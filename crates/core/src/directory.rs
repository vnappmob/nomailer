//! The organization's directory (card p4-21, D44): people, distribution
//! lists, rooms and resources the server lists as principals, cached in the
//! store so autocomplete and the room picker work offline.
//!
//! See the architecture document, "Directory, rooms and event fields".

use crate::backend::mail::{MailBackend, MailError};
use crate::model::AccountId;
use crate::share::{Principal, PrincipalKind};
use crate::shell::Store;
use crate::shell::persistence::StoreError;

/// Most principals one listing asks for.
pub const LIST_LIMIT: u32 = 2000;

/// How long a listing is used before the next sync reads it again.
pub const REFRESH_AFTER_MILLIS: i64 = 12 * 60 * 60 * 1000;

/// What the last attempt to list the directory found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectoryState {
    /// The server listed its directory.
    Listed,
    /// The server has a directory but refuses to list it.
    Refused,
    /// The server has no directory.
    Unsupported,
}

impl DirectoryState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Listed => "listed",
            Self::Refused => "refused",
            Self::Unsupported => "unsupported",
        }
    }

    /// Unknown text reads as `Unsupported`.
    #[must_use]
    pub fn parse(s: &str) -> Self {
        match s {
            "listed" => Self::Listed,
            "refused" => Self::Refused,
            _ => Self::Unsupported,
        }
    }
}

/// The stored state of an account's directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectoryInfo {
    pub state: DirectoryState,
    /// When it was last read, milliseconds since the Unix epoch.
    pub refreshed_at: i64,
}

/// The account whose directory serves `account`: its parent for a linked
/// account, else itself (principals belong to the user's own account).
///
/// # Errors
///
/// Fails if the store fails.
pub fn directory_account<S: Store>(store: &S, account: AccountId) -> Result<AccountId, StoreError> {
    Ok(store
        .account(account)?
        .and_then(|a| a.parent)
        .unwrap_or(account))
}

/// Reads the server's directory into the store when the stored listing is
/// older than [`REFRESH_AFTER_MILLIS`] or `force` is set, and records what
/// was found. Linked accounts are skipped (their parent's directory serves
/// them). Returns the state now stored, or `None` when nothing was read.
///
/// A network failure changes nothing and is returned, so the next sync
/// tries again; a refusal and a missing directory are states, not errors.
///
/// # Errors
///
/// Returns a network or protocol failure, or a store failure as a protocol
/// error.
pub async fn refresh<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    now: i64,
    force: bool,
) -> Result<Option<DirectoryState>, MailError> {
    let to_mail = |e: StoreError| MailError::Protocol(e.to_string());
    if store
        .account(account)
        .map_err(to_mail)?
        .is_none_or(|a| a.parent.is_some())
    {
        return Ok(None);
    }
    if !due(store.directory_state(account).map_err(to_mail)?, now, force) {
        return Ok(None);
    }
    let answer = backend.list_directory(LIST_LIMIT).await;
    let state = state_of(&answer)?;
    if let Ok((found, complete)) = &answer {
        store
            .replace_directory(account, found, *complete)
            .map_err(to_mail)?;
    }
    store
        .set_directory_state(account, state, now)
        .map_err(to_mail)?;
    Ok(Some(state))
}

/// True when the directory should be read: forced, never read, or read
/// [`REFRESH_AFTER_MILLIS`] ago or more.
#[must_use]
pub fn due(info: Option<DirectoryInfo>, now: i64, force: bool) -> bool {
    force || info.is_none_or(|i| now.saturating_sub(i.refreshed_at) >= REFRESH_AFTER_MILLIS)
}

/// The state a listing answer leads to: listed, refused (`Rejected`) or
/// unsupported; any other failure is returned and changes nothing.
///
/// # Errors
///
/// Returns the failure that is neither a refusal nor a missing directory.
pub fn state_of<T>(answer: &Result<T, MailError>) -> Result<DirectoryState, MailError> {
    match answer {
        Ok(_) => Ok(DirectoryState::Listed),
        Err(MailError::Rejected(_)) => Ok(DirectoryState::Refused),
        Err(MailError::Unsupported(_)) => Ok(DirectoryState::Unsupported),
        Err(e) => Err(e.clone()),
    }
}

