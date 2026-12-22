//! The nomailer store on SQLite.
//!
//! Implements the core's [`Store`] trait with the schema described in the
//! architecture document, "Mail MVP slice 1", "Mail MVP slice 2" and "Mail
//! MVP slice 3", and the core's `PimStore` with "P3: calendar and contacts
//! core". Local integer ids are primary keys; server ids and sync states are opaque text (invariant 6, D21). No
//! secret is ever written here (invariant 8).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use nomailer_core::backend::mail::{
    EmailAddress, EmailChange, EmailSummary, Keyword, MailboxChange, MailboxRole, RemoteEmailId,
    RemoteMailbox, RemoteMailboxId,
};
use nomailer_core::backend::submit::{RemoteIdentity, WriteCheckpoint};
use nomailer_core::backend::vacation::AutoReplySettings;
use nomailer_core::importance::Importance;
use nomailer_core::model::LinkedAccount;
use nomailer_core::model::{
    Account, AccountId, ArrivalState, AttachmentId, AutoRepliesState, Conversation, Draft,
    DraftAttachment, DraftContent, DraftId, EmailId, EmailListItem, EmailLocator, Identity,
    IdentityId, ListSort, LocalSignature, Mailbox, MailboxId, NewAccount, NewDraft, Operation,
    OperationId, PendingReport, QuotaStatus, ReadFilter, ReplySignature, RulesSave, RulesScript,
    RulesState, SearchFilters, SortKey, UnifiedView, ViewEmail,
};
use nomailer_core::pending::{
    Counts, FinishedLog, ReadMark, ServerFolders, UserChanges, undo_changes,
};
use nomailer_core::share::{Principal, PrincipalKind};
use nomailer_core::shell::Store;
use nomailer_core::shell::persistence::{
    BodyCandidate, BodyPolicy, BodyQuery, Correspondent, Evicted, Eviction, StoreError,
    ThreadingLookup, ThreadingRow,
};
use nomailer_core::templates::{Template, TemplateId};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};

mod attachments;
mod auto_replies;
mod bodies;
mod changes;
mod folders;
mod import;
mod moves;
mod pim;
mod queue;
mod rules;
mod signatures;
mod templates;
mod threading;

/// Emails the reader chose "Show images" for. Created when the store opens,
/// outside the numbered migrations, like the tables of `signatures`.
const IMAGES_SHOWN_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS email_images_shown (
    email_id  INTEGER PRIMARY KEY REFERENCES emails(id) ON DELETE CASCADE
);
";

/// Schema migrations, applied in order. The index plus one is the schema
/// version kept in `PRAGMA user_version`. Never edit an applied migration;
/// add a new one.
const MIGRATIONS: &[&str] = &[
    r"
CREATE TABLE accounts (
    id           INTEGER PRIMARY KEY,
    name         TEXT NOT NULL,
    session_url  TEXT NOT NULL,
    username     TEXT NOT NULL,
    mail_state   TEXT
);
CREATE TABLE mailboxes (
    id                INTEGER PRIMARY KEY,
    account_id        INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    remote_id         TEXT NOT NULL,
    name              TEXT NOT NULL,
    parent_remote_id  TEXT,
    role              TEXT,
    total             INTEGER,
    unread            INTEGER,
    UNIQUE (account_id, remote_id)
);
CREATE TABLE emails (
    id           INTEGER PRIMARY KEY,
    account_id   INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    remote_id    TEXT NOT NULL,
    message_id   TEXT,
    subject      TEXT,
    from_json    TEXT NOT NULL,
    received_at  INTEGER,
    keywords     TEXT NOT NULL,
    size         INTEGER NOT NULL,
    preview      TEXT,
    UNIQUE (account_id, remote_id)
);
CREATE TABLE email_mailboxes (
    email_id    INTEGER NOT NULL REFERENCES emails(id) ON DELETE CASCADE,
    mailbox_id  INTEGER NOT NULL REFERENCES mailboxes(id) ON DELETE CASCADE,
    PRIMARY KEY (email_id, mailbox_id)
) WITHOUT ROWID;
CREATE INDEX email_mailboxes_by_mailbox ON email_mailboxes (mailbox_id, email_id);
CREATE INDEX emails_by_date ON emails (received_at DESC, id DESC);
CREATE TABLE bodies (
    email_id  INTEGER PRIMARY KEY REFERENCES emails(id) ON DELETE CASCADE,
    raw       BLOB NOT NULL
);
",
    r"
CREATE TABLE identities (
    id          INTEGER PRIMARY KEY,
    account_id  INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    remote_id   TEXT NOT NULL,
    position    INTEGER NOT NULL,
    name        TEXT,
    email       TEXT NOT NULL,
    UNIQUE (account_id, remote_id)
);
CREATE TABLE drafts (
    id               INTEGER PRIMARY KEY,
    account_id       INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    message_id       TEXT NOT NULL UNIQUE,
    identity_id      INTEGER REFERENCES identities(id) ON DELETE SET NULL,
    to_json          TEXT NOT NULL,
    cc_json          TEXT NOT NULL,
    bcc_json         TEXT NOT NULL,
    subject          TEXT NOT NULL,
    body_html        TEXT NOT NULL,
    quote_html       TEXT,
    quote_text       TEXT,
    in_reply_to      TEXT NOT NULL,
    references_json  TEXT NOT NULL,
    remote_id        TEXT,
    checkpoint       TEXT,
    unconfirmed      INTEGER NOT NULL DEFAULT 0,
    status           TEXT NOT NULL,
    updated_at       INTEGER NOT NULL
);
CREATE TABLE operations (
    id               INTEGER PRIMARY KEY,
    account_id       INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    kind             TEXT NOT NULL,
    draft_id         INTEGER REFERENCES drafts(id) ON DELETE CASCADE,
    args_json        TEXT,
    state            TEXT NOT NULL,
    attempts         INTEGER NOT NULL DEFAULT 0,
    next_attempt_at  INTEGER NOT NULL,
    last_error       TEXT
);
CREATE INDEX operations_due ON operations (state, next_attempt_at);
CREATE INDEX operations_by_draft ON operations (draft_id);
",
    r"
ALTER TABLE emails ADD COLUMN to_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE mailboxes ADD COLUMN list_before INTEGER;
ALTER TABLE mailboxes ADD COLUMN list_complete INTEGER NOT NULL DEFAULT 0;
UPDATE mailboxes SET list_complete = 1
WHERE total IS NOT NULL
  AND total <= (SELECT count(*) FROM email_mailboxes m WHERE m.mailbox_id = mailboxes.id);
CREATE VIRTUAL TABLE email_search USING fts5(
    subject, addresses, preview, body,
    tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TRIGGER emails_unindex AFTER DELETE ON emails BEGIN
    DELETE FROM email_search WHERE rowid = old.id;
END;
INSERT INTO email_search (rowid, subject, addresses, preview, body)
SELECT id, coalesce(subject, ''),
       coalesce((SELECT group_concat(coalesce(json_extract(a.value, '$.name') || ' ', '')
                                     || coalesce(json_extract(a.value, '$.email'), ''), ' ')
                 FROM json_each(from_json) a), ''),
       coalesce(preview, ''), ''
FROM emails;
",
    // Version 4: files attached to drafts (P1, attachments). The content is
    // kept in the row until the draft is sent or discarded.
    r"
CREATE TABLE draft_attachments (
    id            INTEGER PRIMARY KEY,
    draft_id      INTEGER NOT NULL REFERENCES drafts(id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    content_type  TEXT NOT NULL,
    size          INTEGER NOT NULL,
    data          BLOB NOT NULL
);
CREATE INDEX draft_attachments_by_draft ON draft_attachments (draft_id, id);
",
    r"
ALTER TABLE emails ADD COLUMN thread_id TEXT;
CREATE INDEX emails_by_thread ON emails (account_id, thread_id);
",
    // Version 6: calendars and contacts (P3).
    pim::MIGRATION,
    // Version 7: the colour a user chose for a calendar, until the server has it.
    pim::MIGRATION_COLLECTION_COLOR,
    // Version 8: whether the server reports an attachment (card p2-20).
    r"
ALTER TABLE emails ADD COLUMN has_attachment INTEGER NOT NULL DEFAULT 0;
",
    // Version 9: a sync token per mailbox, for IMAP accounts (P5, D33).
    r"
ALTER TABLE mailboxes ADD COLUMN sync_state TEXT;
",
    // Version 10: a folder's list in date order from an index (card
    // p1-exit-01). The email's `received_at` is copied onto each of its
    // folder links and kept in step by triggers, so a page of a folder reads
    // only the rows it shows instead of sorting the whole folder.
    r"
ALTER TABLE email_mailboxes ADD COLUMN received_at INTEGER;
UPDATE email_mailboxes
   SET received_at = (SELECT e.received_at FROM emails e WHERE e.id = email_mailboxes.email_id);
CREATE INDEX email_mailboxes_by_date
    ON email_mailboxes (mailbox_id, received_at DESC, email_id DESC);
CREATE TRIGGER email_mailboxes_date_on_link AFTER INSERT ON email_mailboxes
BEGIN
    UPDATE email_mailboxes
       SET received_at = (SELECT e.received_at FROM emails e WHERE e.id = NEW.email_id)
     WHERE email_id = NEW.email_id AND mailbox_id = NEW.mailbox_id;
END;
CREATE TRIGGER email_mailboxes_date_on_change AFTER UPDATE OF received_at ON emails
WHEN NEW.received_at IS NOT OLD.received_at
BEGIN
    UPDATE email_mailboxes SET received_at = NEW.received_at WHERE email_id = NEW.id;
END;
",
    // Version 11: local threading (card p5-07). The parent chain of each
    // email and its base subject, for accounts without server threads. Rows
    // stored before keep their thread ids; their thread id, which was the
    // first reference or `In-Reply-To` under the earlier rule, stands in as
    // their only reference. The base subject is filled in after the SQL.
    r"
ALTER TABLE emails ADD COLUMN subject_base TEXT;
CREATE INDEX emails_by_subject_base ON emails (account_id, subject_base, received_at);
CREATE INDEX emails_by_message_id ON emails (account_id, message_id);
CREATE TABLE email_references (
    email_id  INTEGER NOT NULL REFERENCES emails(id) ON DELETE CASCADE,
    position  INTEGER NOT NULL,
    ref_id    TEXT NOT NULL,
    PRIMARY KEY (email_id, position)
);
CREATE INDEX email_references_by_ref ON email_references (ref_id);
INSERT INTO email_references (email_id, position, ref_id)
    SELECT id, 0, thread_id FROM emails
     WHERE thread_id IS NOT NULL AND (message_id IS NULL OR thread_id <> message_id);
",
    // Version 12: lookups by address for a contact's recent mail and upcoming
    // events (card p4-12). The events are filled in after the SQL.
    pim::MIGRATION_PARTICIPANTS,
    // Version 13: folder and list housekeeping (card p4-19). The message a
    // reply or forward was made from, so it is marked once sent; and the
    // sort keys of the message list copied onto each folder link, as
    // version 10 did with the date, with one index per key so a page in any
    // order reads only the rows it shows.
    r"
ALTER TABLE drafts ADD COLUMN source_remote_id TEXT;
ALTER TABLE drafts ADD COLUMN source_keyword TEXT;
ALTER TABLE email_mailboxes ADD COLUMN sort_from TEXT;
ALTER TABLE email_mailboxes ADD COLUMN sort_subject TEXT;
ALTER TABLE email_mailboxes ADD COLUMN size INTEGER;
ALTER TABLE email_mailboxes ADD COLUMN flagged INTEGER;
UPDATE email_mailboxes SET
    sort_from = (SELECT lower(coalesce(nullif(json_extract(e.from_json, '$[0].name'), ''),
                                       json_extract(e.from_json, '$[0].email'), ''))
                 FROM emails e WHERE e.id = email_mailboxes.email_id),
    sort_subject = (SELECT lower(coalesce(e.subject_base, ''))
                    FROM emails e WHERE e.id = email_mailboxes.email_id),
    size = (SELECT e.size FROM emails e WHERE e.id = email_mailboxes.email_id),
    flagged = (SELECT instr(' ' || e.keywords || ' ', ' $flagged ') > 0
               FROM emails e WHERE e.id = email_mailboxes.email_id);
CREATE INDEX email_mailboxes_by_from
    ON email_mailboxes (mailbox_id, sort_from, received_at, email_id);
CREATE INDEX email_mailboxes_by_subject
    ON email_mailboxes (mailbox_id, sort_subject, received_at, email_id);
CREATE INDEX email_mailboxes_by_size
    ON email_mailboxes (mailbox_id, size, received_at, email_id);
CREATE INDEX email_mailboxes_by_flagged
    ON email_mailboxes (mailbox_id, flagged, received_at, email_id);
CREATE TRIGGER email_mailboxes_sort_on_link AFTER INSERT ON email_mailboxes
BEGIN
    UPDATE email_mailboxes SET
        sort_from = (SELECT lower(coalesce(nullif(json_extract(e.from_json, '$[0].name'), ''),
                                           json_extract(e.from_json, '$[0].email'), ''))
                     FROM emails e WHERE e.id = NEW.email_id),
        sort_subject = (SELECT lower(coalesce(e.subject_base, '')) FROM emails e
                        WHERE e.id = NEW.email_id),
        size = (SELECT e.size FROM emails e WHERE e.id = NEW.email_id),
        flagged = (SELECT instr(' ' || e.keywords || ' ', ' $flagged ') > 0 FROM emails e
                   WHERE e.id = NEW.email_id)
     WHERE email_id = NEW.email_id AND mailbox_id = NEW.mailbox_id;
END;
CREATE TRIGGER email_mailboxes_sort_on_change AFTER UPDATE OF from_json, subject_base, size, keywords
    ON emails
WHEN NEW.from_json IS NOT OLD.from_json
  OR NEW.subject_base IS NOT OLD.subject_base
  OR NEW.size IS NOT OLD.size
  OR (instr(' ' || NEW.keywords || ' ', ' $flagged ') > 0)
     IS NOT (instr(' ' || OLD.keywords || ' ', ' $flagged ') > 0)
BEGIN
    UPDATE email_mailboxes SET
        sort_from = lower(coalesce(nullif(json_extract(NEW.from_json, '$[0].name'), ''),
                                   json_extract(NEW.from_json, '$[0].email'), '')),
        sort_subject = lower(coalesce(NEW.subject_base, '')),
        size = NEW.size,
        flagged = instr(' ' || NEW.keywords || ' ', ' $flagged ') > 0
     WHERE email_id = NEW.id;
END;
",
    // Version 14: send later and the mailbox quota (cards p4-13, p4-15). The
    // release time of a send and the id of the submission the server holds
    // it as, on the draft; the quota last read from the account's server.
    r"
ALTER TABLE drafts ADD COLUMN send_at INTEGER;
ALTER TABLE drafts ADD COLUMN held TEXT;
CREATE TABLE account_quota (
    account_id  INTEGER PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    used        INTEGER NOT NULL,
    hard_limit  INTEGER NOT NULL,
    soft_limit  INTEGER,
    warn_limit  INTEGER
);
",
    // Version 15: shared mailboxes, calendars and address books, and
    // delegation (cards p4-16, p4-17). Linked accounts point at the account
    // they are reached through; folders keep the user's rights and their
    // shares; collections keep whether they may be shared, their shares and
    // the share changes not yet sent; drafts keep the address they are sent
    // on behalf of; principals the server reported are kept per account.
    r"
ALTER TABLE accounts ADD COLUMN parent_id INTEGER REFERENCES accounts(id) ON DELETE CASCADE;
ALTER TABLE accounts ADD COLUMN remote_account TEXT;
ALTER TABLE accounts ADD COLUMN owner_email TEXT;
ALTER TABLE accounts ADD COLUMN missing INTEGER NOT NULL DEFAULT 0;
CREATE UNIQUE INDEX accounts_linked ON accounts (parent_id, remote_account)
    WHERE parent_id IS NOT NULL;
ALTER TABLE mailboxes ADD COLUMN access TEXT;
ALTER TABLE pim_collections ADD COLUMN may_share INTEGER NOT NULL DEFAULT 0;
ALTER TABLE pim_collections ADD COLUMN share_with TEXT;
ALTER TABLE pim_collections ADD COLUMN pending_shares TEXT;
ALTER TABLE drafts ADD COLUMN on_behalf_name TEXT;
ALTER TABLE drafts ADD COLUMN on_behalf_email TEXT;
CREATE TABLE principals (
    account_id  INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    remote_id   TEXT NOT NULL,
    kind        TEXT NOT NULL,
    name        TEXT NOT NULL,
    email       TEXT,
    PRIMARY KEY (account_id, remote_id)
);
",
    // Version 16: receipts asked for by a draft (card p4-14): bit 1 a read
    // receipt, bit 2 a delivery receipt.
    r"
ALTER TABLE drafts ADD COLUMN receipts INTEGER NOT NULL DEFAULT 0;
",
    // Version 17: the organization's directory (card p4-21): a principal's
    // description, whether the directory listing holds it, and the state
    // of each account's listing.
    r"
ALTER TABLE principals ADD COLUMN description TEXT;
ALTER TABLE principals ADD COLUMN listed INTEGER NOT NULL DEFAULT 0;
CREATE TABLE directories (
    account_id   INTEGER PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    state        TEXT NOT NULL,
    refreshed_at INTEGER NOT NULL
);
",
    // Version 18: bytes for calendars and contacts (card p4-22): contact
    // photos downloaded from the server and event attachments, either
    // waiting for upload (no blob id yet) or downloaded.
    r"
CREATE TABLE pim_blobs (
    id           INTEGER PRIMARY KEY,
    account_id   INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    blob_id      TEXT,
    purpose      TEXT NOT NULL,
    content_type TEXT NOT NULL,
    data         BLOB NOT NULL,
    created_at   INTEGER NOT NULL
);
CREATE UNIQUE INDEX pim_blobs_remote ON pim_blobs(account_id, blob_id) WHERE blob_id IS NOT NULL;
",
    // Version 19: mail sync coverage (card ux-32, D49). Each mailbox's
    // header backfill (a mailbox already listed to the end starts done);
    // each body's size and fetch and open times, for the body cache; each
    // account's body window and cache limit. `list_before` and
    // `list_complete` stay for backends without `list_ids`.
    r"
ALTER TABLE mailboxes ADD COLUMN backfill_cursor TEXT;
ALTER TABLE mailboxes ADD COLUMN backfill_done INTEGER NOT NULL DEFAULT 0;
UPDATE mailboxes SET backfill_done = list_complete;
ALTER TABLE bodies ADD COLUMN size INTEGER;
ALTER TABLE bodies ADD COLUMN fetched_at INTEGER;
ALTER TABLE bodies ADD COLUMN opened_at INTEGER;
UPDATE bodies SET size = length(raw), fetched_at = CAST(strftime('%s', 'now') AS INTEGER);
CREATE INDEX bodies_opened ON bodies(opened_at);
ALTER TABLE accounts ADD COLUMN body_window_months INTEGER NOT NULL DEFAULT 3;
ALTER TABLE accounts ADD COLUMN body_cache_mb INTEGER NOT NULL DEFAULT 2048;
",
    // Version 20: the order the user chose for the accounts (card ux-38,
    // D50), a preference of this device; NULL for an account not placed.
    // Existing accounts are placed in their current order, oldest first.
    r"
ALTER TABLE accounts ADD COLUMN position INTEGER;
UPDATE accounts SET position = (SELECT count(*) FROM accounts AS older WHERE older.id < accounts.id);
",
    // Version 21: the colour of each account, 1 to 8 (card ux-38, D50, slice
    // 3), a preference of this device. Existing accounts keep the colour the
    // UI derived until now, the palette entry of their place in the order
    // accounts were added, so nothing changes on upgrade.
    r"
ALTER TABLE accounts ADD COLUMN colour INTEGER;
UPDATE accounts SET colour = ((SELECT count(*) FROM accounts AS older WHERE older.id < accounts.id) % 8) + 1;
",
    // Version 22: changing an account's settings in place (card ux-41, D51,
    // slice 1): the opaque server fingerprint the backend reported after the
    // last successful sync, and the mark that a new password waits in the
    // secret store's staging item.
    r"
ALTER TABLE accounts ADD COLUMN server_fingerprint TEXT;
ALTER TABLE accounts ADD COLUMN pending_secret INTEGER NOT NULL DEFAULT 0;
",
    // Version 23: the body cache (card ux-35, D49, slice 3). When eviction
    // had to remove bodies inside the body window, mail received at or
    // before this time is no longer prefetched (the window is in effect
    // shorter); cleared when the window or the limit changes.
    r"
ALTER TABLE accounts ADD COLUMN body_cut INTEGER;
",
    // Version 24: pinned mail (card ux-56, D61). Whether the email carries
    // the keyword `pin:top`, copied onto each folder link like `flagged`
    // (version 13), so a folder's pinned emails are found through a small
    // partial index and listed before the others.
    r"
ALTER TABLE email_mailboxes ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
UPDATE email_mailboxes SET pinned = 1
 WHERE email_id IN (SELECT id FROM emails WHERE instr(' ' || keywords || ' ', ' pin:top ') > 0);
CREATE INDEX email_mailboxes_pinned
    ON email_mailboxes (mailbox_id, received_at, email_id) WHERE pinned = 1;
CREATE TRIGGER email_mailboxes_pin_on_link AFTER INSERT ON email_mailboxes
BEGIN
    UPDATE email_mailboxes SET
        pinned = (SELECT instr(' ' || e.keywords || ' ', ' pin:top ') > 0 FROM emails e
                  WHERE e.id = NEW.email_id)
     WHERE email_id = NEW.email_id AND mailbox_id = NEW.mailbox_id;
END;
CREATE TRIGGER email_mailboxes_pin_on_change AFTER UPDATE OF keywords ON emails
WHEN (instr(' ' || NEW.keywords || ' ', ' pin:top ') > 0)
     IS NOT (instr(' ' || OLD.keywords || ' ', ' pin:top ') > 0)
BEGIN
    UPDATE email_mailboxes SET pinned = instr(' ' || NEW.keywords || ' ', ' pin:top ') > 0
     WHERE email_id = NEW.id;
END;
",
    // Version 25: a moved mailbox and local mail (card ux-41, D51, slices
    // 3 to 5). Folders only on this computer and the role they had; keyword
    // changes held by `Message-ID` through a rebuild; signatures held by
    // address while the identities are listed again, and the address a
    // draft's identity had; new events and cards waiting for a collection
    // of the new server.
    r"
ALTER TABLE mailboxes ADD COLUMN local INTEGER NOT NULL DEFAULT 0;
ALTER TABLE mailboxes ADD COLUMN local_role TEXT;
CREATE TABLE held_changes (
    id          INTEGER PRIMARY KEY,
    account_id  INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    message_id  TEXT NOT NULL,
    keyword     TEXT NOT NULL,
    value       INTEGER NOT NULL,
    held_at     INTEGER NOT NULL,
    dropped     INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX held_changes_by_account ON held_changes (account_id, id);
CREATE TABLE held_signatures (
    account_id         INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    email              TEXT NOT NULL,
    text_signature     TEXT,
    html_signature     TEXT,
    local_text         TEXT,
    local_html         TEXT,
    local_server_html  TEXT,
    reply_mode         TEXT,
    reply_text         TEXT,
    reply_html         TEXT,
    PRIMARY KEY (account_id, email)
);
ALTER TABLE drafts ADD COLUMN identity_email TEXT;
ALTER TABLE pim_objects ADD COLUMN held_collection TEXT;
ALTER TABLE pim_objects ADD COLUMN held_notify INTEGER NOT NULL DEFAULT 0;
",
    // Schema 26 (card ux-20, D57 addendum): the Cc addresses of a listed
    // email, for the "To me" filter. Rows synced before this have none until
    // the server's copy is listed again.
    r"
ALTER TABLE emails ADD COLUMN cc_json TEXT NOT NULL DEFAULT '[]';
",
    // Schema 27 (card ux-39, D49): the stored count and the server's total
    // at which the last repair of a mailbox ended without making them
    // agree; `repaired_stored` is NULL when there are none.
    r"
ALTER TABLE mailboxes ADD COLUMN repaired_stored INTEGER;
ALTER TABLE mailboxes ADD COLUMN repaired_total INTEGER;
",
    // Schema 28 (card ux-21, D67): the importance of an email (-1 low, 0
    // normal, 1 high) and of a draft. Emails stored earlier are filled from
    // their stored message by `after_migration`, and from the server's copy
    // when it is listed again; the rest read as normal.
    r"
ALTER TABLE emails ADD COLUMN importance INTEGER NOT NULL DEFAULT 0;
ALTER TABLE drafts ADD COLUMN importance INTEGER NOT NULL DEFAULT 0;
",
    // Schema 29 (card p5-11, D77): a stored quota of an account whose server
    // offers quota but sets no limit on the mailbox. Such a row keeps
    // `unlimited = 1` and zeros in the other columns; earlier rows are
    // limited.
    r"
ALTER TABLE account_quota ADD COLUMN unlimited INTEGER NOT NULL DEFAULT 0;
",
    // Schema 30: an index on the child side of every foreign key that had
    // none. Deleting a parent row looks up its children through the key;
    // without an index each deleted row scanned the whole child table, so
    // clearing a large account's mail (D81, `email_correspondents`) took
    // minutes while holding the store, and the app stopped responding. The
    // import tables get theirs in `import::SCHEMA`, which creates them.
    r"
CREATE INDEX IF NOT EXISTS email_correspondents_by_email ON email_correspondents (email_id);
CREATE INDEX IF NOT EXISTS pim_participants_by_object ON pim_participants (object_id);
CREATE INDEX IF NOT EXISTS pim_memberships_by_collection ON pim_memberships (collection_id);
CREATE INDEX IF NOT EXISTS pim_blobs_by_account ON pim_blobs (account_id);
CREATE INDEX IF NOT EXISTS drafts_by_account ON drafts (account_id);
CREATE INDEX IF NOT EXISTS drafts_by_identity ON drafts (identity_id);
CREATE INDEX IF NOT EXISTS operations_by_account ON operations (account_id);
",
    // Schema 31 (card p5-15, D83): a CalDAV and CardDAV account paired with
    // the mail account it was found from, and whether it uses that account's
    // password. Removing the mail account ends the pairing.
    r"
ALTER TABLE accounts ADD COLUMN paired_with INTEGER REFERENCES accounts(id) ON DELETE SET NULL;
ALTER TABLE accounts ADD COLUMN paired_secret INTEGER NOT NULL DEFAULT 0;
CREATE INDEX IF NOT EXISTS accounts_by_paired ON accounts (paired_with);
",
    // Schema 32 (card ux-87): calendar and contacts changes the server
    // refused, kept until the user dismisses them or makes the change again.
    // `object_id` and `collection_id` are not foreign keys: a refused
    // create's object is gone, and the record outlives it.
    r"
CREATE TABLE pim_refused (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id     INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    at             INTEGER NOT NULL,
    item           TEXT NOT NULL,
    action         TEXT NOT NULL,
    object_id      INTEGER,
    collection_id  INTEGER,
    uid            TEXT,
    title          TEXT NOT NULL,
    start          TEXT,
    organizer      TEXT,
    reason         TEXT NOT NULL
);
CREATE INDEX pim_refused_by_account ON pim_refused (account_id, id);
",
    // Card p2-37: partial indexes for the keyword prefixes looked up on
    // every check of snoozed mail and follow-up reminders and after every
    // sync (muted conversations), so those reads touch only the marked
    // messages instead of every message of the account. The expressions
    // must stay the ones `changes::with_keyword_prefix` writes.
    "
CREATE INDEX emails_snoozed ON emails (account_id)
    WHERE instr(' ' || keywords, ' snooze:until:') > 0;
CREATE INDEX emails_follow_up_reminders ON emails (account_id)
    WHERE instr(' ' || keywords, ' followup:remind:') > 0;
CREATE INDEX emails_muted ON emails (account_id)
    WHERE instr(' ' || keywords, ' $muted') > 0;
",
    // Schema 34 (card p2-38): the size of an email's stored body, copied
    // onto the email and kept in step by triggers on `bodies`, NULL when
    // none is stored. `bodies.size` sits after the raw message in each row,
    // so reading it walked every overflow page of every body: the cache
    // usage read the whole cache at each prefetch step, and the prefetch's
    // candidate query looked up every email that already had its body.
    // The two partial indexes serve those reads from the emails alone: the
    // emails without a body in the prefetch's order, and the body sizes
    // with what the usage filters on. The copy is filled from `length(raw)`,
    // which SQLite reads from each row's header, not from `bodies.size`,
    // which would walk every body again; the two are equal (every write
    // since schema 19 stores `size = length(raw)`).
    "
ALTER TABLE emails ADD COLUMN body_size INTEGER;
UPDATE emails
   SET body_size = (SELECT length(b.raw) FROM bodies b WHERE b.email_id = emails.id)
 WHERE id IN (SELECT email_id FROM bodies);
CREATE INDEX emails_without_body ON emails (account_id, received_at DESC, id DESC)
    WHERE body_size IS NULL;
CREATE INDEX emails_body_sizes ON emails (account_id, body_size, remote_id)
    WHERE body_size IS NOT NULL;
CREATE TRIGGER bodies_size_on_insert AFTER INSERT ON bodies
BEGIN
    UPDATE emails SET body_size = coalesce(NEW.size, length(NEW.raw)) WHERE id = NEW.email_id;
END;
CREATE TRIGGER bodies_size_on_update AFTER UPDATE OF raw, size ON bodies
BEGIN
    UPDATE emails SET body_size = coalesce(NEW.size, length(NEW.raw)) WHERE id = NEW.email_id;
END;
CREATE TRIGGER bodies_size_on_delete AFTER DELETE ON bodies
BEGIN
    UPDATE emails SET body_size = NULL WHERE id = OLD.email_id;
END;
",
    // Version 28: whether an account has a section in the folder pane (card
    // ux-42, slice 7, D88), a preference of this device.
    r"
ALTER TABLE accounts ADD COLUMN in_pane INTEGER NOT NULL DEFAULT 1;
",
    // Version 31: recipient suggestions the user removed (card ux-95, D90), a
    // preference of this device. The primary key starts with the foreign key.
    r"
CREATE TABLE suggestion_dismissals (
    account_id    INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    email         TEXT NOT NULL,
    dismissed_at  INTEGER NOT NULL,
    PRIMARY KEY (account_id, email)
);
",
    // Version 32: a draft written in plain text (card ux-97, D96), sent with
    // a `text/plain` body only.
    r"
ALTER TABLE drafts ADD COLUMN plain_text INTEGER NOT NULL DEFAULT 0;
",
    // Version 33: the sensitivity a draft is sent with (card ux-97, D96):
    // 0 normal, 1 personal, 2 private, 3 confidential.
    r"
ALTER TABLE drafts ADD COLUMN sensitivity INTEGER NOT NULL DEFAULT 0;
",
    // Version 39: how fast the account's background work downloads (card
    // perf-07, D109), a preference of this device: `fast`, `standard` or
    // `slow`.
    r"
ALTER TABLE accounts ADD COLUMN download_speed TEXT NOT NULL DEFAULT 'standard';
",
    // Version 40: the search index rows written before `đ` was folded to `d`
    // (card perf-12, D111). The app folds them in the background
    // (`refold_search_step`); rows written from now on are folded already.
    r"
CREATE TABLE IF NOT EXISTS search_refold (after INTEGER NOT NULL, upto INTEGER NOT NULL);
DELETE FROM search_refold;
INSERT INTO search_refold SELECT 0, max(id) FROM emails HAVING count(*) > 0;
",
];

/// Work a migration needs beyond SQL, run in its transaction after it.
fn after_migration(version: usize, tx: &Connection) -> Result<(), StoreError> {
    match version {
        3 => changes::index_stored_bodies(tx),
        11 => threading::fill_subject_bases(tx),
        12 => pim::backfill_participants(tx),
        28 => changes::backfill_importance(tx),
        _ => Ok(()),
    }
}

/// A [`Store`] backed by one SQLite database.
pub struct SqliteStore {
    conn: Mutex<Connection>,
    /// Changes the server accepted while an answer of it is on its way
    /// (card ux-129). Locked after `conn` where both are.
    finished: Mutex<FinishedLog>,
}

fn err(e: impl std::fmt::Display) -> StoreError {
    StoreError(e.to_string())
}

impl SqliteStore {
    /// Opens or creates the database at `path` and brings its schema up to
    /// date.
    ///
    /// # Errors
    ///
    /// Fails if the file cannot be opened or a migration fails.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        Self::init(Connection::open(path).map_err(err)?)
    }

    /// The schema version of the database file at `path` when it is newer
    /// than this build knows, read without changing the file; `None` when
    /// the file is missing or its schema is one this build can open (D58).
    ///
    /// # Errors
    ///
    /// Fails if the file exists but cannot be read as a database.
    pub fn newer_schema(path: &Path) -> Result<Option<usize>, StoreError> {
        if !path.exists() {
            return Ok(None);
        }
        let conn =
            Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(err)?;
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(err)?;
        let version = usize::try_from(version).map_err(err)?;
        Ok((version > MIGRATIONS.len()).then_some(version))
    }

    /// Opens a database that lives in memory only, for tests.
    ///
    /// # Errors
    ///
    /// Fails if a migration fails.
    pub fn open_in_memory() -> Result<Self, StoreError> {
        Self::init(Connection::open_in_memory().map_err(err)?)
    }

    fn init(mut conn: Connection) -> Result<Self, StoreError> {
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;")
            .map_err(err)?;
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(err)?;
        let current = usize::try_from(version).map_err(err)?;
        if current > MIGRATIONS.len() {
            return Err(StoreError(format!(
                "the database was created by a newer version of NoMailer (schema {current})"
            )));
        }
        for (index, migration) in MIGRATIONS.iter().enumerate().skip(current) {
            let tx = conn.transaction().map_err(err)?;
            tx.execute_batch(migration).map_err(err)?;
            after_migration(index + 1, &tx)?;
            tx.pragma_update(None, "user_version", i64::try_from(index + 1).map_err(err)?)
                .map_err(err)?;
            tx.commit().map_err(err)?;
        }
        // Not a numbered migration; see "P2: automatic replies".
        conn.execute_batch(auto_replies::SCHEMA).map_err(err)?;
        // Likewise; see "P2: signatures".
        conn.execute_batch(signatures::SCHEMA).map_err(err)?;
        conn.execute_batch(templates::SCHEMA).map_err(err)?;
        // Likewise; see "P2: rules as Sieve".
        conn.execute_batch(rules::SCHEMA).map_err(err)?;
        rules::upgrade(&conn)?;
        // Likewise; see "P2: PST import".
        conn.execute_batch(import::SCHEMA).map_err(err)?;
        import::upgrade(&conn)?;
        // Likewise; see "Remote images" (a local choice per message, so it
        // needs no schema number of its own).
        conn.execute_batch(IMAGES_SHOWN_SCHEMA).map_err(err)?;
        Ok(Self {
            conn: Mutex::new(conn),
            finished: Mutex::default(),
        })
    }

    /// Folds some of the search index rows of an older version, for about
    /// `budget` (card perf-12, D111); `true` while rows are left. Searches
    /// work meanwhile: a row not yet folded matches as it did before.
    ///
    /// # Errors
    ///
    /// Fails if the database cannot be read or written; the rows of the failed
    /// step are folded by a later call.
    pub fn refold_search_step(&self, budget: Duration) -> Result<bool, StoreError> {
        changes::refold_step(&mut *self.conn()?, budget)
    }

    fn finished(&self) -> Result<MutexGuard<'_, FinishedLog>, StoreError> {
        self.finished
            .lock()
            .map_err(|_| StoreError("the store was poisoned by an earlier failure".into()))
    }

    /// The changes to lay over an answer asked for at `asked`. Read in the
    /// transaction that stores the answer, whose connection every change
    /// needs too.
    fn user_changes(
        &self,
        conn: &Connection,
        account: AccountId,
        asked: ReadMark,
    ) -> Result<UserChanges, StoreError> {
        let operations = queue::operations(conn, account)?;
        Ok(self.finished()?.since(account, asked, operations))
    }

    fn conn(&self) -> Result<MutexGuard<'_, Connection>, StoreError> {
        self.conn
            .lock()
            .map_err(|_| StoreError("the store was poisoned by an earlier failure".into()))
    }
}

