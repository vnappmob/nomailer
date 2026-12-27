//! The shell's side of an open Office file: the reader process and its questions.

use std::collections::HashMap;
use std::io::{self, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

use tauri::ipc::InvokeResponseBody;
use tokio::sync::oneshot;

use super::failure::Failure;
use super::memory;
use super::wire::{self, Kind};

/// The argument that makes the app's binary a reader. Not for people.
pub const ARGUMENT: &str = "--office-reader";

/// How long a file may take until something of it can be drawn, and one question after that.
/// Then the reader is stopped, and with it the file.
const DEADLINE: Duration = Duration::from_secs(20);

/// The questions whose answer is something to draw.
const DRAWINGS: [&str; 3] = ["tile", "wordPage", "deckSlide"];

/// `Err` holds a [`Failure`] as JSON.
type Answer = Result<InvokeResponseBody, String>;
/// Who waits for an answer, and how long it may be.
struct Asked {
    tell: oneshot::Sender<Answer>,
    longest: u32,
}
/// The questions without an answer; `None` once the reader has gone.
type Waiting = Mutex<Option<HashMap<u64, Asked>>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why the shell ended a reader, or why one ended on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Closed,
    Time,
    Memory,
    /// It crashed, or something else ended it.
    Itself,
}

impl End {
    fn failure(self) -> Failure {
        let (code, message) = match self {
            End::Closed => ("closed", "the window has closed"),
            End::Time => ("timeout", "the file took too long to read"),
            End::Memory => ("memory", "the file needs too much memory"),
            End::Itself => ("reader_stopped", "the reader has stopped"),
        };
        Failure::failed(code, message)
    }
}

/// The process, shared by the reader, the thread that takes its answers and the watch.
struct Process {
    child: Mutex<Child>,
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    guard: memory::Guard,
    waiting: Waiting,
    ended: Mutex<Option<End>>,
    /// The most memory it used, noted as it ends; 0 where only the system watches it.
    peak: AtomicU64,
    /// Wakes the watch when a question comes or the process ends.
    news: Condvar,
}

impl Process {
    /// Ends the process and reaps it at once, so no process entry is left behind. The first
    /// reason stays.
    fn stop(&self, why: End) {
        lock(&self.ended).get_or_insert(why);
        let mut child = lock(&self.child);
        let _ = child.kill();
        #[cfg(target_os = "macos")]
        if let Ok(None) = child.try_wait()
            && let Some(used) = memory::usage(&child)
        {
            self.peak.fetch_max(used.peak, Ordering::Relaxed);
        }
        let _ = child.wait();
        drop(child);
        self.news.notify_all();
    }

    /// After the process closed its side: notes why, when the shell did not end it.
    fn has_gone(&self) {
        let mut child = lock(&self.child);
        let _ = child.kill();
        let ended = child.wait();
        drop(child);
        #[cfg(not(target_os = "macos"))]
        let why = match ended {
            Ok(ended) if self.guard.was_reached(ended) => End::Memory,
            _ => End::Itself,
        };
        #[cfg(target_os = "macos")]
        let (why, _) = (End::Itself, ended);
        lock(&self.ended).get_or_insert(why);
        // Whoever still waits learns it by the dropped senders.
        lock(&self.waiting).take();
        self.news.notify_all();
    }

    fn gone(&self) -> String {
        let why = *lock(&self.ended);
        why.unwrap_or(End::Itself).failure().text()
    }

    /// Looks at the memory of the process until it ends, and ends it above `limit`.
    #[cfg(target_os = "macos")]
    fn watch(&self, limit: u64) {
        let mut pause = memory::LOOK;
        let mut time = 0;
        loop {
            // Under the lock nobody reaps the process, so its id is still its own.
            let mut child = lock(&self.child);
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            let used = memory::usage(&child);
            drop(child);
            if let Some(used) = used {
                self.peak.fetch_max(used.peak, Ordering::Relaxed);
            }
            // A process that cannot be watched is not let run either.
            let Some(used) = used.filter(|used| used.bytes <= limit) else {
                return self.stop(End::Memory);
            };
            let waiting = lock(&self.waiting);
            let Some(asked) = waiting.as_ref() else {
                return;
            };
            pause = if !asked.is_empty() || used.time != time {
                memory::LOOK
            } else {
                (pause * 2).min(memory::LOOK_IDLE)
            };
            time = used.time;
            drop(
                self.news
                    .wait_timeout(waiting, pause)
                    .unwrap_or_else(PoisonError::into_inner),
            );
        }
    }
}

/// A running reader. Dropping it stops the process, whatever it is doing.
pub struct Reader {
    process: Arc<Process>,
    /// To the thread that writes the questions: a reader that takes none must not block the shell.
    questions: mpsc::Sender<(u64, String)>,
    next: AtomicU64,
    /// When the first drawing must be there.
    due: Instant,
    drawn: AtomicBool,
}

