//! Word, Excel and PowerPoint attachments in a window of their own, to read and never to change
//! (card ux-142, D120; "Office files" in `docs/02-architecture.md`).
//!
//! The page (`ui/office.html`) is a page of its own, so the rest of the app never loads the
//! packages it is made of. The file is read by a process of its own per window ([`reader`]),
//! which answers reads only and ends with the window, after a time limit or above a memory
//! limit ([`host`], [`memory`]). A page that no longer answers is ended too ([`watch`]).

mod check;
#[cfg(feature = "office-measure")]
pub mod control;
mod copy;
mod failure;
mod host;
mod memory;
pub mod reader;
mod sandbox;
mod tile_text;
mod watch;
mod wire;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use nomailer_core::attachment::safe_file_name;
use nomailer_core::links::Placement;
use nomailer_core::model::EmailId;
use serde::{Deserialize, Serialize};
use tauri::ipc::{InvokeResponseBody, Response};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::commands::blocking;
use crate::mail::App;
use crate::window_state::{Scope, restore, track};
use check::MAX_FILE_BYTES;
use copy::Copy;
use failure::Failure;
use host::Reader;

pub use copy::sweep;

const PREFIX: &str = "office-";
/// Sent to a window when the rest of a large sheet was read.
const SHEET_COMPLETE: &str = "office-sheet-complete";
const MIN: (f64, f64) = (480.0, 400.0);
/// How often the page of a window that ended is loaded again.
const RELOADS: u8 = 2;

/// An attachment, as the page that shows its chip names it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Attachment {
    /// Of a stored message.
    Message { email_id: i64, index: usize },
    /// Of a message file opened under a token.
    Eml { token: String, index: usize },
    /// Of a calendar event.
    Event { event_id: i64, key: String },
    /// Of a draft.
    Draft { draft_id: i64, attachment_id: i64 },
}

impl Attachment {
    /// A message window reaches the files of its message, a composer window those of its draft,
    /// and only the main window any.
    fn may_open(&self, caller: &str) -> bool {
        match self {
            _ if caller == "main" => true,
            Attachment::Message { email_id, .. } => caller == format!("message-{email_id}"),
            Attachment::Draft { draft_id, .. } => caller == format!("composer-{draft_id}"),
            Attachment::Eml { .. } | Attachment::Event { .. } => false,
        }
    }

    /// Its name and content; a message that is not stored yet is fetched. Blocks.
    fn load(&self, handle: &AppHandle) -> Result<(String, Vec<u8>), String> {
        let app = handle.state::<Arc<App>>();
        match self {
            Attachment::Message { email_id, index } => {
                let id = EmailId(*email_id);
                let raw = tauri::async_runtime::block_on(crate::mail::raw(&app, id))?;
                of_message(&raw, *index)
            }
            Attachment::Eml { token, index } => {
                let files = handle.state::<Arc<crate::eml::EmlFiles>>();
                of_message(&files.source(token)?.1, *index)
            }
            Attachment::Event { event_id, key } => {
                crate::calendar::attachment_of(&app, *event_id, key)
            }
            Attachment::Draft {
                draft_id,
                attachment_id,
            } => crate::commands::attachment_of_draft(&app, *draft_id, *attachment_id),
        }
    }
}

impl Source {
    /// The stored message whose place says how careful a link of the file has to be. None for a
    /// file of a draft: what is forwarded is somebody else's, so it is treated as received.
    fn message(&self) -> Option<EmailId> {
        match self {
            Source::Mail(Attachment::Message { email_id, .. }) => Some(EmailId(*email_id)),
            _ => None,
        }
    }
}

fn of_message(raw: &[u8], index: usize) -> Result<(String, Vec<u8>), String> {
    let (info, bytes) =
        nomailer_core::attachment::extract(raw, index).ok_or("The attachment no longer exists.")?;
    Ok((info.name, bytes))
}

/// Where a file comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Source {
    Mail(Attachment),
    /// Only from the measuring build, never from a page.
    #[cfg_attr(not(feature = "office-measure"), allow(dead_code))]
    Local(PathBuf),
}