/// True for the kinds a message can be addressed to: people and
/// distribution lists.
#[must_use]
pub fn is_recipient(kind: PrincipalKind) -> bool {
    matches!(kind, PrincipalKind::Individual | PrincipalKind::Group)
}

/// True for rooms and resources, which are booked from the event editor.
#[must_use]
pub fn is_bookable(kind: PrincipalKind) -> bool {
    matches!(kind, PrincipalKind::Location | PrincipalKind::Resource)
}

/// True when every word (lower case) is in the principal's name, address
/// or description.
#[must_use]
pub fn matches(p: &Principal, words: &[String]) -> bool {
    let hay = format!(
        "{} {} {}",
        p.name,
        p.email.as_deref().unwrap_or(""),
        p.description.as_deref().unwrap_or("")
    )
    .to_lowercase();
    words.iter().all(|w| hay.contains(w.as_str()))
}

/// The listed rooms and resources of the directory serving `account` that
/// have an address, by name.
///
/// # Errors
///
/// Fails if the store fails.
pub fn rooms<S: Store>(store: &S, account: AccountId) -> Result<Vec<Principal>, StoreError> {
    let dir = directory_account(store, account)?;
    Ok(store
        .directory(dir)?
        .into_iter()
        .filter(|p| is_bookable(p.kind) && p.email.is_some())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(kind: PrincipalKind, name: &str, email: Option<&str>, desc: Option<&str>) -> Principal {
        Principal {
            id: name.into(),
            kind,
            name: name.into(),
            email: email.map(Into::into),
            description: desc.map(Into::into),
        }
    }

    #[test]
    fn states_round_trip() {
        for s in [
            DirectoryState::Listed,
            DirectoryState::Refused,
            DirectoryState::Unsupported,
        ] {
            assert_eq!(DirectoryState::parse(s.as_str()), s);
        }
        assert_eq!(DirectoryState::parse("x"), DirectoryState::Unsupported);
    }

    #[test]
    fn listing_is_due_after_twelve_hours_or_when_forced() {
        let at = |t| {
            Some(DirectoryInfo {
                state: DirectoryState::Listed,
                refreshed_at: t,
            })
        };
        assert!(due(None, 0, false));
        assert!(!due(at(1000), 1000 + REFRESH_AFTER_MILLIS - 1, false));
        assert!(due(at(1000), 1000 + REFRESH_AFTER_MILLIS, false));
        assert!(due(at(1000), 1001, true));
    }

    #[test]
    fn answers_map_to_states() {
        let ok: Result<(), MailError> = Ok(());
        assert_eq!(state_of(&ok), Ok(DirectoryState::Listed));
        let refused: Result<(), MailError> = Err(MailError::Rejected("forbidden".into()));
        assert_eq!(state_of(&refused), Ok(DirectoryState::Refused));
        let none: Result<(), MailError> = Err(MailError::Unsupported("x"));
        assert_eq!(state_of(&none), Ok(DirectoryState::Unsupported));
        let net: Result<(), MailError> = Err(MailError::Network("down".into()));
        assert!(state_of(&net).is_err());
    }

    #[test]
    fn kinds_split_into_recipients_and_rooms() {
        assert!(is_recipient(PrincipalKind::Individual));
        assert!(is_recipient(PrincipalKind::Group));
        assert!(!is_recipient(PrincipalKind::Location));
        assert!(is_bookable(PrincipalKind::Location));
        assert!(is_bookable(PrincipalKind::Resource));
        assert!(!is_bookable(PrincipalKind::Other));
    }

    #[test]
    fn matching_uses_name_address_and_description() {
        let room = p(
            PrincipalKind::Location,
            "Room A",
            Some("room-a@example.test"),
            Some("2nd floor, 8 seats"),
        );
        let w = |s: &str| {
            s.split_whitespace()
                .map(str::to_lowercase)
                .collect::<Vec<_>>()
        };
        assert!(matches(&room, &w("room floor")));
        assert!(matches(&room, &w("ROOM-A@")));
        assert!(!matches(&room, &w("room 3rd")));
    }
}
