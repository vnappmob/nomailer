//! Contact cards: the read view of a JSContact body and its search text.

use serde_json::{Map, Value};

use super::{ObjectIndex, text};

/// One email address of a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactEmail {
    pub key: String,
    pub address: String,
    /// JSContact contexts, for example `work` or `private`.
    pub contexts: Vec<String>,
}

/// One phone number of a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactPhone {
    pub key: String,
    pub number: String,
    /// JSContact features, for example `voice` or `mobile`.
    pub features: Vec<String>,
}

/// One postal address of a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactAddress {
    pub key: String,
    /// The address as one text: the `full` property, or the components
    /// joined by commas.
    pub text: String,
    pub contexts: Vec<String>,
}

/// A birthday, possibly without a year.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Birthday {
    pub day: u8,
    pub month: u8,
    pub year: Option<u16>,
}

/// What the UI shows of a card. Parsed from the effective body on every
/// read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContactView {
    pub uid: Option<String>,
    /// True for a group (`kind` `group`).
    pub is_group: bool,
    /// The full name, or one built from the name components, or the first
    /// email address.
    pub display_name: String,
    pub given_name: Option<String>,
    pub surname: Option<String>,
    pub emails: Vec<ContactEmail>,
    pub phones: Vec<ContactPhone>,
    pub organizations: Vec<String>,
    /// Job titles.
    pub titles: Vec<String>,
    pub addresses: Vec<ContactAddress>,
    pub birthday: Option<Birthday>,
    pub notes: Vec<String>,
    /// For a group, the `uid`s of its members.
    pub members: Vec<String>,
    /// The card's photo (card p4-22), if it has one the app may show.
    pub photo: Option<Photo>,
}

/// A contact photo from JSContact `media` (RFC 9553 section 2.6.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Photo {
    /// A `data:` URI of a raster image type the UI shows.
    Data(String),
    /// A blob of the account; shown once [`super::photos::fetch`] cached it.
    Blob {
        blob_id: String,
        media_type: Option<String>,
    },
}

/// Image types a photo may have; anything else (SVG among them) is not
/// shown.
pub const PHOTO_TYPES: &[&str] = &["image/png", "image/jpeg", "image/gif", "image/webp"];

/// The largest `data:` URI a photo set by the user may be, in bytes.
pub const MAX_PHOTO_URI: usize = 256 * 1024;

/// Whether `uri` is a base64 `data:` URI of one of [`PHOTO_TYPES`].
#[must_use]
pub fn is_photo_data_uri(uri: &str) -> bool {
    let Some(rest) = uri.strip_prefix("data:") else {
        return false;
    };
    let Some((head, _)) = rest.split_once(',') else {
        return false;
    };
    let Some(kind) = head.strip_suffix(";base64") else {
        return false;
    };
    PHOTO_TYPES.iter().any(|t| t.eq_ignore_ascii_case(kind))
}

/// The first `photo` entry of `media`, by key order, that the app may show.
/// A remote `uri` is never fetched (invariant 7), so it gives `None`.
#[must_use]
pub fn photo_of(body: &Map<String, Value>) -> Option<Photo> {
    let (_, entry) = entries(body, "media")
        .into_iter()
        .find(|(_, m)| text(m, "kind").is_some_and(|k| k.eq_ignore_ascii_case("photo")))?;
    let media_type = text(&entry, "mediaType").map(str::to_ascii_lowercase);
    if let Some(blob_id) = text(&entry, "blobId") {
        if media_type
            .as_deref()
            .is_some_and(|t| !PHOTO_TYPES.contains(&t))
        {
            return None;
        }
        return Some(Photo::Blob {
            blob_id: blob_id.to_owned(),
            media_type,
        });
    }
    let uri = text(&entry, "uri")?;
    is_photo_data_uri(uri).then(|| Photo::Data(uri.to_owned()))
}

/// What the contact form does to the photo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PhotoChange {
    #[default]
    Keep,
    /// A `data:` URI of one of [`PHOTO_TYPES`], at most [`MAX_PHOTO_URI`].
    Set(String),
    Remove,
}