/// An open window.
struct Shown {
    /// As the page that asked for the window named it, until the file was read.
    name: String,
    source: Source,
    /// Kept while the window is open, so that Save works when the message is gone.
    copy: Option<Arc<Copy>>,
    reader: Option<Arc<Reader>>,
    /// How often the process of its page ended by itself, or was ended.
    ended: u8,
    /// The dialogs the user has open for it.
    asking: Arc<AtomicUsize>,
    /// The user has closed it: nothing takes its place any more.
    closing: bool,
    /// The window it takes the place of, until that one has gone.
    instead_of: Option<String>,
}

impl Shown {
    fn new(name: String, source: Source) -> Shown {
        Shown {
            name,
            source,
            copy: None,
            reader: None,
            ended: 0,
            asking: Arc::default(),
            closing: false,
            instead_of: None,
        }
    }
}

/// A dialog of a window, for as long as it is open.
struct Asking(Arc<AtomicUsize>);

impl Asking {
    fn of(offices: &Offices, label: &str) -> Option<Asking> {
        let count = Arc::clone(&offices.lock().get(label)?.asking);
        count.fetch_add(1, Ordering::Relaxed);
        Some(Asking(count))
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The open windows, by label.
#[derive(Default)]
pub struct Offices {
    shown: Mutex<HashMap<String, Shown>>,
    next: AtomicU64,
}

impl Offices {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Shown>> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends every reader and deletes every copy. Called when the app ends, which does not close
    /// its windows one by one.
    pub fn close_all(&self) {
        let shown = std::mem::take(&mut *self.lock());
        drop(shown);
    }

    /// Whether a window is one of a file, and its page may still be ended.
    fn watched(&self, label: &str) -> bool {
        self.lock().get(label).is_some_and(|s| s.ended <= RELOADS)
    }

    fn asking(&self, label: &str) -> bool {
        let shown = self.lock();
        shown
            .get(label)
            .is_some_and(|s| s.asking.load(Ordering::Relaxed) > 0)
    }

    fn label(&self) -> String {
        format!("{PREFIX}{}", self.next.fetch_add(1, Ordering::Relaxed))
    }

    /// Gives the file of a window to another one, which takes its place. The name of the file;
    /// `None` when the user has closed the window meanwhile.
    fn hand_over(&self, from: &str, to: &str) -> Option<String> {
        let mut shown = self.lock();
        if shown.get(from)?.closing {
            return None;
        }
        let mut own = shown.remove(from)?;
        own.instead_of = Some(from.to_owned());
        let name = own.name.clone();
        shown.insert(to.to_owned(), own);
        Some(name)
    }

    fn holds(&self, label: &str) -> bool {
        self.lock().contains_key(label)
    }

    /// The user closes a window. While another one takes its place, that one is what the user means
    /// too: its label and what it held, which is no longer held here.
    fn close_asked(&self, label: &str) -> Option<(String, Shown)> {
        let mut shown = self.lock();
        if let Some(own) = shown.get_mut(label) {
            own.closing = true;
            return None;
        }
        let taking = |s: &Shown| s.instead_of.as_deref() == Some(label);
        let new = shown.iter().find(|(_, s)| taking(s))?.0.clone();
        shown.remove_entry(&new)
    }

    /// A window has gone: what it held. The one that took its place is on its own from now on.
    fn closed(&self, label: &str) -> Option<Shown> {
        let mut shown = self.lock();
        for other in shown.values_mut() {
            other.instead_of.take_if(|old| old == label);
        }
        shown.remove(label)
    }

    /// Notes that the page of a window ended, which stops its reader. Whether the page may load
    /// again: it then says why the file is not shown, and is not loaded for ever.
    fn page_ended(&self, label: &str) -> bool {
        let mut shown = self.lock();
        let Some(own) = shown.get_mut(label) else {
            return false;
        };
        own.ended = own.ended.saturating_add(1);
        let (reader, again) = (own.reader.take(), own.ended <= RELOADS);
        drop(shown);
        // Not here: this is the main thread, and the process is waited for.
        std::thread::spawn(move || drop(reader));
        again
    }

    /// The reason a window shows no file any more after its page ended.
    fn refused(&self, label: &str) -> Option<Failure> {
        let ended = self.lock().get(label)?.ended > 0;
        ended.then(|| Failure::failed("memory", "the page of the file has ended"))
    }

    #[cfg(feature = "office-measure")]
    fn readers(&self) -> Vec<(String, u32)> {
        let shown = self.lock();
        let pids = shown.iter().filter_map(|(label, s)| {
            let reader = s.reader.as_ref()?;
            Some((label.clone(), reader.pid()))
        });
        pids.collect()
    }
}

/// One of the three kinds of file that are shown.
struct Kind {
    /// The ending of the format without macros, which the copy of a file gets.
    format: &'static str,
    /// Where the size of its windows is remembered.
    key: &'static str,
    /// The size of its first window.
    size: (f64, f64),
}

const KINDS: [Kind; 3] = [
    Kind {
        format: "xlsx",
        key: "office-xlsx",
        size: (1100.0, 720.0),
    },
    Kind {
        format: "docx",
        key: "office-docx",
        size: (900.0, 800.0),
    },
    Kind {
        format: "pptx",
        key: "office-pptx",
        size: (1100.0, 720.0),
    },
];

/// The kind of a file by the ending of its name, `None` when it is not shown.
fn kind_of(name: &str) -> Option<&'static Kind> {
    let ending = name.rsplit_once('.')?.1.to_ascii_lowercase();
    let format = match ending.as_str() {
        "xlsm" => "xlsx",
        "docm" => "docx",
        "pptm" => "pptx",
        other => other,
    };
    KINDS.iter().find(|k| k.format == format)
}

/// Opens the window of a file, or brings the one it is already in to the front.
fn open_window(handle: &AppHandle, name: String, source: Source) -> Result<String, String> {
    let kind = kind_of(&name).ok_or("NoMailer cannot show this kind of file.")?;
    let offices = handle.state::<Offices>();
    let label = {
        let mut shown = offices.lock();
        let open = shown.iter().find(|(_, s)| s.source == source);
        if let Some((label, _)) = open {
            let label = label.clone();
            drop(shown);
            if let Some(window) = handle.get_webview_window(&label) {
                let _ = window.unminimize();
                window.show().map_err(|e| e.to_string())?;
                window.set_focus().map_err(|e| e.to_string())?;
            }
            return Ok(label);
        }
        let label = offices.label();
        // Before the window: its page asks for the file as soon as it runs.
        shown.insert(label.clone(), Shown::new(name.clone(), source));
        label
    };
    if let Err(e) = build(handle, &label, &name, kind, None) {
        offices.lock().remove(&label);
        return Err(e.to_string());
    }
    Ok(label)
}

/// Makes the window of a file that [`Offices`] holds under `label`. `instead`: the window it
/// takes the place of; it is then not shown yet.
fn build(
    handle: &AppHandle,
    label: &str,
    name: &str,
    kind: &'static Kind,
    instead: Option<&Place>,
) -> tauri::Result<WebviewWindow> {
    let builder = WebviewWindowBuilder::new(handle, label, WebviewUrl::App("office.html".into()))
        .title(name)
        .inner_size(kind.size.0, kind.size.1)
        .min_inner_size(MIN.0, MIN.1)
        .on_download(crate::native::on_download);
    #[cfg(feature = "office-measure")]
    let builder = builder.focused(!control::running());
    let builder = match instead {
        Some(place) => builder
            .inner_size(place.size.0, place.size.1)
            .position(place.at.0, place.at.1)
            .focused(false)
            .visible(false),
        None => {
            let builder = restore(handle, builder, kind.key, MIN, Scope::SizeOnly);
            crate::windows::cascaded(handle, builder, PREFIX, kind.key, MIN, kind.size)
        }
    };
    let window = crate::chrome::overlay(builder).build()?;
    crate::windows::remember_opened(handle, label);
    track(&window, kind.key, Scope::SizeOnly);
    let (app, closed) = (handle.clone(), label.to_owned());
    // What a window held goes on a thread of its own: that stops the reader, whatever it is doing,
    // and deletes the copy of the file, and waiting for a process has no place on the main one.
    window.on_window_event(move |event| match event {
        // Only when the user closes the window, not when it is destroyed to be replaced.
        tauri::WindowEvent::CloseRequested { .. } => {
            if let Some((new, gone)) = app.state::<Offices>().close_asked(&closed) {
                let window = app.get_webview_window(&new);
                std::thread::spawn(move || {
                    // Not there yet: `replace` finds that its file has gone.
                    let _ = window.map(|w| w.destroy());
                    drop(gone);
                });
            }
        }
        tauri::WindowEvent::Destroyed => {
            let gone = app.state::<Offices>().closed(&closed);
            std::thread::spawn(move || drop(gone));
        }
        _ => {}
    });
    let (open, held, stuck) = (handle.clone(), handle.clone(), handle.clone());
    let own = label.to_owned();
    let (own_open, own_held) = (own.clone(), own.clone());
    watch::watch(
        window.clone(),
        move || open.state::<Offices>().watched(&own_open),
        move || held.state::<Offices>().asking(&own_held),
        move || replace(&stuck, &own),
    );
    Ok(window)
}

/// Where a window is and how it is seen, in logical pixels.
struct Place {
    at: (f64, f64),
    size: (f64, f64),
    focused: bool,
    visible: bool,
    minimized: bool,
    maximized: bool,
    fullscreen: bool,
}

impl Place {
    fn of(window: &WebviewWindow) -> tauri::Result<Place> {
        let scale = window.scale_factor()?;
        let at = window.outer_position()?.to_logical::<f64>(scale);
        let size = window.inner_size()?.to_logical::<f64>(scale);
        Ok(Place {
            at: (at.x, at.y),
            size: (size.width, size.height),
            focused: window.is_focused()?,
            visible: window.is_visible()?,
            minimized: window.is_minimized()?,
            maximized: window.is_maximized()?,
            fullscreen: window.is_fullscreen()?,
        })
    }

