//! Local conversation threading for accounts whose server supplies no
//! thread ids (IMAP, POP3).
//!
//! The algorithm is the REFERENCES threading algorithm of RFC 5256 section
//! 3, which is based on Jamie Zawinski's "Message Threading", with the
//! subject extraction of RFC 5256 section 2.1. Where this module departs
//! from the RFC, the comment says so; the full list is under "Local
//! threading" in the architecture document.
//!
//! Threads are recomputed per affected component, not for the whole
//! account: [`thread_pending`] starts from the stored emails that have no
//! thread id yet, gathers every stored email they could join (by message
//! id, by reference, by thread and by subject within a time window), runs
//! the algorithm over that set and writes back the thread ids that changed.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::model::{AccountId, EmailId};
use crate::shell::persistence::{Store, StoreError, SubjectWindow, ThreadingLookup, ThreadingRow};

/// Two threads with the same base subject are joined only if the gap
/// between them is at most this long (seconds). Not part of RFC 5256.
pub const SUBJECT_WINDOW: i64 = 30 * 24 * 60 * 60;

/// Unthreaded emails taken per round of [`thread_pending`].
const SEED_BATCH: u32 = 500;

/// Upper bound on the emails of one component; beyond it the component is
/// threaded with what was gathered so far.
const MAX_COMPONENT: usize = 5_000;

/// Rounds of gathering per component.
const MAX_ROUNDS: usize = 8;

/// Rounds of [`thread_pending`] in one call.
const MAX_BATCHES: usize = 200;

/// Reply and forward prefixes removed from a subject (RFC 5256 section 5,
/// `subj-refwd`, plus the German "AW" and the Scandinavian "SV", which the
/// RFC leaves out; see its section 7).
const PREFIXES: [&str; 5] = ["fwd", "fw", "re", "aw", "sv"];

/// The base subject of RFC 5256 section 2.1, lower-cased for comparison,
/// and whether the subject marked a reply or forward. Encoded words must be
/// decoded already.
#[must_use]
pub fn base_subject(subject: &str) -> (String, bool) {
    // Step 1: whitespace to single spaces.
    let mut s = subject.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut reply = false;
    loop {
        // Step 2: trailing "(fwd)" and whitespace.
        loop {
            let trimmed = s.trim_end();
            if let Some(rest) = strip_suffix_ci(trimmed, "(fwd)") {
                reply = true;
                s = rest.to_owned();
            } else {
                let len = trimmed.len();
                s.truncate(len);
                break;
            }
        }
        // Steps 3 to 5: leaders and blobs.
        loop {
            let before = s.len();
            let trimmed = s.trim_start();
            let mut rest = trimmed;
            if let Some(after) = strip_leader(rest) {
                reply = true;
                rest = after;
            }
            if let Some(after) = strip_blob(rest)
                && !after.trim().is_empty()
            {
                rest = after;
            }
            s = rest.to_owned();
            if s.len() == before {
                break;
            }
        }
        // Step 6: "[fwd: ...]".
        if s.len() >= 6 && starts_with_ci(&s, "[fwd:") && s.ends_with(']') {
            reply = true;
            s = s[5..s.len() - 1].to_owned();
            continue;
        }
        break;
    }
    (s.trim().to_lowercase(), reply)
}

fn starts_with_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len()
        && s.is_char_boundary(prefix.len())
        && s[..prefix.len()].eq_ignore_ascii_case(prefix)
}

fn strip_suffix_ci<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let at = s.len().checked_sub(suffix.len())?;
    (s.is_char_boundary(at) && s[at..].eq_ignore_ascii_case(suffix)).then(|| &s[..at])
}

/// `subj-blob`: `[` text without brackets `]` and trailing whitespace.
fn strip_blob(s: &str) -> Option<&str> {
    let rest = s.strip_prefix('[')?;
    let end = rest.find([']', '['])?;
    if rest.as_bytes()[end] != b']' {
        return None;
    }
    Some(rest[end + 1..].trim_start())
}

/// `subj-leader` without its whitespace alternative: blobs, then a reply or
/// forward prefix with an optional blob before its colon.
fn strip_leader(s: &str) -> Option<&str> {
    let mut rest = s;
    while let Some(after) = strip_blob(rest) {
        rest = after;
    }
    let prefix = PREFIXES.iter().find(|p| starts_with_ci(rest, p))?;
    let mut after = rest[prefix.len()..].trim_start();
    if let Some(no_blob) = strip_blob(after) {
        after = no_blob;
    }
    after.strip_prefix(':')
}