fn keys_true(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter(|(_, v)| v.as_bool() == Some(true))
                .map(|(k, _)| k.clone())
                .collect()
        })
        .unwrap_or_default()
}

fn entries(body: &Map<String, Value>, key: &str) -> Vec<(String, Map<String, Value>)> {
    let mut list: Vec<(String, Map<String, Value>)> = body
        .get(key)
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_object()?.clone())))
                .collect()
        })
        .unwrap_or_default();
    list.sort_by(|a, b| a.0.cmp(&b.0));
    list
}

fn component(name: Option<&Map<String, Value>>, kind: &str) -> Option<String> {
    let parts: Vec<&str> = name?
        .get("components")?
        .as_array()?
        .iter()
        .filter(|c| c.get("kind").and_then(Value::as_str) == Some(kind))
        .filter_map(|c| c.get("value").and_then(Value::as_str))
        .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

fn birthday(body: &Map<String, Value>) -> Option<Birthday> {
    entries(body, "anniversaries")
        .into_iter()
        .find_map(|(_, a)| {
            if text(&a, "kind") != Some("birth") {
                return None;
            }
            let date = a.get("date")?.as_object()?;
            let number = |k: &str| date.get(k).and_then(Value::as_u64);
            Some(Birthday {
                day: u8::try_from(number("day")?).ok()?,
                month: u8::try_from(number("month")?).ok()?,
                year: number("year").and_then(|y| u16::try_from(y).ok()),
            })
        })
}

/// Reads the view of a card body.
#[must_use]
pub fn view(body: &Map<String, Value>) -> ContactView {
    let name = body.get("name").and_then(Value::as_object);
    let given_name = component(name, "given");
    let surname = component(name, "surname");
    let emails: Vec<ContactEmail> = entries(body, "emails")
        .into_iter()
        .filter_map(|(key, e)| {
            Some(ContactEmail {
                address: text(&e, "address")?.to_owned(),
                contexts: keys_true(e.get("contexts")),
                key,
            })
        })
        .collect();
    let built = match (&given_name, &surname) {
        (Some(g), Some(s)) => Some(format!("{g} {s}")),
        (Some(n), None) | (None, Some(n)) => Some(n.clone()),
        (None, None) => None,
    };
    let display_name = name
        .and_then(|n| text(n, "full"))
        .map(str::to_owned)
        .filter(|s| !s.trim().is_empty())
        .or(built)
        .or_else(|| emails.first().map(|e| e.address.clone()))
        .unwrap_or_default();
    ContactView {
        uid: text(body, "uid").map(str::to_owned),
        is_group: text(body, "kind") == Some("group"),
        display_name,
        given_name,
        surname,
        phones: entries(body, "phones")
            .into_iter()
            .filter_map(|(key, p)| {
                Some(ContactPhone {
                    number: text(&p, "number")?.to_owned(),
                    features: keys_true(p.get("features")),
                    key,
                })
            })
            .collect(),
        organizations: entries(body, "organizations")
            .into_iter()
            .filter_map(|(_, o)| text(&o, "name").map(str::to_owned))
            .collect(),
        titles: entries(body, "titles")
            .into_iter()
            .filter_map(|(_, t)| text(&t, "name").map(str::to_owned))
            .collect(),
        addresses: entries(body, "addresses")
            .into_iter()
            .filter_map(|(key, a)| {
                let joined = a
                    .get("components")
                    .and_then(Value::as_array)
                    .map(|c| {
                        c.iter()
                            .filter_map(|c| c.get("value").and_then(Value::as_str))
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .filter(|t| !t.is_empty());
                let text = text(&a, "full").map(str::to_owned).or(joined)?;
                Some(ContactAddress {
                    contexts: keys_true(a.get("contexts")),
                    key,
                    text,
                })
            })
            .collect(),
        birthday: birthday(body),
        notes: entries(body, "notes")
            .into_iter()
            .filter_map(|(_, n)| text(&n, "note").map(str::to_owned))
            .collect(),
        members: keys_true(body.get("members")),
        photo: photo_of(body),
        emails,
    }
}

/// The index of a card body: its display name and lower-case search text
/// of names, addresses and organizations.
#[must_use]
pub fn index(body: &Map<String, Value>) -> ObjectIndex {
    let v = view(body);
    let mut words = vec![v.display_name.clone()];
    words.extend(v.given_name.clone());
    words.extend(v.surname.clone());
    words.extend(v.emails.iter().map(|e| e.address.clone()));
    words.extend(v.organizations.iter().cloned());
    ObjectIndex {
        title: v.display_name,
        range_start: None,
        range_end: None,
        search_text: words.join(" ").to_lowercase(),
        participants: Vec::new(),
    }
}

// ---- editing -----------------------------------------------------------------

/// One email address, phone number or postal address entered by the user.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EntryInput {
    /// The key of the entry being edited, so properties the core does not
    /// model survive; `None` for a new entry.
    pub key: Option<String>,
    /// `work`, `home`, `mobile` (phones only) or `other`.
    pub label: String,
    pub value: String,
}

/// What the contact form edits.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContactInput {
    pub given: String,
    pub surname: String,
    pub title: String,
    pub organization: String,
    pub emails: Vec<EntryInput>,
    pub phones: Vec<EntryInput>,
    pub addresses: Vec<EntryInput>,
    pub birthday: Option<Birthday>,
    pub notes: String,
    /// The photo (card p4-22).
    pub photo: PhotoChange,
}

fn object(map: &Map<String, Value>, key: &str) -> Map<String, Value> {
    map.get(key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// The label of an entry as the form shows it.
#[must_use]
pub fn label_of(contexts: &[String], features: &[String]) -> &'static str {
    if features.iter().any(|f| f == "mobile") {
        "mobile"
    } else if contexts.iter().any(|c| c == "work") {
        "work"
    } else if contexts.iter().any(|c| c == "private" || c == "home") {
        "home"
    } else {
        "other"
    }
}

fn apply_label(entry: &mut Map<String, Value>, label: &str) {
    entry.remove("contexts");
    let mut features = object(entry, "features");
    if label == "mobile" {
        features.insert("mobile".into(), Value::Bool(true));
    } else {
        features.remove("mobile");
    }
    if features.is_empty() {
        entry.remove("features");
    } else {
        entry.insert("features".into(), Value::Object(features));
    }
    let context = match label {
        "work" => Some("work"),
        "home" => Some("private"),
        _ => None,
    };
    if let Some(c) = context {
        entry.insert("contexts".into(), serde_json::json!({ c: true }));
    }
}

/// Rebuilds the map `property` from the entries of the form. Entries keep
/// the properties they had, entries not in the form are dropped, empty
/// values are skipped.
fn set_entries(
    body: &mut Map<String, Value>,
    property: &str,
    prefix: &str,
    type_name: &str,
    value_key: &str,
    entries: &[EntryInput],
    with_label: bool,
) {
    let old = object(body, property);
    let mut out = Map::new();
    let mut next = 1;
    for e in entries {
        let value = e.value.trim();
        if value.is_empty() {
            continue;
        }
        let key = match &e.key {
            Some(k) if old.contains_key(k) && !out.contains_key(k) => k.clone(),
            _ => loop {
                let k = format!("{prefix}{next}");
                next += 1;
                if !old.contains_key(&k) && !out.contains_key(&k) {
                    break k;
                }
            },
        };
        let mut entry = old
            .get(&key)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        entry.insert("@type".into(), Value::String(type_name.into()));
        entry.insert(value_key.into(), Value::String(value.into()));
        if with_label {
            apply_label(&mut entry, &e.label);
        } else if !e.label.is_empty() {
            entry.remove("contexts");
            match e.label.as_str() {
                "work" => entry.insert("contexts".into(), serde_json::json!({"work": true})),
                "home" => entry.insert("contexts".into(), serde_json::json!({"private": true})),
                _ => None,
            };
        }
        out.insert(key, Value::Object(entry));
    }
    if out.is_empty() {
        body.remove(property);
    } else {
        body.insert(property.into(), Value::Object(out));
    }
}

/// Sets or clears the first entry of a map property that holds one text
/// (title, organization, note).
fn set_single(
    body: &mut Map<String, Value>,
    property: &str,
    key: &str,
    type_name: &str,
    field: &str,
    value: &str,
) {
    let mut map = object(body, property);
    let first = map.keys().min().cloned();
    let value = value.trim();
    if value.is_empty() {
        if let Some(k) = first {
            map.remove(&k);
        }
    } else {
        let k = first.unwrap_or_else(|| key.to_owned());
        let mut entry = object(&map, &k);
        entry.insert("@type".into(), Value::String(type_name.into()));
        entry.insert(field.into(), Value::String(value.into()));
        map.insert(k, Value::Object(entry));
    }
    if map.is_empty() {
        body.remove(property);
    } else {
        body.insert(property.into(), Value::Object(map));
    }
}

/// The card body that results from applying the form to `body` (an empty
/// map for a new card). Properties the form does not edit are kept.
///
/// # Errors
///
/// Fails when the form holds no name, organization or email address.
pub fn apply_input(
    body: &Map<String, Value>,
    input: &ContactInput,
) -> Result<Map<String, Value>, &'static str> {
    let given = input.given.trim();
    let surname = input.surname.trim();
    let has_email = input.emails.iter().any(|e| !e.value.trim().is_empty());
    if given.is_empty() && surname.is_empty() && input.organization.trim().is_empty() && !has_email
    {
        return Err("Enter a name, an organisation or an email address.");
    }
    let mut out = body.clone();
    out.entry("@type")
        .or_insert_with(|| Value::String("Card".into()));
    out.entry("version")
        .or_insert_with(|| Value::String("1.0".into()));
    out.entry("kind")
        .or_insert_with(|| Value::String("individual".into()));

    let mut name = object(&out, "name");
    let mut components: Vec<Value> = Vec::new();
    for (kind, value) in [("given", given), ("surname", surname)] {
        if !value.is_empty() {
            components.push(serde_json::json!({
                "@type": "NameComponent", "kind": kind, "value": value
            }));
        }
    }
    let others = name
        .get("components")
        .and_then(Value::as_array)
        .map(|c| {
            c.iter()
                .filter(|c| {
                    !matches!(
                        c.get("kind").and_then(Value::as_str),
                        Some("given" | "surname")
                    )
                })
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    components.extend(others);
    if components.is_empty() {
        name.remove("components");
        name.remove("full");
    } else {
        name.insert("@type".into(), Value::String("Name".into()));
        name.insert("components".into(), Value::Array(components));
        name.insert("isOrdered".into(), Value::Bool(true));
        let full = [given, surname]
            .iter()
            .filter(|p| !p.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        if full.is_empty() {
            name.remove("full");
        } else {
            name.insert("full".into(), Value::String(full));
        }
    }
    if name.is_empty() {
        out.remove("name");
    } else {
        out.insert("name".into(), Value::Object(name));
    }

    set_single(&mut out, "titles", "t1", "Title", "name", &input.title);
    set_single(
        &mut out,
        "organizations",
        "o1",
        "Organization",
        "name",
        &input.organization,
    );
    set_single(&mut out, "notes", "n1", "Note", "note", &input.notes);
    set_entries(
        &mut out,
        "emails",
        "e",
        "EmailAddress",
        "address",
        &input.emails,
        false,
    );
    set_entries(
        &mut out,
        "phones",
        "p",
        "Phone",
        "number",
        &input.phones,
        true,
    );
    set_entries(
        &mut out,
        "addresses",
        "a",
        "Address",
        "full",
        &input.addresses,
        false,
    );

    let mut anniversaries = object(&out, "anniversaries");
    let birth_key = anniversaries
        .iter()
        .find(|(_, a)| a.get("kind").and_then(Value::as_str) == Some("birth"))
        .map(|(k, _)| k.clone());
    match input.birthday {
        Some(b) => {
            let k = birth_key.unwrap_or_else(|| "b1".into());
            let mut entry = object(&anniversaries, &k);
            let mut date = serde_json::json!({
                "@type": "PartialDate", "month": b.month, "day": b.day
            });
            if let (Some(y), Some(d)) = (b.year, date.as_object_mut()) {
                d.insert("year".into(), Value::from(y));
            }
            entry.insert("@type".into(), Value::String("Anniversary".into()));
            entry.insert("kind".into(), Value::String("birth".into()));
            entry.insert("date".into(), date);
            anniversaries.insert(k, Value::Object(entry));
        }
        None => {
            if let Some(k) = birth_key {
                anniversaries.remove(&k);
            }
        }
    }
    if anniversaries.is_empty() {
        out.remove("anniversaries");
    } else {
        out.insert("anniversaries".into(), Value::Object(anniversaries));
    }
    apply_photo(&mut out, &input.photo)?;
    Ok(out)
}

/// Replaces or removes the `photo` entries of `media`; other media stay.
fn apply_photo(out: &mut Map<String, Value>, change: &PhotoChange) -> Result<(), &'static str> {
    let uri = match change {
        PhotoChange::Keep => return Ok(()),
        PhotoChange::Remove => None,
        PhotoChange::Set(uri) => {
            if !is_photo_data_uri(uri) {
                return Err("Choose a PNG, JPEG, GIF or WebP picture.");
            }
            if uri.len() > MAX_PHOTO_URI {
                return Err("The picture is too large. Choose a smaller one.");
            }
            Some(uri)
        }
    };
    let mut media = object(out, "media");
    media.retain(|_, m| {
        !m.get("kind")
            .and_then(Value::as_str)
            .is_some_and(|k| k.eq_ignore_ascii_case("photo"))
    });
    if let Some(uri) = uri {
        let media_type = uri
            .trim_start_matches("data:")
            .split(';')
            .next()
            .unwrap_or("image/jpeg")
            .to_ascii_lowercase();
        let mut key = "photo".to_owned();
        let mut n = 1;
        while media.contains_key(&key) {
            n += 1;
            key = format!("photo{n}");
        }
        media.insert(
            key,
            serde_json::json!({
                "@type": "Media", "kind": "photo", "uri": uri, "mediaType": media_type
            }),
        );
    }
    if media.is_empty() {
        out.remove("media");
    } else {
        out.insert("media".into(), Value::Object(media));
    }
    Ok(())
}

/// The body of a new contact group.
#[must_use]
pub fn group_body(name: &str) -> Map<String, Value> {
    let mut body = Map::new();
    body.insert("@type".into(), Value::String("Card".into()));
    body.insert("version".into(), Value::String("1.0".into()));
    body.insert("kind".into(), Value::String("group".into()));
    body.insert(
        "name".into(),
        serde_json::json!({"@type": "Name", "full": name.trim()}),
    );
    body
}

/// `body` with the group renamed.
#[must_use]
pub fn rename_group(body: &Map<String, Value>, name: &str) -> Map<String, Value> {
    let mut out = body.clone();
    let mut n = object(&out, "name");
    n.insert("full".into(), Value::String(name.trim().to_owned()));
    out.insert("name".into(), Value::Object(n));
    out
}

/// `body` with exactly these members (by `uid`).
#[must_use]
pub fn set_members(body: &Map<String, Value>, uids: &[String]) -> Map<String, Value> {
    let mut out = body.clone();
    let members: Map<String, Value> = uids
        .iter()
        .map(|u| (u.clone(), Value::Bool(true)))
        .collect();
    out.insert("members".into(), Value::Object(members));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn photos_are_read_from_media_and_never_from_remote_uris() {
        let blob = map(json!({"media": {
            "a": {"@type": "Media", "kind": "logo", "uri": "data:image/png;base64,AA=="},
            "p1": {"@type": "Media", "kind": "photo", "blobId": "B1", "mediaType": "image/png"}
        }}));
        assert_eq!(
            photo_of(&blob),
            Some(Photo::Blob {
                blob_id: "B1".into(),
                media_type: Some("image/png".into())
            })
        );
        let data =
            map(json!({"media": {"p": {"kind": "photo", "uri": "data:image/jpeg;base64,/9j/"}}}));
        assert_eq!(
            photo_of(&data),
            Some(Photo::Data("data:image/jpeg;base64,/9j/".into()))
        );
        let remote = map(
            json!({"media": {"p": {"kind": "photo", "uri": "https://tracker.example.net/p.jpg"}}}),
        );
        assert_eq!(photo_of(&remote), None);
        let svg = map(
            json!({"media": {"p": {"kind": "photo", "uri": "data:image/svg+xml;base64,PHN2Zz4="}}}),
        );
        assert_eq!(photo_of(&svg), None);
        let svg_blob = map(
            json!({"media": {"p": {"kind": "photo", "blobId": "B", "mediaType": "image/svg+xml"}}}),
        );
        assert_eq!(photo_of(&svg_blob), None);
        assert_eq!(view(&blob).photo, photo_of(&blob));
    }

    #[test]
    fn the_form_sets_replaces_and_removes_the_photo() {
        let body = map(json!({"@type": "Card", "name": {"full": "Carol"},
            "media": {"logo": {"kind": "logo", "uri": "data:image/png;base64,AA=="},
                      "p1": {"kind": "photo", "blobId": "OLD"}}}));
        let mut input = ContactInput {
            given: "Carol".into(),
            ..ContactInput::default()
        };
        // Keep leaves media alone.
        let kept = apply_input(&body, &input).unwrap();
        assert_eq!(kept["media"], body["media"]);
        input.photo = PhotoChange::Set("data:image/jpeg;base64,/9j/4AAQ".into());
        let set = apply_input(&body, &input).unwrap();
        let media = set["media"].as_object().unwrap();
        assert_eq!(media.len(), 2, "the logo stays, the old photo goes");
        assert_eq!(media["photo"]["uri"], "data:image/jpeg;base64,/9j/4AAQ");
        assert_eq!(media["photo"]["mediaType"], "image/jpeg");
        assert_eq!(media["photo"]["@type"], "Media");
        input.photo = PhotoChange::Remove;
        let removed = apply_input(&set, &input).unwrap();
        assert_eq!(removed["media"].as_object().unwrap().len(), 1);
        let only_photo =
            map(json!({"name": {"full": "C"}, "media": {"p": {"kind": "photo", "blobId": "X"}}}));
        assert!(
            apply_input(&only_photo, &input)
                .unwrap()
                .get("media")
                .is_none()
        );
        input.photo = PhotoChange::Set("https://example.net/p.png".into());
        assert!(apply_input(&body, &input).is_err());
        input.photo = PhotoChange::Set(format!(
            "data:image/png;base64,{}",
            "A".repeat(MAX_PHOTO_URI)
        ));
        assert!(apply_input(&body, &input).is_err());
    }

    #[test]
    fn reads_a_card_as_the_reference_server_returns_it() {
        let card = map(json!({
            "@type": "Card", "version": "1.0", "kind": "individual",
            "name": {"full": "Carol Example", "components": [
                {"kind": "given", "value": "Carol", "@type": "NameComponent"},
                {"kind": "surname", "value": "Example", "@type": "NameComponent"}],
                "isOrdered": true, "@type": "Name"},
            "emails": {"e1": {"address": "carol@example.test", "contexts": {"work": true}, "@type": "EmailAddress"}},
            "phones": {"t1": {"number": "+1-555-0100", "features": {"voice": true}, "@type": "Phone"}},
            "organizations": {"o1": {"name": "Example Org", "@type": "Organization"}},
            "notes": {"n1": {"note": "Synthetic contact", "@type": "Note"}}
        }));
        let v = view(&card);
        assert_eq!(v.display_name, "Carol Example");
        assert_eq!(v.given_name.as_deref(), Some("Carol"));
        assert_eq!(v.emails[0].address, "carol@example.test");
        assert_eq!(v.emails[0].contexts, ["work"]);
        assert_eq!(v.phones[0].features, ["voice"]);
        assert_eq!(v.organizations, ["Example Org"]);
        assert!(!v.is_group);
        let idx = index(&card);
        assert_eq!(idx.title, "Carol Example");
        assert!(idx.search_text.contains("carol@example.test"));
        assert!(idx.search_text.contains("example org"));
    }

    #[test]
    fn groups_and_name_fallbacks() {
        let group = map(json!({"kind": "group", "name": {"full": "Team"},
                               "members": {"urn:uuid:1": true, "urn:uuid:2": true}}));
        let v = view(&group);
        assert!(v.is_group);
        assert_eq!(v.members.len(), 2);
        let only_email = map(json!({"emails": {"e1": {"address": "dan@example.test"}}}));
        assert_eq!(view(&only_email).display_name, "dan@example.test");
        let components =
            map(json!({"name": {"components": [{"kind": "surname", "value": "Sample"}]}}));
        assert_eq!(view(&components).display_name, "Sample");
    }

    #[test]
    fn form_edits_keep_unknown_properties_and_rewrite_known_ones() {
        let card = map(json!({
            "@type": "Card", "version": "1.0", "kind": "individual", "uid": "u",
            "name": {"full": "Carol Example", "components": [
                {"kind": "given", "value": "Carol"}, {"kind": "surname", "value": "Example"}]},
            "emails": {"e1": {"address": "carol@example.test", "contexts": {"work": true}, "pref": 1}},
            "phones": {"t1": {"number": "1", "features": {"voice": true}}},
            "organizations": {"o1": {"name": "Old Org"}},
            "nicknames": {"n": {"name": "CE"}}
        }));
        let input = ContactInput {
            given: "Carla".into(),
            surname: "Example".into(),
            title: "Buyer".into(),
            organization: String::new(),
            emails: vec![
                EntryInput {
                    key: Some("e1".into()),
                    label: "home".into(),
                    value: "carla@example.test".into(),
                },
                EntryInput {
                    key: None,
                    label: "work".into(),
                    value: "c@work.example.test".into(),
                },
                EntryInput {
                    key: None,
                    label: "work".into(),
                    value: "  ".into(),
                },
            ],
            phones: vec![EntryInput {
                key: Some("t1".into()),
                label: "mobile".into(),
                value: "+1-555-0101".into(),
            }],
            addresses: vec![EntryInput {
                key: None,
                label: "work".into(),
                value: "1 Example Street".into(),
            }],
            birthday: Some(Birthday {
                day: 14,
                month: 3,
                year: None,
            }),
            notes: "n".into(),
            photo: Default::default(),
        };
        let out = apply_input(&card, &input).unwrap();
        let v = view(&out);
        assert_eq!(v.display_name, "Carla Example");
        assert_eq!(v.titles, ["Buyer"]);
        assert!(v.organizations.is_empty());
        assert_eq!(v.emails.len(), 2);
        assert_eq!(v.emails[0].address, "carla@example.test");
        assert_eq!(label_of(&v.emails[0].contexts, &[]), "home");
        assert_eq!(out["emails"]["e1"]["pref"], 1, "unmodelled property kept");
        assert_eq!(label_of(&[], &v.phones[0].features), "mobile");
        assert!(v.phones[0].features.contains(&"voice".to_owned()));
        assert_eq!(v.addresses[0].text, "1 Example Street");
        assert_eq!(
            v.birthday,
            Some(Birthday {
                day: 14,
                month: 3,
                year: None
            })
        );
        assert_eq!(v.notes, ["n"]);
        assert!(out.contains_key("nicknames"));
        assert_eq!(out["uid"], "u");
    }

    #[test]
    fn form_needs_something_and_clears_what_is_emptied() {
        assert!(apply_input(&Map::new(), &ContactInput::default()).is_err());
        let only_mail = ContactInput {
            emails: vec![EntryInput {
                key: None,
                label: "other".into(),
                value: "x@example.test".into(),
            }],
            ..ContactInput::default()
        };
        let out = apply_input(&Map::new(), &only_mail).unwrap();
        assert_eq!(view(&out).display_name, "x@example.test");
        assert!(!out.contains_key("name"));
        assert_eq!(out["kind"], "individual");
    }

    #[test]
    fn groups_are_built_renamed_and_filled() {
        let g = group_body(" Team ");
        assert!(view(&g).is_group);
        assert_eq!(view(&g).display_name, "Team");
        let g = set_members(&rename_group(&g, "Crew"), &["urn:uuid:1".into()]);
        assert_eq!(view(&g).display_name, "Crew");
        assert_eq!(view(&g).members, ["urn:uuid:1"]);
    }
}