    /// Shows `new` as `old` was seen. It takes the focus only from `old` itself, and otherwise
    /// comes in front of nothing the user works in.
    fn take(&self, old: &WebviewWindow, new: &WebviewWindow) -> tauri::Result<()> {
        if self.minimized {
            return new.minimize();
        }
        if !self.visible {
            return Ok(());
        }
        if self.maximized {
            new.maximize()?;
        }
        if self.fullscreen {
            new.set_fullscreen(true)?;
        }
        if self.focused {
            new.show()?;
            return new.set_focus();
        }
        show_beside(old, new)
    }
}

/// Shows a window right behind another one, without the focus.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn show_beside(old: &WebviewWindow, new: &WebviewWindow) -> tauri::Result<()> {
    let (old, shown) = (old.clone(), new.clone());
    new.run_on_main_thread(move || {
        let (Ok(old), Ok(new)) = (old.ns_window(), shown.ns_window()) else {
            return;
        };
        let (old, new) = (
            old.cast::<objc2::runtime::AnyObject>(),
            new.cast::<objc2::runtime::AnyObject>(),
        );
        // `NSWindowBelow`.
        const BELOW: isize = -1;
        // SAFETY: both are the `NSWindow`s of windows that `old` and `shown` keep, used on the main
        // thread; `windowNumber` takes nothing and returns an `NSInteger`, and
        // `orderWindow:relativeTo:` takes an `NSInteger` for the order and one for the window.
        unsafe {
            let number: isize = objc2::msg_send![&*old, windowNumber];
            let _: () = objc2::msg_send![&*new, orderWindow: BELOW, relativeTo: number];
        }
    })
}

