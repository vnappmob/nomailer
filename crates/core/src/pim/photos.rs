//! Contact photos (card p4-22). The reference server keeps a photo as a
//! blob even when it was written as a `data:` URI, so photos are downloaded
//! after each contacts sync and kept in the store, where the UI reads them
//! (invariant 1). See "Contact photos" in the architecture document.

use std::collections::{BTreeMap, BTreeSet};

use crate::backend::pim::{PimBackend, PimKind};
use crate::model::AccountId;
use crate::shell::persistence::StoreError;

use super::PimStore;
use super::contact::{Photo, photo_of};
use super::store::BlobPurpose;

/// At most this many photos are downloaded in one sync.
pub const MAX_PER_SYNC: usize = 200;

/// A photo larger than this is not kept, in bytes.
pub const MAX_PHOTO_BYTES: usize = 512 * 1024;

/// What [`fetch`] did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Fetched {
    pub downloaded: usize,
    pub failed: usize,
    pub removed: usize,
}

/// Downloads the photos of the account's cards that are not cached yet and
/// removes cached photos no card refers to. A failed or oversized download
/// is skipped (and tried again next time); only a store failure is an
/// error.
///
/// # Errors
///
/// Fails if the store fails.
pub async fn fetch<B: PimBackend, S: PimStore>(
    backend: &mut B,
    store: &S,
    account: AccountId,
) -> Result<Fetched, StoreError> {
    let mut report = Fetched::default();
    if !backend
        .pim_capabilities(PimKind::Contacts)
        .is_some_and(|c| c.blobs)
    {
        return Ok(report);
    }
    let mut wanted: BTreeMap<String, String> = BTreeMap::new();
    for object in store.objects(account, PimKind::Contacts, None)? {
        if object.deleted {
            continue;
        }
        // The server's body: a photo set locally is shown from its own
        // `data:` URI until the server answers.
        let Some(server) = &object.server else {
            continue;
        };
        if let Some(Photo::Blob {
            blob_id,
            media_type,
        }) = photo_of(server)
        {
            wanted.insert(blob_id, media_type.unwrap_or_else(|| "image/jpeg".into()));
        }
    }
    let cached: BTreeSet<String> = store
        .pim_blob_remote_ids(account, BlobPurpose::Photo)?
        .into_iter()
        .collect();
    let stale: Vec<String> = cached
        .iter()
        .filter(|id| !wanted.contains_key(*id))
        .cloned()
        .collect();
    if !stale.is_empty() {
        store.remove_pim_blobs(account, BlobPurpose::Photo, &stale)?;
        report.removed = stale.len();
    }
    for (blob_id, media_type) in wanted
        .iter()
        .filter(|(id, _)| !cached.contains(*id))
        .take(MAX_PER_SYNC)
    {
        match backend
            .download_blob(PimKind::Contacts, blob_id, media_type)
            .await
        {
            Ok(data) if !data.is_empty() && data.len() <= MAX_PHOTO_BYTES => {
                store.add_pim_blob(
                    account,
                    BlobPurpose::Photo,
                    Some(blob_id),
                    media_type,
                    &data,
                    // The core has no clock here; the time is informational.
                    0,
                )?;
                report.downloaded += 1;
            }
            _ => report.failed += 1,
        }
    }
    Ok(report)
}

/// The photo of a card body as a `data:` URI for the UI: the card's own URI,
/// or the cached bytes of its blob; `None` when there is no photo or it is
/// not cached yet.
///
/// # Errors
///
/// Fails if the store fails.
pub fn data_uri<S: PimStore>(
    store: &S,
    account: AccountId,
    photo: Option<&Photo>,
) -> Result<Option<String>, StoreError> {
    Ok(match photo {
        None => None,
        Some(Photo::Data(uri)) => Some(uri.clone()),
        Some(Photo::Blob { blob_id, .. }) => store
            .pim_blob_by_remote(account, blob_id)?
            .filter(|b| super::contact::PHOTO_TYPES.contains(&b.content_type.as_str()))
            .map(|b| {
                format!(
                    "data:{};base64,{}",
                    b.content_type,
                    crate::mime::base64(&b.data)
                )
            }),
    })
}

/// For each of `addresses` (compared without regard to case) that a stored
/// card of one of `accounts` lists, that card's photo as a `data:` URI. An
/// address without a card, or whose card has no photo the store holds, is
/// left out. Reads only the store (invariant 1).
///
/// # Errors
///
/// Fails if the store fails.
pub fn for_addresses<S: PimStore>(
    store: &S,
    accounts: &[AccountId],
    addresses: &[String],
) -> Result<BTreeMap<String, String>, StoreError> {
    let mut out = BTreeMap::new();
    for address in addresses {
        let wanted = address.trim().to_lowercase();
        if wanted.is_empty() || out.contains_key(&wanted) {
            continue;
        }
        'accounts: for account in accounts {
            for object in store.search_contacts(*account, std::slice::from_ref(&wanted), 20)? {
                let view = super::contact::view(&object.effective());
                if !view
                    .emails
                    .iter()
                    .any(|e| e.address.trim().eq_ignore_ascii_case(&wanted))
                {
                    continue;
                }
                if let Some(uri) = data_uri(store, *account, view.photo.as_ref())? {
                    out.insert(wanted.clone(), uri);
                    break 'accounts;
                }
            }
        }
    }
    Ok(out)
}