impl Reader {
    /// Starts `program` as a reader of `file` that may use `limit` bytes. `on_event` gets what
    /// it says unasked, as JSON.
    pub fn start(
        program: &Path,
        file: &Path,
        limit: u64,
        on_event: impl Fn(String) + Send + 'static,
    ) -> io::Result<Reader> {
        let mut command = Command::new(program);
        command
            .arg(ARGUMENT)
            .arg(file)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // The user's own fonts are found from the first, Windows programs do not start without
        // the second, and a Linux package may keep its libraries where the third says.
        for name in ["HOME", "SystemRoot", "LD_LIBRARY_PATH"] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW: no console opens.
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn()?;
        // The reader does nothing before the first question, so the limit is in time.
        let ready = match (child.stdin.take(), child.stdout.take()) {
            (Some(to), Some(from)) => memory::Guard::put(&child, limit).map(|g| (to, from, g)),
            _ => Err(io::Error::other("the reader has no pipes")),
        };
        let (mut to, from, guard) = match ready {
            Ok(ready) => ready,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        };
        let process = Arc::new(Process {
            child: Mutex::new(child),
            guard,
            waiting: Mutex::new(Some(HashMap::new())),
            ended: Mutex::new(None),
            peak: AtomicU64::new(0),
            news: Condvar::new(),
        });
        let (questions, asked) = mpsc::channel::<(u64, String)>();
        // From here on dropping it ends the process, also when a thread does not start.
        let reader = Reader {
            process,
            questions,
            next: AtomicU64::new(1),
            due: Instant::now() + DEADLINE,
            drawn: AtomicBool::new(false),
        };
        #[cfg(target_os = "macos")]
        {
            let process = Arc::clone(&reader.process);
            std::thread::Builder::new()
                .name("office-memory".into())
                .spawn(move || process.watch(limit))?;
        }
        std::thread::Builder::new()
            .name("office-questions".into())
            .spawn(move || {
                for (id, question) in asked {
                    if wire::write(&mut to, Kind::Ask, id, question.as_bytes()).is_err() {
                        // It has gone, which the thread below notices.
                        return;
                    }
                }
            })?;
        let process = Arc::clone(&reader.process);
        std::thread::Builder::new()
            .name("office-answers".into())
            .spawn(move || {
                let mut from = BufReader::new(from);
                // Nothing is taken that nobody asked for.
                let longest = |kind, id: u64| match kind {
                    Kind::Json | Kind::Bytes => lock(&process.waiting)
                        .as_ref()
                        .and_then(|w| w.get(&id))
                        .map_or(0, |asked| asked.longest),
                    _ => wire::SMALL,
                };
                while let Ok(Some(frame)) = wire::read(&mut from, longest) {
                    let text = |bytes| String::from_utf8(bytes).unwrap_or_default();
                    let answer = match frame.kind {
                        Kind::Json => Ok(InvokeResponseBody::Json(text(frame.payload))),
                        Kind::Bytes => Ok(InvokeResponseBody::Raw(frame.payload)),
                        Kind::Error => Err(text(frame.payload)),
                        Kind::Event => {
                            on_event(text(frame.payload));
                            continue;
                        }
                        Kind::Ask => continue,
                    };
                    let asked = lock(&process.waiting)
                        .as_mut()
                        .and_then(|w| w.remove(&frame.id));
                    if let Some(asked) = asked {
                        let _ = asked.tell.send(answer);
                    }
                }
                process.has_gone();
            })?;
        Ok(reader)
    }

    /// The process, for measuring.
    #[cfg_attr(not(feature = "office-measure"), allow(dead_code))]
    pub fn pid(&self) -> u32 {
        lock(&self.process.child).id()
    }

    /// The most memory the process used so far, for measuring; macOS only.
    #[allow(dead_code)] // Read by tests/office_reader.rs.
    pub fn peak(&self) -> u64 {
        self.process.peak.load(Ordering::Relaxed)
    }

    /// The answer to one question. A reader that is too slow, or needs too much memory, is
    /// stopped, and every question after that gets the same reason.
    pub async fn ask(&self, method: &str, args: serde_json::Value) -> Answer {
        let time = if self.drawn.load(Ordering::Relaxed) {
            DEADLINE
        } else {
            self.due.saturating_duration_since(Instant::now())
        };
        let answer = self.ask_within(method, args, time).await;
        if answer.is_ok() && DRAWINGS.contains(&method) {
            self.drawn.store(true, Ordering::Relaxed);
        }
        answer
    }

    async fn ask_within(&self, method: &str, args: serde_json::Value, time: Duration) -> Answer {
        let process = &self.process;
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let question = if args.is_null() {
            serde_json::json!({ "method": method })
        } else {
            serde_json::json!({ "method": method, "args": args })
        };
        let (tell, answer) = oneshot::channel();
        match lock(&process.waiting).as_mut() {
            Some(waiting) => waiting.insert(
                id,
                Asked {
                    tell,
                    longest: wire::longest(method),
                },
            ),
            None => return Err(process.gone()),
        };
        process.news.notify_all();
        // Fails only when the reader has gone, and then the sender was dropped or is soon.
        let _ = self.questions.send((id, question.to_string()));
        match tokio::time::timeout(time, answer).await {
            Ok(answer) => answer.unwrap_or_else(|_| Err(process.gone())),
            Err(_) => {
                process.stop(End::Time);
                Err(process.gone())
            }
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.process.stop(End::Closed);
    }
}