/// Rows in one write from which the page cache is enlarged for the write.
const LARGE_WRITE_ROWS: usize = 500;

/// A larger page cache for one large write (card perf-08): with SQLite's
/// default of about 2 MiB, a round of 1,500 backfilled summaries spills
/// dirty pages before its commit, and the writes took about a fifth of the
/// backfill's time. The cache goes back to the default after the write,
/// which frees the pages above it, so the app's memory after a sync is
/// what it was, also after a write that failed.
struct LargeCache(bool);

impl LargeCache {
    /// The cache size for large writes, in KiB (SQLite's negative form).
    const LARGE: i64 = -8192;
    /// SQLite's default cache size.
    const DEFAULT: i64 = -2000;

    fn for_rows(conn: &Connection, rows: usize) -> Result<Self, StoreError> {
        if rows < LARGE_WRITE_ROWS {
            return Ok(Self(false));
        }
        conn.pragma_update(None, "cache_size", Self::LARGE)
            .map_err(err)?;
        Ok(Self(true))
    }

    fn restore(self, conn: &Connection) -> Result<(), StoreError> {
        if self.0 {
            conn.pragma_update(None, "cache_size", Self::DEFAULT)
                .map_err(err)?;
        }
        Ok(())
    }
}

/// A page of `offset` and `limit` over the pinned rows (all of them, from
/// `part(true, 0, MAX_PINNED)`) followed by the other rows (`part(false,
/// …)`), card ux-56.
fn pinned_first<T>(
    offset: u32,
    limit: u32,
    part: impl Fn(bool, u32, u32) -> Result<Vec<T>, StoreError>,
) -> Result<Vec<T>, StoreError> {
    let pinned = part(true, 0, MAX_PINNED)?;
    let count = u32::try_from(pinned.len()).unwrap_or(u32::MAX);
    let mut out: Vec<T> = pinned
        .into_iter()
        .skip(offset as usize)
        .take(limit as usize)
        .collect();
    let taken = u32::try_from(out.len()).unwrap_or(u32::MAX);
    if taken < limit {
        out.extend(part(false, offset.saturating_sub(count), limit - taken)?);
    }
    Ok(out)
}

/// Every pinned row is read for each page; pinning is meant for a few.
const MAX_PINNED: u32 = u32::MAX;

/// A page of a folder's emails that are pinned or not, in the order of
/// `sort`.
fn mailbox_page(
    conn: &Connection,
    mailbox: MailboxId,
    sort: ListSort<'_>,
    pinned: bool,
    offset: u32,
    limit: u32,
) -> Result<Vec<EmailListItem>, StoreError> {
    let mut stmt = conn.prepare(&mailbox_page_sql(sort, pinned)).map_err(err)?;
    stmt.query_map(params![mailbox.0, limit, offset], list_item)
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
}

/// The query of [`mailbox_page`]: the folder as `?1`, the limit and offset
/// as `?2` and `?3`.
fn mailbox_page_sql(sort: ListSort<'_>, pinned: bool) -> String {
    // Every order is the leading columns of one index on the folder links
    // (schema versions 10 and 13), walked in one direction; the pinned
    // emails come from their partial index (version 24). The planner is
    // told so: in any order but Date it otherwise walks the whole folder's
    // index of that order to avoid sorting the few pinned rows (card
    // perf-01: 5 to 15 ms for a 30,000-message folder, at every page).
    format!(
        "SELECT {LIST_COLUMNS} FROM email_mailboxes m {index} JOIN emails e ON e.id = m.email_id
         WHERE m.mailbox_id = ?1 AND m.pinned = {pinned} AND {read}
         ORDER BY {order} LIMIT ?2 OFFSET ?3",
        index = if pinned {
            "INDEXED BY email_mailboxes_pinned"
        } else {
            ""
        },
        pinned = i32::from(pinned),
        read = list_condition("e", sort),
        order = link_order(sort, false),
    )
}