/// One email as the algorithm sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadInput {
    pub email: EmailId,
    pub message_id: Option<String>,
    /// The parent chain, oldest first: the message ids of `References`, or
    /// the first message id of `In-Reply-To` when there is none.
    pub references: Vec<String>,
    pub subject: Option<String>,
    pub date: Option<i64>,
}

#[derive(Debug)]
struct Node {
    id: String,
    message: Option<usize>,
    parent: Option<usize>,
    children: Vec<usize>,
}

struct Forest {
    nodes: Vec<Node>,
    by_id: HashMap<String, usize>,
}

impl Forest {
    fn node(&mut self, id: &str) -> usize {
        if let Some(&n) = self.by_id.get(id) {
            return n;
        }
        let n = self.nodes.len();
        self.nodes.push(Node {
            id: id.to_owned(),
            message: None,
            parent: None,
            children: Vec::new(),
        });
        self.by_id.insert(id.to_owned(), n);
        n
    }

    /// Whether making `parent` the parent of `child` would make a loop.
    fn would_loop(&self, parent: usize, child: usize) -> bool {
        let mut at = Some(parent);
        while let Some(n) = at {
            if n == child {
                return true;
            }
            at = self.nodes[n].parent;
        }
        false
    }

    fn unlink(&mut self, child: usize) {
        if let Some(p) = self.nodes[child].parent.take() {
            self.nodes[p].children.retain(|&c| c != child);
        }
    }

    fn link(&mut self, parent: usize, child: usize) {
        self.unlink(child);
        self.nodes[child].parent = Some(parent);
        self.nodes[parent].children.push(child);
    }
}

/// Threads `inputs` and returns one thread id per input, in input order.
///
/// A thread id is the message id of the thread's top container (a message
/// or a missing parent), or `local:<email id>` for a top message without a
/// usable message id.
#[must_use]
pub fn thread(inputs: &[ThreadInput]) -> Vec<String> {
    // Messages are taken oldest first, ties by local id, standing in for the
    // RFC's sequence numbers.
    let mut order: Vec<usize> = (0..inputs.len()).collect();
    order.sort_by_key(|&i| (inputs[i].date.unwrap_or(i64::MIN), inputs[i].email));

    let mut forest = Forest {
        nodes: Vec::new(),
        by_id: HashMap::new(),
    };

    // Step 1.
    for &i in &order {
        let input = &inputs[i];
        // A missing message id gets a unique one. RFC 5256 gives a repeated
        // message id to the first message only and makes the others
        // unrelated; here a repeat is put below the first holder instead,
        // because an IMAP account stores each copy of a message (the Sent
        // copy of a message to oneself, a copy in another folder) as an
        // email of its own, and the copies belong to one conversation.
        let mut copy_of = None;
        let own = match input.message_id.as_deref().filter(|m| !m.is_empty()) {
            Some(id) => match forest.by_id.get(id) {
                Some(&n) if forest.nodes[n].message.is_some() => {
                    copy_of = Some(n);
                    format!("local:{}", input.email.0)
                }
                _ => id.to_owned(),
            },
            None => format!("local:{}", input.email.0),
        };
        let me = forest.node(&own);
        forest.nodes[me].message = Some(i);

        // 1.A: link the references in order, never changing an existing
        // parent and never making a loop.
        let refs: Vec<usize> = input
            .references
            .iter()
            .filter(|r| !r.is_empty())
            .map(|r| forest.node(r))
            .collect();
        for pair in refs.windows(2) {
            let (parent, child) = (pair[0], pair[1]);
            if forest.nodes[child].parent.is_none() && !forest.would_loop(parent, child) {
                forest.link(parent, child);
            }
        }
        // 1.B: the last reference (or the first copy) is the parent; an
        // existing parent link is broken first.
        forest.unlink(me);
        if let Some(parent) = refs.last().copied().or(copy_of)
            && !forest.would_loop(parent, me)
        {
            forest.link(parent, me);
        }
    }

    // Step 2: the root set, in creation order.
    let roots: Vec<usize> = (0..forest.nodes.len())
        .filter(|&n| forest.nodes[n].parent.is_none())
        .collect();

    // Step 3: prune empty containers.
    let mut tops = Vec::new();
    for root in roots {
        prune(&mut forest, root);
        let node = &forest.nodes[root];
        if node.message.is_some() {
            tops.push(root);
        } else if node.children.len() == 1 {
            let only = node.children[0];
            forest.unlink(only);
            tops.push(only);
        } else if !node.children.is_empty() {
            tops.push(root);
        }
    }

    // Step 5: subject grouping, adapted (see `group_by_subject`).
    let top_of = group_by_subject(&forest, inputs, &tops);

    let mut out = vec![String::new(); inputs.len()];
    for (top, key) in &top_of {
        let id = forest.nodes[*key].id.clone();
        let mut stack = vec![*top];
        while let Some(n) = stack.pop() {
            if let Some(m) = forest.nodes[n].message {
                out[m].clone_from(&id);
            }
            stack.extend(forest.nodes[n].children.iter().copied());
        }
    }
    out
}