#[cfg(not(target_os = "macos"))]
fn show_beside(_old: &WebviewWindow, new: &WebviewWindow) -> tauri::Result<()> {
    new.show()
}

/// Ends the page of a window that no longer answers. A page cannot be made to stop, but its window
/// can go, and its process goes with it. Another window takes its place first, so that the app is
/// never without one; its page says that the file is too large, as after a page that ended by
/// itself. When the user closes the old window meanwhile, the other one goes too. Not on the main
/// thread.
fn replace(handle: &AppHandle, label: &str) {
    let offices = handle.state::<Offices>();
    let Some(old) = handle.get_webview_window(label) else {
        return;
    };
    // Counts as an end whatever follows, and stops the reader.
    if !offices.page_ended(label) {
        return;
    }
    let new = offices.label();
    let Some(name) = offices.hand_over(label, &new) else {
        return;
    };
    crate::logging::warn("office", "a page did not answer and was ended");
    let made = || -> tauri::Result<()> {
        let kind = kind_of(&name).ok_or(tauri::Error::WindowNotFound)?;
        let place = Place::of(&old)?;
        let window = build(handle, &new, &name, kind, Some(&place))?;
        // Closed before there was a window to destroy. From here on closing the old one finds it.
        if !offices.holds(&new) {
            return window.destroy();
        }
        let taken = place.take(&old, &window);
        // Never left where nobody sees it.
        if taken.is_err() && place.visible {
            return window.show();
        }
        taken
    };
    if let Err(e) = made() {
        crate::logging::warn("office", &format!("a window could not be replaced: {e}"));
        // Without a window nobody would close the file.
        if handle.get_webview_window(&new).is_none() {
            offices.lock().remove(&new);
        }
    }
    let _ = old.destroy();
}

