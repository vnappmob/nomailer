//! Push over EventSource (RFC 8620 section 7.3): the `text/event-stream`
//! format and JMAP `StateChange` objects.
//!
//! The shell reads the stream and feeds its bytes to [`EventStream`]; this
//! module never opens a connection. See "P1: push over EventSource" in the
//! architecture document.

use std::collections::HashMap;

use nomailer_core::push::SyncKinds;
use serde::Deserialize;

use crate::client::Session;

/// The data types whose changes make the mail sync worth running.
pub const MAIL_TYPES: [&str; 2] = ["Email", "Mailbox"];

/// The data types the calendar sync reads (JMAP for Calendars).
pub const CALENDAR_TYPES: [&str; 2] = ["Calendar", "CalendarEvent"];

/// The data types the contacts sync reads (JMAP for Contacts).
pub const CONTACTS_TYPES: [&str; 2] = ["AddressBook", "ContactCard"];

/// The data type of the identities sync (RFC 8621 section 6).
pub const IDENTITY_TYPE: &str = "Identity";

/// The data type of the automatic replies sync (RFC 8621 section 8).
pub const VACATION_TYPE: &str = "VacationResponse";

/// The data type of the rules sync (RFC 9661).
pub const SIEVE_TYPE: &str = "SieveScript";

/// What one account's push stream asks for, and which sync a state change
/// calls for. Only types the session supports are asked for: the
/// reference server refuses the whole stream for a type it does not know.
/// See "Push for calendars and contacts" in the architecture document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subscription {
    mail: String,
    calendars: Option<String>,
    contacts: Option<String>,
    /// Account data types of the mail account the session offers, asked
    /// for so that a sync reads them only when they change (card p2-35).
    settings: Vec<&'static str>,
}

impl Subscription {
    /// The JMAP account ids of mail, and of calendars and contacts when
    /// the session offers them.
    #[must_use]
    pub fn new(mail: &str, calendars: Option<&str>, contacts: Option<&str>) -> Self {
        Self {
            mail: mail.to_owned(),
            calendars: calendars.map(str::to_owned),
            contacts: contacts.map(str::to_owned),
            settings: Vec::new(),
        }
    }

    /// Also asks for the identities, automatic replies and Sieve scripts of
    /// the mail account, each when `true` (the session offers it).
    #[must_use]
    pub fn with_settings(mut self, identities: bool, auto_replies: bool, rules: bool) -> Self {
        self.settings = [
            (identities, IDENTITY_TYPE),
            (auto_replies, VACATION_TYPE),
            (rules, SIEVE_TYPE),
        ]
        .into_iter()
        .filter_map(|(offered, t)| offered.then_some(t))
        .collect();
        self
    }

    #[must_use]
    pub fn for_session(session: &Session) -> Self {
        Self::new(
            &session.account_id,
            session.calendars_account_id.as_deref(),
            session.contacts_account_id.as_deref(),
        )
        .with_settings(
            session.can_submit,
            session.can_auto_reply,
            session.can_sieve,
        )
    }

    /// The `types` of the stream request.
    #[must_use]
    pub fn types(&self) -> Vec<&'static str> {
        let mut types = MAIL_TYPES.to_vec();
        if self.calendars.is_some() {
            types.extend(CALENDAR_TYPES);
        }
        if self.contacts.is_some() {
            types.extend(CONTACTS_TYPES);
        }
        types.extend(&self.settings);
        types
    }

    /// The syncs `change` calls for; empty when it names nothing this
    /// subscription cares about.
    #[must_use]
    pub fn kinds(&self, change: &StateChange) -> SyncKinds {
        let touches = |account: Option<&String>, types: &[&str]| {
            account.is_some_and(|a| change.touches(a, types))
        };
        let setting = |t: &str| self.settings.contains(&t) && change.touches(&self.mail, &[t]);
        SyncKinds {
            mail: touches(Some(&self.mail), &MAIL_TYPES),
            calendar: touches(self.calendars.as_ref(), &CALENDAR_TYPES),
            contacts: touches(self.contacts.as_ref(), &CONTACTS_TYPES),
            identities: setting(IDENTITY_TYPE),
            auto_replies: setting(VACATION_TYPE),
            rules: setting(SIEVE_TYPE),
        }
    }
}

/// Longest event the parser keeps before giving up on it, so a server that
/// never ends a line cannot exhaust memory.
const MAX_EVENT_BYTES: usize = 1 << 20;

/// One event of a `text/event-stream`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerEvent {
    /// The `event` field, `message` when absent.
    pub event: String,
    /// The `data` lines joined by line feeds.
    pub data: String,
}