/// The `ORDER BY` terms of a folder's list in the order of `sort`, on the
/// folder links `m`. With `unindexed`, each term is written as an
/// expression (`+m.…`), which no index can serve: the planner then reads
/// the rows a narrower condition selects and sorts them, rather than
/// walking the whole folder in index order to find them.
fn link_order(sort: ListSort<'_>, unindexed: bool) -> String {
    let key = match sort.key {
        SortKey::Date => None,
        SortKey::From => Some("m.sort_from"),
        SortKey::Subject => Some("m.sort_subject"),
        SortKey::Size => Some("m.size"),
        SortKey::Flagged => Some("m.flagged"),
    };
    let dir = if sort.descending { "DESC" } else { "ASC" };
    let plus = if unindexed { "+" } else { "" };
    key.into_iter()
        .chain(["m.received_at", "m.email_id"])
        .map(|column| format!("{plus}{column} {dir}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A page of a folder's conversations that are pinned (any of their emails
/// in the folder carries `pin:top`) or not; see
/// `Store::conversations_by_read`.
fn conversation_page(
    conn: &Connection,
    mailbox: MailboxId,
    sort: ListSort<'_>,
    pinned: bool,
    offset: u32,
    limit: u32,
) -> Result<Vec<Conversation>, StoreError> {
    let mut stmt = conn
        .prepare(&conversation_page_sql(sort, pinned))
        .map_err(err)?;
    stmt.query_map(params![mailbox.0, limit, offset], |r| {
        Ok(Conversation {
            latest: list_item(r)?,
            count: u32::try_from(r.get::<_, i64>(LIST_COLUMN_COUNT)?).unwrap_or(u32::MAX),
            unread: u32::try_from(r.get::<_, i64>(LIST_COLUMN_COUNT + 1)?).unwrap_or(u32::MAX),
            has_attachment: r.get::<_, i64>(LIST_COLUMN_COUNT + 2)? != 0,
            size: u64::try_from(r.get::<_, i64>(LIST_COLUMN_COUNT + 3)?).unwrap_or(0),
        })
    })
    .map_err(err)?
    .collect::<Result<_, _>>()
    .map_err(err)
}

/// The query of [`conversation_page`]: the folder as `?1`, the limit and
/// offset as `?2` and `?3`.
fn conversation_page_sql(sort: ListSort<'_>, pinned: bool) -> String {
    let read = sort.read;
    // A conversation is unread when any of its emails in the folder is
    // (card ux-20, D57); the test runs on the newest email's row only.
    let read = match read {
        ReadFilter::All => "1".to_string(),
        _ => {
            // Read is the complement of Unread; the others look for a match.
            let wanted = if read == ReadFilter::Read {
                ReadFilter::Unread
            } else {
                read
            };
            let any = |own: String, other: String| {
                format!(
                    "(CASE WHEN e.thread_id IS NULL THEN {own} ELSE
                    EXISTS (SELECT 1 FROM emails t
                       JOIN email_mailboxes tm ON tm.email_id = t.id AND tm.mailbox_id = ?1
                      WHERE t.account_id = e.account_id AND t.thread_id = e.thread_id
                        AND {other})
                END)"
                )
            };
            let matching = any(read_condition("e", wanted), read_condition("t", wanted));
            let matching = if read == ReadFilter::Read {
                format!("NOT {matching}")
            } else {
                matching
            };
            // A held email keeps its conversation listed (card ux-132, D114).
            if read.by_read_state() && !sort.held.is_empty() {
                let held = any(
                    held_condition("e", sort.held),
                    held_condition("t", sort.held),
                );
                format!("({matching} OR {held})")
            } else {
                matching
            }
        }
    };
    // The folder's emails in the order of `sort`, from the folder index
    // for its key (`email_mailboxes_by_date` of version 10, or one of
    // version 13), keeping the newest of each conversation in this folder;
    // an email without a conversation id forms its own group. Every key is
    // the row's own (card ux-19, D69), so the order, the grouping and the
    // counts are those of a window over the whole folder, but only the
    // rows up to the page's end are read, so the cost follows the page,
    // not the folder's size (card p1-exit-01). `t` ranges over the other
    // emails of the same conversation in the folder; an undated email is
    // older than any dated one, as in the `ORDER BY` of the date.
    let pin = format!(
        "{not}EXISTS (SELECT 1 FROM email_mailboxes pm JOIN emails pt ON pt.id = pm.email_id
          WHERE pm.mailbox_id = ?1 AND pm.pinned = 1
            AND (pt.id = e.id OR (e.thread_id IS NOT NULL AND pt.account_id = e.account_id
                                  AND pt.thread_id = e.thread_id)))",
        not = if pinned { "" } else { "NOT " }
    );
    // The pinned conversations are read from their emails, listed once
    // from the pinned links' partial index (the same rows as `pin`), and
    // sorted, rather than by walking the folder index and running `pin`
    // for every email of the folder (card perf-01: 7 to 23 ms in a
    // 30,000-message folder without a pin, 24 to 42 ms with five; 0.1 ms
    // with this). The other conversations are a page of the folder index.
    let order = link_order(sort, pinned);
    let pinned_ids = if pinned {
        "AND m.email_id IN (SELECT t.id FROM email_mailboxes pm
               JOIN emails pt ON pt.id = pm.email_id
               JOIN emails t ON t.id = pt.id
                    OR (pt.thread_id IS NOT NULL AND t.account_id = pt.account_id
                        AND t.thread_id = pt.thread_id)
              WHERE pm.mailbox_id = ?1 AND pm.pinned = 1)"
    } else {
        ""
    };
    format!(
        "SELECT {LIST_COLUMNS},
                CASE WHEN e.thread_id IS NULL THEN 1 ELSE
                    (SELECT count(*) FROM emails t
                       JOIN email_mailboxes tm ON tm.email_id = t.id AND tm.mailbox_id = ?1
                      WHERE t.account_id = e.account_id AND t.thread_id = e.thread_id)
                END AS n,
                CASE WHEN e.thread_id IS NULL
                     THEN instr(' ' || e.keywords || ' ', ' $seen ') = 0 ELSE
                    (SELECT count(*) FROM emails t
                       JOIN email_mailboxes tm ON tm.email_id = t.id AND tm.mailbox_id = ?1
                      WHERE t.account_id = e.account_id AND t.thread_id = e.thread_id
                        AND instr(' ' || t.keywords || ' ', ' $seen ') = 0)
                END AS unread,
                CASE WHEN e.thread_id IS NULL THEN e.has_attachment ELSE
                    EXISTS (SELECT 1 FROM emails t
                       JOIN email_mailboxes tm ON tm.email_id = t.id AND tm.mailbox_id = ?1
                      WHERE t.account_id = e.account_id AND t.thread_id = e.thread_id
                        AND t.has_attachment <> 0)
                END AS attached,
                coalesce(e.size, 0) AS size
             FROM email_mailboxes m JOIN emails e ON e.id = m.email_id
             WHERE m.mailbox_id = ?1 AND {read} AND {pin} {pinned_ids}
               AND (e.thread_id IS NULL OR NOT EXISTS (
                    SELECT 1 FROM emails t
                      JOIN email_mailboxes tm ON tm.email_id = t.id AND tm.mailbox_id = ?1
                     WHERE t.account_id = e.account_id AND t.thread_id = e.thread_id
                       AND t.id <> e.id
                       AND (t.received_at > e.received_at
                            OR (t.received_at IS NOT NULL AND e.received_at IS NULL)
                            OR (t.received_at IS e.received_at AND t.id > e.id))))
             ORDER BY {order} LIMIT ?2 OFFSET ?3"
    )
}

fn role_to_str(role: MailboxRole) -> &'static str {
    match role {
        MailboxRole::Inbox => "inbox",
        MailboxRole::Sent => "sent",
        MailboxRole::Drafts => "drafts",
        MailboxRole::Trash => "trash",
        MailboxRole::Junk => "junk",
        MailboxRole::Archive => "archive",
        MailboxRole::Snoozed => "snoozed",
    }
}

fn role_from_str(role: &str) -> Option<MailboxRole> {
    Some(match role {
        "inbox" => MailboxRole::Inbox,
        "sent" => MailboxRole::Sent,
        "drafts" => MailboxRole::Drafts,
        "trash" => MailboxRole::Trash,
        "junk" => MailboxRole::Junk,
        "archive" => MailboxRole::Archive,
        "snoozed" => MailboxRole::Snoozed,
        _ => return None,
    })
}

fn addresses_to_json(addresses: &[EmailAddress]) -> String {
    serde_json::Value::Array(
        addresses
            .iter()
            .map(|a| serde_json::json!({ "name": a.name, "email": a.email }))
            .collect(),
    )
    .to_string()
}

fn addresses_from_json(json: &str) -> Vec<EmailAddress> {
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str(json) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            Some(EmailAddress {
                name: item
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
                email: item.get("email")?.as_str()?.to_owned(),
            })
        })
        .collect()
}

/// Keywords never contain spaces (RFC 8621 section 4.1.1), so they are kept
/// space-separated.
pub(crate) fn keywords_to_text(keywords: &BTreeSet<Keyword>) -> String {
    keywords
        .iter()
        .map(Keyword::as_str)
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn keywords_from_text(text: &str) -> BTreeSet<Keyword> {
    text.split_ascii_whitespace().map(Keyword::new).collect()
}

fn count(value: Option<u32>) -> Option<i64> {
    value.map(i64::from)
}

fn uncount(value: Option<i64>) -> Option<u32> {
    value.and_then(|v| u32::try_from(v).ok())
}

/// The columns [`list_item`] reads, for a query over `emails e`. The last
/// one asks whether the email is in a Sent or Drafts folder (card ux-15);
/// it reads the email's few folder links by their primary key.
pub(crate) const LIST_COLUMNS: &str = "e.id, e.subject, e.from_json, e.received_at, e.keywords, \
     e.preview, e.to_json, e.has_attachment, \
     EXISTS (SELECT 1 FROM email_mailboxes sx JOIN mailboxes sb ON sb.id = sx.mailbox_id \
             WHERE sx.email_id = e.id AND sb.role IN ('sent', 'drafts')), \
     e.importance";

/// The number of columns in [`LIST_COLUMNS`]; a query's own columns follow.
pub(crate) const LIST_COLUMN_COUNT: usize = 10;

/// The folders of an email `e`, comma-separated, for a row of a view.
const FOLDERS: &str = "(SELECT group_concat(fm.mailbox_id) FROM email_mailboxes fm \
     WHERE fm.email_id = e.id)";

/// The condition of a list on an `emails` row: its filter, which held
/// emails pass when it is about the read state (card ux-132, D114).
fn list_condition(alias: &str, sort: ListSort<'_>) -> String {
    let read = read_condition(alias, sort.read);
    if !sort.read.by_read_state() || sort.held.is_empty() {
        return read;
    }
    format!("({read} OR {})", held_condition(alias, sort.held))
}

/// Whether an `emails` row is one of `held`. Local ids are integers, so they
/// are written into the query.
pub(crate) fn held_condition(alias: &str, held: &[EmailId]) -> String {
    let ids: Vec<String> = held.iter().map(|id| id.0.to_string()).collect();
    format!("{alias}.id IN ({})", ids.join(","))
}

/// The SQL condition on an `emails` row (named by `alias`) for a list filter
/// (card ux-20, D57): keywords are stored space-separated; addresses are
/// JSON lists of `{"email": …, "name": …}` objects.
///
/// "To me" compares the lower-cased address against the account's own
/// addresses: its identities (an identity of the form `*@domain` matches the
/// whole domain), its sign-in name when that is an address, and a shared
/// account's owner. A message synced before schema 26 has no stored Cc.
fn read_condition(alias: &str, read: ReadFilter) -> String {
    let keyword = |name: &str, present: bool| {
        format!(
            "instr(' ' || {alias}.keywords || ' ', ' {name} ') {} 0",
            if present { ">" } else { "=" }
        )
    };
    match read {
        ReadFilter::All => "1".to_string(),
        ReadFilter::Unread => keyword("$seen", false),
        ReadFilter::Read => keyword("$seen", true),
        ReadFilter::Flagged => keyword("$flagged", true),
        ReadFilter::HasAttachment => format!("{alias}.has_attachment <> 0"),
        ReadFilter::ToMe => format!(
            "EXISTS (SELECT 1 FROM (
                SELECT lower(i.email) AS addr FROM identities i WHERE i.account_id = {alias}.account_id
                UNION SELECT lower(a.username) FROM accounts a
                       WHERE a.id = {alias}.account_id AND instr(a.username, '@') > 0
                UNION SELECT lower(a.owner_email) FROM accounts a
                       WHERE a.id = {alias}.account_id AND a.owner_email IS NOT NULL) o
              WHERE instr(lower({alias}.to_json || {alias}.cc_json),
                          CASE WHEN o.addr LIKE '*@%' THEN substr(o.addr, 2) || '\"'
                               ELSE '\"email\":\"' || o.addr || '\"' END) > 0)"
        ),
    }
}

pub(crate) fn list_item(row: &Row<'_>) -> rusqlite::Result<EmailListItem> {
    let from: String = row.get(2)?;
    let keywords: String = row.get(4)?;
    let to: String = row.get(6)?;
    Ok(EmailListItem {
        importance: Importance::from_bits(row.get(9)?),
        id: EmailId(row.get(0)?),
        subject: row.get(1)?,
        from: addresses_from_json(&from),
        to: addresses_from_json(&to),
        received_at: row.get(3)?,
        keywords: keywords_from_text(&keywords),
        preview: row.get(5)?,
        has_attachment: row.get::<_, i64>(7)? != 0,
        in_sent_or_drafts: row.get::<_, i64>(8)? != 0,
    })
}

fn account_row(row: &Row<'_>) -> rusqlite::Result<Account> {
    Ok(Account {
        id: AccountId(row.get(0)?),
        name: row.get(1)?,
        session_url: row.get(2)?,
        username: row.get(3)?,
        mail_state: row.get(4)?,
        parent: row.get::<_, Option<i64>>(5)?.map(AccountId),
        remote_account: row.get(6)?,
        owner_email: row.get(7)?,
        colour: row
            .get::<_, Option<i64>>(8)?
            .and_then(|c| u8::try_from(c).ok()),
        paired_with: row.get::<_, Option<i64>>(9)?.map(AccountId),
        paired_secret: row.get::<_, i64>(10)? != 0,
        in_pane: row.get::<_, i64>(11)? != 0,
    })
}

const ACCOUNT_COLUMNS: &str = "id, name, session_url, username, mail_state, parent_id, remote_account, owner_email, colour, paired_with, paired_secret, in_pane";

/// The colour for a new account, or for `except` when it is reset: the first
/// palette entry no other account uses.
fn free_account_colour(conn: &Connection, except: Option<i64>) -> Result<u8, StoreError> {
    let mut stmt = conn
        .prepare("SELECT colour FROM accounts WHERE colour IS NOT NULL AND id IS NOT ?1")
        .map_err(err)?;
    let used: Vec<u8> = stmt
        .query_map([except], |r| r.get::<_, i64>(0))
        .map_err(err)?
        .filter_map(|c| c.ok().and_then(|c| u8::try_from(c).ok()))
        .collect();
    let existing: i64 = conn
        .query_row("SELECT count(*) FROM accounts", [], |r| r.get(0))
        .map_err(err)?;
    Ok(nomailer_core::model::next_account_colour(
        &used,
        usize::try_from(existing).unwrap_or(0),
    ))
}

pub(crate) const MAILBOX_COLUMNS: &str = "id, account_id, remote_id, name, parent_remote_id, role, total, \
                               unread, list_before, list_complete, access, backfill_cursor, \
                               backfill_done, local, local_role";

pub(crate) fn mailbox_row(r: &Row<'_>) -> rusqlite::Result<Mailbox> {
    let role: Option<String> = r.get(5)?;
    Ok(Mailbox {
        id: MailboxId(r.get(0)?),
        account: AccountId(r.get(1)?),
        remote_id: RemoteMailboxId(r.get(2)?),
        name: r.get(3)?,
        parent: r.get::<_, Option<String>>(4)?.map(RemoteMailboxId),
        role: role.as_deref().and_then(role_from_str),
        total: uncount(r.get(6)?),
        unread: uncount(r.get(7)?),
        list_before: r.get(8)?,
        list_complete: r.get::<_, i64>(9)? != 0,
        access: r
            .get::<_, Option<String>>(10)?
            .as_deref()
            .and_then(nomailer_core::share::access_from_text),
        backfill_cursor: r.get(11)?,
        backfill_done: r.get::<_, i64>(12)? != 0,
        local: r.get::<_, i64>(13)? != 0,
        local_role: r
            .get::<_, Option<String>>(14)?
            .as_deref()
            .and_then(role_from_str),
    })
}

impl SqliteStore {
    /// The principals of `account` by name; only the listed ones when
    /// `listed_only`.
    fn principals_where(
        &self,
        account: AccountId,
        listed_only: bool,
    ) -> Result<Vec<Principal>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT remote_id, kind, name, email, description FROM principals
                 WHERE account_id = ?1 AND (?2 = 0 OR listed = 1)
                 ORDER BY name COLLATE NOCASE, remote_id",
            )
            .map_err(err)?;
        stmt.query_map(params![account.0, i64::from(listed_only)], |r| {
            Ok(Principal {
                id: r.get(0)?,
                kind: PrincipalKind::parse(&r.get::<_, String>(1)?),
                name: r.get(2)?,
                email: r.get(3)?,
                description: r.get(4)?,
            })
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
    }
}

/// Replaces the account's mailboxes (see [`Store::replace_mailboxes`]);
/// those whose server id `kept` accepts are not removed.
fn write_mailboxes(
    tx: &Connection,
    account: AccountId,
    mailboxes: &[RemoteMailbox],
    kept: impl Fn(&str) -> bool,
) -> Result<(), StoreError> {
    let mut upsert = tx
        .prepare(
            "INSERT INTO mailboxes
                (account_id, remote_id, name, parent_remote_id, role, total, unread,
                 access)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (account_id, remote_id) DO UPDATE SET
                name = excluded.name,
                parent_remote_id = excluded.parent_remote_id,
                role = excluded.role,
                total = excluded.total,
                unread = excluded.unread,
                access = excluded.access",
        )
        .map_err(err)?;
    for m in mailboxes {
        upsert
            .execute(params![
                account.0,
                m.id.0,
                m.name,
                m.parent.as_ref().map(|p| p.0.as_str()),
                m.role.map(role_to_str),
                count(m.total_emails),
                count(m.unread_emails),
                m.access.as_ref().map(nomailer_core::share::access_to_text),
            ])
            .map_err(err)?;
    }
    let keep: HashSet<&str> = mailboxes.iter().map(|m| m.id.0.as_str()).collect();
    let mut existing = tx
        .prepare("SELECT id, remote_id FROM mailboxes WHERE account_id = ?1")
        .map_err(err)?;
    let gone: Vec<i64> = existing
        .query_map([account.0], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(err)?
        .filter_map(Result::ok)
        .filter(|(_, remote)| {
            !keep.contains(remote.as_str())
                && !kept(remote)
            && !remote.starts_with(changes::PLACEHOLDER)
                && !nomailer_core::model::on_computer(remote)
                // Folders the user made on an account that keeps
                // its folders here (card p6-03, D74).
                && !nomailer_core::model::made_here(remote)
        })
        .map(|(id, _)| id)
        .collect();
    for id in gone {
        tx.execute("DELETE FROM mailboxes WHERE id = ?1", [id])
            .map_err(err)?;
    }
    Ok(())
}

/// Inserts or updates emails with their memberships (see
/// [`Store::upsert_emails`]).
fn write_emails(
    tx: &Connection,
    account: AccountId,
    emails: &[EmailSummary],
) -> Result<(), StoreError> {
    let mut upsert = tx
        .prepare(
            "INSERT INTO emails (account_id, remote_id, message_id, subject, from_json,
                             received_at, keywords, size, preview, to_json, thread_id,
                             has_attachment, subject_base, cc_json, importance)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
         ON CONFLICT (account_id, remote_id) DO UPDATE SET
            message_id = excluded.message_id,
            subject = excluded.subject,
            from_json = excluded.from_json,
            to_json = excluded.to_json,
            cc_json = excluded.cc_json,
            received_at = excluded.received_at,
            keywords = excluded.keywords,
            size = excluded.size,
            preview = excluded.preview,
            thread_id = COALESCE(excluded.thread_id, emails.thread_id),
            has_attachment = excluded.has_attachment,
            importance = excluded.importance,
            subject_base = excluded.subject_base
         RETURNING id",
        )
        .map_err(err)?;
    let mut clear = tx
        .prepare("DELETE FROM email_mailboxes WHERE email_id = ?1")
        .map_err(err)?;
    let mut link = tx
        .prepare(
            "INSERT OR IGNORE INTO email_mailboxes (email_id, mailbox_id)
         SELECT ?1, id FROM mailboxes WHERE account_id = ?2 AND remote_id = ?3",
        )
        .map_err(err)?;
    for e in emails {
        let size = i64::try_from(e.size).map_err(err)?;
        let from = addresses_to_json(&e.from);
        let to = addresses_to_json(&e.to);
        let cc = addresses_to_json(&e.cc);
        let id: i64 = upsert
            .query_row(
                params![
                    account.0,
                    e.id.0,
                    e.message_id,
                    e.subject,
                    from,
                    e.received_at,
                    keywords_to_text(&e.keywords),
                    size,
                    e.preview,
                    to,
                    e.thread_id,
                    e.has_attachment,
                    threading::subject_base(e.subject.as_deref()),
                    cc,
                    e.importance.bits(),
                ],
                |r| r.get(0),
            )
            .map_err(err)?;
        threading::store_references(tx, id, &e.references)?;
        changes::index_summary(
            tx,
            id,
            e.subject.as_deref(),
            &changes::address_text(&[&from, &to]),
            e.preview.as_deref(),
        )?;
        changes::index_correspondents(tx, id, &[&e.from, &e.to])?;
        clear.execute([id]).map_err(err)?;
        for mailbox in &e.mailboxes {
            link.execute(params![id, account.0, mailbox.0])
                .map_err(err)?;
        }
    }
    Ok(())
}