/// The process of a page has ended, most likely because it needed too much memory. A window of the
/// app loads its page again, as Tauri does when nobody asks; the window of an Office file does not
/// read the file again, which would only end the same way.
#[cfg(target_os = "macos")]
pub fn on_page_ended(webview: &tauri::Webview) {
    let label = webview.label();
    let again = !label.starts_with(PREFIX) || webview.state::<Offices>().page_ended(label);
    if again {
        let _ = webview.reload();
    }
}

/// Opens an attachment in a window that shows it. `name` is the name on its chip; it chooses the
/// size of the window and is its title until the file was read.
///
/// Async because creating a window from a synchronous command deadlocks on Windows.
#[tauri::command]
pub async fn open_office_file(
    webview: tauri::Webview,
    handle: AppHandle,
    file: Attachment,
    name: String,
) -> Result<(), String> {
    if !file.may_open(webview.label()) {
        return Err("This window cannot open that file.".into());
    }
    open_window(&handle, safe_file_name(&name), Source::Mail(file)).map(|_| ())
}

/// What a page is told about its file.
#[derive(Serialize)]
pub struct Opened {
    name: String,
    #[serde(flatten)]
    checked: serde_json::Value,
}

/// The source and, once it was read, the copy of the calling window's file.
fn own(offices: &Offices, label: &str) -> Result<(Source, Option<Arc<Copy>>, String), String> {
    let shown = offices.lock();
    let own = shown.get(label).ok_or("This window has no file.")?;
    Ok((own.source.clone(), own.copy.clone(), own.name.clone()))
}

/// The name of the calling window's file, before anything of it was read.
#[tauri::command]
pub fn office_name(window: WebviewWindow, offices: State<'_, Offices>) -> Result<String, String> {
    own(&offices, window.label()).map(|(_, _, name)| name)
}

/// The copy of the calling window's file, made now when there is none.
fn copy_of(handle: &AppHandle, label: &str) -> Result<(Arc<Copy>, String), Failure> {
    let failed = |code: &str, e: String| Failure::failed(code, e);
    let offices = handle.state::<Offices>();
    let (source, copy, name) = own(&offices, label).map_err(|e| failed("closed", e))?;
    if let Some(copy) = copy {
        return Ok((copy, name));
    }
    let (name, bytes) = match source {
        Source::Mail(file) => file.load(handle).map_err(|e| failed("not_loaded", e))?,
        Source::Local(path) => {
            let bytes = std::fs::read(&path).map_err(|e| failed("not_loaded", e.to_string()))?;
            (name, bytes)
        }
    };
    let name = safe_file_name(&name);
    let kind = kind_of(&name).ok_or_else(|| failed("unsupported", "not a shown file".into()))?;
    let copy = Copy::new(kind.format, &bytes).map_err(|e| failed("internal", e.to_string()))?;
    let copy = Arc::new(copy);
    // Closed meanwhile: the copy goes as it is dropped here.
    let mut shown = offices.lock();
    let own = shown
        .get_mut(label)
        .ok_or_else(|| failed("closed", "the window has closed".into()))?;
    own.name.clone_from(&name);
    own.copy = Some(Arc::clone(&copy));
    Ok((copy, name))
}

