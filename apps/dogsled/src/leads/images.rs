//! Snapshot portal-owned images and resolve their paths only on the execution host.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use crate::error::{Error, Result};
use crate::launch_files::{self, Inputs};
use crate::ledger::Ledger;
use crate::web::attachments::{attachments, image_extension, valid_attachment_name};
use crate::web_store::attachments as records;

fn unique_names(names: &[String]) -> Vec<&str> {
    let mut seen = BTreeSet::new();
    names
        .iter()
        .map(String::as_str)
        .filter(|name| seen.insert(*name))
        .collect()
}

fn check_image(name: &str, bytes: &[u8]) -> Result<()> {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    if valid_attachment_name(name)
        && let Some(detected) = image_extension(bytes)
        && extension == Some(detected)
    {
        return Ok(());
    }
    Err(Error::Invalid(format!(
        "lead attachment {name} is not a valid image"
    )))
}

pub(super) fn read(ledger: &Ledger, names: &[String]) -> Result<Inputs> {
    if names.is_empty() {
        return Inputs::read(&[]);
    }
    let names = unique_names(names);
    if names.iter().any(|name| !valid_attachment_name(name)) {
        return Err(Error::Invalid(
            "lead attachments must use uploaded image names".into(),
        ));
    }
    let folder = attachments(ledger);
    let (paths, sizes): (Vec<_>, Vec<_>) = crate::store::read(ledger, |tx| {
        names
            .iter()
            .map(|name| {
                let path = folder.join(name);
                let attachment = records::attachment(tx, name)?
                    .filter(|record| Path::new(&record.path) == path.as_path())
                    .ok_or_else(|| {
                        Error::Invalid(format!("lead attachment {name} was not uploaded here"))
                    })?;
                Ok((path, attachment.size))
            })
            .collect::<Result<Vec<_>>>()
    })?
    .into_iter()
    .unzip();
    let mut sizes = sizes.into_iter();
    Inputs::read_with(&paths, |name, bytes| {
        if sizes.next() != Some(bytes.len() as u64) {
            return Err(Error::Invalid(format!(
                "lead attachment {name} changed after upload"
            )));
        }
        check_image(name, bytes)
    })
    .map_err(|error| match error {
        Error::Io(_) => Error::Invalid("a lead attachment could not be read".into()),
        other => other,
    })
}

pub(super) fn prompt(ledger: &Ledger, id: &str, text: &str, names: &[String]) -> Result<String> {
    if names.is_empty() {
        return Ok(text.into());
    }
    launch_files::verified_directory(
        &launch_files::lead_images(ledger),
        id,
        &unique_names(names),
        check_image,
    )?;
    recorded_prompt(ledger, id, text, names)
}

/// A finished ingress replays the recorded intent even after its files expire.
/// Computing its expected prompt does not access files named by the request.
pub(super) fn recorded_prompt(
    ledger: &Ledger,
    id: &str,
    text: &str,
    names: &[String],
) -> Result<String> {
    if names.is_empty() {
        return Ok(text.into());
    }
    if !names.iter().all(|name| valid_attachment_name(name)) {
        return Err(Error::Invalid("invalid lead image name".into()));
    }
    let path = std::path::absolute(launch_files::path(&launch_files::lead_images(ledger), id))?;
    let dir = path
        .to_str()
        .filter(|path| !path.chars().any(char::is_control))
        .ok_or_else(|| {
            Error::Invalid("lead image paths cannot be represented in the prompt".into())
        })?;
    let mut prompt = text.to_owned();
    prompt.push_str("\n\nReference images:");
    for name in names {
        let _ = write!(prompt, "\n- {dir}/{name}");
    }
    Ok(prompt)
}

/// The receiving host can have files before it has a lead row (lost file ACK).
/// Only examine the lead-image namespace; a job has different retention rules.
/// Keep open leads and unclaimed starts, even when their files are old.
pub(crate) fn expire(ledger: &Ledger, now: u64) -> Result<()> {
    let images = launch_files::lead_images(ledger);
    let root = images.child("launches");
    let entries = match std::fs::read_dir(&root.dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let cutoff = now.saturating_sub(crate::jobs::RECORD_KEEP_MS);
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(id) = name.to_str().and_then(|s| s.strip_suffix(".files")) else {
            continue;
        };
        if crate::jobs::validate_id(id).is_err() || !entry.file_type()?.is_dir() {
            continue;
        }
        let modified = entry
            .metadata()?
            .modified()?
            .duration_since(std::time::UNIX_EPOCH);
        if !modified.is_ok_and(|age| age.as_millis() < u128::from(cutoff)) {
            continue;
        }
        let Some(_ingress) = ledger.child("lead-ingress").try_lock(id)? else {
            continue;
        };
        let Some(_snapshot) = root.try_lock(id)? else {
            continue;
        };
        let retained: bool = crate::store::read(ledger, |tx| {
            Ok(tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM lead_requests WHERE id = ?1 AND
               (state IN ('accepted', 'dispatching') OR updated_ms >= ?2))
             OR EXISTS(SELECT 1 FROM leads WHERE id = ?1 AND
               ((closed_ms IS NULL AND (pane IS NOT NULL OR error IS NULL))
                 OR COALESCE(closed_ms, updated_ms) >= ?2))",
                rusqlite::params![id, crate::rows::integer(cutoff)?],
                |row| row.get(0),
            )?)
        })?;
        if !retained && !crate::launch::remove_files(&images, id)? {
            eprintln!("dogsled: retaining unexpected files for lead {id}");
        }
    }
    Ok(())
}