fn email_id(
    conn: &Connection,
    account: AccountId,
    remote: &RemoteEmailId,
) -> Result<Option<EmailId>, StoreError> {
    conn.query_row(
        "SELECT id FROM emails WHERE account_id = ?1 AND remote_id = ?2",
        params![account.0, remote.0],
        |r| Ok(EmailId(r.get(0)?)),
    )
    .optional()
    .map_err(err)
}

/// Deletes emails by server id; returns how many were stored.
fn delete_emails(
    tx: &Connection,
    account: AccountId,
    ids: &[RemoteEmailId],
) -> Result<usize, StoreError> {
    let mut remove = tx
        .prepare("DELETE FROM emails WHERE account_id = ?1 AND remote_id = ?2")
        .map_err(err)?;
    let mut removed = 0;
    for id in ids {
        removed += remove.execute(params![account.0, id.0]).map_err(err)?;
    }
    Ok(removed)
}

impl Store for SqliteStore {
    fn create_account(&self, account: &NewAccount) -> Result<AccountId, StoreError> {
        let conn = self.conn()?;
        let colour = free_account_colour(&conn, None)?;
        conn.execute(
            "INSERT INTO accounts (name, session_url, username, colour) VALUES (?1, ?2, ?3, ?4)",
            params![account.name, account.session_url, account.username, colour],
        )
        .map_err(err)?;
        Ok(AccountId(conn.last_insert_rowid()))
    }

    fn replace_linked_accounts(
        &self,
        parent: AccountId,
        linked: &[LinkedAccount],
    ) -> Result<Vec<AccountId>, StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        let parent_row: Option<(String, String, Option<i64>)> = tx
            .query_row(
                "SELECT session_url, username, parent_id FROM accounts WHERE id = ?1",
                [parent.0],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(err)?;
        let Some((session_url, username, None)) = parent_row else {
            return Ok(Vec::new());
        };
        let existing: Vec<(i64, String)> = {
            let mut stmt = tx
                .prepare("SELECT id, remote_account FROM accounts WHERE parent_id = ?1")
                .map_err(err)?;
            stmt.query_map([parent.0], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(err)?
                .collect::<Result<_, _>>()
                .map_err(err)?
        };
        let mut created = Vec::new();
        for l in linked {
            if let Some((id, _)) = existing.iter().find(|(_, r)| *r == l.remote_account) {
                tx.execute(
                    "UPDATE accounts SET name = ?2, owner_email = ?3, missing = 0 WHERE id = ?1",
                    params![id, l.name, l.owner_email],
                )
                .map_err(err)?;
            } else {
                let colour = free_account_colour(&tx, None)?;
                tx.execute(
                    "INSERT INTO accounts
                        (name, session_url, username, parent_id, remote_account, owner_email, colour)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        l.name,
                        session_url,
                        username,
                        parent.0,
                        l.remote_account,
                        l.owner_email,
                        colour
                    ],
                )
                .map_err(err)?;
                created.push(AccountId(tx.last_insert_rowid()));
            }
        }
        // A session may leave an account out for a moment; it goes (with
        // its data and waiting operations) after two syncs in a row without
        // it.
        for (id, remote) in &existing {
            if !linked.iter().any(|l| &l.remote_account == remote) {
                tx.execute("DELETE FROM accounts WHERE id = ?1 AND missing >= 1", [id])
                    .map_err(err)?;
                tx.execute(
                    "UPDATE accounts SET missing = missing + 1 WHERE id = ?1",
                    [id],
                )
                .map_err(err)?;
            }
        }
        tx.commit().map_err(err)?;
        Ok(created)
    }

    fn upsert_principals(
        &self,
        account: AccountId,
        principals: &[Principal],
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        for p in principals {
            tx.execute(
                "INSERT INTO principals (account_id, remote_id, kind, name, email, description)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (account_id, remote_id) DO UPDATE SET
                    kind = excluded.kind, name = excluded.name, email = excluded.email,
                    description = excluded.description",
                params![
                    account.0,
                    p.id,
                    p.kind.as_str(),
                    p.name,
                    p.email,
                    p.description
                ],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)
    }

    fn principals(&self, account: AccountId) -> Result<Vec<Principal>, StoreError> {
        self.principals_where(account, false)
    }

    fn replace_directory(
        &self,
        account: AccountId,
        listed: &[Principal],
        complete: bool,
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        if complete {
            tx.execute(
                "UPDATE principals SET listed = 0 WHERE account_id = ?1",
                [account.0],
            )
            .map_err(err)?;
        }
        for p in listed {
            tx.execute(
                "INSERT INTO principals (account_id, remote_id, kind, name, email, description, listed)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1)
                 ON CONFLICT (account_id, remote_id) DO UPDATE SET
                    kind = excluded.kind, name = excluded.name, email = excluded.email,
                    description = excluded.description, listed = 1",
                params![account.0, p.id, p.kind.as_str(), p.name, p.email, p.description],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)
    }

    fn directory(&self, account: AccountId) -> Result<Vec<Principal>, StoreError> {
        self.principals_where(account, true)
    }

    fn set_directory_state(
        &self,
        account: AccountId,
        state: nomailer_core::directory::DirectoryState,
        at: i64,
    ) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "INSERT INTO directories (account_id, state, refreshed_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT (account_id) DO UPDATE SET
                    state = excluded.state, refreshed_at = excluded.refreshed_at",
                params![account.0, state.as_str(), at],
            )
            .map(|_| ())
            .map_err(err)
    }

    fn directory_state(
        &self,
        account: AccountId,
    ) -> Result<Option<nomailer_core::directory::DirectoryInfo>, StoreError> {
        self.conn()?
            .query_row(
                "SELECT state, refreshed_at FROM directories WHERE account_id = ?1",
                [account.0],
                |r| {
                    Ok(nomailer_core::directory::DirectoryInfo {
                        state: nomailer_core::directory::DirectoryState::parse(
                            &r.get::<_, String>(0)?,
                        ),
                        refreshed_at: r.get(1)?,
                    })
                },
            )
            .optional()
            .map_err(err)
    }