/// Reads and checks the file of the calling window; also asked by Try again. Errors are a
/// [`Failure`] as JSON.
#[tauri::command]
pub async fn office_open(
    window: WebviewWindow,
    offices: State<'_, Offices>,
) -> Result<Opened, String> {
    let label = window.label().to_owned();
    if let Some(why) = offices.refused(&label) {
        return Err(why.text());
    }
    let internal = |e: String| Failure::failed("internal", e).text();
    let to = window.clone();
    let start = move || -> Result<(Reader, String), Failure> {
        let (copy, name) = copy_of(to.app_handle(), to.label())?;
        let size = std::fs::metadata(&copy.file).map_or(0, |m| m.len());
        if size > MAX_FILE_BYTES {
            return Err(Failure::failed("too_large", "the file is too large"));
        }
        let program =
            std::env::current_exe().map_err(|e| Failure::failed("internal", e.to_string()))?;
        let tell = move |event: String| {
            if let Ok(event) = serde_json::from_str::<serde_json::Value>(&event) {
                let _ = to.emit_to(to.label(), SHEET_COMPLETE, event);
            }
        };
        let reader = Reader::start(&program, &copy.file, memory::LIMIT, tell);
        let reader = reader.map_err(|e| Failure::failed("internal", e.to_string()))?;
        Ok((reader, name))
    };
    let started = tauri::async_runtime::spawn_blocking(start).await;
    let (reader, name) = started
        .map_err(|e| internal(e.to_string()))?
        .map_err(|e| e.text())?;
    let reader = Arc::new(reader);
    match offices.lock().get_mut(&label) {
        Some(shown) => shown.reader = Some(Arc::clone(&reader)),
        // Closed meanwhile: the reader stops as it is dropped here.
        None => return Err(Failure::failed("closed", "the window has closed").text()),
    }
    let _ = window.set_title(&name);
    let checked = reader.ask("open", serde_json::Value::Null).await;
    if checked.is_err() {
        // Nothing more is asked of a refused file, so its process goes at once. The copy stays
        // for Save.
        if let Some(shown) = offices.lock().get_mut(&label) {
            shown.reader = None;
        }
    }
    let checked = match checked? {
        InvokeResponseBody::Json(text) => {
            serde_json::from_str(&text).map_err(|e| internal(e.to_string()))?
        }
        InvokeResponseBody::Raw(_) => return Err(internal("not an answer".into())),
    };
    Ok(Opened { name, checked })
}

/// Asks the reader of the calling window. It knows reads only (`reader::Ask`).
#[tauri::command]
pub async fn office_read(
    window: WebviewWindow,
    offices: State<'_, Offices>,
    method: String,
    args: Option<serde_json::Value>,
) -> Result<Response, String> {
    let reader = offices
        .lock()
        .get(window.label())
        .and_then(|s| s.reader.clone());
    let Some(reader) = reader else {
        return Err(Failure::invalid("not_open", "the window has no open file").text());
    };
    let answer = reader.ask(&method, args.unwrap_or_default()).await;
    answer.map(Response::new)
}

/// Saves the file of the calling window where the user chooses, or with `open` opens it in the
/// system's default application, as `save_attachment` does. Also for a file that could not be
/// shown.
#[tauri::command]
pub async fn office_save(window: WebviewWindow, open: bool) -> Result<Option<String>, String> {
    let asking = Asking::of(&window.state::<Offices>(), window.label());
    blocking(move || {
        let _asking = asking;
        let (copy, name) = copy_of(window.app_handle(), window.label()).map_err(|e| e.message)?;
        let bytes = std::fs::read(&copy.file).map_err(|e| format!("Cannot read the file: {e}"))?;
        crate::files::save_or_open_bytes(&name, &bytes, open, window.label())
    })
    .await
}

#[derive(Serialize)]
pub struct OfficeLink {
    #[serde(flatten)]
    link: crate::commands::LinkDto,
    /// Nothing of the text it is shown with can be seen.
    blank: bool,
}

