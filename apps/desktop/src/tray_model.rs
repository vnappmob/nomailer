//! What the tray menu shows (card ux-107, D102; architecture document,
//! "Tray"): a pure function from a snapshot of the local store and the
//! shell's state to the menu's items, the icon and the tooltip. `tray.rs`
//! reads the snapshot and turns the items into a native menu.

use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

/// The newest unread messages listed.
pub const MESSAGES: usize = 5;
/// The meetings listed under Today.
pub const MEETINGS: usize = 4;
/// The longest sender name, in grapheme clusters.
const SENDER_MAX: usize = 22;
/// The longest line, in grapheme clusters.
const LINE_MAX: usize = 60;
/// The longest account name of the counts-only menu.
const ACCOUNT_MAX: usize = 30;

/// One of the user's own mail accounts, in the order of the folder pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountLine {
    pub id: i64,
    /// Its Inbox (local id), if it has one.
    pub inbox: Option<i64>,
    pub name: String,
    /// Unread messages in its Inboxes.
    pub unread: u32,
    /// The colour of the account, `#rrggbb`.
    pub colour: [u8; 3],
}

/// One of the newest unread messages of All Inboxes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageLine {
    pub account: i64,
    pub inbox: i64,
    pub email: i64,
    /// The sender's name, else the address.
    pub sender: String,
    pub subject: Option<String>,
}

/// A meeting left today.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meeting {
    pub event_id: i64,
    pub recurrence_id: Option<String>,
    pub title: String,
    /// The local clock at the start and end, as seconds read as UTC.
    pub start_local: i64,
    pub end_local: i64,
    /// Started before now.
    pub in_progress: bool,
    /// The user answered Tentative.
    pub tentative: bool,
    pub colour: [u8; 3],
}

/// Everything the menu is made from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub accounts: Vec<AccountLine>,
    /// Newest first, at most [`MESSAGES`].
    pub messages: Vec<MessageLine>,
    /// `None` when no account has a calendar; then the menu has no Today
    /// block and no New event.
    pub meetings: Option<Vec<Meeting>>,
    /// Some calendar accepts new events.
    pub can_create_event: bool,
    pub offline: bool,
    pub syncing: bool,
    /// Accounts whose last sync was refused at sign-in: id and name.
    pub sign_in: Vec<(i64, String)>,
    pub hour12: bool,
}

/// What a click does; the menu item's id is its [`Action::id`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Open a message in its account's Inbox.
    Message {
        account: i64,
        inbox: i64,
        email: i64,
    },
    /// Open an account's Inbox (the counts-only menu).
    Inbox {
        account: i64,
        inbox: i64,
    },
    /// All Inboxes, unread only.
    ShowAll,
    Event {
        event_id: i64,
        recurrence_id: Option<String>,
    },
    NewMessage,
    NewEvent,
    Sync,
    /// Report a problem (card ux-127): the dialog in the main window.
    ReportProblem,
    AddAccount,
    /// The account settings of an account that must sign in again.
    SignIn {
        account: i64,
    },
    Open,
    Quit,
}

/// The prefix of every tray menu id.
pub const PREFIX: &str = "tray:";

impl Action {
    /// The menu item's id.
    pub fn id(&self) -> String {
        match self {
            Self::Message {
                account,
                inbox,
                email,
            } => format!("{PREFIX}msg:{account}:{inbox}:{email}"),
            Self::Inbox { account, inbox } => format!("{PREFIX}inbox:{account}:{inbox}"),
            Self::ShowAll => format!("{PREFIX}all"),
            // The recurrence id holds colons, so it comes last.
            Self::Event {
                event_id,
                recurrence_id,
            } => format!(
                "{PREFIX}event:{event_id}:{}",
                recurrence_id.as_deref().unwrap_or("")
            ),
            Self::NewMessage => format!("{PREFIX}new"),
            Self::NewEvent => format!("{PREFIX}newEvent"),
            Self::Sync => format!("{PREFIX}sync"),
            Self::ReportProblem => format!("{PREFIX}report"),
            Self::AddAccount => format!("{PREFIX}addAccount"),
            Self::SignIn { account } => format!("{PREFIX}signIn:{account}"),
            Self::Open => format!("{PREFIX}open"),
            Self::Quit => format!("{PREFIX}quit"),
        }
    }

