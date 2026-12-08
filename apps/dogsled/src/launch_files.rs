//! Request-scoped input files. Only a complete, verified directory is published.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::hosts::{Fleet, Host};
use crate::ledger::Ledger;
use crate::transfer::{
    delivery::{Attachment, MAX_ATTACHMENT_BYTES, attachment_names, check_attachment_size},
    peer,
};

const MANIFEST: &str = ".dogsled-manifest.json";
const VERSION: u32 = 1;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    request: String,
    files: Vec<Attachment>,
    /// A lead retains these files for the lifetime of its thread, not a job's lifetime.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    lead_images: bool,
}

impl Manifest {
    fn valid(&self, id: &str) -> bool {
        self.version == VERSION
            && self.request == id
            && !self.files.is_empty()
            && self
                .files
                .iter()
                .all(|file| valid_name(&file.name) && file.bytes <= MAX_ATTACHMENT_BYTES)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Stored {
    request: String,
}

fn valid_name(name: &str) -> bool {
    !matches!(name, MANIFEST | ".git")
        && !name.contains('\0')
        && Path::new(name).file_name().is_some_and(|part| part == name)
}

fn optional_metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn lead_images(ledger: &Ledger) -> Ledger {
    ledger.child("lead-images")
}

pub(crate) fn path(ledger: &Ledger, id: &str) -> PathBuf {
    ledger.dir.join("launches").join(format!("{id}.files"))
}

pub(crate) fn directory(ledger: &Ledger, id: &str) -> Result<Option<PathBuf>> {
    crate::jobs::validate_id(id)?;
    let path = path(ledger, id);
    match optional_metadata(&path)? {
        None => Ok(None),
        Some(metadata) if metadata.is_dir() => Ok(Some(std::path::absolute(path)?)),
        Some(_) => Err(Error::Invalid(format!(
            "{} is not a directory",
            path.display()
        ))),
    }
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    // Do not follow a symlink or block on a FIFO if the source changed after preflight.
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(Error::Invalid(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    check_attachment_size(path, metadata.len())?;
    let mut bytes = Vec::new();
    file.take(MAX_ATTACHMENT_BYTES + 1)
        .read_to_end(&mut bytes)?;
    check_attachment_size(path, bytes.len() as u64)?;
    Ok(bytes)
}

/// Snapshot and validate the inputs before making the request or writing to state.
pub(crate) struct Inputs(Vec<(Attachment, Vec<u8>)>);

impl Inputs {
    pub(crate) fn read(paths: &[PathBuf]) -> Result<Self> {
        Self::read_with(paths, |_, _| Ok(()))
    }

    pub(crate) fn read_with(
        paths: &[PathBuf],
        mut check: impl FnMut(&str, &[u8]) -> Result<()>,
    ) -> Result<Self> {
        if paths.is_empty() {
            return Ok(Self(Vec::new()));
        }
        let names = attachment_names(paths)?;
        let mut files = Vec::new();
        for (path, name) in paths.iter().zip(names) {
            if !valid_name(&name) {
                return Err(Error::Invalid(format!("reserved launch file name {name}")));
            }
            let bytes = read_file(path)?;
            check(&name, &bytes)?;
            files.push((
                Attachment {
                    name,
                    bytes: bytes.len() as u64,
                    sha256: peer::hash(&bytes),
                },
                bytes,
            ));
        }
        Ok(Self(files))
    }

    pub(crate) fn store(self, ledger: &Ledger, id: &str) -> Result<()> {
        self.store_as(ledger, id, false)
    }

    pub(crate) fn store_lead_images(self, ledger: &Ledger, id: &str) -> Result<()> {
        self.store_as(ledger, id, true)
    }

    fn store_as(self, ledger: &Ledger, id: &str, lead_images: bool) -> Result<()> {
        if self.0.is_empty() {
            return Ok(());
        }
        let (files, bytes): (Vec<_>, Vec<_>) = self.0.into_iter().unzip();
        let manifest = Manifest {
            version: VERSION,
            request: id.into(),
            files,
            lead_images,
        };
        let header = serde_json::to_vec(&manifest)?;
        if !peer::header_fits(&header) {
            return Err(Error::Invalid(
                "too many launch files for one manifest".into(),
            ));
        }
        store(
            ledger,
            id,
            &manifest,
            &header,
            bytes.iter().map(Vec::as_slice),
        )
    }
}

fn store<'a>(
    ledger: &Ledger,
    id: &str,
    manifest: &Manifest,
    header: &[u8],
    bytes: impl Iterator<Item = &'a [u8]>,
) -> Result<()> {
    let image_store;
    let ledger = if manifest.lead_images {
        image_store = lead_images(ledger);
        &image_store
    } else {
        ledger
    };
    ledger.child("launches").with_lock(id, || {
        if let Some(dir) = directory(ledger, id)? {
            if read_file(&dir.join(MANIFEST))? == header {
                return Ok(());
            }
            return Err(Error::Invalid(format!(
                "launch files conflict for request {id}"
            )));
        }
        let destination = path(ledger, id);
        let staged = destination.with_file_name(format!(".{}.files.tmp", crate::ledger::new_id()));
        DirBuilder::new().mode(0o700).create(&staged)?;
        let result = (|| {
            for (file, bytes) in manifest.files.iter().zip(bytes) {
                write_new(&staged.join(&file.name), bytes)?;
            }
            // Preserve the exact header bytes so a different envelope cannot replay.
            write_new(&staged.join(MANIFEST), header)?;
            fs::rename(&staged, &destination)
        })();
        if result.is_err()
            && let Err(error) = fs::remove_dir_all(&staged)
        {
            eprintln!("dogsled: cannot remove staged launch files: {error}");
        }
        Ok(result?)
    })
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // Exact names can still collide on a case-insensitive filesystem.
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(bytes)
}

pub(crate) fn receive(ledger: &Ledger, id: &str, input: &[u8]) -> Result<Stored> {
    crate::jobs::validate_id(id)?;
    let invalid = || Error::Invalid("invalid launch files envelope".into());
    let (header, body) = peer::split_envelope(input).ok_or_else(invalid)?;
    let manifest: Manifest = serde_json::from_slice(header).map_err(|_| invalid())?;
    if !manifest.valid(id) {
        return Err(invalid());
    }
    let bytes = peer::checked_parts(&manifest.files, body).ok_or_else(invalid)?;
    store(ledger, id, &manifest, header, bytes.into_iter())?;
    Ok(Stored { request: id.into() })
}

fn missing_files(id: &str) -> Error {
    Error::Invalid(format!("missing launch files for {id}"))
}

fn read_manifest(dir: &Path, id: &str) -> Result<(Vec<u8>, Manifest)> {
    let header = read_file(&dir.join(MANIFEST))?;
    let manifest: Manifest = serde_json::from_slice(&header)?;
    if !manifest.valid(id) || !peer::header_fits(&header) {
        return Err(Error::Invalid(format!(
            "invalid launch files manifest for {id}"
        )));
    }
    Ok((header, manifest))
}

/// Resolve the receiving host's directory only if every required file matches the
/// manifest and passes the caller's content check.
pub(crate) fn verified_directory(
    ledger: &Ledger,
    id: &str,
    names: &[&str],
    mut check: impl FnMut(&str, &[u8]) -> Result<()>,
) -> Result<PathBuf> {
    let dir = directory(ledger, id)?.ok_or_else(|| missing_files(id))?;
    let (_, manifest) = read_manifest(&dir, id)?;
    if manifest
        .files
        .iter()
        .map(|file| file.name.as_str())
        .ne(names.iter().copied())
    {
        return Err(Error::Invalid(format!(
            "launch file names do not match request {id}"
        )));
    }
    for file in &manifest.files {
        check(&file.name, &read_part(&dir, file)?)?;
    }
    Ok(dir)
}

fn read_part(dir: &Path, file: &Attachment) -> Result<Vec<u8>> {
    let bytes = read_file(&dir.join(&file.name))?;
    if bytes.len() as u64 != file.bytes || peer::hash(&bytes) != file.sha256 {
        return Err(Error::Invalid(format!("launch file {} changed", file.name)));
    }
    Ok(bytes)
}

pub(crate) fn envelope(ledger: &Ledger, id: &str) -> Result<Option<Vec<u8>>> {
    let Some(dir) = directory(ledger, id)? else {
        return Ok(None);
    };
    let (header, manifest) = read_manifest(&dir, id)?;
    let mut body = Vec::new();
    for file in &manifest.files {
        body.extend(read_part(&dir, file)?);
    }
    Ok(Some(peer::pack(&header, &body)))
}

/// Send the same stored envelope on each attempt. Dispatch can proceed only on a matching ACK.
pub(crate) fn push(fleet: &Fleet<'_>, host: &Host, id: &str) -> Result<()> {
    if let Some(envelope) = envelope(fleet.ledger, id)? {
        send(fleet, host, id, &envelope)?;
    }
    Ok(())
}

pub(crate) fn push_lead_images(fleet: &Fleet<'_>, host: &Host, id: &str) -> Result<()> {
    let envelope = envelope(&lead_images(fleet.ledger), id)?.ok_or_else(|| missing_files(id))?;
    send(fleet, host, id, &envelope)
}

fn send(fleet: &Fleet<'_>, host: &Host, id: &str, envelope: &[u8]) -> Result<()> {
    let args = [
        "launch-files-put".into(),
        "--request".into(),
        id.into(),
        "--input".into(),
        "-".into(),
    ];
    let timeout = fleet
        .shell
        .budget()
        .with_limit("ssh", crate::budget::SETUP_LIMIT)?;
    let ssh = fleet.remote_argv(host, &args);
    let output = match fleet
        .shell
        .run_input_bounded("ssh", &ssh, envelope, timeout)
    {
        Err(Error::Io(error)) if error.kind() == io::ErrorKind::BrokenPipe => {
            // An old peer can exit while SSH still writes a large envelope. An empty
            // input cannot store anything, but lets us recover the parser's refusal.
            if fleet
                .shell
                .run_bounded("ssh", &ssh, timeout)
                .is_ok_and(|out| older_peer(&out))
            {
                return Err(unsupported(host));
            }
            return Err(error.into());
        }
        result => result?,
    };
    if older_peer(&output) {
        return Err(unsupported(host));
    }
    if output.ok()
        && serde_json::from_str::<Stored>(&output.stdout).is_ok_and(|stored| stored.request == id)
    {
        return Ok(());
    }
    Err(Error::Invalid(format!(
        "{} did not acknowledge launch files for {id}",
        host.label
    )))
}

fn older_peer(output: &crate::shell::Output) -> bool {
    output.status == i32::from(crate::error::EXIT_ERROR)
        && output
            .stderr
            .lines()
            .any(|line| line == "error: unrecognized subcommand 'launch-files-put'")
}

fn unsupported(host: &Host) -> Error {
    Error::Invalid(format!(
        "{} runs an older dogsled without launch file support; the launch did not start",
        host.label
    ))
}