/// What the core says of a link of the file with the text of its cell: the page shows where it
/// goes, and asks before a suspicious one opens (card ux-101, D97). `None` for what is not a web
/// address. A file from Junk asks for every link, as its message does.
#[tauri::command]
pub async fn office_link(
    window: WebviewWindow,
    offices: State<'_, Offices>,
    url: String,
    text: String,
) -> Result<Option<OfficeLink>, String> {
    let (source, _, _) = own(&offices, window.label())?;
    let handle = window.app_handle().clone();
    blocking(move || {
        let place = match source.message() {
            Some(id) => crate::mail::link_placement(&handle.state::<Arc<App>>(), id)?,
            None => Placement::default(),
        };
        let link = nomailer_core::links::classify(&url, &[&text], place);
        Ok(link.map(|link| OfficeLink {
            link: link.into(),
            blank: nomailer_core::links::shows_nothing(&text),
        }))
    })
    .await
}

/// Opens a link of the file in the browser; the page asked first when it looks suspicious.
#[tauri::command]
pub async fn office_open_link(url: String) -> Result<(), String> {
    crate::commands::open_mail_link(url).await
}

/// Closes the calling window (Ctrl+W, where no menu bar does it).
#[tauri::command]
pub fn office_close(window: WebviewWindow) -> Result<(), String> {
    window.close().map_err(|e| e.to_string())
}