/// RFC 5256 step 3 below `node`: an empty container without children is
/// removed, one with children is replaced by them.
fn prune(forest: &mut Forest, node: usize) {
    let children = std::mem::take(&mut forest.nodes[node].children);
    let mut kept = Vec::new();
    for child in children {
        prune(forest, child);
        if forest.nodes[child].message.is_some() {
            kept.push(child);
        } else {
            let grandchildren = std::mem::take(&mut forest.nodes[child].children);
            forest.nodes[child].parent = None;
            for g in grandchildren {
                forest.nodes[g].parent = Some(node);
                kept.push(g);
            }
        }
    }
    forest.nodes[node].children = kept;
}

struct Top {
    node: usize,
    base: String,
    reply: bool,
    first: i64,
    last: i64,
}

/// Subject grouping (RFC 5256 step 5) with two changes, so that unrelated
/// messages with a common subject ("Hello", "Invoice") stay apart:
///
/// - Two threads that both start with an original (a message whose subject
///   has no reply or forward prefix) are never joined; the RFC joins them
///   under a new empty container.
/// - Threads are joined only within [`SUBJECT_WINDOW`] of each other.
///
/// A thread that starts with a reply, or with a missing parent, joins the
/// nearest original with the same base subject within the window: the
/// latest one that started no later than it, else the earliest after it.
/// Reply threads with no such original are joined with each other when
/// each is within the window of the previous one, as the RFC's "both are
/// replies" case does.
///
/// Returns each top with the node whose id names its thread.
fn group_by_subject(
    forest: &Forest,
    inputs: &[ThreadInput],
    tops: &[usize],
) -> Vec<(usize, usize)> {
    let mut groups: BTreeMap<String, Vec<Top>> = BTreeMap::new();
    let mut out = Vec::new();
    for &node in tops {
        let n = &forest.nodes[node];
        let subject_message = n.message.or_else(|| {
            n.children
                .iter()
                .filter_map(|&c| forest.nodes[c].message)
                .min_by_key(|&m| (inputs[m].date.unwrap_or(i64::MIN), inputs[m].email))
        });
        let (base, prefixed) = subject_message
            .and_then(|m| inputs[m].subject.as_deref())
            .map(base_subject)
            .unwrap_or_default();
        if base.is_empty() {
            out.push((node, node));
            continue;
        }
        let (first, last) = span(forest, inputs, node);
        groups.entry(base.clone()).or_default().push(Top {
            node,
            base,
            reply: prefixed || n.message.is_none(),
            first,
            last,
        });
    }
    for (_, mut group) in groups {
        group.sort_by_key(|t| (t.first, forest.nodes[t.node].id.clone()));
        let originals: Vec<&Top> = group.iter().filter(|t| !t.reply).collect();
        let mut cluster: Option<(usize, i64)> = None;
        for top in &group {
            debug_assert!(!top.base.is_empty());
            if !top.reply {
                out.push((top.node, top.node));
                continue;
            }
            let near = |o: &&&Top| gap(o.first, o.last, top.first, top.last) <= SUBJECT_WINDOW;
            let before = originals
                .iter()
                .rev()
                .filter(|o| o.first <= top.first)
                .find(near);
            let after = originals.iter().filter(|o| o.first > top.first).find(near);
            if let Some(original) = before.or(after) {
                out.push((top.node, original.node));
                continue;
            }
            match cluster {
                Some((key, last)) if top.first - last <= SUBJECT_WINDOW => {
                    out.push((top.node, key));
                    cluster = Some((key, last.max(top.last)));
                }
                _ => {
                    out.push((top.node, top.node));
                    cluster = Some((top.node, top.last));
                }
            }
        }
    }
    out
}

/// Earliest and latest date in the tree below `node`.
fn span(forest: &Forest, inputs: &[ThreadInput], node: usize) -> (i64, i64) {
    let mut first = i64::MAX;
    let mut last = i64::MIN;
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        if let Some(m) = forest.nodes[n].message {
            let d = inputs[m].date.unwrap_or(0);
            first = first.min(d);
            last = last.max(d);
        }
        stack.extend(forest.nodes[n].children.iter().copied());
    }
    (first, last)
}