    fn delete_account(&self, account: AccountId) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        // The accounts reached through it go with it.
        let gone: Vec<i64> = tx
            .prepare("SELECT id FROM accounts WHERE id = ?1 OR parent_id = ?1")
            .map_err(err)?
            .query_map([account.0], |r| r.get(0))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        // `ON DELETE SET NULL` ends the pairing; the password is no longer
        // shared with anything either.
        tx.execute(
            "UPDATE accounts SET paired_secret = 0 WHERE paired_with = ?1",
            [account.0],
        )
        .map_err(err)?;
        tx.execute("DELETE FROM accounts WHERE id = ?1", [account.0])
            .map_err(err)?;
        tx.commit().map_err(err)?;
        let mut finished = self.finished()?;
        for id in gone {
            finished.forget_account(AccountId(id));
        }
        Ok(())
    }

    fn set_account_pairing(
        &self,
        account: AccountId,
        paired_with: Option<AccountId>,
        same_secret: bool,
    ) -> Result<(), StoreError> {
        if paired_with == Some(account) {
            return Err(StoreError("an account cannot be paired with itself".into()));
        }
        self.conn()?
            .execute(
                "UPDATE accounts SET paired_with = ?2, paired_secret = ?3 WHERE id = ?1",
                params![
                    account.0,
                    paired_with.map(|a| a.0),
                    paired_with.is_some() && same_secret
                ],
            )
            .map_err(err)?;
        Ok(())
    }

    fn rename_account(&self, account: AccountId, name: &str) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "UPDATE accounts SET name = ?2 WHERE id = ?1",
                params![account.0, name],
            )
            .map_err(err)?;
        Ok(())
    }

    fn accounts(&self) -> Result<Vec<Account>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {ACCOUNT_COLUMNS} FROM accounts ORDER BY id"
            ))
            .map_err(err)?;
        stmt.query_map([], account_row)
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)
    }

    fn account_order(&self) -> Result<Vec<AccountId>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare("SELECT id FROM accounts ORDER BY position IS NULL, position, id")
            .map_err(err)?;
        stmt.query_map([], |r| r.get(0).map(AccountId))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)
    }

    fn set_account_colour(&self, account: AccountId, colour: Option<u8>) -> Result<(), StoreError> {
        if colour.is_some_and(|c| !(1..=nomailer_core::model::ACCOUNT_COLOURS).contains(&c)) {
            return Err(StoreError("the colour is not in the palette".into()));
        }
        let conn = self.conn()?;
        let chosen = match colour {
            Some(c) => c,
            None => free_account_colour(&conn, Some(account.0))?,
        };
        conn.execute(
            "UPDATE accounts SET colour = ?2 WHERE id = ?1",
            params![account.0, chosen],
        )
        .map_err(err)?;
        Ok(())
    }

    fn set_account_in_pane(&self, account: AccountId, in_pane: bool) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE accounts SET in_pane = ?2 WHERE id = ?1",
            params![account.0, i64::from(in_pane)],
        )
        .map_err(err)?;
        Ok(())
    }

    fn set_account_order(&self, order: &[AccountId]) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        tx.execute("UPDATE accounts SET position = NULL", [])
            .map_err(err)?;
        for (position, id) in order.iter().enumerate() {
            tx.execute(
                "UPDATE accounts SET position = ?2 WHERE id = ?1",
                params![id.0, i64::try_from(position).map_err(err)?],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)
    }

    fn account(&self, account: AccountId) -> Result<Option<Account>, StoreError> {
        self.conn()?
            .query_row(
                &format!("SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE id = ?1"),
                [account.0],
                account_row,
            )
            .optional()
            .map_err(err)
    }

    fn set_mail_state(&self, account: AccountId, state: Option<&str>) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "UPDATE accounts SET mail_state = ?2 WHERE id = ?1",
                params![account.0, state],
            )
            .map_err(err)?;
        Ok(())
    }

    fn server_fingerprint(&self, account: AccountId) -> Result<Option<String>, StoreError> {
        self.conn()?
            .query_row(
                "SELECT server_fingerprint FROM accounts WHERE id = ?1",
                [account.0],
                |r| r.get(0),
            )
            .optional()
            .map(Option::flatten)
            .map_err(err)
    }

    fn set_server_fingerprint(
        &self,
        account: AccountId,
        fingerprint: Option<&str>,
    ) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "UPDATE accounts SET server_fingerprint = ?2 WHERE id = ?1",
                params![account.0, fingerprint],
            )
            .map_err(err)?;
        Ok(())
    }

    fn change_connection(
        &self,
        account: AccountId,
        session_url: &str,
        username: &str,
        pending_secret: bool,
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        tx.execute(
            "UPDATE accounts SET session_url = ?2, username = ?3, pending_secret = ?4
             WHERE id = ?1",
            params![account.0, session_url, username, i64::from(pending_secret)],
        )
        .map_err(err)?;
        // Linked accounts are reached through this account's session with
        // its credentials, and keep copies of both (cards p4-16, p4-17).
        tx.execute(
            "UPDATE accounts SET session_url = ?2, username = ?3 WHERE parent_id = ?1",
            params![account.0, session_url, username],
        )
        .map_err(err)?;
        tx.commit().map_err(err)
    }

    fn pending_secret(&self, account: AccountId) -> Result<bool, StoreError> {
        self.conn()?
            .query_row(
                "SELECT pending_secret FROM accounts WHERE id = ?1",
                [account.0],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .map(|v| v.is_some_and(|v| v != 0))
            .map_err(err)
    }

    fn clear_pending_secret(&self, account: AccountId) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "UPDATE accounts SET pending_secret = 0 WHERE id = ?1",
                [account.0],
            )
            .map_err(err)?;
        Ok(())
    }

    fn email_samples(
        &self,
        mailbox: MailboxId,
        limit: u32,
    ) -> Result<Vec<nomailer_core::model::SampleEmail>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT e.remote_id, e.message_id, e.size
                 FROM email_mailboxes m JOIN emails e ON e.id = m.email_id
                 WHERE m.mailbox_id = ?1
                 ORDER BY m.received_at DESC, m.email_id DESC LIMIT ?2",
            )
            .map_err(err)?;
        stmt.query_map(params![mailbox.0, limit], |row| {
            Ok(nomailer_core::model::SampleEmail {
                id: RemoteEmailId(row.get(0)?),
                message_id: row.get(1)?,
                size: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
            })
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
    }

    fn emails_only_in(
        &self,
        mailbox: MailboxId,
        within: &[RemoteMailboxId],
        before: Option<i64>,
    ) -> Result<Vec<RemoteEmailId>, StoreError> {
        let conn = self.conn()?;
        let within =
            serde_json::to_string(&within.iter().map(|m| m.0.as_str()).collect::<Vec<_>>())
                .map_err(err)?;
        let mut stmt = conn
            .prepare(
                "SELECT e.remote_id FROM email_mailboxes m JOIN emails e ON e.id = m.email_id
                 WHERE m.mailbox_id = ?1
                   AND (?3 IS NULL OR e.received_at IS NULL OR e.received_at < ?3)
                   AND NOT EXISTS (
                       SELECT 1 FROM email_mailboxes o JOIN mailboxes b ON b.id = o.mailbox_id
                       WHERE o.email_id = e.id
                         AND b.remote_id NOT IN (SELECT value FROM json_each(?2)))",
            )
            .map_err(err)?;
        stmt.query_map(params![mailbox.0, within, before], |r| {
            Ok(RemoteEmailId(r.get(0)?))
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
    }

    fn replace_mailboxes(
        &self,
        account: AccountId,
        mailboxes: &[RemoteMailbox],
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        write_mailboxes(&tx, account, mailboxes, |_| false)?;
        tx.commit().map_err(err)
    }

    fn mailboxes(&self, account: AccountId) -> Result<Vec<Mailbox>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {MAILBOX_COLUMNS} FROM mailboxes WHERE account_id = ?1 ORDER BY id"
            ))
            .map_err(err)?;
        stmt.query_map([account.0], mailbox_row)
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)
    }

    fn upsert_emails(&self, account: AccountId, emails: &[EmailSummary]) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let large = LargeCache::for_rows(&conn, emails.len())?;
        // The default cache comes back also when the write fails.
        let written = (|| {
            let tx = conn.transaction().map_err(err)?;
            write_emails(&tx, account, emails)?;
            tx.commit().map_err(err)
        })();
        let restored = large.restore(&conn);
        written.and(restored)
    }

    fn begin_server_read(&self) -> Result<ReadMark, StoreError> {
        Ok(self.finished()?.begin())
    }

    fn end_server_read(&self, mark: ReadMark) {
        if let Ok(mut finished) = self.finished() {
            finished.end(mark);
        }
    }

    fn store_server_emails(
        &self,
        account: AccountId,
        emails: &[EmailSummary],
        asked: ReadMark,
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let large = LargeCache::for_rows(&conn, emails.len())?;
        // The default cache comes back also when the write fails.
        let written = (|| {
            let tx = conn.transaction().map_err(err)?;
            let laid = self.user_changes(&tx, account, asked)?.lay_over(emails);
            write_emails(&tx, account, &laid.emails)?;
            delete_emails(&tx, account, &laid.gone)?;
            self.finished()?.hid(account, laid.hidden);
            tx.commit().map_err(err)
        })();
        let restored = large.restore(&conn);
        written.and(restored)
    }

    fn store_server_mailboxes(
        &self,
        account: AccountId,
        folders: &ServerFolders<'_>,
        asked: ReadMark,
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        let changes = self.user_changes(&tx, account, asked)?;
        let old: HashMap<RemoteMailboxId, Counts> = tx
            .prepare("SELECT remote_id, total, unread FROM mailboxes WHERE account_id = ?1")
            .map_err(err)?
            .query_map([account.0], |r| {
                Ok((RemoteMailboxId(r.get(0)?), (r.get(1)?, r.get(2)?)))
            })
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        let mut stored: HashSet<&RemoteEmailId> = HashSet::new();
        for id in changes.emails() {
            if email_id(&tx, account, id)?.is_some() {
                stored.insert(id);
            }
        }
        let mailboxes = changes.folders(folders, &old, |id| stored.contains(id));
        write_mailboxes(&tx, account, &mailboxes, |id| changes.created(id))?;
        let laid = changes.lay_over(folders.states);
        write_emails(&tx, account, &laid.emails)?;
        delete_emails(&tx, account, &laid.gone)?;
        self.finished()?.hid(account, laid.hidden);
        for change in &changes.folder_changes() {
            folders::apply(&tx, account, change)?;
        }
        tx.commit().map_err(err)
    }

    fn hidden_emails(
        &self,
        account: AccountId,
        until: ReadMark,
    ) -> Result<Vec<RemoteEmailId>, StoreError> {
        Ok(self.finished()?.hidden(account, until))
    }

    fn forget_hidden_emails(&self, account: AccountId, until: ReadMark) -> Result<(), StoreError> {
        self.finished()?.forget_hidden(account, until);
        Ok(())
    }

    fn read_emails_again(
        &self,
        account: AccountId,
        emails: &[RemoteEmailId],
        asked: ReadMark,
    ) -> Result<(), StoreError> {
        let conn = self.conn()?;
        let changed = self.user_changes(&conn, account, asked)?.changed(emails);
        self.finished()?.hid(account, changed);
        Ok(())
    }

    fn emails_with_changes(
        &self,
        account: AccountId,
        asked: ReadMark,
    ) -> Result<Vec<RemoteEmailId>, StoreError> {
        let conn = self.conn()?;
        let changes = self.user_changes(&conn, account, asked)?;
        Ok(changes.emails().cloned().collect())
    }

    fn undo_email_change(
        &self,
        account: AccountId,
        email: &RemoteEmailId,
        undo: &[EmailChange],
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        if let Some((_, state)) = changes::stored(&tx, account, email)? {
            let operations = queue::operations(&tx, account)?;
            for change in undo_changes(email, state, undo, &operations) {
                changes::apply(&tx, account, email, &change)?;
            }
        }
        tx.commit().map_err(err)?;
        self.finished()?.hid(account, vec![email.clone()]);
        Ok(())
    }

    fn remove_emails(
        &self,
        account: AccountId,
        ids: &[RemoteEmailId],
    ) -> Result<usize, StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        let removed = delete_emails(&tx, account, ids)?;
        tx.commit().map_err(err)?;
        Ok(removed)
    }

    fn clear_emails(&self, account: AccountId) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        // Local mail is the only copy and no server lists it (card ux-41).
        tx.execute(
            "DELETE FROM emails WHERE account_id = ?1 AND remote_id NOT LIKE 'computer:%'",
            [account.0],
        )
        .map_err(err)?;
        tx.execute(
            "UPDATE mailboxes SET list_before = NULL, list_complete = 0, sync_state = NULL,
                                  backfill_cursor = NULL, backfill_done = 0,
                                  repaired_stored = NULL, repaired_total = NULL
             WHERE account_id = ?1 AND local = 0",
            [account.0],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        self.finished()?.forget_all_hidden(account);
        Ok(())
    }

    fn emails_in_mailbox(
        &self,
        mailbox: MailboxId,
        sort: ListSort<'_>,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<EmailListItem>, StoreError> {
        let conn = self.conn()?;
        // Pinned emails first (card ux-56, D61), each part in the order of
        // `sort`: the pinned ones are few and read whole through their
        // partial index; the rest are a page of the folder index.
        pinned_first(offset, limit, |pinned, offset, limit| {
            mailbox_page(&conn, mailbox, sort, pinned, offset, limit)
        })
    }

    fn emails_in_view(
        &self,
        view: UnifiedView,
        accounts: &[AccountId],
        sort: ListSort<'_>,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<ViewEmail>, StoreError> {
        if accounts.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.conn()?;
        // Local ids are integers, so the list is written into the query.
        let ids = accounts
            .iter()
            .map(|a| a.0.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let dir = if sort.descending { "DESC" } else { "ASC" };
        let sql = if view == UnifiedView::AllInboxes {
            // A page of each Inbox up to the page's end, each read from its
            // own folder index (schema versions 10 and 13), then merged: the
            // cost follows the page and the number of accounts, not the size
            // of the folders.
            let inboxes: Vec<i64> = conn
                .prepare(&format!(
                    "SELECT id FROM mailboxes WHERE role = 'inbox' AND account_id IN ({ids})"
                ))
                .map_err(err)?
                .query_map([], |r| r.get(0))
                .map_err(err)?
                .collect::<Result<_, _>>()
                .map_err(err)?;
            if inboxes.is_empty() {
                return Ok(Vec::new());
            }
            let key = match sort.key {
                SortKey::Date => "",
                SortKey::From => "m.sort_from {d}, ",
                SortKey::Subject => "m.sort_subject {d}, ",
                SortKey::Size => "m.size {d}, ",
                SortKey::Flagged => "m.flagged {d}, ",
            };
            let order = format!("{key}m.received_at {{d}}, m.email_id {{d}}").replace("{d}", dir);
            let end = u64::from(offset) + u64::from(limit);
            let parts = inboxes
                .iter()
                .map(|id| {
                    format!(
                        "SELECT * FROM (SELECT m.email_id, m.received_at, m.sort_from, \
                         m.sort_subject, m.size, m.flagged FROM email_mailboxes m \
                         JOIN emails x ON x.id = m.email_id \
                         WHERE m.mailbox_id = {id} AND {read} ORDER BY {order} LIMIT {end})",
                        read = list_condition("x", sort)
                    )
                })
                .collect::<Vec<_>>()
                .join(" UNION ALL ");
            format!(
                "SELECT {LIST_COLUMNS}, e.account_id, {FOLDERS} FROM ({parts}) m
                 JOIN emails e ON e.id = m.email_id
                 ORDER BY {order} LIMIT ?1 OFFSET ?2"
            )
        } else {
            // Read in the order of `emails_by_date` for the default sort, so
            // a page stops once it has its rows (the unary plus on `account_id`
            // keeps SQLite from reading by the account index and sorting the
            // whole view instead: 38 ms against 0.4 ms for a first page on
            // the `perf_50k` mailbox); the other orders sort the
            // view's emails. The sort expressions are those copied onto the
            // folder links (schema version 13).
            let key = match sort.key {
                SortKey::Date => "",
                SortKey::From => {
                    "lower(coalesce(nullif(json_extract(e.from_json, '$[0].name'), ''), \
                     json_extract(e.from_json, '$[0].email'), '')) {d}, "
                }
                SortKey::Subject => "lower(coalesce(e.subject_base, '')) {d}, ",
                SortKey::Size => "e.size {d}, ",
                SortKey::Flagged => "(instr(' ' || e.keywords || ' ', ' $flagged ') > 0) {d}, ",
            };
            let order = format!("{key}e.received_at {{d}}, e.id {{d}}").replace("{d}", dir);
            let keyword = match view {
                UnifiedView::Unread => list_condition(
                    "e",
                    ListSort {
                        read: ReadFilter::Unread,
                        ..sort
                    },
                ),
                _ => read_condition("e", ReadFilter::Flagged),
            };
            let roles = view
                .excluded_roles()
                .iter()
                .map(|r| format!("'{}'", role_to_str(*r)))
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "SELECT {LIST_COLUMNS}, e.account_id, {FOLDERS} FROM emails e
                 WHERE +e.account_id IN ({ids}) AND {keyword} AND {read}
                   AND EXISTS (SELECT 1 FROM email_mailboxes x WHERE x.email_id = e.id)
                   AND NOT EXISTS (SELECT 1 FROM email_mailboxes x
                                     JOIN mailboxes b ON b.id = x.mailbox_id
                                    WHERE x.email_id = e.id AND b.role IN ({roles}))
                 ORDER BY {order} LIMIT ?1 OFFSET ?2",
                read = list_condition("e", sort)
            )
        };
        let mut stmt = conn.prepare(&sql).map_err(err)?;
        stmt.query_map(params![limit, offset], |r| {
            Ok(ViewEmail {
                email: list_item(r)?,
                account: AccountId(r.get(LIST_COLUMN_COUNT)?),
                mailboxes: r
                    .get::<_, Option<String>>(LIST_COLUMN_COUNT + 1)?
                    .unwrap_or_default()
                    .split(',')
                    .filter_map(|id| id.parse().ok().map(MailboxId))
                    .collect(),
            })
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
    }

    fn rule_candidates(
        &self,
        mailbox: MailboxId,
        limit: u32,
    ) -> Result<Vec<nomailer_core::rules::Candidate>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT e.id, e.subject, e.from_json, e.to_json, e.has_attachment, e.keywords
                 FROM email_mailboxes m JOIN emails e ON e.id = m.email_id
                 WHERE m.mailbox_id = ?1
                 ORDER BY m.received_at DESC, m.email_id DESC LIMIT ?2",
            )
            .map_err(err)?;
        stmt.query_map(params![mailbox.0, limit], |row| {
            let from: String = row.get(2)?;
            let to: String = row.get(3)?;
            let keywords: String = row.get(5)?;
            Ok(nomailer_core::rules::Candidate {
                id: EmailId(row.get(0)?),
                subject: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                from: addresses_from_json(&from),
                to: addresses_from_json(&to),
                has_attachment: row.get::<_, i64>(4)? != 0,
                keywords: keywords_from_text(&keywords),
            })
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
    }

    fn conversations_sorted(
        &self,
        mailbox: MailboxId,
        sort: ListSort<'_>,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<Conversation>, StoreError> {
        let conn = self.conn()?;
        // Pinned conversations first (card ux-56, D61), as for emails.
        pinned_first(offset, limit, |pinned, offset, limit| {
            conversation_page(&conn, mailbox, sort, pinned, offset, limit)
        })
    }

    fn conversation_of(&self, email: EmailId) -> Result<Vec<EmailListItem>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {LIST_COLUMNS} FROM emails e
                 WHERE e.id = ?1
                    OR (e.thread_id IS NOT NULL
                        AND e.account_id = (SELECT account_id FROM emails WHERE id = ?1)
                        AND e.thread_id = (SELECT thread_id FROM emails WHERE id = ?1))
                 ORDER BY e.received_at ASC, e.id ASC"
            ))
            .map_err(err)?;
        stmt.query_map([email.0], list_item)
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)
    }

    fn emails_without_thread(
        &self,
        account: AccountId,
        limit: u32,
    ) -> Result<Vec<RemoteEmailId>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT remote_id FROM emails WHERE account_id = ?1 AND thread_id IS NULL
                 ORDER BY received_at DESC, id DESC LIMIT ?2",
            )
            .map_err(err)?;
        stmt.query_map(params![account.0, limit], |r| Ok(RemoteEmailId(r.get(0)?)))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)
    }

    fn threading_rows(
        &self,
        account: AccountId,
        lookup: &ThreadingLookup,
    ) -> Result<Vec<ThreadingRow>, StoreError> {
        let conn = self.conn()?;
        threading::rows(&conn, account, lookup)
    }

    fn set_thread_ids(
        &self,
        account: AccountId,
        threads: &[(EmailId, String)],
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        threading::set_thread_ids(&tx, account, threads)?;
        tx.commit().map_err(err)
    }

    fn email(&self, email: EmailId) -> Result<Option<EmailListItem>, StoreError> {
        self.conn()?
            .query_row(
                &format!("SELECT {LIST_COLUMNS} FROM emails e WHERE e.id = ?1"),
                [email.0],
                list_item,
            )
            .optional()
            .map_err(err)
    }

    fn email_locator(&self, email: EmailId) -> Result<Option<EmailLocator>, StoreError> {
        self.conn()?
            .query_row(
                "SELECT account_id, remote_id FROM emails WHERE id = ?1",
                [email.0],
                |r| {
                    Ok(EmailLocator {
                        account: AccountId(r.get(0)?),
                        remote_id: RemoteEmailId(r.get(1)?),
                    })
                },
            )
            .optional()
            .map_err(err)
    }

    fn recount_mailboxes(&self, account: AccountId) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "UPDATE mailboxes SET
                    total = (SELECT count(*) FROM email_mailboxes em
                             WHERE em.mailbox_id = mailboxes.id),
                    unread = (SELECT count(*) FROM email_mailboxes em
                              JOIN emails e ON e.id = em.email_id
                              WHERE em.mailbox_id = mailboxes.id
                                AND instr(' ' || e.keywords || ' ', ' $seen ') = 0)
                 WHERE account_id = ?1",
                [account.0],
            )
            .map_err(err)?;
        Ok(())
    }

    fn email_by_remote(
        &self,
        account: AccountId,
        remote: &RemoteEmailId,
    ) -> Result<Option<EmailId>, StoreError> {
        email_id(&*self.conn()?, account, remote)
    }

    fn raw_body(&self, email: EmailId) -> Result<Option<Vec<u8>>, StoreError> {
        self.conn()?
            .query_row(
                "SELECT raw FROM bodies WHERE email_id = ?1",
                [email.0],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)
    }

    fn images_shown(&self, email: EmailId) -> Result<bool, StoreError> {
        self.conn()?
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM email_images_shown WHERE email_id = ?1)",
                [email.0],
                |r| r.get(0),
            )
            .map_err(err)
    }

    fn show_images(&self, email: EmailId) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "INSERT OR IGNORE INTO email_images_shown (email_id)
                 SELECT id FROM emails WHERE id = ?1",
                [email.0],
            )
            .map_err(err)?;
        Ok(())
    }

    fn emails_without_body(
        &self,
        account: AccountId,
        query: &BodyQuery,
    ) -> Result<Vec<BodyCandidate>, StoreError> {
        bodies::emails_without_body(&*self.conn()?, account, query)
    }

    fn body_policy(&self, account: AccountId) -> Result<BodyPolicy, StoreError> {
        bodies::body_policy(&*self.conn()?, account)
    }

    fn set_body_policy(
        &self,
        account: AccountId,
        window_months: u32,
        cache_mb: u64,
    ) -> Result<(), StoreError> {
        bodies::set_body_policy(&*self.conn()?, account, window_months, cache_mb)
    }

    fn set_body_cut(&self, account: AccountId, cut: Option<i64>) -> Result<(), StoreError> {
        bodies::set_body_cut(&*self.conn()?, account, cut)
    }

    fn set_download_speed(
        &self,
        account: AccountId,
        speed: nomailer_core::model::DownloadSpeed,
    ) -> Result<(), StoreError> {
        bodies::set_download_speed(&*self.conn()?, account, speed)
    }

    fn set_raw_bodies(
        &self,
        bodies: &[nomailer_core::shell::persistence::BodyWrite<'_>],
        fetched_at: i64,
    ) -> Result<(), StoreError> {
        bodies::set_raw_bodies(&mut *self.conn()?, bodies, fetched_at)
    }

    fn body_usage(&self, account: AccountId) -> Result<u64, StoreError> {
        bodies::body_usage(&*self.conn()?, account)
    }

    fn search_text_usage(&self, account: AccountId) -> Result<u64, StoreError> {
        bodies::search_text_usage(&*self.conn()?, account)
    }

    fn evict_bodies(&self, account: AccountId, eviction: &Eviction) -> Result<Evicted, StoreError> {
        bodies::evict_bodies(&mut *self.conn()?, account, eviction)
    }

    fn set_raw_body(&self, email: EmailId, raw: &[u8], fetched_at: i64) -> Result<(), StoreError> {
        bodies::set_raw_body(&*self.conn()?, email, raw, fetched_at)
    }

    fn set_body_opened(&self, email: EmailId, at: i64) -> Result<(), StoreError> {
        bodies::set_body_opened(&*self.conn()?, email, at)
    }

    fn set_has_attachment(&self, email: EmailId, value: bool) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "UPDATE emails SET has_attachment = ?2 WHERE id = ?1",
                params![email.0, value],
            )
            .map_err(err)?;
        Ok(())
    }

    fn replace_identities(
        &self,
        account: AccountId,
        identities: &[RemoteIdentity],
    ) -> Result<(), StoreError> {
        queue::replace_identities(&mut *self.conn()?, account, identities)
    }

    fn identities(&self, account: AccountId) -> Result<Vec<Identity>, StoreError> {
        queue::identities(&*self.conn()?, account)
    }

    fn set_local_signature(
        &self,
        identity: IdentityId,
        local: Option<&LocalSignature>,
    ) -> Result<bool, StoreError> {
        signatures::set_local(&*self.conn()?, identity, local)
    }

    fn set_reply_signature(
        &self,
        identity: IdentityId,
        reply: &ReplySignature,
    ) -> Result<bool, StoreError> {
        signatures::set_reply(&*self.conn()?, identity, reply)
    }

    fn queue_signature(
        &self,
        identity: IdentityId,
        text: &str,
        html: &str,
        now: i64,
    ) -> Result<bool, StoreError> {
        signatures::queue(&mut *self.conn()?, identity, text, html, now)
    }

    fn templates(&self, account: AccountId) -> Result<Vec<Template>, StoreError> {
        templates::list(&*self.conn()?, account)
    }

    fn template(&self, id: TemplateId) -> Result<Option<Template>, StoreError> {
        templates::get(&*self.conn()?, id)
    }

    fn template_by_uid(
        &self,
        account: AccountId,
        uid: &str,
    ) -> Result<Option<Template>, StoreError> {
        templates::by_uid(&*self.conn()?, account, uid)
    }

    fn queue_template(&self, item: &Template, now: i64) -> Result<TemplateId, StoreError> {
        templates::queue(&mut *self.conn()?, item, now)
    }

    fn queue_template_delete(&self, id: TemplateId, now: i64) -> Result<(), StoreError> {
        templates::queue_delete(&mut *self.conn()?, id, now)
    }

    fn save_template_row(&self, item: &Template) -> Result<TemplateId, StoreError> {
        templates::upsert(&*self.conn()?, item)
    }

    fn remove_template_row(&self, id: TemplateId) -> Result<(), StoreError> {
        templates::remove(&*self.conn()?, id)
    }

    fn set_template_remote(
        &self,
        id: TemplateId,
        remote: Option<&RemoteEmailId>,
    ) -> Result<(), StoreError> {
        templates::set_remote(&*self.conn()?, id, remote)
    }

    fn create_draft(&self, draft: &NewDraft) -> Result<DraftId, StoreError> {
        queue::create_draft(&*self.conn()?, draft)
    }

    fn draft(&self, draft: DraftId) -> Result<Option<Draft>, StoreError> {
        queue::draft(&*self.conn()?, draft)
    }

    fn drafts(&self, account: AccountId) -> Result<Vec<Draft>, StoreError> {
        queue::drafts(&*self.conn()?, account)
    }

    fn draft_for_email(&self, email: EmailId) -> Result<Option<DraftId>, StoreError> {
        queue::draft_for_email(&*self.conn()?, email)
    }

    fn save_draft(
        &self,
        draft: DraftId,
        content: &DraftContent,
        now: i64,
    ) -> Result<bool, StoreError> {
        queue::save_draft(&mut *self.conn()?, draft, content, now)
    }

    fn drop_draft_quote(&self, draft: DraftId) -> Result<bool, StoreError> {
        queue::drop_draft_quote(&*self.conn()?, draft)
    }

    fn add_draft_attachment(
        &self,
        draft: DraftId,
        name: &str,
        content_type: &str,
        data: &[u8],
        now: i64,
    ) -> Result<Option<AttachmentId>, StoreError> {
        attachments::add(&mut *self.conn()?, draft, name, content_type, data, now)
    }

    fn remove_draft_attachment(
        &self,
        draft: DraftId,
        attachment: AttachmentId,
        now: i64,
    ) -> Result<bool, StoreError> {
        attachments::remove(&mut *self.conn()?, draft, attachment, now)
    }

    fn draft_attachments(&self, draft: DraftId) -> Result<Vec<DraftAttachment>, StoreError> {
        attachments::list(&*self.conn()?, draft)
    }

    fn draft_attachment_data(
        &self,
        attachment: AttachmentId,
    ) -> Result<Option<Vec<u8>>, StoreError> {
        attachments::data(&*self.conn()?, attachment)
    }

    fn queue_send(
        &self,
        draft: DraftId,
        content: &DraftContent,
        now: i64,
        send_at: Option<i64>,
    ) -> Result<bool, StoreError> {
        queue::queue_send(&mut *self.conn()?, draft, content, now, send_at)
    }

    fn record_send_held(&self, draft: DraftId, submission: &str) -> Result<(), StoreError> {
        queue::record_send_held(&*self.conn()?, draft, submission)
    }

    fn reopen_held(&self, draft: DraftId, remote_id: &RemoteEmailId) -> Result<bool, StoreError> {
        queue::reopen_held(&mut *self.conn()?, draft, remote_id)
    }

    fn purge_released(&self, before: i64) -> Result<usize, StoreError> {
        queue::purge_released(&*self.conn()?, before)
    }

    fn queue_cancel_scheduled(&self, draft: DraftId, now: i64) -> Result<bool, StoreError> {
        queue::queue_cancel_scheduled(&mut *self.conn()?, draft, now)
    }

    fn quota(&self, account: AccountId) -> Result<QuotaStatus, StoreError> {
        queue::quota(&*self.conn()?, account)
    }

    fn set_quota(&self, account: AccountId, quota: QuotaStatus) -> Result<(), StoreError> {
        queue::set_quota(&*self.conn()?, account, quota)
    }

    fn reopen_draft(&self, draft: DraftId) -> Result<bool, StoreError> {
        queue::reopen_draft(&mut *self.conn()?, draft)
    }

    fn queue_discard(&self, draft: DraftId, now: i64) -> Result<(), StoreError> {
        queue::queue_discard(&mut *self.conn()?, draft, now)
    }

    fn move_draft(&self, draft: DraftId, new: &NewDraft) -> Result<Option<DraftId>, StoreError> {
        queue::move_draft(&mut *self.conn()?, draft, new)
    }

    fn queue_discard_copies(
        &self,
        account: AccountId,
        message_id: &str,
        remote_id: Option<&RemoteEmailId>,
        unconfirmed_since: Option<&WriteCheckpoint>,
        now: i64,
    ) -> Result<(), StoreError> {
        queue::insert_discard(
            &*self.conn()?,
            account,
            message_id,
            remote_id,
            unconfirmed_since.map(|c| c.0.as_str()),
            now,
        )
    }

    fn set_draft_checkpoint(
        &self,
        draft: DraftId,
        checkpoint: Option<&WriteCheckpoint>,
        unconfirmed: bool,
    ) -> Result<(), StoreError> {
        queue::set_draft_checkpoint(&*self.conn()?, draft, checkpoint, unconfirmed)
    }

    fn samples_by_remote(
        &self,
        account: AccountId,
        ids: &[RemoteEmailId],
    ) -> Result<Vec<nomailer_core::model::SampleEmail>, StoreError> {
        moves::samples_by_remote(&*self.conn()?, account, ids)
    }

    fn rebuild_account(
        &self,
        account: AccountId,
        plan: &nomailer_core::account_change::RebuildPlan,
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        moves::rebuild(&mut conn, account, plan)?;
        self.finished()?.forget_account(account);
        Ok(())
    }

    fn held_changes(
        &self,
        account: AccountId,
    ) -> Result<Vec<nomailer_core::account_change::HeldChange>, StoreError> {
        moves::held_changes(&*self.conn()?, account)
    }

    fn remove_held_changes(&self, ids: &[i64]) -> Result<(), StoreError> {
        moves::set_held(&*self.conn()?, ids, true)
    }

    fn drop_held_changes(&self, ids: &[i64]) -> Result<(), StoreError> {
        moves::set_held(&*self.conn()?, ids, false)
    }

    fn emails_by_message_id(
        &self,
        account: AccountId,
        message_id: &str,
    ) -> Result<Vec<EmailId>, StoreError> {
        moves::emails_by_message_id(&*self.conn()?, account, message_id)
    }

    fn local_mail_usage(&self, account: AccountId) -> Result<(u32, u64), StoreError> {
        moves::local_mail_usage(&*self.conn()?, account)
    }

    fn local_duplicates(&self, account: AccountId) -> Result<Vec<EmailId>, StoreError> {
        moves::local_duplicates(&*self.conn()?, account)
    }

    fn delete_local_emails(
        &self,
        account: AccountId,
        ids: &[EmailId],
    ) -> Result<usize, StoreError> {
        moves::delete_local_emails(&mut *self.conn()?, account, ids)
    }

    fn has_local_copy(
        &self,
        account: AccountId,
        message_id: &str,
        size: u64,
    ) -> Result<bool, StoreError> {
        moves::has_local_copy(&*self.conn()?, account, message_id, size)
    }

    fn restart_downloads(
        &self,
        account: AccountId,
        state: Option<&str>,
        connection: Option<&nomailer_core::account_change::NewConnection>,
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        moves::restart_downloads(&mut conn, account, state, connection)?;
        self.finished()?.forget_account(account);
        Ok(())
    }

    fn record_draft_saved(
        &self,
        draft: DraftId,
        remote_id: &RemoteEmailId,
        checkpoint: &WriteCheckpoint,
    ) -> Result<bool, StoreError> {
        queue::record_draft_saved(&*self.conn()?, draft, remote_id, checkpoint)
    }

    fn delete_draft(&self, draft: DraftId) -> Result<(), StoreError> {
        self.conn()?
            .execute("DELETE FROM drafts WHERE id = ?1", [draft.0])
            .map_err(err)?;
        Ok(())
    }

    fn due_operations(&self, now: i64) -> Result<Vec<Operation>, StoreError> {
        queue::due_operations(&*self.conn()?, now)
    }

    fn next_due(&self) -> Result<Option<i64>, StoreError> {
        queue::next_due(&*self.conn()?)
    }

    fn operations(&self, account: AccountId) -> Result<Vec<Operation>, StoreError> {
        queue::operations(&*self.conn()?, account)
    }

    fn begin_attempt(&self, op: OperationId) -> Result<bool, StoreError> {
        queue::begin_attempt(&*self.conn()?, op)
    }

    fn finish_operation(&self, op: OperationId) -> Result<(), StoreError> {
        let conn = self.conn()?;
        let done = queue::operation(&conn, op).ok().flatten();
        queue::finish_operation(&conn, op)?;
        // Before the connection is released, so that nobody sees the
        // operation neither in the queue nor finished.
        if let Some(done) = done {
            self.finished()?.finished(&done);
        }
        Ok(())
    }

    fn defer_operation(
        &self,
        op: OperationId,
        next_attempt_at: i64,
        error: &str,
    ) -> Result<(), StoreError> {
        queue::defer_operation(&*self.conn()?, op, next_attempt_at, error)
    }

    fn fail_operation(&self, op: OperationId, error: &str) -> Result<(), StoreError> {
        queue::fail_operation(&*self.conn()?, op, error)
    }

    fn retry_draft_operations(&self, draft: DraftId, now: i64) -> Result<(), StoreError> {
        queue::retry_draft_operations(&*self.conn()?, draft, now)
    }

    fn wake_operations(&self, account: AccountId, now: i64) -> Result<(), StoreError> {
        queue::wake_operations(&*self.conn()?, account, now)
    }

    fn reset_in_flight(&self) -> Result<(), StoreError> {
        queue::reset_in_flight(&*self.conn()?)
    }

    fn mailbox(&self, mailbox: MailboxId) -> Result<Option<Mailbox>, StoreError> {
        self.conn()?
            .query_row(
                &format!("SELECT {MAILBOX_COLUMNS} FROM mailboxes WHERE id = ?1"),
                [mailbox.0],
                mailbox_row,
            )
            .optional()
            .map_err(err)
    }

    fn email_mailboxes(&self, email: EmailId) -> Result<Vec<RemoteMailboxId>, StoreError> {
        changes::email_mailboxes(&*self.conn()?, email)
    }

    fn apply_email_change(
        &self,
        account: AccountId,
        email: &RemoteEmailId,
        change: &EmailChange,
    ) -> Result<bool, StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        let applied = changes::apply(&tx, account, email, change)?;
        tx.commit().map_err(err)?;
        Ok(applied)
    }

    fn queue_email_change(
        &self,
        account: AccountId,
        email: &RemoteEmailId,
        change: &EmailChange,
        now: i64,
    ) -> Result<bool, StoreError> {
        changes::queue(&mut *self.conn()?, account, email, change, now)
    }

    fn apply_mailbox_change(
        &self,
        account: AccountId,
        change: &MailboxChange,
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        folders::apply(&tx, account, change)?;
        tx.commit().map_err(err)
    }

    fn queue_mailbox_change(
        &self,
        account: AccountId,
        change: &MailboxChange,
        now: i64,
    ) -> Result<(), StoreError> {
        folders::queue(&mut *self.conn()?, account, change, None, now)
    }

    fn queue_mailbox_change_with_rules(
        &self,
        account: AccountId,
        change: &MailboxChange,
        local_rules: &str,
        now: i64,
    ) -> Result<(), StoreError> {
        folders::queue(&mut *self.conn()?, account, change, Some(local_rules), now)
    }

    fn queue_create_mailbox(
        &self,
        account: AccountId,
        name: &str,
        parent: Option<MailboxId>,
        now: i64,
    ) -> Result<Option<Mailbox>, StoreError> {
        changes::queue_create_mailbox(&mut *self.conn()?, account, name, parent, now)
    }

    fn complete_mailbox_creation(
        &self,
        account: AccountId,
        temp: &RemoteMailboxId,
        created: &RemoteMailbox,
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        changes::complete_mailbox_creation(&mut conn, account, temp, created)?;
        self.finished()?.created(account, &created.id);
        Ok(())
    }

    fn discard_placeholder_mailbox(
        &self,
        account: AccountId,
        temp: &RemoteMailboxId,
    ) -> Result<(), StoreError> {
        changes::discard_placeholder_mailbox(&*self.conn()?, account, temp)
    }

    fn auto_replies(&self, account: AccountId) -> Result<Option<AutoRepliesState>, StoreError> {
        auto_replies::get(&*self.conn()?, account)
    }

    fn set_auto_replies_support(
        &self,
        account: AccountId,
        supported: bool,
    ) -> Result<(), StoreError> {
        auto_replies::set_support(&*self.conn()?, account, supported)
    }

    fn replace_auto_replies(
        &self,
        account: AccountId,
        settings: &AutoReplySettings,
    ) -> Result<(), StoreError> {
        auto_replies::replace(&*self.conn()?, account, settings)
    }

    fn queue_auto_replies(
        &self,
        account: AccountId,
        settings: &AutoReplySettings,
        now: i64,
    ) -> Result<bool, StoreError> {
        auto_replies::queue(&mut *self.conn()?, account, settings, now)
    }

    fn rules(&self, account: AccountId) -> Result<Option<RulesState>, StoreError> {
        rules::get(&*self.conn()?, account)
    }

    fn replace_rules(
        &self,
        account: AccountId,
        supported: bool,
        extensions: &[String],
        folder_separator: &str,
        script: &RulesScript,
    ) -> Result<(), StoreError> {
        rules::replace(
            &*self.conn()?,
            account,
            supported,
            extensions,
            folder_separator,
            script,
        )
    }

    fn queue_rules(
        &self,
        account: AccountId,
        save: &RulesSave,
        now: i64,
    ) -> Result<bool, StoreError> {
        rules::queue(&mut *self.conn()?, account, save, now)
    }

    fn local_rules(&self, account: AccountId) -> Result<Option<String>, StoreError> {
        rules::local(&*self.conn()?, account)
    }

    fn set_local_rules(&self, account: AccountId, text: &str) -> Result<bool, StoreError> {
        rules::set_local(&*self.conn()?, account, text)
    }

    fn arrival_mark(&self, account: AccountId) -> Result<Option<ArrivalState>, StoreError> {
        rules::arrival(&*self.conn()?, account)
    }

    fn set_arrival_mark(
        &self,
        account: AccountId,
        state: Option<&ArrivalState>,
    ) -> Result<bool, StoreError> {
        rules::set_arrival(&*self.conn()?, account, state)
    }

    fn set_mailbox_listing(
        &self,
        mailbox: MailboxId,
        before: Option<i64>,
        complete: bool,
    ) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "UPDATE mailboxes SET list_before = ?2, list_complete = ?3 WHERE id = ?1",
                params![mailbox.0, before, i64::from(complete)],
            )
            .map_err(err)?;
        Ok(())
    }

    fn set_mailbox_backfill(
        &self,
        mailbox: MailboxId,
        cursor: Option<&str>,
        done: bool,
    ) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "UPDATE mailboxes SET backfill_cursor = ?2, backfill_done = ?3 WHERE id = ?1",
                params![mailbox.0, cursor, i64::from(done)],
            )
            .map_err(err)?;
        Ok(())
    }

    fn repaired_counts(
        &self,
        account: AccountId,
    ) -> Result<Vec<(MailboxId, u32, Option<u32>)>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare_cached(
                "SELECT id, repaired_stored, repaired_total FROM mailboxes
                 WHERE account_id = ?1 AND repaired_stored IS NOT NULL ORDER BY id",
            )
            .map_err(err)?;
        let rows = stmt
            .query_map([account.0], |r| {
                Ok((MailboxId(r.get(0)?), r.get(1)?, r.get(2)?))
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    fn set_repaired_counts(
        &self,
        mailbox: MailboxId,
        counts: Option<(u32, Option<u32>)>,
    ) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "UPDATE mailboxes SET repaired_stored = ?2, repaired_total = ?3 WHERE id = ?1",
                params![mailbox.0, counts.map(|c| c.0), counts.and_then(|c| c.1)],
            )
            .map_err(err)?;
        Ok(())
    }

    fn missing_remote_ids(
        &self,
        account: AccountId,
        ids: &[RemoteEmailId],
    ) -> Result<Vec<RemoteEmailId>, StoreError> {
        let conn = self.conn()?;
        let mut stored = conn
            .prepare_cached("SELECT 1 FROM emails WHERE account_id = ?1 AND remote_id = ?2")
            .map_err(err)?;
        let mut missing = Vec::new();
        for id in ids {
            if !stored.exists(params![account.0, id.0]).map_err(err)? {
                missing.push(id.clone());
            }
        }
        Ok(missing)
    }

    fn mailbox_stored_counts(
        &self,
        account: AccountId,
    ) -> Result<Vec<(MailboxId, u32)>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT m.id, COUNT(*) FROM email_mailboxes em
                 JOIN mailboxes m ON m.id = em.mailbox_id
                 WHERE m.account_id = ?1 GROUP BY m.id",
            )
            .map_err(err)?;
        stmt.query_map([account.0], |r| {
            Ok((
                MailboxId(r.get(0)?),
                u32::try_from(r.get::<_, i64>(1)?).unwrap_or(u32::MAX),
            ))
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
    }

    fn mailbox_sync_state(&self, mailbox: MailboxId) -> Result<Option<String>, StoreError> {
        self.conn()?
            .query_row(
                "SELECT sync_state FROM mailboxes WHERE id = ?1",
                [mailbox.0],
                |r| r.get(0),
            )
            .optional()
            .map(Option::flatten)
            .map_err(err)
    }

    fn set_mailbox_sync_state(
        &self,
        mailbox: MailboxId,
        state: Option<&str>,
    ) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "UPDATE mailboxes SET sync_state = ?2 WHERE id = ?1",
                params![mailbox.0, state],
            )
            .map_err(err)?;
        Ok(())
    }

    fn remote_ids_in_mailbox(&self, mailbox: MailboxId) -> Result<Vec<RemoteEmailId>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT e.remote_id FROM emails e
                 JOIN email_mailboxes m ON m.email_id = e.id
                 WHERE m.mailbox_id = ?1",
            )
            .map_err(err)?;
        stmt.query_map([mailbox.0], |r| r.get::<_, String>(0).map(RemoteEmailId))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)
    }

    fn set_body_text(&self, email: EmailId, text: &str) -> Result<(), StoreError> {
        changes::set_body_text(&*self.conn()?, email, text)
    }

    fn search_emails(
        &self,
        account: AccountId,
        query: Option<&str>,
        filters: &SearchFilters,
        limit: u32,
    ) -> Result<Vec<EmailListItem>, StoreError> {
        changes::search(&*self.conn()?, account, query, filters, limit)
    }

    fn recent_senders(
        &self,
        account: AccountId,
        scan: u32,
    ) -> Result<Vec<EmailAddress>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT from_json FROM emails WHERE account_id = ?1
                 ORDER BY received_at DESC, id DESC LIMIT ?2",
            )
            .map_err(err)?;
        let rows = stmt
            .query_map(params![account.0, i64::from(scan)], |r| {
                r.get::<_, String>(0)
            })
            .map_err(err)?;
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for json in rows {
            for a in addresses_from_json(&json.map_err(err)?) {
                if seen.insert(a.email.to_lowercase()) {
                    out.push(a);
                }
            }
        }
        Ok(out)
    }

    fn recent_correspondents(
        &self,
        account: AccountId,
        scan: u32,
    ) -> Result<Vec<Correspondent>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT from_json, to_json, received_at FROM emails WHERE account_id = ?1
                 ORDER BY received_at DESC, id DESC LIMIT ?2",
            )
            .map_err(err)?;
        let rows = stmt
            .query_map(params![account.0, i64::from(scan)], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                ))
            })
            .map_err(err)?;
        let mut tally = nomailer_core::shell::RecipientTally::default();
        for row in rows {
            let (from, to, at) = row.map_err(err)?;
            let mut names = addresses_from_json(&from);
            names.extend(addresses_from_json(&to));
            tally.add(&names, at.unwrap_or(0));
        }
        Ok(tally.finish())
    }

    fn dismiss_suggestion(
        &self,
        account: AccountId,
        email: &str,
        at: i64,
    ) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO suggestion_dismissals (account_id, email, dismissed_at)
             SELECT id, ?2, ?3 FROM accounts WHERE id = ?1
             ON CONFLICT (account_id, email) DO UPDATE SET dismissed_at = excluded.dismissed_at",
            params![account.0, email.trim().to_lowercase(), at],
        )
        .map_err(err)?;
        Ok(())
    }

    fn dismissed_suggestions(&self, account: AccountId) -> Result<Vec<(String, i64)>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare("SELECT email, dismissed_at FROM suggestion_dismissals WHERE account_id = ?1")
            .map_err(err)?;
        let rows = stmt
            .query_map([account.0], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(err)
    }

    fn emails_with_addresses(
        &self,
        account: AccountId,
        addresses: &[String],
        limit: u32,
    ) -> Result<Vec<EmailListItem>, StoreError> {
        changes::with_addresses(&*self.conn()?, account, addresses, limit)
    }

    fn emails_by_remote(
        &self,
        account: AccountId,
        ids: &[RemoteEmailId],
    ) -> Result<Vec<EmailListItem>, StoreError> {
        changes::by_remote(&*self.conn()?, account, ids)
    }

    fn emails_with_keyword_prefix(
        &self,
        account: AccountId,
        prefix: &str,
    ) -> Result<Vec<EmailListItem>, StoreError> {
        changes::with_keyword_prefix(&*self.conn()?, account, prefix)
    }

    fn queue_report(
        &self,
        account: AccountId,
        report: &PendingReport,
        now: i64,
    ) -> Result<(), StoreError> {
        queue::queue_report(&*self.conn()?, account, report, now)
    }

    fn set_report_checkpoint(
        &self,
        op: OperationId,
        checkpoint: Option<&WriteCheckpoint>,
        unconfirmed: bool,
    ) -> Result<(), StoreError> {
        queue::set_report_checkpoint(&*self.conn()?, op, checkpoint, unconfirmed)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const RAW: &[u8] = b"Subject: x\r\nContent-Type: text/plain\r\n\r\nThe zanzibar budget.\r\n";

    /// Every foreign key can be looked up by an index on the child side, so
    /// deleting parent rows (clearing an account's mail, D81) costs a lookup
    /// per row rather than a scan of the child table per row. Without one,
    /// clearing a large account took minutes and held the store, which froze
    /// the app (0.1.12).
    #[test]
    fn every_foreign_key_has_an_index() {
        let store = SqliteStore::open_in_memory().unwrap();
        let conn = store.conn().unwrap();
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let mut missing = Vec::new();
        for table in &tables {
            let columns: Vec<String> = conn
                .prepare(&format!(
                    "SELECT \"from\" FROM pragma_foreign_key_list('{table}')"
                ))
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            for column in columns {
                let plan: Vec<String> = conn
                    .prepare(&format!(
                        "EXPLAIN QUERY PLAN SELECT 1 FROM \"{table}\" WHERE \"{column}\" = 1"
                    ))
                    .unwrap()
                    .query_map([], |r| r.get::<_, String>(3))
                    .unwrap()
                    .collect::<Result<_, _>>()
                    .unwrap();
                if plan.iter().any(|step| step.starts_with("SCAN")) {
                    missing.push(format!("{table}.{column}"));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "foreign keys without an index: {missing:?}"
        );
    }

    /// The keyword prefixes read on every snooze and reminder check and
    /// after every sync use their partial index instead of reading every
    /// message of the account (card p2-37).
    #[test]
    fn checked_keyword_prefixes_use_their_index() {
        let store = SqliteStore::open_in_memory().unwrap();
        let conn = store.conn().unwrap();
        for prefix in changes::INDEXED_PREFIXES {
            let sql = changes::keyword_prefix_query(prefix);
            let plan: Vec<String> = conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map(params![1, format!(" {prefix}")], |r| r.get::<_, String>(3))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            assert!(
                plan.iter()
                    .any(|step| step.starts_with("SEARCH e USING INDEX emails_")
                        && !step.contains("emails_by_")),
                "{prefix}: {plan:?}"
            );
        }
    }

    /// The pinned part of a folder's page, read for every page in every
    /// order, costs what the few pinned rows cost, not what the folder
    /// does: in any order but Date the planner walked the whole folder's
    /// index of that order to find them (card perf-01).
    #[test]
    fn pinned_rows_are_read_without_walking_the_folder() {
        const FOLDER: i64 = 3_000;
        let store = SqliteStore::open_in_memory().unwrap();
        let conn = store.conn().unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (id, name, session_url, username)
             VALUES (1, 'A', 'https://jmap.example.test', 'a@example.test');
             INSERT INTO mailboxes (id, account_id, remote_id, name, role)
             VALUES (1, 1, 'inbox', 'Inbox', 'inbox');",
        )
        .unwrap();
        // Three emails to a conversation; the conversation of email 1,000
        // is pinned.
        conn.execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
             INSERT INTO emails (id, account_id, remote_id, from_json, keywords, size,
                                 received_at, subject_base, thread_id)
             SELECT i, 1, 'r' || i,
                    '[{\"name\":\"Sender ' || (i % 97) || '\",\"email\":\"s@example.test\"}]',
                    CASE WHEN i = 1000 THEN '$seen pin:top' ELSE '$seen' END,
                    i * 10, 1700000000 + i, 'subject ' || (i % 89), 't' || (i / 3)
               FROM n",
            [FOLDER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO email_mailboxes (email_id, mailbox_id) SELECT id, 1 FROM emails",
            [],
        )
        .unwrap();
        for key in [
            SortKey::Date,
            SortKey::From,
            SortKey::Subject,
            SortKey::Size,
            SortKey::Flagged,
        ] {
            for descending in [true, false] {
                let sort = ListSort {
                    key,
                    descending,
                    ..ListSort::default()
                };
                for (what, sql, rows) in [
                    ("emails", mailbox_page_sql(sort, true), 1),
                    ("conversations", conversation_page_sql(sort, true), 1),
                ] {
                    let mut stmt = conn.prepare(&sql).unwrap();
                    let found = stmt
                        .query_map(params![1, u32::MAX, 0], |_| Ok(()))
                        .unwrap()
                        .count();
                    let steps = stmt.get_status(rusqlite::StatementStatus::VmStep);
                    assert_eq!(found, rows, "{what} by {key:?}");
                    assert!(
                        i64::from(steps) < FOLDER,
                        "{what} by {key:?}, descending {descending}: {steps} steps"
                    );
                }
            }
        }
    }

    /// A database as slice 2 left it: schema version 2 with one account,
    /// mailbox, email and fetched body.
    fn version_2(path: &Path) {
        let conn = Connection::open(path).unwrap();
        for migration in &MIGRATIONS[..2] {
            conn.execute_batch(migration).unwrap();
        }
        conn.execute_batch(
            r#"
            PRAGMA user_version = 2;
            INSERT INTO accounts (id, name, session_url, username) VALUES (1, 'a', 'u', 'a');
            INSERT INTO mailboxes (id, account_id, remote_id, name, role, total, unread)
                VALUES (1, 1, 'inbox', 'Inbox', 'inbox', 1, 1),
                       (2, 1, 'big', 'Big', NULL, 500, 0);
            INSERT INTO emails (id, account_id, remote_id, subject, from_json, received_at,
                                keywords, size, preview)
                VALUES (1, 1, 'e1', 'Quarterly report',
                        '[{"name":"Nguyễn An","email":"an@example.org"}]', 100, '', 1, 'p');
            INSERT INTO email_mailboxes VALUES (1, 1), (1, 2);
            "#,
        )
        .unwrap();
        conn.execute("INSERT INTO bodies VALUES (1, ?1)", [RAW])
            .unwrap();
        // More bodies than one page of the indexing.
        for id in 2..130 {
            conn.execute(
                "INSERT INTO emails (id, account_id, remote_id, from_json, keywords, size)
                 VALUES (?1, 1, ?1, '[]', '', 1)",
                [id],
            )
            .unwrap();
            let raw = format!("Subject: y\r\n\r\nword{id}\r\n");
            conn.execute(
                "INSERT INTO bodies VALUES (?1, ?2)",
                params![id, raw.as_bytes()],
            )
            .unwrap();
        }
    }

    fn fts_rows(store: &SqliteStore) -> i64 {
        store
            .conn()
            .unwrap()
            .query_row("SELECT count(*) FROM email_search", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn version_5_databases_gain_calendars_and_contacts_without_losing_mail() {
        let path = std::env::temp_dir().join(format!("nomailer-v5-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let conn = Connection::open(&path).unwrap();
        for migration in &MIGRATIONS[..5] {
            conn.execute_batch(migration).unwrap();
        }
        conn.execute_batch(
            r#"
            PRAGMA user_version = 5;
            INSERT INTO accounts (id, name, session_url, username) VALUES (7, 'a', 'u', 'a');
            INSERT INTO emails (id, account_id, remote_id, subject, from_json, keywords, size)
                VALUES (9, 7, 'e9', 'Kept', '[]', '', 1);
            "#,
        )
        .unwrap();
        drop(conn);
        let store = SqliteStore::open(&path).unwrap();
        let conn = store.conn().unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, i64::try_from(MIGRATIONS.len()).unwrap());
        let kept: String = conn
            .query_row("SELECT subject FROM emails WHERE id = 9", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, "Kept");
        // The new tables accept rows for the existing account and go with it.
        conn.execute(
            "INSERT INTO pim_objects (account_id, kind, remote_id, uid) VALUES (7, 'calendar', 'r', 'u')",
            [],
        )
        .unwrap();
        conn.execute("DELETE FROM accounts WHERE id = 7", [])
            .unwrap();
        let left: i64 = conn
            .query_row("SELECT count(*) FROM pim_objects", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
        drop(conn);
        drop(store);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn version_8_mailboxes_keep_their_rows_and_get_no_sync_state() {
        let path = std::env::temp_dir().join(format!("nomailer-v8-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let conn = Connection::open(&path).unwrap();
        for migration in &MIGRATIONS[..8] {
            conn.execute_batch(migration).unwrap();
        }
        conn.execute_batch(
            r#"
            PRAGMA user_version = 8;
            INSERT INTO accounts (id, name, session_url, username) VALUES (7, 'a', 'u', 'a');
            INSERT INTO mailboxes (id, account_id, remote_id, name, role, total, unread)
                VALUES (3, 7, 'INBOX', 'Inbox', 'inbox', 12, 2);
            "#,
        )
        .unwrap();
        drop(conn);
        let store = SqliteStore::open(&path).unwrap();
        let version: i64 = store
            .conn()
            .unwrap()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, i64::try_from(MIGRATIONS.len()).unwrap());
        let inbox = store.mailbox(MailboxId(3)).unwrap().unwrap();
        assert_eq!(
            (inbox.name.as_str(), inbox.total, inbox.unread),
            ("Inbox", Some(12), Some(2))
        );
        assert_eq!(store.mailbox_sync_state(MailboxId(3)).unwrap(), None);
        store
            .set_mailbox_sync_state(MailboxId(3), Some("imap1:1:2:0"))
            .unwrap();
        assert_eq!(
            store.mailbox_sync_state(MailboxId(3)).unwrap().as_deref(),
            Some("imap1:1:2:0")
        );
        drop(store);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn version_11_mail_and_events_are_found_by_address_after_the_migration() {
        let path = std::env::temp_dir().join(format!("nomailer-v11-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let conn = Connection::open(&path).unwrap();
        for migration in &MIGRATIONS[..11] {
            conn.execute_batch(migration).unwrap();
        }
        conn.execute_batch(
            r#"
            PRAGMA user_version = 11;
            INSERT INTO accounts (id, name, session_url, username) VALUES (7, 'a', 'u', 'a');
            INSERT INTO emails (id, account_id, remote_id, from_json, to_json, keywords, size, received_at)
                VALUES (1, 7, 'e1', '[{"name":null,"email":"Dan@Example.org"}]', '[]', '', 1, 100),
                       (2, 7, 'e2', '[{"name":null,"email":"me@example.test"}]',
                        '[{"name":"Dan","email":"dan@example.org"}]', '', 1, 200),
                       (3, 7, 'e3', '[{"name":null,"email":"eve@example.org"}]', '[]', '', 1, 300);
            INSERT INTO pim_objects (id, account_id, kind, remote_id, uid, server_json)
                VALUES (1, 7, 'calendar', 'o1', 'u1',
                  '{"@type":"Event","uid":"u1","title":"Sync","start":"2027-03-10T09:00:00",
                    "timeZone":"Etc/UTC","duration":"PT1H",
                    "participants":{"p":{"email":"Dan@Example.org"}}}');
            "#,
        )
        .unwrap();
        drop(conn);
        let store = SqliteStore::open(&path).unwrap();
        let mail = store
            .emails_with_addresses(AccountId(7), &["dan@example.org".to_owned()], 10)
            .unwrap();
        assert_eq!(
            mail.iter().map(|e| e.id).collect::<Vec<_>>(),
            [EmailId(2), EmailId(1)]
        );
        let events = nomailer_core::pim::PimStore::events_with_participants(
            &store,
            AccountId(7),
            &["dan@example.org".to_owned()],
            0,
            10,
        )
        .unwrap();
        assert_eq!(events.len(), 1);
        drop(store);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn version_10_emails_keep_their_threads_and_join_local_threading() {
        let path = std::env::temp_dir().join(format!("nomailer-v10-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let conn = Connection::open(&path).unwrap();
        for migration in &MIGRATIONS[..10] {
            conn.execute_batch(migration).unwrap();
        }
        // Rows threaded by the earlier IMAP rule: the root keeps its own
        // message id as thread id, the reply the root's.
        conn.execute_batch(
            r#"
            PRAGMA user_version = 10;
            INSERT INTO accounts (id, name, session_url, username) VALUES (7, 'a', 'u', 'a');
            INSERT INTO emails (id, account_id, remote_id, message_id, thread_id, subject,
                                from_json, keywords, size, received_at)
                VALUES (1, 7, 'e1', 'root@example.test', 'root@example.test', 'Plan', '[]', '', 1, 100),
                       (2, 7, 'e2', 'reply@example.test', 'root@example.test', 'Re: [team] Plan',
                        '[]', '', 1, 200),
                       (3, 7, 'e3', NULL, NULL, NULL, '[]', '', 1, 300);
            "#,
        )
        .unwrap();
        drop(conn);
        let store = SqliteStore::open(&path).unwrap();
        let version: i64 = store
            .conn()
            .unwrap()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, i64::try_from(MIGRATIONS.len()).unwrap());
        let account = AccountId(7);
        let rows = store
            .threading_rows(
                account,
                &ThreadingLookup {
                    ids: vec!["root@example.test".into()],
                    ..ThreadingLookup::default()
                },
            )
            .unwrap();
        assert_eq!(rows.len(), 2);
        let root = rows.iter().find(|r| r.email == EmailId(1)).unwrap();
        let reply = rows.iter().find(|r| r.email == EmailId(2)).unwrap();
        // The thread ids are kept; the earlier thread id is the reply's only
        // reference, the root has none.
        assert_eq!(root.thread_id.as_deref(), Some("root@example.test"));
        assert!(root.references.is_empty());
        assert_eq!(reply.thread_id.as_deref(), Some("root@example.test"));
        assert_eq!(reply.references, ["root@example.test"]);
        // Base subjects were filled in.
        let by_subject = store
            .threading_rows(
                account,
                &ThreadingLookup {
                    subjects: vec![nomailer_core::shell::persistence::SubjectWindow {
                        base: "plan".into(),
                        from: 0,
                        to: 1_000,
                    }],
                    ..ThreadingLookup::default()
                },
            )
            .unwrap();
        assert_eq!(by_subject.len(), 2);
        // A late reply to the old reply joins the old conversation.
        drop(store);
        let store = SqliteStore::open(&path).unwrap();
        store
            .replace_mailboxes(
                account,
                &[nomailer_core::backend::mail::RemoteMailbox {
                    access: None,
                    id: RemoteMailboxId("INBOX".into()),
                    name: "Inbox".into(),
                    parent: None,
                    role: Some(MailboxRole::Inbox),
                    can_hold_emails: true,
                    total_emails: None,
                    unread_emails: None,
                }],
            )
            .unwrap();
        let mut late = summary_for_threading("e4", "late@example.test", 400);
        late.references = vec!["reply@example.test".into()];
        store.upsert_emails(account, &[late]).unwrap();
        nomailer_core::thread::thread_pending(&store, account).unwrap();
        let conversation = store.conversation_of(EmailId(1)).unwrap();
        assert_eq!(conversation.len(), 3);
        drop(store);
        let _ = std::fs::remove_file(&path);
    }

    fn summary_for_threading(remote: &str, message_id: &str, at: i64) -> EmailSummary {
        EmailSummary {
            importance: Default::default(),
            cc: Vec::new(),
            id: RemoteEmailId(remote.into()),
            mailboxes: vec![RemoteMailboxId("INBOX".into())],
            message_id: Some(message_id.into()),
            thread_id: None,
            references: Vec::new(),
            subject: Some("Re: Plan".into()),
            from: Vec::new(),
            to: Vec::new(),
            received_at: Some(at),
            keywords: std::collections::BTreeSet::new(),
            size: 1,
            preview: None,
            has_attachment: false,
        }
    }

    /// Schema version 18 with data, upgraded to 19 (D49): a mailbox listed
    /// to the end starts its backfill done, the others start at the newest
    /// email; bodies get their size and a fetch time; accounts get the
    /// default body window and cache limit.
    #[test]
    fn version_18_databases_are_upgraded_to_19() {
        let path = std::env::temp_dir().join(format!("nomailer-v18-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let mut conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
            for (index, migration) in MIGRATIONS.iter().take(18).enumerate() {
                let tx = conn.transaction().unwrap();
                tx.execute_batch(migration).unwrap();
                after_migration(index + 1, &tx).unwrap();
                tx.commit().unwrap();
            }
            conn.execute_batch(
                "INSERT INTO accounts (id, name, session_url, username, mail_state)
                     VALUES (1, 'a@example.test', 'https://example.test/jmap', 'a@example.test', 's1');
                 INSERT INTO mailboxes (id, account_id, remote_id, name, role, list_before, list_complete)
                     VALUES (1, 1, 'a', 'Inbox', 'inbox', 100, 1),
                            (2, 1, 'b', 'Archive', 'archive', 50, 0);
                 INSERT INTO emails (id, account_id, remote_id, from_json, received_at, keywords, size)
                     VALUES (1, 1, 'e1', '[]', 100, '', 10);
                 INSERT INTO email_mailboxes (email_id, mailbox_id, received_at) VALUES (1, 1, 100);
                 INSERT INTO bodies (email_id, raw) VALUES (1, X'48656C6C6F');
                 PRAGMA user_version = 18;",
            )
            .unwrap();
        }
        let store = SqliteStore::open(&path).unwrap();
        let version: i64 = store
            .conn()
            .unwrap()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, i64::try_from(MIGRATIONS.len()).unwrap());
        let inbox = store.mailbox(MailboxId(1)).unwrap().unwrap();
        assert_eq!(
            (inbox.backfill_cursor.as_deref(), inbox.backfill_done),
            (None, true)
        );
        // The old listing is kept for backends without `list_ids`.
        assert_eq!((inbox.list_before, inbox.list_complete), (Some(100), true));
        let archive = store.mailbox(MailboxId(2)).unwrap().unwrap();
        assert_eq!(
            (archive.backfill_cursor.as_deref(), archive.backfill_done),
            (None, false)
        );
        let (size, fetched, opened): (i64, Option<i64>, Option<i64>) = store
            .conn()
            .unwrap()
            .query_row(
                "SELECT size, fetched_at, opened_at FROM bodies WHERE email_id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(size, 5);
        assert!(fetched.is_some_and(|t| t > 1_700_000_000));
        assert_eq!(opened, None);
        let (window, cache): (i64, i64) = store
            .conn()
            .unwrap()
            .query_row(
                "SELECT body_window_months, body_cache_mb FROM accounts WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((window, cache), (3, 2048));
        assert_eq!(
            store.raw_body(EmailId(1)).unwrap().as_deref(),
            Some(&b"Hello"[..])
        );
        // Version 23: no cut yet, so the defaults apply.
        assert_eq!(
            store.body_policy(AccountId(1)).unwrap(),
            nomailer_core::shell::persistence::BodyPolicy::default()
        );
        // A body stored after the upgrade records its size too.
        store.set_raw_body(EmailId(1), b"Hello again", 1).unwrap();
        let size: i64 = store
            .conn()
            .unwrap()
            .query_row("SELECT size FROM bodies WHERE email_id = 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(size, 11);
        drop(store);
        let _ = std::fs::remove_file(&path);
    }

    /// Eviction removes the raw message only: the summary and the body's
    /// searchable text stay, so offline search still finds an evicted
    /// message (D49, "Body cache and eviction").
    #[test]
    fn evicted_bodies_stay_searchable() {
        use nomailer_core::backend::mail::{EmailSummary, RemoteEmailId, RemoteMailboxId};
        use nomailer_core::shell::persistence::Eviction;
        let store = SqliteStore::open_in_memory().unwrap();
        let account = store
            .create_account(&NewAccount {
                name: "a@example.test".into(),
                session_url: "https://example.test/jmap".into(),
                username: "a@example.test".into(),
            })
            .unwrap();
        store
            .replace_mailboxes(
                account,
                &[nomailer_core::backend::mail::RemoteMailbox {
                    access: None,
                    id: RemoteMailboxId("a".into()),
                    name: "Inbox".into(),
                    parent: None,
                    role: Some(MailboxRole::Inbox),
                    can_hold_emails: true,
                    total_emails: Some(1),
                    unread_emails: Some(1),
                }],
            )
            .unwrap();
        store
            .upsert_emails(
                account,
                &[EmailSummary {
                    importance: Default::default(),
                    cc: Vec::new(),
                    id: RemoteEmailId("e1".into()),
                    mailboxes: vec![RemoteMailboxId("a".into())],
                    message_id: None,
                    thread_id: None,
                    references: Vec::new(),
                    subject: Some("Minutes".into()),
                    from: Vec::new(),
                    to: Vec::new(),
                    received_at: Some(10),
                    keywords: Default::default(),
                    size: 40,
                    preview: None,
                    has_attachment: false,
                }],
            )
            .unwrap();
        let email = store
            .email_by_remote(account, &RemoteEmailId("e1".into()))
            .unwrap()
            .unwrap();
        let raw = b"Subject: Minutes\r\n\r\nzanzibar budget\r\n";
        store.set_raw_body(email, raw, 1).unwrap();
        store
            .set_body_text(email, &nomailer_core::message::search_text(raw))
            .unwrap();
        let found = || {
            store
                .search_emails(
                    account,
                    Some("\"zanzibar\"*"),
                    &SearchFilters::default(),
                    10,
                )
                .unwrap()
                .len()
        };
        assert_eq!(found(), 1);
        let text = store.search_text_usage(account).unwrap();
        assert!(text > 0, "the index holds the body text");
        let r = store
            .evict_bodies(
                account,
                &Eviction {
                    target: 0,
                    window_start: Some(1_000),
                    in_window_before: None,
                    keep: &[],
                },
            )
            .unwrap();
        assert_eq!((r.count, r.usage), (1, 0));
        assert_eq!(store.raw_body(email).unwrap(), None);
        assert_eq!(found(), 1, "the search text is kept");
        assert_eq!(store.search_text_usage(account).unwrap(), text);
        assert!(store.email(email).unwrap().is_some(), "the summary is kept");
    }

    /// Schema version 19 with two accounts, upgraded to 20 (card ux-38,
    /// D50): existing accounts are placed in their current order, oldest
    /// first, and an order set afterwards is kept.
    #[test]
    fn version_19_databases_are_upgraded_to_20() {
        let path = std::env::temp_dir().join(format!("nomailer-v19-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let mut conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
            for (index, migration) in MIGRATIONS.iter().take(19).enumerate() {
                let tx = conn.transaction().unwrap();
                tx.execute_batch(migration).unwrap();
                after_migration(index + 1, &tx).unwrap();
                tx.commit().unwrap();
            }
            conn.execute_batch(
                "INSERT INTO accounts (id, name, session_url, username)
                     VALUES (1, 'A', 'https://jmap.example.test', 'a@example.test'),
                            (2, 'B', 'https://jmap.example.test', 'b@example.test');
                 PRAGMA user_version = 19;",
            )
            .unwrap();
        }
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(
            store.account_order().unwrap(),
            vec![AccountId(1), AccountId(2)]
        );
        let positions: Vec<Option<i64>> = store
            .conn()
            .unwrap()
            .prepare("SELECT position FROM accounts ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(positions, vec![Some(0), Some(1)]);
        store.set_account_order(&[AccountId(2)]).unwrap();
        assert_eq!(
            store.account_order().unwrap(),
            vec![AccountId(2), AccountId(1)]
        );
        drop(store);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn version_20_databases_keep_their_derived_colours() {
        let path = std::env::temp_dir().join(format!("nomailer-v20-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let mut conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
            for (index, migration) in MIGRATIONS.iter().take(20).enumerate() {
                let tx = conn.transaction().unwrap();
                tx.execute_batch(migration).unwrap();
                after_migration(index + 1, &tx).unwrap();
                tx.commit().unwrap();
            }
            // Ten accounts, ids with a gap: the colour is the palette entry
            // of the place in the order accounts were added.
            for id in [1, 2, 4, 5, 6, 7, 8, 9, 10, 11] {
                conn.execute(
                    "INSERT INTO accounts (id, name, session_url, username)
                     VALUES (?1, 'A', 'https://jmap.example.test', 'a@example.test')",
                    [id],
                )
                .unwrap();
            }
            conn.execute_batch("PRAGMA user_version = 20;").unwrap();
        }
        let store = SqliteStore::open(&path).unwrap();
        let colours: Vec<(i64, Option<u8>)> = store
            .accounts()
            .unwrap()
            .iter()
            .map(|a| (a.id.0, a.colour))
            .collect();
        let expected: Vec<(i64, Option<u8>)> = [1, 2, 4, 5, 6, 7, 8, 9, 10, 11]
            .iter()
            .enumerate()
            .map(|(i, id)| (*id, Some(u8::try_from(i % 8).unwrap() + 1)))
            .collect();
        assert_eq!(colours, expected);
        drop(store);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn version_21_databases_get_no_fingerprint_and_no_staging_mark() {
        let path = std::env::temp_dir().join(format!("nomailer-v21-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let mut conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
            for (index, migration) in MIGRATIONS.iter().take(21).enumerate() {
                let tx = conn.transaction().unwrap();
                tx.execute_batch(migration).unwrap();
                after_migration(index + 1, &tx).unwrap();
                tx.commit().unwrap();
            }
            conn.execute(
                "INSERT INTO accounts (id, name, session_url, username, mail_state)
                 VALUES (3, 'A', 'https://jmap.example.test', 'a@example.test', 's9')",
                [],
            )
            .unwrap();
            conn.execute_batch("PRAGMA user_version = 21;").unwrap();
        }
        let store = SqliteStore::open(&path).unwrap();
        let id = AccountId(3);
        assert_eq!(store.server_fingerprint(id).unwrap(), None);
        assert!(!store.pending_secret(id).unwrap());
        // The account syncs on from its token.
        assert_eq!(
            store.account(id).unwrap().unwrap().mail_state.as_deref(),
            Some("s9")
        );
        drop(store);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn version_27_databases_get_importance_from_their_stored_messages() {
        use nomailer_core::importance::Importance;
        let path = std::env::temp_dir().join(format!("nomailer-v27-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let mut conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
            for (index, migration) in MIGRATIONS.iter().take(27).enumerate() {
                let tx = conn.transaction().unwrap();
                tx.execute_batch(migration).unwrap();
                after_migration(index + 1, &tx).unwrap();
                tx.commit().unwrap();
            }
            conn.execute(
                "INSERT INTO accounts (id, name, session_url, username)
                 VALUES (1, 'A', 'https://jmap.example.test', 'a@example.test')",
                [],
            )
            .unwrap();
            // Three emails with a stored message and one without.
            for (id, raw) in [
                (1_i64, Some("Importance: high\r\nSubject: x\r\n\r\nBody")),
                (2, Some("X-Priority: 5\r\n\r\nImportance: high")),
                (3, Some("Subject: plain\r\n\r\nBody")),
                (4, None),
            ] {
                conn.execute(
                    "INSERT INTO emails (id, account_id, remote_id, from_json, keywords, size)
                     VALUES (?1, 1, ?1, '[]', '', 1)",
                    [id],
                )
                .unwrap();
                if let Some(raw) = raw {
                    conn.execute(
                        "INSERT INTO bodies (email_id, raw) VALUES (?1, ?2)",
                        params![id, raw.as_bytes()],
                    )
                    .unwrap();
                }
            }
            conn.execute_batch("PRAGMA user_version = 27;").unwrap();
        }
        let store = SqliteStore::open(&path).unwrap();
        let levels: Vec<Importance> = (1..=4)
            .map(|id| store.email(EmailId(id)).unwrap().unwrap().importance)
            .collect();
        // The body of an email is read to its header only, and an email
        // with no stored message stays normal until it is listed again.
        assert_eq!(
            levels,
            [
                Importance::High,
                Importance::Low,
                Importance::Normal,
                Importance::Normal
            ]
        );
        drop(store);
        let _ = std::fs::remove_file(&path);
    }

    /// The schema-34 copy of each body's size onto its email (card p2-38):
    /// filled from the bodies a database already holds, then kept in step
    /// with every write of a body, an eviction and an email's removal.
    #[test]
    fn body_sizes_follow_the_bodies() {
        let path = std::env::temp_dir().join(format!("nomailer-v33-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let mut conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
            for (index, migration) in MIGRATIONS.iter().take(33).enumerate() {
                let tx = conn.transaction().unwrap();
                tx.execute_batch(migration).unwrap();
                after_migration(index + 1, &tx).unwrap();
                tx.commit().unwrap();
            }
            conn.execute_batch(
                "INSERT INTO accounts (id, name, session_url, username)
                     VALUES (1, 'A', 'https://jmap.example.test', 'a@example.test');
                 INSERT INTO accounts (id, name, session_url, username, parent_id)
                     VALUES (2, 'Shared', 'https://jmap.example.test', 'a@example.test', 1);
                 INSERT INTO emails (id, account_id, remote_id, from_json, keywords, size, received_at)
                     VALUES (1, 1, 'e1', '[]', '', 1, 10), (2, 1, 'e2', '[]', '', 1, 20),
                            (3, 1, 'e3', '[]', '', 1, 30), (4, 2, 'e4', '[]', '', 1, 40),
                            (5, 1, 'computer:e5', '[]', '', 1, 15);
                 INSERT INTO bodies (email_id, raw, size) VALUES (1, X'48656C6C6F', 5);
                 INSERT INTO bodies (email_id, raw) VALUES (2, X'4869');
                 INSERT INTO bodies (email_id, raw, size) VALUES (4, X'4869', 2);
                 INSERT INTO bodies (email_id, raw, size) VALUES (5, X'414243', 3);
                 PRAGMA user_version = 33;",
            )
            .unwrap();
        }
        let store = SqliteStore::open(&path).unwrap();
        let sizes = |store: &SqliteStore| -> Vec<Option<i64>> {
            store
                .conn()
                .unwrap()
                .prepare("SELECT body_size FROM emails ORDER BY id")
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        // A body stored before schema 19 without its size is measured.
        assert_eq!(sizes(&store), [Some(5), Some(2), None, Some(2), Some(3)]);
        // The linked account's body counts, local mail does not.
        assert_eq!(store.body_usage(AccountId(1)).unwrap(), 9);
        assert_eq!(store.body_usage(AccountId(2)).unwrap(), 9);
        store.set_raw_body(EmailId(3), b"abc", 1).unwrap();
        store.set_raw_body(EmailId(1), b"replaced!", 1).unwrap();
        assert_eq!(sizes(&store), [Some(9), Some(2), Some(3), Some(2), Some(3)]);
        // Opening a message changes no size.
        store.set_body_opened(EmailId(1), 2).unwrap();
        assert_eq!(sizes(&store), [Some(9), Some(2), Some(3), Some(2), Some(3)]);
        let evicted = store
            .evict_bodies(
                AccountId(1),
                &Eviction {
                    target: 10,
                    window_start: Some(0),
                    in_window_before: Some(25),
                    keep: &[],
                },
            )
            .unwrap();
        // Oldest inside the window first, local mail never: email 1 (9
        // octets) brings 16 to 7.
        assert_eq!((evicted.count, evicted.freed, evicted.usage), (1, 9, 7));
        assert_eq!(sizes(&store), [None, Some(2), Some(3), Some(2), Some(3)]);
        assert_eq!(store.body_usage(AccountId(1)).unwrap(), 7);
        store
            .conn()
            .unwrap()
            .execute("DELETE FROM emails WHERE id = 2", [])
            .unwrap();
        assert_eq!(store.body_usage(AccountId(1)).unwrap(), 5);
        drop(store);
        let _ = std::fs::remove_file(&path);
    }

    /// The prefetch's candidate query and the cache usage read the partial
    /// indexes of schema 34 and never the bodies (card p2-38): with a time,
    /// the candidates are a range of the index, not a walk to its end.
    #[test]
    fn prefetch_reads_use_their_index() {
        let store = SqliteStore::open_in_memory().unwrap();
        let conn = store.conn().unwrap();
        let plan = |sql: &str, params: &[&dyn rusqlite::ToSql]| -> Vec<String> {
            conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map(params, |r| r.get::<_, String>(3))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        let none: Option<i64> = None;
        let args: [&dyn rusqlite::ToSql; 6] = [&1, &Some(5_i64), &10, &"[]", &10, &none];
        let with_time = plan(&bodies::without_body_query(true, false), &args);
        assert!(
            with_time.iter().any(|s| s.starts_with(
                "SEARCH e USING INDEX emails_without_body (account_id=? AND received_at>?)"
            )),
            "{with_time:?}"
        );
        // The recent mail of one folder (card perf-07) walks the same range.
        let args_inbox: [&dyn rusqlite::ToSql; 6] =
            [&1, &Some(5_i64), &10, &"[]", &10, &Some(3_i64)];
        let in_folder = plan(&bodies::without_body_query(true, true), &args_inbox);
        assert!(
            in_folder.iter().any(|s| s.starts_with(
                "SEARCH e USING INDEX emails_without_body (account_id=? AND received_at>?)"
            )),
            "{in_folder:?}"
        );
        let any_time = plan(&bodies::without_body_query(false, false), &args);
        assert!(
            any_time
                .iter()
                .any(|s| s.starts_with("SEARCH e USING INDEX emails_without_body (account_id=?)")),
            "{any_time:?}"
        );
        for steps in [&with_time, &in_folder, &any_time] {
            assert!(
                !steps
                    .iter()
                    .any(|s| s.contains("bodies") || s.contains("TEMP B-TREE")),
                "{steps:?}"
            );
        }
        let usage = plan(bodies::USAGE_QUERY, &[&1]);
        assert!(
            usage
                .iter()
                .any(|s| s.starts_with("SEARCH e USING COVERING INDEX emails_body_sizes")),
            "{usage:?}"
        );
        assert!(!usage.iter().any(|s| s.contains("bodies")), "{usage:?}");
    }

    #[test]
    fn a_newer_schema_is_told_without_changing_the_file() {
        let path = std::env::temp_dir().join(format!("nomailer-newer-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        assert_eq!(SqliteStore::newer_schema(&path).unwrap(), None);
        assert!(!path.exists(), "the check created the file");
        drop(SqliteStore::open(&path).unwrap());
        assert_eq!(SqliteStore::newer_schema(&path).unwrap(), None);
        let newer = MIGRATIONS.len() + 1;
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", i64::try_from(newer).unwrap())
            .unwrap();
        drop(conn);
        assert_eq!(SqliteStore::newer_schema(&path).unwrap(), Some(newer));
        let version: i64 = Connection::open(&path)
            .unwrap()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(usize::try_from(version).unwrap(), newer);
        assert!(SqliteStore::open(&path).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn version_2_databases_are_migrated_and_indexed() {
        let path = std::env::temp_dir().join(format!("nomailer-v2-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        version_2(&path);
        let store = SqliteStore::open(&path).unwrap();
        let version: i64 = store
            .conn()
            .unwrap()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, i64::try_from(MIGRATIONS.len()).unwrap());
        // Version 10 copied each email's date onto its folder links.
        let undated: i64 = store
            .conn()
            .unwrap()
            .query_row(
                "SELECT count(*) FROM email_mailboxes WHERE received_at IS NOT 100",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(undated, 0);
        // Version 4 added the table for files attached to drafts.
        let attachments: i64 = store
            .conn()
            .unwrap()
            .query_row("SELECT count(*) FROM draft_attachments", [], |r| r.get(0))
            .unwrap();
        assert_eq!(attachments, 0);
        let account = AccountId(1);
        for (query, hits) in [
            ("\"quarterly\"*", 1),
            ("\"nguyen\"*", 1),
            ("\"an@example.org\"*", 1),
            ("\"zanzibar\"*", 1),
            ("\"missing\"*", 0),
            ("\"word2\"", 1),
            ("\"word129\"", 1),
        ] {
            assert_eq!(
                store
                    .search_emails(account, Some(query), &SearchFilters::default(), 10)
                    .unwrap()
                    .len(),
                hits,
                "{query}"
            );
        }
        // Where the listing stopped is not known for a migrated mailbox, so
        // the first older page starts at the newest email.
        let inbox = store.mailbox(MailboxId(1)).unwrap().unwrap();
        assert_eq!((inbox.list_before, inbox.list_complete), (None, true));
        let big = store.mailbox(MailboxId(2)).unwrap().unwrap();
        assert_eq!((big.list_before, big.list_complete), (None, false));

        store.delete_account(account).unwrap();
        assert_eq!(fts_rows(&store), 0);
        drop(store);
        // Opening again applies nothing more.
        drop(SqliteStore::open(&path).unwrap());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn shown_images_survive_reopening_the_store() {
        let path = std::env::temp_dir().join(format!("nomailer-images-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let store = SqliteStore::open(&path).unwrap();
        let account = store
            .create_account(&NewAccount {
                name: "a".into(),
                session_url: "u".into(),
                username: "a".into(),
            })
            .unwrap();
        let summary = EmailSummary {
            importance: Default::default(),
            cc: Vec::new(),
            id: RemoteEmailId("e1".into()),
            mailboxes: Vec::new(),
            message_id: None,
            thread_id: None,
            references: Vec::new(),
            subject: None,
            from: Vec::new(),
            to: Vec::new(),
            received_at: Some(1),
            keywords: BTreeSet::new(),
            size: 1,
            preview: None,
            has_attachment: false,
        };
        store.upsert_emails(account, &[summary]).unwrap();
        let id = store
            .email_by_remote(account, &RemoteEmailId("e1".into()))
            .unwrap()
            .unwrap();
        store.show_images(id).unwrap();
        drop(store);
        let store = SqliteStore::open(&path).unwrap();
        assert!(store.images_shown(id).unwrap());
        drop(store);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn removed_emails_leave_the_index() {
        let store = SqliteStore::open_in_memory().unwrap();
        let account = store
            .create_account(&NewAccount {
                name: "a".into(),
                session_url: "u".into(),
                username: "a".into(),
            })
            .unwrap();
        let email = |id: &str| EmailSummary {
            importance: Default::default(),
            cc: Vec::new(),
            id: RemoteEmailId(id.into()),
            mailboxes: Vec::new(),
            message_id: None,
            thread_id: None,
            references: Vec::new(),
            subject: Some("Budget".into()),
            from: Vec::new(),
            to: Vec::new(),
            received_at: Some(1),
            keywords: BTreeSet::new(),
            size: 1,
            preview: None,
            has_attachment: false,
        };
        store
            .upsert_emails(account, &[email("a"), email("b"), email("c")])
            .unwrap();
        store.upsert_emails(account, &[email("a")]).unwrap();
        assert_eq!(fts_rows(&store), 3);
        store
            .remove_emails(account, &[RemoteEmailId("a".into())])
            .unwrap();
        assert_eq!(fts_rows(&store), 2);
        store.clear_emails(account).unwrap();
        assert_eq!(fts_rows(&store), 0);
    }

    /// A large write runs with the larger page cache and leaves the default
    /// behind it, so the memory a backfill used is given back (card perf-08).
    #[test]
    fn a_large_write_puts_the_page_cache_back() {
        let store = SqliteStore::open_in_memory().unwrap();
        let account = store
            .create_account(&NewAccount {
                name: "a".into(),
                session_url: "u".into(),
                username: "a".into(),
            })
            .unwrap();
        let cache = |store: &SqliteStore| -> i64 {
            store
                .conn()
                .unwrap()
                .query_row("PRAGMA cache_size", [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(cache(&store), LargeCache::DEFAULT);
        let emails: Vec<EmailSummary> = (0..LARGE_WRITE_ROWS)
            .map(|n| EmailSummary {
                importance: Default::default(),
                cc: Vec::new(),
                id: RemoteEmailId(format!("e{n}")),
                mailboxes: Vec::new(),
                message_id: None,
                thread_id: None,
                references: Vec::new(),
                subject: Some("Budget".into()),
                from: Vec::new(),
                to: Vec::new(),
                received_at: Some(1),
                keywords: BTreeSet::new(),
                size: 1,
                preview: None,
                has_attachment: false,
            })
            .collect();
        store.upsert_emails(account, &emails).unwrap();
        assert_eq!(cache(&store), LargeCache::DEFAULT);
        assert_eq!(fts_rows(&store), LARGE_WRITE_ROWS as i64);
    }
    /// A large write that fails also gives the default page cache back: the
    /// larger one must not stay for the rest of the app run (card perf-08).
    #[test]
    fn a_failed_large_write_puts_the_page_cache_back() {
        let store = SqliteStore::open_in_memory().unwrap();
        let account = store
            .create_account(&NewAccount {
                name: "a".into(),
                session_url: "u".into(),
                username: "a".into(),
            })
            .unwrap();
        let mut emails: Vec<EmailSummary> = (0..LARGE_WRITE_ROWS)
            .map(|n| EmailSummary {
                importance: Default::default(),
                cc: Vec::new(),
                id: RemoteEmailId(format!("e{n}")),
                mailboxes: Vec::new(),
                message_id: None,
                thread_id: None,
                references: Vec::new(),
                subject: Some("Budget".into()),
                from: Vec::new(),
                to: Vec::new(),
                received_at: Some(1),
                keywords: BTreeSet::new(),
                size: 1,
                preview: None,
                has_attachment: false,
            })
            .collect();
        // A size SQLite cannot hold fails the write after rows were stored.
        emails.last_mut().unwrap().size = u64::MAX;
        assert!(store.upsert_emails(account, &emails).is_err());
        let cache: i64 = store
            .conn()
            .unwrap()
            .query_row("PRAGMA cache_size", [], |r| r.get(0))
            .unwrap();
        assert_eq!(cache, LargeCache::DEFAULT);
    }
    #[test]
    fn version_31_drafts_read_as_html_after_the_plain_text_column() {
        let path = std::env::temp_dir().join(format!("nomailer-v31-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let mut conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
            for (index, migration) in MIGRATIONS.iter().take(31).enumerate() {
                let tx = conn.transaction().unwrap();
                tx.execute_batch(migration).unwrap();
                after_migration(index + 1, &tx).unwrap();
                tx.commit().unwrap();
            }
            conn.execute(
                "INSERT INTO accounts (id, name, session_url, username)
                 VALUES (1, 'A', 'https://jmap.example.test', 'a@example.test')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO drafts (id, account_id, message_id, to_json, cc_json, bcc_json,
                                     subject, body_html, in_reply_to, references_json, status,
                                     updated_at)
                 VALUES (7, 1, 'old@example.test', '[]', '[]', '[]', 'Old', '<p>Hi</p>', '[]',
                         '[]', 'editing', 1)",
                [],
            )
            .unwrap();
            conn.execute_batch("PRAGMA user_version = 31;").unwrap();
        }
        let store = SqliteStore::open(&path).unwrap();
        let draft = store.draft(DraftId(7)).unwrap().unwrap();
        assert!(!draft.content.plain_text);
        assert_eq!(draft.content.body_html, "<p>Hi</p>");
        drop(store);
        let _ = std::fs::remove_file(&path);
    }
}
