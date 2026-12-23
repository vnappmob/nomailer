//! The notification of an event reminder on Windows (card ux-138): a menu of
//! snooze times with the buttons Snooze and Dismiss, as Outlook has it.
//!
//! Windows puts the buttons of a toast in one row of equal widths, so the
//! five actions the other systems get were all cut to "Snooze". The
//! notification plugin can only add buttons, so this toast is made here,
//! from the system's own XML format. It is posted under the same app id as
//! the plugin's, and its response comes back as the same action ids.
//!
//! Nothing here logs titles, bodies or ids.

/// The id of the menu, under which Windows reports the chosen time.
const MENU: &str = "time";
/// What the Snooze button reports; the menu says for how long.
const SNOOZE: &str = "snooze";

/// The toast as XML: title and body, the menu with the first of `times`
/// chosen, Snooze, and `dismiss`. Each item is an action id and its label.
pub fn xml(title: &str, body: &str, times: &[(&str, &str)], dismiss: (&str, &str)) -> String {
    let mut out = String::from("<toast><visual><binding template=\"ToastGeneric\">");
    for text in [title, body] {
        out.push_str(&format!("<text>{}</text>", escape(text)));
    }
    out.push_str("</binding></visual><audio silent=\"true\"/><actions>");
    let first = times.first().map_or("", |(id, _)| id);
    out.push_str(&format!(
        "<input id=\"{MENU}\" type=\"selection\" title=\"Snooze for\" defaultInput=\"{}\">",
        escape(first)
    ));
    for (id, label) in times {
        out.push_str(&format!(
            "<selection id=\"{}\" content=\"{}\"/>",
            escape(id),
            escape(label)
        ));
    }
    out.push_str("</input>");
    for (id, label) in [(SNOOZE, "Snooze"), dismiss] {
        out.push_str(&format!(
            "<action content=\"{}\" arguments=\"{}\"/>",
            escape(label),
            escape(id)
        ));
    }
    out.push_str("</actions></toast>");
    out
}

/// Text for XML content and attributes. Characters XML 1.0 does not allow
/// are left out: one of them in an event's title would refuse the toast.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(' '),
            '\u{0}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

/// The action id of a response: the chosen time for Snooze, the button's own
/// id for another button, `tap` for a click on the toast itself. `None` when
/// Snooze comes without a time.
fn action(arguments: &str, chosen: Option<String>, tap: &str) -> Option<String> {
    match arguments {
        "" => Some(tap.to_owned()),
        SNOOZE => chosen.filter(|c| !c.is_empty()),
        other => Some(other.to_owned()),
    }
}

/// The toasts shown last. Windows reports a response to the object that was
/// shown, so it is kept instead of relying on the system to hold it; the
/// oldest goes first, so the list stays short in an app that runs for weeks.
#[cfg(target_os = "windows")]
static SHOWN: std::sync::Mutex<
    std::collections::VecDeque<windows::UI::Notifications::ToastNotification>,
> = std::sync::Mutex::new(std::collections::VecDeque::new());

/// How many toasts [`SHOWN`] keeps.
#[cfg(target_os = "windows")]
const KEPT: usize = 32;

/// Shows a toast made by [`xml`]. `respond` gets the action id of what the
/// user does with it, on a thread of its own, also after the toast moved to
/// the notification centre, while the app runs.
#[cfg(target_os = "windows")]
pub fn show(
    app_id: &str,
    xml: &str,
    tap: &'static str,
    respond: impl Fn(&str) + Clone + Send + 'static,
) -> windows::core::Result<()> {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::{IPropertyValue, TypedEventHandler};
    use windows::UI::Notifications::{
        ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
    };
    use windows::core::{HSTRING, IInspectable, Interface};

    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&document)?;
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
        move |_, args| {
            let Some(args) = args.as_ref() else {
                return Ok(());
            };
            let args = args.cast::<ToastActivatedEventArgs>()?;
            let chosen = args
                .UserInput()
                .and_then(|input| input.Lookup(&HSTRING::from(MENU)))
                .and_then(|value| value.cast::<IPropertyValue>())
                .and_then(|value| value.GetString())
                .ok()
                .map(|value| value.to_string());
            if let Some(action) = action(&args.Arguments()?.to_string(), chosen, tap) {
                // Off the system's callback thread, since a response may open
                // windows and write to the store.
                let respond = respond.clone();
                std::thread::spawn(move || respond(&action));
            }
            Ok(())
        },
    ))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id))?.Show(&toast)?;
    let mut shown = SHOWN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if shown.len() == KEPT {
        shown.pop_front();
    }
    shown.push_back(toast);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMES: &[(&str, &str)] = &[("snooze-5", "5 minutes"), ("snooze-60", "1 hour")];

    #[test]
    fn the_times_are_a_menu_and_only_two_buttons_share_the_row() {
        let xml = xml("Review", "10:00, Room 2", TIMES, ("dismiss", "Dismiss"));
        assert_eq!(
            xml,
            "<toast><visual><binding template=\"ToastGeneric\">\
             <text>Review</text><text>10:00, Room 2</text></binding></visual>\
             <audio silent=\"true\"/><actions>\
             <input id=\"time\" type=\"selection\" title=\"Snooze for\" defaultInput=\"snooze-5\">\
             <selection id=\"snooze-5\" content=\"5 minutes\"/>\
             <selection id=\"snooze-60\" content=\"1 hour\"/></input>\
             <action content=\"Snooze\" arguments=\"snooze\"/>\
             <action content=\"Dismiss\" arguments=\"dismiss\"/></actions></toast>"
        );
    }

    #[test]
    fn an_events_title_cannot_add_markup_or_refuse_the_toast() {
        let xml = xml(
            "A & B </text><action content=\"x\"/>\u{1}\u{b}",
            "one\r\ntwo",
            TIMES,
            ("dismiss", "Dismiss"),
        );
        assert!(xml.contains(
            "<text>A &amp; B &lt;/text&gt;&lt;action content=&quot;x&quot;/&gt;</text>\
             <text>one  two</text>"
        ));
        assert_eq!(xml.matches("<action ").count(), 2);
    }

    #[test]
    fn a_response_names_the_action() {
        let act = |a: &str, c: Option<&str>| action(a, c.map(str::to_owned), "tap");
        assert_eq!(act("", Some("snooze-5")).as_deref(), Some("tap"));
        assert_eq!(
            act("snooze", Some("snooze-60")).as_deref(),
            Some("snooze-60")
        );
        assert_eq!(act("dismiss", Some("snooze-5")).as_deref(), Some("dismiss"));
        assert_eq!(act("snooze", None), None);
        assert_eq!(act("snooze", Some("")), None);
    }
}