    /// The action of a menu id, if it is one of the tray's.
    pub fn parse(id: &str) -> Option<Self> {
        let rest = id.strip_prefix(PREFIX)?;
        let (kind, args) = rest.split_once(':').unwrap_or((rest, ""));
        let num = |s: Option<&str>| s.and_then(|s| s.parse::<i64>().ok());
        match kind {
            "msg" => {
                let mut p = args.split(':');
                let (account, inbox, email) = (num(p.next())?, num(p.next())?, num(p.next())?);
                p.next().is_none().then_some(Self::Message {
                    account,
                    inbox,
                    email,
                })
            }
            "inbox" => {
                let mut p = args.split(':');
                let (account, inbox) = (num(p.next())?, num(p.next())?);
                p.next().is_none().then_some(Self::Inbox { account, inbox })
            }
            "event" => {
                let (event, rid) = args.split_once(':')?;
                Some(Self::Event {
                    event_id: event.parse().ok()?,
                    recurrence_id: (!rid.is_empty()).then(|| rid.to_owned()),
                })
            }
            "signIn" => Some(Self::SignIn {
                account: args.parse().ok()?,
            }),
            _ if !args.is_empty() => None,
            "all" => Some(Self::ShowAll),
            "new" => Some(Self::NewMessage),
            "newEvent" => Some(Self::NewEvent),
            "sync" => Some(Self::Sync),
            "report" => Some(Self::ReportProblem),
            "addAccount" => Some(Self::AddAccount),
            "open" => Some(Self::Open),
            "quit" => Some(Self::Quit),
            _ => None,
        }
    }
}

/// One item of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Separator,
    /// Disabled text: a heading or a state.
    Label(String),
    Action {
        action: Action,
        text: String,
        enabled: bool,
        /// A coloured dot before the text, with two accounts or more.
        dot: Option<[u8; 3]>,
        /// Quit's key, shown on macOS.
        quit_key: bool,
    },
}

fn act(action: Action, text: impl Into<String>, enabled: bool) -> Item {
    Item::Action {
        action,
        text: text.into(),
        enabled,
        dot: None,
        quit_key: false,
    }
}

fn dotted(action: Action, text: String, dot: Option<[u8; 3]>) -> Item {
    Item::Action {
        action,
        text,
        enabled: true,
        dot,
        quit_key: false,
    }
}

/// The unread count of the icon and the first line: every Inbox of the
/// user's own accounts (D50), as the Dock badge counts it.
pub fn unread_total(accounts: &[AccountLine]) -> u64 {
    accounts.iter().map(|a| u64::from(a.unread)).sum()
}