/// Gap in seconds between two date ranges; 0 when they overlap.
fn gap(a_first: i64, a_last: i64, b_first: i64, b_last: i64) -> i64 {
    if b_first > a_last {
        b_first - a_last
    } else if a_first > b_last {
        a_first - b_last
    } else {
        0
    }
}

impl From<&ThreadingRow> for ThreadInput {
    fn from(row: &ThreadingRow) -> Self {
        Self {
            email: row.email,
            message_id: row.message_id.clone(),
            references: row.references.clone(),
            subject: row.subject.clone(),
            date: row.received_at,
        }
    }
}

/// Threads the account's stored emails that have no thread id yet, with
/// every stored email they could join, and stores the thread ids that
/// changed. Returns the number of emails whose thread id was written.
///
/// Only for accounts whose backend does not supply thread ids; the sync
/// engine calls it after storing summaries.
///
/// # Errors
///
/// Fails if the store fails.
pub fn thread_pending<S: Store>(store: &S, account: AccountId) -> Result<usize, StoreError> {
    let mut written = 0;
    for _ in 0..MAX_BATCHES {
        let seeds = store.threading_rows(
            account,
            &ThreadingLookup {
                unthreaded: SEED_BATCH,
                ..ThreadingLookup::default()
            },
        )?;
        if seeds.is_empty() {
            break;
        }
        let rows = gather(store, account, seeds)?;
        let inputs: Vec<ThreadInput> = rows.iter().map(ThreadInput::from).collect();
        let threads = thread(&inputs);
        let changed: Vec<(EmailId, String)> = rows
            .iter()
            .zip(threads)
            .filter(|(row, t)| row.thread_id.as_deref() != Some(t.as_str()))
            .map(|(row, t)| (row.email, t))
            .collect();
        if changed.is_empty() {
            break;
        }
        store.set_thread_ids(account, &changed)?;
        written += changed.len();
    }
    Ok(written)
}

/// The component of `seeds`: every stored email reachable by message id,
/// reference, thread id or base subject within the window.
fn gather<S: Store>(
    store: &S,
    account: AccountId,
    seeds: Vec<ThreadingRow>,
) -> Result<Vec<ThreadingRow>, StoreError> {
    let mut rows: BTreeMap<EmailId, ThreadingRow> = BTreeMap::new();
    let mut asked_ids: BTreeSet<String> = BTreeSet::new();
    let mut asked_threads: BTreeSet<String> = BTreeSet::new();
    let mut asked_subjects: BTreeSet<(String, i64, i64)> = BTreeSet::new();
    let mut frontier: Vec<EmailId> = seeds.iter().map(|r| r.email).collect();
    for row in seeds {
        rows.insert(row.email, row);
    }
    for _ in 0..MAX_ROUNDS {
        if rows.len() >= MAX_COMPONENT {
            break;
        }
        let mut lookup = ThreadingLookup::default();
        for email in &frontier {
            let row = &rows[email];
            for id in row.message_id.iter().chain(&row.references) {
                if !id.is_empty() && asked_ids.insert(id.clone()) {
                    lookup.ids.push(id.clone());
                }
            }
            if let Some(t) = &row.thread_id
                && asked_threads.insert(t.clone())
            {
                lookup.thread_ids.push(t.clone());
            }
            let base = row
                .subject
                .as_deref()
                .map(base_subject)
                .unwrap_or_default()
                .0;
            if !base.is_empty() {
                let date = row.received_at.unwrap_or(0);
                let window = (base, date - SUBJECT_WINDOW, date + SUBJECT_WINDOW);
                if asked_subjects.insert(window.clone()) {
                    lookup.subjects.push(SubjectWindow {
                        base: window.0,
                        from: window.1,
                        to: window.2,
                    });
                }
            }
        }
        if lookup.ids.is_empty() && lookup.thread_ids.is_empty() && lookup.subjects.is_empty() {
            break;
        }
        frontier.clear();
        for row in store.threading_rows(account, &lookup)? {
            if let std::collections::btree_map::Entry::Vacant(slot) = rows.entry(row.email) {
                frontier.push(row.email);
                slot.insert(row);
            }
        }
        if frontier.is_empty() {
            break;
        }
    }
    Ok(rows.into_values().collect())
}

#[cfg(test)]
#[path = "thread_tests.rs"]
mod tests;
