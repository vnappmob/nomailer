//! Opt-in: converts every item of the PST files in a directory and parses
//! each result back. Prints counts and error classes only, never content,
//! so it may run on real files under D23.
//!
//! `NOMAILER_PST_DIR=<dir> cargo test -p nomailer-import-pst -- --ignored --nocapture pst_samples`

use std::collections::BTreeMap;
use std::path::Path;

use mail_parser::MessageParser;
use nomailer_import_pst::bag::prop;
use nomailer_import_pst::{Content, Outcome, PimOutcome, PstFile, convert, convert_pim};

#[test]
#[ignore = "needs NOMAILER_PST_DIR"]
fn pst_samples() {
    let Ok(dir) = std::env::var("NOMAILER_PST_DIR") else {
        panic!("set NOMAILER_PST_DIR");
    };
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pst")))
        .collect();
    files.sort();
    let mut failures = 0;
    for path in files {
        failures += sample(&path);
    }
    assert_eq!(failures, 0, "converted messages that did not parse back");
}

fn sample(path: &Path) -> u64 {
    let label = path.file_stem().and_then(|s| s.to_str()).unwrap_or("?");
    let started = std::time::Instant::now();
    let pst = match PstFile::open(path) {
        Ok(p) => p,
        Err(e) => {
            println!("{label}\topen failed\t{e}");
            return 0;
        }
    };
    let folders = match pst.folders() {
        Ok(f) => f,
        Err(e) => {
            println!("{label}\tfolders failed\t{e}");
            return 0;
        }
    };
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut bump = |k: String| *counts.entry(k).or_default() += 1;
    let mut parse_failures = 0;
    let mut bytes = 0u64;
    for folder in &folders {
        for item in pst.items(folder.id).unwrap_or_default() {
            bump("items".into());
            let bag = match pst.message(item) {
                Ok(b) => b,
                Err(e) => {
                    bump(format!("read error\t{e}"));
                    continue;
                }
            };
            let expected_parts = bag
                .attachments
                .iter()
                .filter(|a| !matches!(a.content, Content::Missing))
                .count();
            let had_subject = bag.props.text(prop::SUBJECT).is_some();
            match convert(
                &bag,
                &format!("pst.test.{item:08x}@import.nomailer.invalid"),
            ) {
                Outcome::NotMail(_) => {
                    let uid = format!("pst.test.{item:08x}@import.nomailer.invalid");
                    match convert_pim(&bag, &uid) {
                        PimOutcome::Event(e) => {
                            bump("event".into());
                            if e.body.contains_key("recurrenceRule") {
                                bump("event with a recurrence".into());
                            }
                            if e.body.contains_key("participants") {
                                bump("event with participants".into());
                            }
                            if e.body.contains_key("alerts") {
                                bump("event with a reminder".into());
                            }
                            if e.body.get("uid").and_then(|u| u.as_str()) != Some(uid.as_str()) {
                                bump("event with its own uid".into());
                            }
                            for class in &e.left_out {
                                bump(format!("event left out\t{class}"));
                            }
                        }
                        PimOutcome::Contact(c) => {
                            bump("contact".into());
                            let v = nomailer_core::pim::contact::view(&c.body);
                            if !v.emails.is_empty() {
                                bump("contact with an email address".into());
                            }
                            if !v.phones.is_empty() {
                                bump("contact with a phone number".into());
                            }
                            if !v.addresses.is_empty() {
                                bump("contact with a postal address".into());
                            }
                            if v.birthday.is_some() {
                                bump("contact with a birthday".into());
                            }
                            for class in &c.left_out {
                                bump(format!("contact left out\t{class}"));
                            }
                        }
                        PimOutcome::Skip(class) => bump(format!("skipped\t{class}")),
                        PimOutcome::Failed(class) => bump(format!("not converted\t{class}")),
                    }
                }
                Outcome::Mail(c) => {
                    bump("mail".into());
                    bytes += c.raw.len() as u64;
                    for class in &c.left_out {
                        bump(format!("left out\t{class}"));
                    }
                    let Some(parsed) = MessageParser::default().parse(&c.raw) else {
                        parse_failures += 1;
                        bump("parse failed".into());
                        continue;
                    };
                    if parsed.message_id() != Some(c.message_id.as_str()) {
                        bump("message id differs after parsing".into());
                    }
                    if had_subject && parsed.subject().is_none() {
                        bump("subject lost".into());
                    }
                    if parsed.attachments().count() < expected_parts {
                        bump("fewer attachments after parsing".into());
                    }
                }
            }
        }
    }
    println!(
        "{label}\tfolders={}\tconverted_bytes={bytes}\tms={}",
        folders.len(),
        started.elapsed().as_millis()
    );
    for (k, v) in counts {
        println!("{label}\t{k}\t{v}");
    }
    parse_failures
}