/// The menu for `snapshot`; `details` is "Show senders, subjects and
/// meeting titles".
pub fn model(s: &Snapshot, details: bool) -> Vec<Item> {
    let mut out = Vec::new();
    let several = s.accounts.len() > 1;
    let dot = |c: [u8; 3]| several.then_some(c);
    // The state line: a refused sign-in before offline.
    if let Some((first, name)) = s.sign_in.first() {
        let text = if s.sign_in.len() == 1 {
            format!("{} needs you to sign in again…", clip(name, ACCOUNT_MAX))
        } else {
            format!("{} accounts need you to sign in again…", s.sign_in.len())
        };
        out.push(act(Action::SignIn { account: *first }, text, true));
        out.push(Item::Separator);
    } else if s.offline {
        out.push(Item::Label(
            "Offline · changes will be sent when you reconnect".to_owned(),
        ));
        out.push(Item::Separator);
    }
    if s.accounts.is_empty() {
        out.push(Item::Label("No accounts yet".to_owned()));
        out.push(act(Action::AddAccount, "Add account…", true));
    } else {
        unread_block(s, details, &dot, &mut out);
    }
    if let (false, Some(meetings)) = (s.accounts.is_empty(), &s.meetings) {
        out.push(Item::Separator);
        out.push(Item::Label("Today".to_owned()));
        if meetings.is_empty() {
            out.push(Item::Label("No more meetings today".to_owned()));
        }
        for m in meetings.iter().take(MEETINGS) {
            let text = meeting_text(m, details, s.hour12);
            out.push(dotted(
                Action::Event {
                    event_id: m.event_id,
                    recurrence_id: m.recurrence_id.clone(),
                },
                text,
                dot(m.colour),
            ));
        }
    }
    let none = s.accounts.is_empty();
    out.push(Item::Separator);
    out.push(act(Action::NewMessage, "New message", !none));
    if none || s.meetings.is_some() {
        out.push(act(
            Action::NewEvent,
            "New event",
            !none && s.can_create_event,
        ));
    }
    out.push(act(
        Action::Sync,
        if s.syncing { "Syncing…" } else { "Sync now" },
        !none && !s.syncing && !s.offline,
    ));
    // Always on: without an account the dialog offers Save to file only.
    out.push(act(Action::ReportProblem, "Report a problem…", true));
    out.push(Item::Separator);
    out.push(act(Action::Open, "Open NoMailer", true));
    out.push(Item::Action {
        action: Action::Quit,
        text: "Quit NoMailer".to_owned(),
        enabled: true,
        dot: None,
        quit_key: true,
    });
    out
}

fn unread_block(
    s: &Snapshot,
    details: bool,
    dot: &dyn Fn([u8; 3]) -> Option<[u8; 3]>,
    out: &mut Vec<Item>,
) {
    let total = unread_total(&s.accounts);
    if total == 0 {
        out.push(Item::Label("No unread mail".to_owned()));
        return;
    }
    out.push(Item::Label(format!("Unread mail ({total})")));
    let colour = |id: i64| {
        s.accounts
            .iter()
            .find(|a| a.id == id)
            .map_or([0x57, 0x53, 0x4e], |a| a.colour)
    };
    let shown = if details {
        let lines: Vec<&MessageLine> = s.messages.iter().take(MESSAGES).collect();
        for m in &lines {
            out.push(dotted(
                Action::Message {
                    account: m.account,
                    inbox: m.inbox,
                    email: m.email,
                },
                message_text(&m.sender, m.subject.as_deref()),
                dot(colour(m.account)),
            ));
        }
        u64::try_from(lines.len()).unwrap_or(u64::MAX)
    } else {
        let with_mail: Vec<&AccountLine> = s.accounts.iter().filter(|a| a.unread > 0).collect();
        for a in with_mail.iter().take(MESSAGES) {
            let text = format!("{}: {} unread", clip(&a.name, ACCOUNT_MAX), a.unread);
            match a.inbox {
                Some(inbox) => out.push(dotted(
                    Action::Inbox {
                        account: a.id,
                        inbox,
                    },
                    text,
                    dot(a.colour),
                )),
                None => out.push(Item::Label(text)),
            }
        }
        // More accounts than lines; otherwise every unread message is
        // reachable from its account's line.
        if with_mail.len() > MESSAGES { 0 } else { total }
    };
    if total > shown {
        let text = if s.accounts.len() == 1 {
            "Show all in Inbox"
        } else {
            "Show all in All Inboxes"
        };
        out.push(act(Action::ShowAll, text, true));
    }
}

/// "Sender — Subject", the sender at most 22 and the line at most 60
/// grapheme clusters.
pub fn message_text(sender: &str, subject: Option<&str>) -> String {
    let sender = clip(sender, SENDER_MAX);
    let subject = subject
        .map(clean)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "(No subject)".to_owned());
    clip(&format!("{sender} — {subject}"), LINE_MAX)
}

