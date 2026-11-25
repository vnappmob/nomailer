//! Categories and follow-up flags (card p4-23, D43): assigning categories
//! and follow-ups to mail through the operation queue (invariant 2) and the
//! per-account master list of categories, a preference of this device kept
//! in the settings file. Each command is listed in `build.rs` and granted
//! in `capabilities/`.

use std::sync::Arc;

use nomailer_core::category;
use nomailer_core::followup::{DateContext, FollowUpTarget};
use nomailer_core::model::EmailId;
use nomailer_core::queue;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::config::CategoryEntry;
use crate::mail::{App, queue_error};
use crate::platform::SystemClock;

type AppState<'a> = State<'a, Arc<App>>;

/// Adds the category `name` to an email (`on`) or removes it.
#[tauri::command]
pub fn set_category(
    app: AppState<'_>,
    email_id: i64,
    name: String,
    on: bool,
) -> Result<(), String> {
    let keyword = category::keyword_for(&name).map_err(|e| e.to_string())?;
    queue::set_keyword(
        &app.store,
        &SystemClock,
        EmailId(email_id),
        keyword.as_str(),
        on,
    )
    .map_err(|e| queue_error(&e))?;
    app.wake_queue();
    Ok(())
}

/// What the follow-up menu chose, as the UI sends it: `{kind}` with
/// `today`, `tomorrow`, `thisWeek`, `nextWeek`, `noDate`, `complete` or
/// `clear`, or `{kind: "custom", due, remindAt}`.
#[derive(Deserialize, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FollowUpTargetDto {
    Today,
    Tomorrow,
    ThisWeek,
    NextWeek,
    NoDate,
    Custom {
        #[serde(default)]
        due: Option<String>,
        /// Seconds since the Unix epoch.
        #[serde(default, rename = "remindAt")]
        remind_at: Option<i64>,
    },
    Complete,
    Clear,
}

impl From<FollowUpTargetDto> for FollowUpTarget {
    fn from(t: FollowUpTargetDto) -> Self {
        match t {
            FollowUpTargetDto::Today => Self::Today,
            FollowUpTargetDto::Tomorrow => Self::Tomorrow,
            FollowUpTargetDto::ThisWeek => Self::ThisWeek,
            FollowUpTargetDto::NextWeek => Self::NextWeek,
            FollowUpTargetDto::NoDate => Self::NoDate,
            FollowUpTargetDto::Custom { due, remind_at } => Self::Custom { due, remind_at },
            FollowUpTargetDto::Complete => Self::Complete,
            FollowUpTargetDto::Clear => Self::Clear,
        }
    }
}

/// The user's day, from the UI's clock and zone.
#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DateContextDto {
    today: String,
    offset_minutes: i64,
    reminders: bool,
}

impl From<DateContextDto> for DateContext {
    fn from(c: DateContextDto) -> Self {
        Self {
            today: c.today,
            offset_minutes: c.offset_minutes,
            reminders: c.reminders,
        }
    }
}

/// Sets the follow-up of an email; each keyword change is queued.
#[tauri::command]
pub fn set_follow_up(
    app: AppState<'_>,
    email_id: i64,
    target: FollowUpTargetDto,
    context: DateContextDto,
) -> Result<(), String> {
    queue::set_follow_up(
        &app.store,
        &SystemClock,
        EmailId(email_id),
        &target.into(),
        &context.into(),
    )
    .map_err(|e| queue_error(&e))?;
    app.wake_queue();
    Ok(())
}

/// One category of the master list as the UI reads and writes it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CategoryDto {
    name: String,
    /// A colour of the calendar palette, 1 to 8.
    colour: u8,
}

/// Checks a master list: names trimmed, not empty, at most
/// [`category::MAX_NAME_CHARS`] characters, valid as keywords and unique
/// without regard to case; colours in the palette.
pub fn clean_list(list: Vec<CategoryDto>) -> Result<Vec<CategoryEntry>, String> {
    let mut out: Vec<CategoryEntry> = Vec::with_capacity(list.len());
    for c in list {
        let name = c.name.trim().to_owned();
        if name.chars().count() > category::MAX_NAME_CHARS {
            return Err(format!(
                "A category name can have at most {} characters.",
                category::MAX_NAME_CHARS
            ));
        }
        category::keyword_for(&name).map_err(|e| e.to_string())?;
        if out
            .iter()
            .any(|o| o.name.to_lowercase() == name.to_lowercase())
        {
            return Err(format!(
                "There is already a category named \u{201c}{name}\u{201d}."
            ));
        }
        if !(1..=category::PALETTE_SIZE).contains(&c.colour) {
            return Err("Choose one of the category colours.".into());
        }
        out.push(CategoryEntry {
            name,
            colour: c.colour,
        });
    }
    Ok(out)
}

/// The account's master list of categories on this device.
#[tauri::command]
pub fn get_category_list(app: AppState<'_>, account_id: i64) -> Vec<CategoryDto> {
    app.settings
        .get()
        .categories
        .get(&account_id.to_string())
        .map(|list| {
            list.iter()
                .map(|c| CategoryDto {
                    name: c.name.clone(),
                    colour: c.colour,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Replaces the account's master list. Mail keeps its categories; a name
/// removed from the list still shows on the messages that have it.
#[tauri::command]
pub fn set_category_list(
    app: AppState<'_>,
    account_id: i64,
    list: Vec<CategoryDto>,
) -> Result<(), String> {
    let list = clean_list(list)?;
    app.settings.update(|s| {
        if list.is_empty() {
            s.categories.remove(&account_id.to_string());
        } else {
            s.categories.insert(account_id.to_string(), list);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dto(name: &str, colour: u8) -> CategoryDto {
        CategoryDto {
            name: name.into(),
            colour,
        }
    }

    #[test]
    fn a_master_list_is_checked() {
        let list = clean_list(vec![dto(" Khách hàng ", 3), dto("Red", 1)]).unwrap();
        assert_eq!(list[0].name, "Khách hàng");
        assert!(clean_list(vec![dto("Red", 1), dto("RED", 2)]).is_err());
        assert!(clean_list(vec![dto(" ", 1)]).is_err());
        assert!(clean_list(vec![dto("Red", 9)]).is_err());
        assert!(clean_list(vec![dto(&"x".repeat(65), 1)]).is_err());
    }

    #[test]
    fn follow_up_choices_are_read_from_the_ui() {
        let t: FollowUpTargetDto = serde_json::from_str(r#"{"kind":"thisWeek"}"#).unwrap();
        assert_eq!(t, FollowUpTargetDto::ThisWeek);
        let t: FollowUpTargetDto =
            serde_json::from_str(r#"{"kind":"custom","due":"2026-12-01","remindAt":1800000000}"#)
                .unwrap();
        assert_eq!(
            FollowUpTarget::from(t),
            FollowUpTarget::Custom {
                due: Some("2026-12-01".into()),
                remind_at: Some(1_800_000_000)
            }
        );
    }
}
