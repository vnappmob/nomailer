//! Encoding of IMAP references into the core's opaque ids and tokens.
//!
//! Every reference carries the UIDVALIDITY it was issued under, so a stale
//! one is detected instead of silently pointing at a different message.

use nomailer_core::backend::mail::{MailError, PageCursor, RemoteEmailId, SyncToken};

/// One message in one mailbox: the IMAP notion of a message.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct EmailRef {
    pub mailbox: String,
    pub uid_validity: u32,
    pub uid: u32,
}

impl EmailRef {
    /// `<uidvalidity>.<uid>.<mailbox>`. The mailbox name comes last because
    /// it may contain any character, including the separator.
    pub fn encode(&self) -> RemoteEmailId {
        RemoteEmailId(format!(
            "{}.{}.{}",
            self.uid_validity, self.uid, self.mailbox
        ))
    }

    pub fn decode(id: &RemoteEmailId) -> Result<Self, MailError> {
        // The value is left out: an id contains a mailbox name and errors reach logs.
        let invalid = || MailError::InvalidReference("not an IMAP email id".into());
        let mut parts = id.0.splitn(3, '.');
        let uid_validity = parts
            .next()
            .and_then(|p| p.parse().ok())
            .ok_or_else(invalid)?;
        let uid = parts
            .next()
            .and_then(|p| p.parse().ok())
            .ok_or_else(invalid)?;
        let mailbox = parts.next().ok_or_else(invalid)?.to_owned();
        Ok(Self {
            mailbox,
            uid_validity,
            uid,
        })
    }
}

/// Per-mailbox sync state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MailboxState {
    pub uid_validity: u32,
    pub uid_next: u32,
    /// `HIGHESTMODSEQ`, or 0 when the server or mailbox has none.
    pub highest_modseq: u64,
    /// The number of messages (`EXISTS`, `STATUS MESSAGES`), so that an
    /// expunge shows on a server whose `HIGHESTMODSEQ` it need not raise
    /// (card p2-35). `None` in a token written before it was kept.
    pub messages: Option<u32>,
}

/// Tokens written before the message count was kept.
const STATE_PREFIX_V1: &str = "imap1";
const STATE_PREFIX: &str = "imap2";

impl MailboxState {
    pub fn encode(&self) -> SyncToken {
        match self.messages {
            Some(messages) => SyncToken(format!(
                "{STATE_PREFIX}:{}:{}:{}:{messages}",
                self.uid_validity, self.uid_next, self.highest_modseq
            )),
            None => SyncToken(format!(
                "{STATE_PREFIX_V1}:{}:{}:{}",
                self.uid_validity, self.uid_next, self.highest_modseq
            )),
        }
    }

    pub fn decode(token: &SyncToken) -> Result<Self, MailError> {
        let invalid = || MailError::InvalidReference("not an IMAP sync token".into());
        let mut parts = token.0.split(':');
        let counted = match parts.next() {
            Some(STATE_PREFIX) => true,
            Some(STATE_PREFIX_V1) => false,
            _ => return Err(invalid()),
        };
        let mut number = || parts.next().and_then(|p| p.parse::<u64>().ok());
        let uid_validity = number().and_then(|n| u32::try_from(n).ok());
        let uid_next = number().and_then(|n| u32::try_from(n).ok());
        let highest_modseq = number();
        let messages = if counted {
            match number().and_then(|n| u32::try_from(n).ok()) {
                Some(n) => Some(n),
                None => return Err(invalid()),
            }
        } else {
            None
        };
        match (uid_validity, uid_next, highest_modseq, parts.next()) {
            (Some(uid_validity), Some(uid_next), Some(highest_modseq), None) => Ok(Self {
                uid_validity,
                uid_next,
                highest_modseq,
                messages,
            }),
            _ => Err(invalid()),
        }
    }

    /// Whether a mailbox at `self` (from `STATUS`) has had no change since
    /// the token `old`. Needs `HIGHESTMODSEQ` (`CONDSTORE`), which every
    /// flag change raises, and `UIDNEXT`, which every new message raises.
    /// An expunge raises `HIGHESTMODSEQ` only with `QRESYNC` (RFC 7162),
    /// so without it the message count must match as well; a token without
    /// a count then never matches.
    pub fn unchanged_since(&self, old: &Self, qresync: bool) -> bool {
        old.highest_modseq > 0
            && self.uid_validity == old.uid_validity
            && self.uid_next == old.uid_next
            && self.highest_modseq == old.highest_modseq
            && (qresync || (old.messages.is_some() && self.messages == old.messages))
    }
}

/// Position in a mailbox listing: the lowest UID already returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub uid_validity: u32,
    pub before_uid: u32,
}

impl Cursor {
    pub fn encode(&self) -> PageCursor {
        PageCursor(format!("{}:{}", self.uid_validity, self.before_uid))
    }