/// "Now · Title, until 11:00" for a meeting in progress, "15:00 · Title"
/// for one to come; "Meeting" when details are hidden.
pub fn meeting_text(m: &Meeting, details: bool, hour12: bool) -> String {
    let mut title = if details {
        let t = clean(&m.title);
        if t.is_empty() {
            "(No title)".to_owned()
        } else {
            t
        }
    } else {
        "Meeting".to_owned()
    };
    if m.tentative {
        title.push_str(" (Tentative)");
    }
    let line = if m.in_progress {
        format!("Now · {title}, until {}", clock(m.end_local, hour12))
    } else {
        format!("{} · {title}", clock(m.start_local, hour12))
    };
    // The end time of a line in progress must survive the cut.
    if m.in_progress && graphemes(&line) > LINE_MAX {
        let tail = format!(", until {}", clock(m.end_local, hour12));
        let room = LINE_MAX.saturating_sub(graphemes(&tail) + "Now · ".len());
        return format!("Now · {}{tail}", clip(&title, room));
    }
    clip(&line, LINE_MAX)
}

/// The local clock time of `wall` (seconds read as UTC): `15:00`, or
/// `3:00 PM` on a 12-hour clock.
pub fn clock(wall: i64, hour12: bool) -> String {
    let of_day = wall.rem_euclid(86_400);
    let (h, m) = (of_day / 3600, (of_day % 3600) / 60);
    if hour12 {
        let suffix = if h < 12 { "AM" } else { "PM" };
        let h12 = match h % 12 {
            0 => 12,
            n => n,
        };
        format!("{h12}:{m:02} {suffix}")
    } else {
        format!("{h:02}:{m:02}")
    }
}

/// The tooltip (Windows): "NoMailer", "NoMailer · 7 unread" or
/// "NoMailer · Offline".
pub fn tooltip(s: &Snapshot) -> String {
    let total = unread_total(&s.accounts);
    if s.offline {
        "NoMailer · Offline".to_owned()
    } else if total > 0 {
        format!("NoMailer · {total} unread")
    } else {
        "NoMailer".to_owned()
    }
}

/// The platforms' icons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Mac,
    Windows,
    Linux,
}

impl Platform {
    /// The platform this build runs on.
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// Which picture the icon shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    /// macOS template glyph, with the unread dot or without.
    Template { unread: bool },
    /// The coloured app icon without a badge.
    Colour,
    /// The coloured icon with a dot.
    ColourDot,
    /// The coloured icon with a number, 1 to 9.
    ColourCount(u8),
    /// The coloured icon with "9+".
    ColourMany,
}

/// The icon for `total` unread messages. Windows shows the number unless
/// details are hidden; Linux only a dot (panels shrink icons); macOS only
/// the dot of the template glyph.
pub fn icon(platform: Platform, total: u64, details: bool) -> Icon {
    match platform {
        Platform::Mac => Icon::Template { unread: total > 0 },
        _ if total == 0 => Icon::Colour,
        Platform::Linux => Icon::ColourDot,
        Platform::Windows if !details => Icon::ColourDot,
        Platform::Windows => match u8::try_from(total) {
            Ok(n) if n <= 9 => Icon::ColourCount(n),
            _ => Icon::ColourMany,
        },
    }
}

/// Text for one line of a native menu: NFC, without control and
/// bidirectional formatting characters, line breaks and tabs as spaces,
/// runs of spaces as one, trimmed.
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.nfc() {
        let c = if c == '\n' || c == '\r' || c == '\t' {
            ' '
        } else {
            c
        };
        if c.is_control() || is_bidi_control(c) {
            continue;
        }
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    out
}

/// Characters that change the direction of the text around them.
fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

fn graphemes(text: &str) -> usize {
    text.graphemes(true).count()
}