#[cfg(feature = "office-measure")]
fn open_local(handle: &AppHandle, path: PathBuf) -> Result<String, String> {
    let name = path.file_name().unwrap_or_default();
    let name = name.to_string_lossy().into_owned();
    open_window(handle, name, Source::Local(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_three_formats_are_taken() {
        let format = |name: &str| kind_of(name).map(|k| k.format);
        assert_eq!(format("Plan.XLSX"), Some("xlsx"));
        assert_eq!(format("a.b.docx"), Some("docx"));
        assert_eq!(format("deck.pptx"), Some("pptx"));
        assert_eq!(format("count.xlsm"), Some("xlsx"));
        assert_eq!(format("form.DOCM"), Some("docx"));
        assert_eq!(format("show.pptm"), Some("pptx"));
        for name in [
            "old.xls",
            "a.doc",
            "a.ppt",
            "a.xlsb",
            "a.ods",
            "docx",
            "x.docx.exe",
            "",
        ] {
            assert_eq!(format(name), None, "{name}");
        }
    }

    #[test]
    fn a_file_whose_page_ended_is_not_read_again() {
        let offices = Offices::default();
        for label in ["office-1", "office-2"] {
            let shown = Shown::new("a.docx".into(), Source::Local(label.into()));
            offices.lock().insert(label.into(), shown);
        }
        assert_eq!(offices.refused("office-1"), None);
        assert!(offices.page_ended("office-1"));
        assert_eq!(offices.refused("office-1").unwrap().code, "memory");
        assert_eq!(offices.refused("office-2"), None);
        // A page that ends even without the file is left alone in the end.
        assert!(offices.page_ended("office-1") && !offices.page_ended("office-1"));
        assert!(!offices.page_ended("office-9"));
    }

    #[test]
    fn the_window_in_place_of_another_has_its_file_and_does_not_read_it() {
        let offices = Offices::default();
        let (old, new) = (offices.label(), offices.label());
        assert_ne!(old, new);
        let shown = Shown::new("a.pptx".into(), Source::Local("a".into()));
        offices.lock().insert(old.clone(), shown);
        assert!(offices.watched(&old) && !offices.asking(&old));
        let asking = Asking::of(&offices, &old);
        assert!(offices.asking(&old));
        drop(asking);
        assert!(!offices.asking(&old));
        assert!(offices.page_ended(&old));
        assert_eq!(offices.hand_over(&old, &new).as_deref(), Some("a.pptx"));
        // Nothing asks about the old one any more, and the new one says why there is no file.
        assert!(!offices.watched(&old) && offices.watched(&new));
        assert_eq!(offices.refused(&new).unwrap().code, "memory");
        assert_eq!(offices.hand_over(&old, "office-9"), None);
        assert!(Asking::of(&offices, &old).is_none());
        // Its page is not replaced for ever either.
        while offices.page_ended(&new) {}
        assert!(!offices.watched(&new));
    }

    #[test]
    fn a_window_closed_while_it_is_replaced_leaves_nothing() {
        let shown = || {
            let offices = Offices::default();
            let own = Shown::new("a.xlsx".into(), Source::Local("a".into()));
            offices.lock().insert("old".into(), own);
            offices
        };
        let empty = |offices: &Offices| offices.lock().is_empty();

        // Closed before its file is handed over: nothing takes its place, and the file goes with it.
        let offices = shown();
        assert!(offices.close_asked("old").is_none());
        assert!(offices.hand_over("old", "new").is_none() && !offices.holds("new"));
        assert!(offices.closed("old").is_some() && empty(&offices));

        // After that, whether the new window is there yet or not: the file goes at once.
        let offices = shown();
        assert!(offices.hand_over("old", "new").is_some() && offices.holds("new"));
        let (new, _) = offices.close_asked("old").unwrap();
        assert_eq!(new, "new");
        assert!(!offices.holds("new") && empty(&offices));
        assert!(offices.closed("old").is_none() && offices.closed("new").is_none());

        // The old one is destroyed by the shell: the new one stays, and closes like any other.
        let offices = shown();
        assert!(offices.hand_over("old", "new").is_some());
        assert!(offices.closed("old").is_none() && offices.holds("new"));
        assert!(offices.close_asked("old").is_none() && offices.holds("new"));
        assert!(offices.close_asked("new").is_none() && offices.holds("new"));
        assert!(offices.closed("new").is_some() && empty(&offices));
    }

    #[test]
    fn closing_a_window_leaves_the_others_that_are_replaced() {
        let offices = Offices::default();
        for (old, new) in [("old-1", "new-1"), ("old-2", "new-2")] {
            let own = Shown::new("a.docx".into(), Source::Local(old.into()));
            offices.lock().insert(old.into(), own);
            assert!(offices.hand_over(old, new).is_some());
        }
        assert_eq!(offices.close_asked("old-2").unwrap().0, "new-2");
        assert!(offices.holds("new-1") && !offices.holds("new-2"));
        // The one that took a place can be replaced in its turn.
        assert!(offices.closed("old-1").is_none());
        assert!(offices.hand_over("new-1", "next").is_some());
        assert_eq!(offices.close_asked("new-1").unwrap().0, "next");
    }

    #[test]
    fn links_of_a_draft_are_as_those_of_a_received_file() {
        let source = |text: &str| Source::Mail(serde_json::from_str(text).unwrap());
        let of_message = source(r#"{"kind":"message","emailId":7,"index":0}"#);
        assert_eq!(of_message.message(), Some(EmailId(7)));
        let of_draft = source(r#"{"kind":"draft","draftId":7,"attachmentId":1}"#);
        assert_eq!(of_draft.message(), None);
        let place = Placement::default();
        assert!(!place.own && !place.junk);
    }

    #[test]
    fn a_window_opens_only_what_it_shows() {
        let file: Attachment =
            serde_json::from_str(r#"{"kind":"message","emailId":7,"index":0}"#).unwrap();
        assert!(file.may_open("main") && file.may_open("message-7"));
        for other in [
            "message-77",
            "message-8",
            "composer-7",
            "settings",
            "office-7",
        ] {
            assert!(!file.may_open(other), "{other}");
        }
        let file: Attachment =
            serde_json::from_str(r#"{"kind":"draft","draftId":7,"attachmentId":1}"#).unwrap();
        assert!(file.may_open("main") && file.may_open("composer-7"));
        assert!(!file.may_open("composer-8") && !file.may_open("message-7"));
        for text in [
            r#"{"kind":"event","eventId":1,"key":"a"}"#,
            r#"{"kind":"eml","token":"t","index":0}"#,
        ] {
            let file: Attachment = serde_json::from_str(text).unwrap();
            assert!(file.may_open("main"));
            assert!(!file.may_open("message-1") && !file.may_open("composer-1"));
        }
        // No page can name a file of the computer.
        assert!(serde_json::from_str::<Attachment>(r#"{"kind":"local","path":"/a"}"#).is_err());
    }
}