/// Incremental parser for the `text/event-stream` format (WHATWG HTML,
/// "Server-sent events"). Bytes may arrive split anywhere, also inside a
/// UTF-8 sequence or between CR and LF.
#[derive(Debug, Default)]
pub struct EventStream {
    /// Bytes after the last complete line.
    pending: Vec<u8>,
    /// The last byte consumed was a CR, so a leading LF is part of it.
    after_cr: bool,
    event: Option<String>,
    data: Option<String>,
    size: usize,
    /// The current event grew past the limit; its lines are dropped.
    oversized: bool,
}

impl EventStream {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Consumes `bytes` and returns the events they complete.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<ServerEvent> {
        let mut events = Vec::new();
        for &byte in bytes {
            if self.after_cr {
                self.after_cr = false;
                if byte == b'\n' {
                    continue;
                }
            }
            match byte {
                b'\r' | b'\n' => {
                    self.after_cr = byte == b'\r';
                    let line = std::mem::take(&mut self.pending);
                    if let Some(event) = self.line(&line) {
                        events.push(event);
                    }
                }
                _ => {
                    if self.pending.len() < MAX_EVENT_BYTES {
                        self.pending.push(byte);
                    } else {
                        self.oversized = true;
                    }
                }
            }
        }
        events
    }

    fn line(&mut self, line: &[u8]) -> Option<ServerEvent> {
        if line.is_empty() {
            let event = self.event.take();
            let data = self.data.take();
            let oversized = std::mem::take(&mut self.oversized);
            self.size = 0;
            return match data {
                Some(data) if !oversized => Some(ServerEvent {
                    event: event.unwrap_or_else(|| "message".into()),
                    data,
                }),
                _ => None,
            };
        }
        if line.first() == Some(&b':') {
            return None;
        }
        self.size += line.len();
        if self.size > MAX_EVENT_BYTES {
            self.oversized = true;
        }
        if self.oversized {
            return None;
        }
        let line = String::from_utf8_lossy(line);
        let (field, value) = line.split_once(':').map_or((line.as_ref(), ""), |(f, v)| {
            (f, v.strip_prefix(' ').unwrap_or(v))
        });
        match field {
            "event" => self.event = Some(value.to_owned()),
            "data" => match &mut self.data {
                Some(data) => {
                    data.push('\n');
                    data.push_str(value);
                }
                None => self.data = Some(value.to_owned()),
            },
            // `id` and `retry` are not used: a reopened stream starts with a
            // sync, so no event needs to be replayed.
            _ => {}
        }
        None
    }
}

/// A JMAP `StateChange` (RFC 8620 section 7.1): for each account id, the
/// new state of each data type that changed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StateChange {
    pub changed: HashMap<String, HashMap<String, String>>,
}

impl StateChange {
    /// Parses the data of an event; `None` for anything that is not a
    /// `StateChange`, such as a ping.
    #[must_use]
    pub fn parse(event: &ServerEvent) -> Option<Self> {
        #[derive(Deserialize)]
        struct Typed {
            #[serde(rename = "@type")]
            kind: String,
        }
        let typed: Typed = serde_json::from_str(&event.data).ok()?;
        if typed.kind != "StateChange" {
            return None;
        }
        serde_json::from_str(&event.data).ok()
    }