/// [`clean`], then at most `max` grapheme clusters, the last one "…" when
/// cut, so a letter is never parted from its marks.
pub fn clip(text: &str, max: usize) -> String {
    let text = clean(text);
    if graphemes(&text) <= max {
        return text;
    }
    let mut out: String = text.graphemes(true).take(max.saturating_sub(1)).collect();
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEAL: [u8; 3] = [0x0f, 0x76, 0x6e];
    const INDIGO: [u8; 3] = [0x4f, 0x5b, 0xd5];

    fn account(id: i64, name: &str, unread: u32, colour: [u8; 3]) -> AccountLine {
        AccountLine {
            id,
            inbox: Some(id * 10),
            name: name.to_owned(),
            unread,
            colour,
        }
    }

    fn message(account: i64, email: i64, sender: &str, subject: &str) -> MessageLine {
        MessageLine {
            account,
            inbox: account * 10,
            email,
            sender: sender.to_owned(),
            subject: Some(subject.to_owned()),
        }
    }

    fn meeting(id: i64, title: &str, start: &str, end: &str, now: bool) -> Meeting {
        let at = |t: &str| {
            let (h, m) = t.split_once(':').unwrap_or(("0", "0"));
            h.parse::<i64>().unwrap_or(0) * 3600 + m.parse::<i64>().unwrap_or(0) * 60
        };
        Meeting {
            event_id: id,
            recurrence_id: None,
            title: title.to_owned(),
            start_local: at(start),
            end_local: at(end),
            in_progress: now,
            tentative: false,
            colour: TEAL,
        }
    }

    fn texts(items: &[Item]) -> Vec<String> {
        items
            .iter()
            .map(|i| match i {
                Item::Separator => "─".to_owned(),
                Item::Label(t) => format!("[{t}]"),
                Item::Action { text, enabled, .. } if !enabled => format!("({text})"),
                Item::Action { text, .. } => text.clone(),
            })
            .collect()
    }

    fn full() -> Snapshot {
        Snapshot {
            accounts: vec![
                account(1, "Work", 5, TEAL),
                account(2, "Personal", 2, INDIGO),
            ],
            messages: vec![
                message(2, 21, "Thu Ha", "Cuối tuần này đi ăn phở không?"),
                message(
                    1,
                    11,
                    "Nguyễn Thị Phương Thảo Nguyên",
                    "Báo giá đợt hàng tháng 12 – cần xác nhận trước thứ Sáu",
                ),
                message(1, 12, "Harbor Supplies Billing", "Invoice INV-2048"),
                message(1, 13, "Duc Pham", "Re: Warehouse move timeline"),
                message(1, 14, "Lan Nguyen", "Invitation: Design review"),
            ],
            meetings: Some(vec![
                meeting(7, "Vendor review prep", "10:00", "11:00", true),
                meeting(8, "Dentist", "15:00", "16:00", false),
            ]),
            can_create_event: true,
            ..Snapshot::default()
        }
    }

    #[test]
    fn the_full_menu_follows_the_design_order() {
        let items = model(&full(), true);
        assert_eq!(
            texts(&items),
            [
                "[Unread mail (7)]",
                "Thu Ha — Cuối tuần này đi ăn phở không?",
                "Nguyễn Thị Phương Thả… — Báo giá đợt hàng tháng 12 – cần xá…",
                "Harbor Supplies Billi… — Invoice INV-2048",
                "Duc Pham — Re: Warehouse move timeline",
                "Lan Nguyen — Invitation: Design review",
                "Show all in All Inboxes",
                "─",
                "[Today]",
                "Now · Vendor review prep, until 11:00",
                "15:00 · Dentist",
                "─",
                "New message",
                "New event",
                "Sync now",
                "Report a problem…",
                "─",
                "Open NoMailer",
                "Quit NoMailer",
            ]
        );
        // Two accounts: every message and meeting has its colour.
        let dots: Vec<_> = items
            .iter()
            .filter_map(|i| match i {
                Item::Action { dot, .. } => Some(*dot),
                _ => None,
            })
            .collect();
        assert_eq!(&dots[..3], &[Some(INDIGO), Some(TEAL), Some(TEAL)]);
        assert!(matches!(
            items.last(),
            Some(Item::Action { quit_key: true, .. })
        ));
    }

    #[test]
    fn limits_hold() {
        let mut s = full();
        s.messages = (0..9).map(|i| message(1, i, "A", "B")).collect();
        s.meetings = Some(
            (0..7)
                .map(|i| meeting(i, "M", "12:00", "13:00", false))
                .collect(),
        );
        let items = model(&s, true);
        let count = |p: &dyn Fn(&Action) -> bool| {
            items
                .iter()
                .filter(|i| matches!(i, Item::Action { action, .. } if p(action)))
                .count()
        };
        assert_eq!(count(&|a| matches!(a, Action::Message { .. })), MESSAGES);
        assert_eq!(count(&|a| matches!(a, Action::Event { .. })), MEETINGS);
    }

    #[test]
    fn show_all_only_when_mail_is_left_out() {
        let mut s = full();
        s.accounts = vec![account(1, "Work", 2, TEAL)];
        s.messages = vec![message(1, 1, "A", "B"), message(1, 2, "C", "D")];
        let t = texts(&model(&s, true));
        assert!(!t.iter().any(|l| l.starts_with("Show all")));
        s.accounts[0].unread = 3;
        let t = texts(&model(&s, true));
        // One account: its Inbox, and no colour column.
        assert!(t.contains(&"Show all in Inbox".to_owned()));
        assert!(
            model(&s, true)
                .iter()
                .all(|i| !matches!(i, Item::Action { dot: Some(_), .. }))
        );
    }

    #[test]
    fn hidden_details_show_counts_and_meeting_times() {
        let t = texts(&model(&full(), false));
        assert_eq!(
            &t[..4],
            [
                "[Unread mail (7)]",
                "Work: 5 unread",
                "Personal: 2 unread",
                "─"
            ]
        );
        assert!(t.contains(&"Now · Meeting, until 11:00".to_owned()));
        assert!(t.contains(&"15:00 · Meeting".to_owned()));
        assert!(
            !t.iter()
                .any(|l| l.contains("Dentist") || l.contains("Thu Ha"))
        );
        let items = model(&full(), false);
        assert!(items.iter().any(|i| matches!(
            i,
            Item::Action {
                action: Action::Inbox {
                    account: 2,
                    inbox: 20
                },
                ..
            }
        )));
    }

    #[test]
    fn empty_menu() {
        let mut s = full();
        s.accounts = vec![account(1, "Work", 0, TEAL)];
        s.messages.clear();
        s.meetings = Some(Vec::new());
        assert_eq!(
            texts(&model(&s, true)),
            [
                "[No unread mail]",
                "─",
                "[Today]",
                "[No more meetings today]",
                "─",
                "New message",
                "New event",
                "Sync now",
                "Report a problem…",
                "─",
                "Open NoMailer",
                "Quit NoMailer",
            ]
        );
        // No calendar at all: no Today and no New event.
        s.meetings = None;
        let t = texts(&model(&s, true));
        assert!(!t.contains(&"[Today]".to_owned()));
        assert!(!t.contains(&"New event".to_owned()));
    }

    #[test]
    fn no_accounts() {
        assert_eq!(
            texts(&model(&Snapshot::default(), true)),
            [
                "[No accounts yet]",
                "Add account…",
                "─",
                "(New message)",
                "(New event)",
                "(Sync now)",
                "Report a problem…",
                "─",
                "Open NoMailer",
                "Quit NoMailer",
            ]
        );
    }

    #[test]
    fn offline_syncing_and_sign_in() {
        let mut s = full();
        s.offline = true;
        let t = texts(&model(&s, true));
        assert_eq!(t[0], "[Offline · changes will be sent when you reconnect]");
        assert!(t.contains(&"(Sync now)".to_owned()));
        assert!(t.contains(&"New message".to_owned()));
        s.offline = false;
        s.syncing = true;
        assert!(texts(&model(&s, true)).contains(&"(Syncing…)".to_owned()));
        s.sign_in = vec![(1, "Work".to_owned())];
        s.offline = true;
        let items = model(&s, true);
        assert_eq!(texts(&items)[0], "Work needs you to sign in again…");
        assert!(matches!(
            &items[0],
            Item::Action {
                action: Action::SignIn { account: 1 },
                enabled: true,
                ..
            }
        ));
        s.sign_in.push((2, "Personal".to_owned()));
        assert_eq!(
            texts(&model(&s, true))[0],
            "2 accounts need you to sign in again…"
        );
    }

    #[test]
    fn truncation_keeps_vietnamese_letters_whole() {
        // Decomposed input (e + combining marks) is composed first.
        let decomposed =
            "Nguye\u{0302}\u{0303}n Thi\u{0323} Phu\u{031B}o\u{031B}ng Tha\u{0309}o Nguyên";
        let line = message_text(decomposed, Some("Báo giá"));
        assert!(line.starts_with("Nguyễn Thị Phương Thả… — "), "{line}");
        assert_eq!(clip("Phở bò tái nạm gầu", 5), "Phở…");
        // Emoji sequences count as one.
        assert_eq!(clip("👨‍👩‍👧‍👦👨‍👩‍👧‍👦👨‍👩‍👧‍👦", 2), "👨‍👩‍👧‍👦…");
        assert!(graphemes(&message_text(&"a".repeat(100), Some(&"b".repeat(100)))) <= 60);
    }

    #[test]
    fn control_and_direction_characters_are_removed() {
        assert_eq!(
            clean("Re:\r\n\tHello\u{202E}dlrow\u{0007}  !"),
            "Re: Hellodlrow !"
        );
        assert_eq!(message_text("A", Some(" \n ")), "A — (No subject)");
        assert_eq!(message_text("A\u{2066}B", None), "AB — (No subject)");
    }

    #[test]
    fn meeting_lines() {
        let mut m = meeting(
            1,
            "Quarterly planning with the regional managers of the south",
            "13:30",
            "15:00",
            false,
        );
        assert_eq!(
            meeting_text(&m, true, false),
            "13:30 · Quarterly planning with the regional managers of th…"
        );
        m.in_progress = true;
        let t = meeting_text(&m, true, true);
        assert!(t.ends_with(", until 3:00 PM"), "{t}");
        assert!(graphemes(&t) <= 60);
        m.tentative = true;
        m.title = "Lunch".to_owned();
        assert_eq!(
            meeting_text(&m, true, false),
            "Now · Lunch (Tentative), until 15:00"
        );
        assert_eq!(clock(0, true), "12:00 AM");
        assert_eq!(clock(12 * 3600 + 5 * 60, true), "12:05 PM");
        assert_eq!(clock(9 * 3600, false), "09:00");
    }

    #[test]
    fn icons_per_platform() {
        assert_eq!(
            icon(Platform::Mac, 0, true),
            Icon::Template { unread: false }
        );
        assert_eq!(
            icon(Platform::Mac, 12, true),
            Icon::Template { unread: true }
        );
        assert_eq!(icon(Platform::Windows, 0, true), Icon::Colour);
        assert_eq!(icon(Platform::Windows, 7, true), Icon::ColourCount(7));
        assert_eq!(icon(Platform::Windows, 10, true), Icon::ColourMany);
        assert_eq!(icon(Platform::Windows, 7, false), Icon::ColourDot);
        assert_eq!(icon(Platform::Linux, 7, true), Icon::ColourDot);
        assert_eq!(icon(Platform::Linux, 0, true), Icon::Colour);
    }

    #[test]
    fn tooltips() {
        let mut s = full();
        assert_eq!(tooltip(&s), "NoMailer · 7 unread");
        s.offline = true;
        assert_eq!(tooltip(&s), "NoMailer · Offline");
        assert_eq!(tooltip(&Snapshot::default()), "NoMailer");
    }

    #[test]
    fn action_ids_round_trip() {
        let all = [
            Action::Message {
                account: 1,
                inbox: 2,
                email: 3,
            },
            Action::Inbox {
                account: 1,
                inbox: 2,
            },
            Action::ShowAll,
            Action::Event {
                event_id: 9,
                recurrence_id: Some("2026-11-25T10:00:00".to_owned()),
            },
            Action::Event {
                event_id: 9,
                recurrence_id: None,
            },
            Action::NewMessage,
            Action::NewEvent,
            Action::Sync,
            Action::ReportProblem,
            Action::AddAccount,
            Action::SignIn { account: 4 },
            Action::Open,
            Action::Quit,
        ];
        for a in all {
            assert_eq!(Action::parse(&a.id()), Some(a.clone()), "{}", a.id());
        }
        for bad in [
            "open",
            "tray:",
            "tray:msg:1:2",
            "tray:open:1",
            "tray:x",
            "cmd:new",
        ] {
            assert_eq!(Action::parse(bad), None, "{bad}");
        }
    }
}