    pub fn decode(cursor: &PageCursor) -> Result<Self, MailError> {
        let invalid = || MailError::InvalidReference("not an IMAP cursor".into());
        let (validity, uid) = cursor.0.split_once(':').ok_or_else(invalid)?;
        Ok(Self {
            uid_validity: validity.parse().map_err(|_| invalid())?,
            before_uid: uid.parse().map_err(|_| invalid())?,
        })
    }
}

/// Formats UIDs as an IMAP sequence set, joining consecutive runs.
/// `uids` must be sorted ascending and must not be empty.
pub(crate) fn uid_set(uids: &[u32]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < uids.len() {
        let start = uids[i];
        let mut end = start;
        while i + 1 < uids.len() && uids[i + 1] == end.saturating_add(1) {
            i += 1;
            end = uids[i];
        }
        if !out.is_empty() {
            out.push(',');
        }
        if start == end {
            out.push_str(&start.to_string());
        } else {
            out.push_str(&format!("{start}:{end}"));
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_ref_round_trips_with_dots_in_mailbox() {
        let r = EmailRef {
            mailbox: "Projects.2026.Q4".into(),
            uid_validity: 1_700_000_000,
            uid: 42,
        };
        assert_eq!(r.encode().0, "1700000000.42.Projects.2026.Q4");
        assert_eq!(EmailRef::decode(&r.encode()).unwrap(), r);
    }

    #[test]
    fn email_ref_rejects_foreign_ids() {
        assert!(EmailRef::decode(&RemoteEmailId("Mabc123".into())).is_err());
        assert!(EmailRef::decode(&RemoteEmailId("1.2".into())).is_err());
    }

    #[test]
    fn state_round_trips_and_rejects_garbage() {
        let s = MailboxState {
            uid_validity: 3,
            uid_next: 10,
            highest_modseq: 99,
            messages: Some(7),
        };
        assert_eq!(s.encode().0, "imap2:3:10:99:7");
        assert_eq!(MailboxState::decode(&s.encode()).unwrap(), s);
        // A token from before the count was kept still reads, without one.
        let v1 = MailboxState::decode(&SyncToken("imap1:3:10:99".into())).unwrap();
        assert_eq!(v1.messages, None);
        assert_eq!(v1.encode().0, "imap1:3:10:99");
        assert!(MailboxState::decode(&SyncToken("s123".into())).is_err());
        assert!(MailboxState::decode(&SyncToken("imap1:3:10".into())).is_err());
        assert!(MailboxState::decode(&SyncToken("imap1:3:10:9:1".into())).is_err());
        assert!(MailboxState::decode(&SyncToken("imap2:3:10:9".into())).is_err());
        assert!(MailboxState::decode(&SyncToken("imap2:3:10:9:1:2".into())).is_err());
    }

    #[test]
    fn unchanged_needs_the_count_without_qresync() {
        let old = MailboxState {
            uid_validity: 3,
            uid_next: 10,
            highest_modseq: 99,
            messages: Some(7),
        };
        assert!(old.unchanged_since(&old, false));
        // An expunge that left HIGHESTMODSEQ alone.
        let expunged = MailboxState {
            messages: Some(6),
            ..old
        };
        assert!(!expunged.unchanged_since(&old, false));
        // With QRESYNC the expunge would have raised HIGHESTMODSEQ.
        assert!(expunged.unchanged_since(&old, true));
        for changed in [
            MailboxState {
                uid_next: 11,
                ..old
            },
            MailboxState {
                highest_modseq: 100,
                ..old
            },
            MailboxState {
                uid_validity: 4,
                ..old
            },
        ] {
            assert!(!changed.unchanged_since(&old, false));
            assert!(!changed.unchanged_since(&old, true));
        }
        // No mod-sequences (NOMODSEQ), or an old token without a count.
        let nomodseq = MailboxState {
            highest_modseq: 0,
            ..old
        };
        assert!(!nomodseq.unchanged_since(&nomodseq, true));
        let v1 = MailboxState {
            messages: None,
            ..old
        };
        assert!(!old.unchanged_since(&v1, false));
        assert!(old.unchanged_since(&v1, true));
    }

    #[test]
    fn cursor_round_trips() {
        let c = Cursor {
            uid_validity: 5,
            before_uid: 17,
        };
        assert_eq!(Cursor::decode(&c.encode()).unwrap(), c);
    }

    #[test]
    fn uid_set_joins_runs() {
        assert_eq!(uid_set(&[1, 2, 3, 5, 7, 8]), "1:3,5,7:8");
        assert_eq!(uid_set(&[4]), "4");
    }

    #[test]
    fn errors_do_not_repeat_the_rejected_value() {
        let secret = "Private Folder";
        for err in [
            EmailRef::decode(&RemoteEmailId(format!("x.{secret}"))).unwrap_err(),
            MailboxState::decode(&SyncToken(format!("{secret}:1"))).unwrap_err(),
            Cursor::decode(&PageCursor(secret.into())).unwrap_err(),
        ] {
            assert!(!err.to_string().contains(secret), "{err}");
            assert!(matches!(err, MailError::InvalidReference(_)));
        }
    }
}