    /// Whether any of `types` changed in `account_id`.
    #[must_use]
    pub fn touches(&self, account_id: &str, types: &[&str]) -> bool {
        self.changed
            .get(account_id)
            .is_some_and(|states| types.iter().any(|t| states.contains_key(*t)))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const RECORDED: &[u8] = include_bytes!("../fixtures/eventsource.txt");

    fn event(event: &str, data: &str) -> ServerEvent {
        ServerEvent {
            event: event.into(),
            data: data.into(),
        }
    }

    #[test]
    fn recorded_stream() {
        let events = EventStream::new().feed(RECORDED);
        assert_eq!(events.len(), 5);
        assert_eq!(events[0], event("ping", r#"{"interval": 30}"#));
        assert_eq!(events[1].event, "state");
        assert_eq!(StateChange::parse(&events[0]), None);
        let change = StateChange::parse(&events[1]).unwrap();
        assert!(change.touches("c", &MAIL_TYPES));
        assert!(!change.touches("d", &MAIL_TYPES));
        assert!(!change.touches("c", &["CalendarEvent"]));
        // A delivery reports types that were not asked for as well.
        let delivery = StateChange::parse(&events[3]).unwrap();
        assert_eq!(delivery.changed["c"]["Mailbox"], "srqnq");
        assert!(delivery.touches("c", &["EmailDelivery"]));
    }

    #[test]
    fn only_supported_types_are_asked_for() {
        let mail_only = Subscription::new("c", None, None);
        assert_eq!(mail_only.types(), ["Email", "Mailbox"]);
        let all = Subscription::new("c", Some("c"), Some("c"));
        assert_eq!(
            all.types(),
            [
                "Email",
                "Mailbox",
                "Calendar",
                "CalendarEvent",
                "AddressBook",
                "ContactCard"
            ]
        );
        let contacts = Subscription::new("c", None, Some("c"));
        assert_eq!(
            contacts.types(),
            ["Email", "Mailbox", "AddressBook", "ContactCard"]
        );
    }

    #[test]
    fn account_settings_are_asked_for_when_offered_and_mapped() {
        let sub = Subscription::new("m", None, None).with_settings(true, false, true);
        assert_eq!(sub.types(), ["Email", "Mailbox", "Identity", "SieveScript"]);
        let change = StateChange::parse(&event(
            "state",
            r#"{"@type":"StateChange","changed":{"m":{"Identity":"3","SieveScript":"9","VacationResponse":"2"}}}"#,
        ))
        .unwrap();
        let kinds = sub.kinds(&change);
        // VacationResponse was not asked for, so its change is not this
        // subscription's.
        assert!(kinds.identities && kinds.rules && !kinds.auto_replies);
        assert!(!kinds.mail && !kinds.calendar && !kinds.contacts);
        let mail_only = Subscription::new("m", None, None);
        assert!(mail_only.kinds(&change).is_empty());
    }

    #[test]
    fn recorded_pim_changes_map_to_their_sync() {
        const PIM: &[u8] = include_bytes!("../fixtures/eventsource-pim.txt");
        let all = Subscription::new("c", Some("c"), Some("c"));
        let kinds: Vec<SyncKinds> = EventStream::new()
            .feed(PIM)
            .iter()
            .filter_map(StateChange::parse)
            .map(|c| all.kinds(&c))
            .collect();
        let calendar = SyncKinds {
            calendar: true,
            ..SyncKinds::default()
        };
        let contacts = SyncKinds {
            contacts: true,
            ..SyncKinds::default()
        };
        let mail = SyncKinds {
            mail: true,
            ..SyncKinds::default()
        };
        assert_eq!(
            kinds,
            [calendar, contacts, calendar, contacts, calendar, mail]
        );
        // A session without calendars ignores calendar changes.
        let change = StateChange::parse(&EventStream::new().feed(PIM)[1]).unwrap();
        assert!(
            Subscription::new("c", None, Some("c"))
                .kinds(&change)
                .is_empty()
        );
    }

    #[test]
    fn calendars_in_another_account_are_matched_by_that_account() {
        let sub = Subscription::new("m", Some("k"), None);
        let change = StateChange::parse(&event(
            "state",
            r#"{"@type":"StateChange","changed":{"k":{"CalendarEvent":"1"},"m":{"Thread":"2"}}}"#,
        ))
        .unwrap();
        let kinds = sub.kinds(&change);
        assert!(kinds.calendar && !kinds.mail && !kinds.contacts);
        // Calendar types in the mail account are not this session's.
        let elsewhere = StateChange::parse(&event(
            "state",
            r#"{"@type":"StateChange","changed":{"m":{"CalendarEvent":"1"}}}"#,
        ))
        .unwrap();
        assert!(sub.kinds(&elsewhere).is_empty());
    }

    #[test]
    fn split_anywhere_gives_the_same_events() {
        let whole = EventStream::new().feed(RECORDED);
        for size in 1..RECORDED.len() {
            let mut parser = EventStream::new();
            let mut events = Vec::new();
            for chunk in RECORDED.chunks(size) {
                events.extend(parser.feed(chunk));
            }
            assert_eq!(events, whole, "chunks of {size} bytes");
        }
    }

    #[test]
    fn line_endings_comments_and_multiline_data() {
        let mut parser = EventStream::new();
        let events =
            parser.feed(b": keep-alive\r\ndata:a\r\ndata: b\r\rid: 7\nretry: 5\n\nevent: x\n");
        assert_eq!(events, vec![event("message", "a\nb")]);
        // An event without data is not dispatched; an unfinished one waits.
        assert_eq!(parser.feed(b"\nevent: y\ndata"), vec![]);
        assert_eq!(parser.feed(b"\n\n"), vec![event("y", "")]);
    }

    #[test]
    fn oversized_events_are_dropped() {
        let mut parser = EventStream::new();
        let mut big = b"data: ".to_vec();
        big.resize(MAX_EVENT_BYTES + 100, b'x');
        assert_eq!(parser.feed(&big), vec![]);
        assert_eq!(parser.feed(b"\n\n"), vec![]);
        assert_eq!(parser.feed(b"data: ok\n\n"), vec![event("message", "ok")]);
    }

    #[test]
    fn other_objects_are_not_state_changes() {
        assert_eq!(StateChange::parse(&event("state", "not json")), None);
        assert_eq!(
            StateChange::parse(&event("state", r#"{"@type":"Other","changed":{}}"#)),
            None
        );
        assert_eq!(
            StateChange::parse(&event("state", r#"{"@type":"StateChange"}"#)),
            None
        );
    }
}
