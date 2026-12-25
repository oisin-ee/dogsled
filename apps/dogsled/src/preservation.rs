//! Local, non-destructive recovery snapshots. No recovery ref is pushed or expired here.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::shell::{Output, Shell};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("recovery refused: {0}")]
    Refused(#[from] Refusal),
    #[error(transparent)]
    Git(#[from] crate::error::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("the index contains unmerged entries")]
    ConflictedIndex,
    #[error("dirty submodule: {0}")]
    DirtySubmodule(PathBuf),
    #[error("nested repository: {0}")]
    NestedRepository(PathBuf),
    #[error("unreadable path: {0}")]
    UnreadablePath(PathBuf),
    #[error("Git cannot store this file type: {0}")]
    UnsupportedFileType(PathBuf),
    #[error("path cannot be transported byte-exactly: {0:?}")]
    UnsupportedPath(Vec<u8>),
    #[error("recovery ref already exists: {0}")]
    RefConflict(String),
    #[error("the live checkout changed during preservation")]
    CheckoutChanged,
    #[error("snapshot verification failed")]
    VerificationFailed,
    #[error("Git is redirected outside the requested checkout")]
    Redirected,
    #[error("destination exists or its identity changed: {0}")]
    Destination(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Head {
    Branch { name: String, commit: String },
    Detached { commit: String },
    Unborn { branch: String },
}

impl Head {
    pub(crate) fn commit(&self) -> Option<&str> {
        match self {
            Self::Branch { commit, .. } | Self::Detached { commit } => Some(commit),
            Self::Unborn { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub id: String,
    pub ref_name: String,
    pub commit: String,
    pub head: Head,
    pub index_tree: String,
    pub worktree_tree: String,
    /// Working-tree blobs contain raw, unfiltered bytes. Restore without smudge filters.
    pub raw_worktree_bytes: bool,
    pub created_ms: u64,
    /// Ignored files stay in the live checkout and are explicitly excluded.
    pub ignored_files_captured: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<RecoveryContext>,
}

/// Recovery meaning lives in the pinned commit, independently of item retention.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryContext {
    pub operation: String,
    pub pane: String,
    pub terminal: Option<String>,
    pub item: Option<String>,
    pub request: Option<String>,
    pub checkout: crate::cleanup::Tree,
    pub mode: CloseMode,
    pub predecessors: Vec<String>,
    pub owner: Option<CloseRequest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CloseMode {
    Owner,
    StoppedOrphan {
        episode: crate::close::StoppedOrphan,
    },
}

/// The host's saved resource result. This never constitutes a task result or merge proof.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recovery {
    pub host: String,
    pub repository: String,
    pub id: String,
    pub pinned_oid: String,
    pub predecessors: Vec<String>,
    pub operation: String,
    pub item: Option<String>,
}

impl Recovery {
    pub fn summary(&self) -> String {
        format!("saved (recovery {})", self.id)
    }
}

/// Stable origin identity used to replay a host close after a lost reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloseRequest {
    pub item: String,
    pub created_ms: u64,
    pub owner_pane: String,
    pub owner_session: Option<String>,
    pub host: String,
}

impl CloseRequest {
    pub fn of(item: &crate::items::Item) -> Self {
        Self {
            item: item.id.clone(),
            created_ms: item.created_ms,
            owner_pane: item.owner_pane.clone(),
            owner_session: item.owner_session.clone(),
            host: item.host.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloseExpectation {
    pub pane: String,
    pub terminal: Option<String>,
    pub request: Option<CloseRequest>,
    pub launch: Option<String>,
    pub owners: Vec<CloseRequest>,
    pub tree: crate::cleanup::Tree,
    pub mode: CloseMode,
    pub caller: crate::close::Caller,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Intent,
    Captured,
    TeardownEntered,
    TeardownComplete,
    FinalCaptured,
    Normalizing,
    Normalized,
    Removed,
    Finished,
}

/// The blocker prefix of a teardown that ran and exited with a failure.
pub const TEARDOWN_FAILED: &str = "failed teardown: ";

/// The blocker prefix of an interrupted teardown that the owner asked to run again.
const TEARDOWN_RERUN: &str = "teardown rerun requested: ";

/// The blocker prefix of a resumed close that failed after its teardown.
const LAST_ATTEMPT_FAILED: &str = "last close attempt failed: ";

/// Kept by this store, not item retention. Incomplete operations must never expire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Operation {
    /// The original store key stays stable when an origin request is adopted.
    #[serde(skip)]
    pub(crate) key: String,
    pub id: String,
    pub expectation: CloseExpectation,
    pub initial_id: String,
    pub successor_id: Option<String>,
    pub initial: Option<Snapshot>,
    pub latest: Option<Snapshot>,
    pub stage: Stage,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stage_started_ms: BTreeMap<Stage, u64>,
    pub blocker: Option<String>,
    pub result: Option<crate::close::Closed>,
}

fn operation_key(pane: &str, request: Option<&CloseRequest>) -> Result<String> {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(serde_json::to_vec(&(pane, request))?);
    let key = digest.iter().fold(String::new(), |mut key, byte| {
        let _ = write!(key, "{byte:02x}");
        key
    });
    Ok(key)
}

pub fn operation(
    ledger: &crate::ledger::Ledger,
    pane: &str,
    request: Option<&CloseRequest>,
) -> crate::error::Result<Option<Operation>> {
    let key = operation_key(pane, request).map_err(close_error)?;
    if let Some(saved) = read_operation(ledger, &key)? {
        if saved.expectation.request.as_ref() != request {
            return Err(saved.refusal("preservation close request changed"));
        }
        return Ok(Some(saved));
    }
    let Some(request) = request else {
        return Ok(None);
    };
    let key = operation_key(pane, None).map_err(close_error)?;
    Ok(read_operation(ledger, &key)?
        .filter(|saved| saved.expectation.pane == pane && saved.accepts_request(Some(request))))
}

fn read_operation(
    ledger: &crate::ledger::Ledger,
    key: &str,
) -> crate::error::Result<Option<Operation>> {
    Ok(crate::host_store::operations(ledger)?
        .remove(key)
        .map(|mut saved| {
            saved.key = key.into();
            saved
        }))
}

pub fn operations(ledger: &crate::ledger::Ledger) -> crate::error::Result<Vec<Operation>> {
    Ok(crate::host_store::operations(ledger)?
        .into_iter()
        .map(|(key, mut operation)| {
            operation.key = key;
            operation
        })
        .collect())
}

pub fn pending_for(
    ledger: &crate::ledger::Ledger,
    tree: &crate::cleanup::Tree,
) -> crate::error::Result<Vec<Operation>> {
    Ok(operations(ledger)?
        .into_iter()
        .filter(|operation| pending_at(operation, tree))
        .collect())
}

/// Whether `operation` is unfinished for the checkout at `tree`.
pub fn pending_at(operation: &Operation, tree: &crate::cleanup::Tree) -> bool {
    !matches!(operation.stage, Stage::Removed | Stage::Finished)
        && crate::worktree::same(&operation.expectation.tree.path, &tree.path)
}

pub fn hold(
    ledger: &crate::ledger::Ledger,
    tree: &crate::cleanup::Tree,
) -> crate::error::Result<Option<String>> {
    Ok(pending_for(ledger, tree)?.first().map(|operation| {
        operation
            .refusal(format!(
                "unfinished preservation operation; checkout retained; {} resumes it; once pane {} is gone, the next sweep withdraws it unless the checkout holds unsaved work",
                operation.resume_command(),
                operation.expectation.pane
            ))
            .to_string()
    }))
}

fn close_error(error: Error) -> crate::error::Error {
    match error {
        Error::Git(error) => error,
        other => crate::error::Error::Invalid(other.to_string()),
    }
}

impl Operation {
    fn accepts_request(&self, request: Option<&CloseRequest>) -> bool {
        self.expectation.request.as_ref() == request
            || (self.expectation.request.is_none()
                && !matches!(self.stage, Stage::Removed | Stage::Finished)
                && request.is_some_and(|request| {
                    self.expectation.launch.as_deref() == Some(request.item.as_str())
                }))
    }

    /// Only a request naming this exact launch can bind a requestless operation.
    pub(crate) fn matches_expectation(&self, expectation: &CloseExpectation) -> bool {
        if !self.accepts_request(expectation.request.as_ref()) {
            return false;
        }
        let mut adopted = self.expectation.clone();
        adopted.request.clone_from(&expectation.request);
        adopted == *expectation
    }

    pub fn begin(
        ledger: &crate::ledger::Ledger,
        expectation: CloseExpectation,
    ) -> crate::error::Result<Self> {
        // This close's own operation first, so a changed close hears what changed.
        let saved = operation(ledger, &expectation.pane, expectation.request.as_ref())?;
        if let Some(saved) = saved
            .as_ref()
            .filter(|saved| !saved.matches_expectation(&expectation))
        {
            return Err(saved.refusal(format_args!(
                "refuse: preservation close expectation changed ({}) since this close began, so nothing was closed; {} from the original caller {} resumes it, or withdraws it once pane {} is gone{}",
                saved.changed(&expectation).join(", "),
                saved.resume_command(),
                saved.expectation.caller.pane.as_deref().unwrap_or("outside Herdr"),
                saved.expectation.pane,
                saved.last_failure(),
            )));
        }
        if let Some(other) = pending_for(ledger, &expectation.tree)?
            .into_iter()
            .find(|operation| !operation.matches_expectation(&expectation))
        {
            // Only the close that started the other operation can finish it: name that close.
            return Err(other.refusal(format_args!(
                "refuse: an unfinished preservation operation of pane {pane} owns this checkout, so nothing was closed; finish its close with {command}{failure}",
                pane = other.expectation.pane,
                command = other.resume_command(),
                failure = other.last_failure(),
            )));
        }
        if let Some(mut saved) = saved {
            if saved.expectation.request != expectation.request {
                saved.expectation.request = expectation.request;
                saved.save(ledger)?;
            }
            return Ok(saved);
        }
        let operation = Self {
            key: operation_key(&expectation.pane, expectation.request.as_ref())
                .map_err(close_error)?,
            id: random_id().map_err(close_error)?,
            expectation,
            initial_id: random_id().map_err(close_error)?,
            successor_id: None,
            initial: None,
            latest: None,
            stage: Stage::Intent,
            stage_started_ms: [(Stage::Intent, crate::ledger::now_ms())].into(),
            blocker: None,
            result: None,
        };
        operation.save(ledger)?;
        Ok(operation)
    }

    pub fn save(&self, ledger: &crate::ledger::Ledger) -> crate::error::Result<()> {
        crate::store::write(ledger, |tx| {
            let mut operations = crate::host_store::operations_rows(tx)?;
            operations.insert(self.key.clone(), self.clone());
            crate::host_store::replace_operations(tx, &operations)
        })
    }

    /// Teardown never ran, so the live checkout still holds the original content.
    pub(crate) fn untouched(&self) -> bool {
        self.stage < Stage::TeardownEntered
    }

    /// End this operation without a close result. Its recovery refs stay pinned. Only the
    /// same operation at the same stage is withdrawn, so a concurrent close keeps its record.
    pub fn withdraw(&self, ledger: &crate::ledger::Ledger) -> crate::error::Result<()> {
        crate::store::write(ledger, |tx| {
            let mut operations = crate::host_store::operations_rows(tx)?;
            if operations
                .get(&self.key)
                .is_none_or(|saved| saved.id != self.id || saved.stage != self.stage)
            {
                return Err(self.refusal("preservation operation changed; nothing was withdrawn"));
            }
            operations.remove(&self.key);
            crate::host_store::replace_operations(tx, &operations)
        })
    }

    pub fn advance(
        &mut self,
        ledger: &crate::ledger::Ledger,
        stage: Stage,
    ) -> crate::error::Result<()> {
        self.stage = stage;
        self.stage_started_ms.insert(stage, crate::ledger::now_ms());
        self.save(ledger)
    }

    pub fn refusal(&self, reason: impl std::fmt::Display) -> crate::error::Error {
        let id = self
            .latest
            .as_ref()
            .or(self.initial.as_ref())
            .map_or(self.initial_id.as_str(), |s| s.id.as_str());
        let stage = self
            .stage_started_ms
            .get(&self.stage)
            .map_or_else(String::new, |started| {
                let age = crate::watchdog::age(crate::ledger::now_ms().saturating_sub(*started));
                format!("; stage {:?} started {age} ago", self.stage)
            });
        crate::error::Error::Invalid(format!(
            "{reason}; recovery {id}; operation {}{stage}; live content {}; inspect it with dogsled recovery show {} --repo {}",
            self.id,
            self.live_content(),
            crate::shell::quote(id),
            crate::shell::quote(&self.expectation.tree.repo)
        ))
    }

    /// The parts of a new close that differ from the close that began this operation.
    fn changed(&self, expectation: &CloseExpectation) -> Vec<&'static str> {
        let saved = &self.expectation;
        [
            (saved.terminal != expectation.terminal, "pane terminal"),
            (!self.accepts_request(expectation.request.as_ref()), "item"),
            (saved.launch != expectation.launch, "launch"),
            (saved.owners != expectation.owners, "owners"),
            (saved.tree != expectation.tree, "checkout"),
            (saved.mode != expectation.mode, "close mode"),
            (saved.caller != expectation.caller, "caller"),
        ]
        .into_iter()
        .filter_map(|(changed, part)| changed.then_some(part))
        .collect()
    }

    /// The close that resumes this operation. An operation for an item accepts only a close
    /// that carries the item's request, and only its owner's host records the item. A close
    /// of a vanished pane withdraws the operation and keeps its recovery.
    fn resume_command(&self) -> String {
        match &self.expectation.request {
            Some(request) => format!(
                "`dogsled close {}` on the host of its owner {}",
                crate::shell::quote(&request.item),
                request.owner_pane
            ),
            None => format!(
                "`dogsled close {}` on this host",
                crate::shell::quote(&self.expectation.pane)
            ),
        }
    }

    /// A close resumed from another host carries no reason back: its peer error text is
    /// redacted. So the host that ran it keeps the failure, and every refusal that sends a
    /// caller to resume the close names it there. Teardown keeps its own blocker.
    pub fn record_failure(
        &mut self,
        ledger: &crate::ledger::Ledger,
        error: &crate::error::Error,
    ) -> crate::error::Result<()> {
        if self.stage == Stage::TeardownEntered {
            return Ok(());
        }
        self.blocker = Some(format!("{LAST_ATTEMPT_FAILED}{error}"));
        self.save(ledger)
    }

    fn last_failure(&self) -> String {
        self.blocker
            .as_deref()
            .filter(|blocker| blocker.starts_with(LAST_ATTEMPT_FAILED))
            .map_or_else(String::new, |blocker| {
                format!("; {blocker}; fix its cause, then run that close again")
            })
    }

    fn live_content(&self) -> &'static str {
        match self.stage {
            Stage::Intent | Stage::Captured => "original",
            Stage::TeardownEntered => "unknown after entering teardown",
            Stage::TeardownComplete | Stage::FinalCaptured => "post-teardown, not normalized",
            Stage::Normalizing => "possibly partially normalized",
            Stage::Normalized => "normalized; recovery pinned",
            Stage::Removed | Stage::Finished => "removed",
        }
    }

    /// The entered teardown can run again: it exited with a failure, so its outcome is
    /// known, or the owner asked to run it again after an unknown outcome.
    fn teardown_rerunnable(&self) -> bool {
        self.stage == Stage::TeardownEntered
            && self.blocker.as_deref().is_some_and(|blocker| {
                blocker.starts_with(TEARDOWN_FAILED) || blocker.starts_with(TEARDOWN_RERUN)
            })
    }

    /// The owner inspected the checkout after an interrupted teardown and asks close to
    /// run it again. Close still runs it only when the checkout matches its initial capture.
    pub fn request_teardown_rerun(
        &mut self,
        ledger: &crate::ledger::Ledger,
    ) -> crate::error::Result<()> {
        if self.stage != Stage::TeardownEntered || self.teardown_rerunnable() {
            return Ok(());
        }
        self.blocker = Some(format!(
            "{TEARDOWN_RERUN}the outcome was unknown; the owner asked to run it again"
        ));
        self.save(ledger)
    }

    pub fn check_retry(&self, mode: &CloseMode) -> crate::error::Result<()> {
        if &self.expectation.mode != mode {
            return Err(self.refusal("close mode or stopped episode changed"));
        }
        self.check_teardown()
    }

    pub fn check_teardown(&self) -> crate::error::Result<()> {
        // A teardown that exited with a failure has a known outcome: it runs again, after the
        // live checkout matches the initial capture once more. An interrupted one never does.
        if self.stage == Stage::TeardownEntered && !self.teardown_rerunnable() {
            return Err(self.refusal(
                self.blocker
                    .as_deref()
                    .unwrap_or(
                        "unknown teardown outcome; hook will not be rerun automatically; after inspection, `close --rerun-teardown` runs it again",
                    ),
            ));
        }
        // An interrupted normalization resumes: `VerifiedRemoval::resume` proves that each
        // live path holds its captured entry, its HEAD entry, or nothing.
        Ok(())
    }

    fn context(&self, predecessors: Vec<String>) -> RecoveryContext {
        // Adoption binds the operation without changing its immutable capture context.
        if let Some(context) = self
            .initial
            .as_ref()
            .and_then(|saved| saved.context.as_ref())
        {
            let mut context = context.clone();
            context.predecessors = predecessors;
            return context;
        }
        RecoveryContext {
            operation: self.id.clone(),
            pane: self.expectation.pane.clone(),
            terminal: self.expectation.terminal.clone(),
            item: self
                .expectation
                .request
                .as_ref()
                .map(|r| r.item.clone())
                .or_else(|| self.expectation.owners.first().map(|r| r.item.clone())),
            request: self.expectation.launch.clone(),
            checkout: self.expectation.tree.clone(),
            mode: self.expectation.mode.clone(),
            predecessors,
            owner: self
                .expectation
                .request
                .clone()
                .or_else(|| self.expectation.owners.first().cloned()),
        }
    }

    /// A crash after pin is recovered by reading that exact reserved ref, never rewriting it.
    fn capture_reserved(
        &self,
        shell: &dyn Shell,
        checkout: &Path,
        id: &str,
        predecessors: Vec<String>,
    ) -> Result<Snapshot> {
        let name = reference(id)?;
        let context = self.context(predecessors);
        let exists = git(
            shell,
            checkout,
            None,
            &["show-ref", "--verify", "--quiet", &name],
        )?;
        if exists.ok() {
            let saved = show(shell, checkout, id)?;
            if saved.context.as_ref() != Some(&context) {
                return Err(Refusal::VerificationFailed.into());
            }
            // `show` has just proved the archive.
            unchanged(shell, checkout, &saved)?;
            Ok(saved)
        } else if exists.status == 1 {
            capture(shell, checkout, id, Some(context))
        } else {
            Err(Refusal::VerificationFailed.into())
        }
    }

    pub fn capture_initial(
        &mut self,
        shell: &dyn Shell,
        ledger: &crate::ledger::Ledger,
    ) -> crate::error::Result<()> {
        crate::work::launch_test_barrier("PRESERVATION_INTENT")?;
        if self.stage != Stage::Intent {
            return Ok(());
        }
        let saved = self
            .capture_reserved(
                shell,
                Path::new(&self.expectation.tree.path),
                &self.initial_id,
                Vec::new(),
            )
            .map_err(|e| self.refusal(e))?;
        self.initial = Some(saved.clone());
        self.latest = Some(saved);
        self.advance(ledger, Stage::Captured)
    }

    pub fn capture_final(
        &mut self,
        shell: &dyn Shell,
        ledger: &crate::ledger::Ledger,
    ) -> crate::error::Result<()> {
        if self.stage != Stage::TeardownComplete {
            return Ok(());
        }
        let checkout = Path::new(&self.expectation.tree.path);
        let previous = self
            .initial
            .as_ref()
            .ok_or_else(|| self.refusal("missing initial snapshot"))?;
        match unchanged(shell, checkout, previous) {
            Ok(()) => (),
            Err(Error::Refused(Refusal::VerificationFailed | Refusal::CheckoutChanged)) => {
                if self.successor_id.is_none() {
                    self.successor_id = Some(random_id().map_err(close_error)?);
                    self.save(ledger)?;
                }
                let id = self
                    .successor_id
                    .as_deref()
                    .ok_or_else(|| self.refusal("missing successor identity"))?;
                self.latest = Some(
                    self.capture_reserved(shell, checkout, id, vec![self.initial_id.clone()])
                        .map_err(|e| self.refusal(e))?,
                );
            }
            Err(error) => return Err(self.refusal(error)),
        }
        self.advance(ledger, Stage::FinalCaptured)
    }

    pub fn recovery(&self) -> crate::error::Result<Recovery> {
        let saved = self
            .latest
            .as_ref()
            .ok_or_else(|| self.refusal("missing verified recovery"))?;
        Ok(Recovery {
            host: self
                .expectation
                .request
                .as_ref()
                .map_or(crate::hosts::LOCAL, |r| r.host.as_str())
                .into(),
            repository: self.expectation.tree.repo.clone(),
            id: saved.id.clone(),
            pinned_oid: saved.commit.clone(),
            predecessors: (saved.id != self.initial_id)
                .then(|| self.initial_id.clone())
                .into_iter()
                .collect(),
            operation: self.id.clone(),
            item: self
                .expectation
                .request
                .as_ref()
                .map(|r| r.item.clone())
                .or_else(|| self.expectation.owners.first().map(|r| r.item.clone())),
        })
    }

    pub fn finish(
        &mut self,
        ledger: &crate::ledger::Ledger,
        closed: &crate::close::Closed,
    ) -> crate::error::Result<()> {
        self.result = Some(closed.clone());
        self.advance(ledger, Stage::Finished)
    }
}

/// The commit message is the durable record; both trees are reachable through parents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    id: String,
    ref_name: String,
    head: Head,
    index_tree: String,
    worktree_tree: String,
    raw_worktree_bytes: bool,
    created_ms: u64,
    ignored_files_captured: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    context: Option<RecoveryContext>,
}

impl Snapshot {
    fn record(&self) -> Record {
        Record {
            id: self.id.clone(),
            ref_name: self.ref_name.clone(),
            head: self.head.clone(),
            index_tree: self.index_tree.clone(),
            worktree_tree: self.worktree_tree.clone(),
            raw_worktree_bytes: self.raw_worktree_bytes,
            created_ms: self.created_ms,
            ignored_files_captured: self.ignored_files_captured,
            context: self.context.clone(),
        }
    }
}

/// Owns all disposable indexes, outside the checkout. The live index is never opened for writing.
#[derive(Debug)]
struct Scratch(crate::temporary::Directory);

impl Scratch {
    fn new() -> Result<Self> {
        Ok(Self(crate::temporary::Directory::new()?))
    }
}

fn random_id() -> Result<String> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    }))
}

/// Environment changes belong to the child only, never to this multithreaded process.
fn git(shell: &dyn Shell, checkout: &Path, index: Option<&Path>, args: &[&str]) -> Result<Output> {
    git_input(shell, checkout, index, args, None)
}

fn git_input(
    shell: &dyn Shell,
    checkout: &Path,
    index: Option<&Path>,
    args: &[&str],
    input: Option<&[u8]>,
) -> Result<Output> {
    let words = git_words(checkout, index, args)?;
    Ok(if let Some(input) = input {
        shell.run_input_bounded("env", &words, input, shell.budget().remaining("git")?)?
    } else {
        shell.run("env", &words)?
    })
}

pub(crate) fn git_words(
    checkout: &Path,
    index: Option<&Path>,
    args: &[&str],
) -> Result<Vec<String>> {
    // Hooks export repository-local routing. The explicit checkout, not the caller's
    // repository or index, owns every Git operation in this module.
    let mut words = Vec::new();
    for key in crate::shell::GIT_LOCAL_ENV
        .iter()
        .copied()
        .chain(["GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM"])
    {
        words.extend(["-u".into(), key.into()]);
    }
    for (key, _) in std::env::vars_os() {
        if key.as_encoded_bytes().starts_with(b"GIT_CONFIG_") {
            words.extend(["-u".into(), key.to_string_lossy().into_owned()]);
        }
    }
    words.push("GIT_OPTIONAL_LOCKS=0".into());
    words.push("GIT_NO_REPLACE_OBJECTS=1".into());
    if let Some(index) = index {
        let index = index
            .to_str()
            .ok_or_else(|| Refusal::UnsupportedPath(index.as_os_str().as_bytes().to_vec()))?;
        words.push(format!("GIT_INDEX_FILE={index}"));
    }
    words.extend([
        "git".into(),
        "-C".into(),
        checkout
            .to_str()
            .ok_or_else(|| Refusal::UnsupportedPath(checkout.as_os_str().as_bytes().to_vec()))?
            .into(),
        "-c".into(),
        "core.fsmonitor=false".into(),
    ]);
    words.extend(args.iter().map(ToString::to_string));
    Ok(words)
}

/// Preservation must read every byte it preserves and has no size policy of its own, so its Git
/// reads are uncapped. The detail codec bound (`crate::shell::OUTPUT_LIMIT`) does not apply here.
const READ_LIMIT: usize = usize::MAX;

pub(crate) fn raw(shell: &dyn Shell, repo: &Path, args: &[&str]) -> Result<Vec<u8>> {
    raw_input(shell, repo, args, None)
}

fn raw_input(
    shell: &dyn Shell,
    repo: &Path,
    args: &[&str],
    input: Option<&[u8]>,
) -> Result<Vec<u8>> {
    let words = git_words(repo, None, args)?;
    let budget = shell.budget().remaining("git")?;
    let out = match input {
        Some(input) => shell.run_input_bytes_bounded("env", &words, input, budget, READ_LIMIT)?,
        None => shell.run_bytes_bounded("env", &words, budget, READ_LIMIT)?,
    };
    if out.status != 0 {
        return Err(crate::error::Error::Command {
            program: "git".into(),
            args: args.join(" "),
            status: out.status.to_string(),
            stderr: out.stderr,
        }
        .into());
    }
    Ok(out.stdout)
}

fn checked(
    shell: &dyn Shell,
    checkout: &Path,
    index: Option<&Path>,
    args: &[&str],
) -> Result<String> {
    let out = git(shell, checkout, index, args)?;
    if !out.ok() {
        return Err(crate::error::Error::Command {
            program: "git".into(),
            args: args.join(" "),
            status: out.status.to_string(),
            stderr: out.stderr,
        }
        .into());
    }
    Ok(out.stdout)
}

fn head(shell: &dyn Shell, checkout: &Path) -> Result<Head> {
    let branch = git(shell, checkout, None, &["symbolic-ref", "-q", "HEAD"])?;
    let commit = git(shell, checkout, None, &["rev-parse", "--verify", "HEAD"])?;
    if branch.ok() {
        let name = branch.stdout.trim().to_owned();
        if commit.ok() {
            Ok(Head::Branch {
                name,
                commit: commit.stdout.trim().into(),
            })
        } else {
            // Only a genuinely absent branch is unborn; broken refs must fail closed.
            let exists = git(
                shell,
                checkout,
                None,
                &["show-ref", "--verify", "--quiet", &name],
            )?;
            if exists.status != 1 {
                return Err(Refusal::VerificationFailed.into());
            }
            Ok(Head::Unborn { branch: name })
        }
    } else if branch.status == 1 && commit.ok() {
        Ok(Head::Detached {
            commit: commit.stdout.trim().into(),
        })
    } else {
        Err(Refusal::VerificationFailed.into())
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Observation {
    head: Head,
    status: String,
    index: Option<Vec<u8>>,
}

fn observe(shell: &dyn Shell, checkout: &Path) -> Result<Observation> {
    let index_path = checked(
        shell,
        checkout,
        None,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
    )?;
    let index = match fs::read(index_path.trim()) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err(Refusal::UnreadablePath(PathBuf::from(index_path.trim())).into()),
    };
    Ok(Observation {
        head: head(shell, checkout)?,
        status: checked(
            shell,
            checkout,
            None,
            &[
                "-c",
                "core.quotePath=true",
                "status",
                "--porcelain=v1",
                "--untracked-files=all",
                "--ignore-submodules=none",
            ],
        )?,
        index,
    })
}

/// Raw trees captured without creating a ref or changing the live index.
#[derive(Debug)]
pub(crate) struct Trees {
    pub(crate) head: Head,
    pub(crate) index_tree: String,
    pub(crate) worktree_tree: String,
}

pub(crate) fn trees(shell: &dyn Shell, checkout: &Path) -> Result<Trees> {
    observed_trees(shell, checkout, None)
}

/// With `rules`, the live worktree tree is listed against that tree, and each of its
/// `.gitignore` files that is missing from the checkout still applies.
fn observed_trees(shell: &dyn Shell, checkout: &Path, rules: Option<&str>) -> Result<Trees> {
    preflight(shell, checkout)?;
    let before = observe(shell, checkout)?;
    let scratch = Scratch::new()?;
    let index_tree = index_tree(shell, checkout, &scratch, before.index.as_deref())?;
    let worktree_tree = worktree_tree(
        shell,
        checkout,
        &scratch,
        rules.unwrap_or(&index_tree),
        rules.is_some(),
    )?;
    if before != observe(shell, checkout)? {
        return Err(Refusal::CheckoutChanged.into());
    }
    Ok(Trees {
        head: before.head,
        index_tree,
        worktree_tree,
    })
}

fn index_tree(
    shell: &dyn Shell,
    checkout: &Path,
    scratch: &Scratch,
    bytes: Option<&[u8]>,
) -> Result<String> {
    let index = scratch.0.join("staged");
    if let Some(bytes) = bytes {
        fs::write(&index, bytes)?;
    } else {
        checked(shell, checkout, Some(&index), &["read-tree", "--empty"])?;
    }
    Ok(checked(shell, checkout, Some(&index), &["write-tree"])?
        .trim()
        .into())
}

/// Decode Git's core.quotePath=true output without passing filenames through UTF-8.
fn unquote_path(quoted: &str) -> Result<Vec<u8>> {
    let bytes = quoted.as_bytes();
    let unsupported = || Refusal::UnsupportedPath(bytes.to_vec());
    if !bytes.is_ascii() || bytes.contains(&0) {
        return Err(unsupported().into());
    }
    if !bytes.starts_with(b"\"") {
        return Ok(bytes.to_vec());
    }
    let escaped = bytes
        .strip_prefix(b"\"")
        .and_then(|bytes| bytes.strip_suffix(b"\""))
        .ok_or_else(unsupported)?;
    let mut decoded = Vec::new();
    let mut offset = 0;
    while offset < escaped.len() {
        let byte = escaped[offset];
        offset += 1;
        if byte != b'\\' {
            if byte == b'"' {
                return Err(unsupported().into());
            }
            decoded.push(byte);
            continue;
        }
        let byte = *escaped.get(offset).ok_or_else(unsupported)?;
        offset += 1;
        decoded.push(match byte {
            b'a' => 7,
            b'b' => 8,
            b't' => b'\t',
            b'n' => b'\n',
            b'v' => 11,
            b'f' => 12,
            b'r' => b'\r',
            b'"' | b'\\' => byte,
            b'0'..=b'3' => {
                let rest = escaped.get(offset..offset + 2).ok_or_else(unsupported)?;
                if !rest.iter().all(|digit| matches!(digit, b'0'..=b'7')) {
                    return Err(unsupported().into());
                }
                offset += 2;
                (byte - b'0') * 64 + (rest[0] - b'0') * 8 + (rest[1] - b'0')
            }
            _ => return Err(unsupported().into()),
        });
    }
    if decoded.contains(&0) {
        return Err(unsupported().into());
    }
    Ok(decoded)
}

fn removed_path(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

/// Never traverse a replaced directory, particularly a symlink out of the checkout.
fn worktree_metadata(checkout: &Path, path: &Path) -> Result<Option<fs::Metadata>> {
    let mut ancestor = checkout.to_path_buf();
    if let Some(parent) = path.parent() {
        for component in parent.components() {
            ancestor.push(component);
            match fs::symlink_metadata(&ancestor) {
                Ok(meta) if meta.is_dir() => {}
                Ok(_) => return Ok(None),
                Err(error) if removed_path(&error) => return Ok(None),
                Err(error) => return Err(error.into()),
            }
        }
    }
    match fs::symlink_metadata(checkout.join(path)) {
        Ok(meta) => Ok(Some(meta)),
        Err(error) if removed_path(&error) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// An interrupted normalization removes `.gitignore` files with the rest of the snapshot.
/// Git reads a missing `.gitignore` from the index only when its entry is skip-worktree, so
/// mark those entries in `index`: the files they ignore then stay ignored.
fn keep_missing_ignores(shell: &dyn Shell, checkout: &Path, index: &Path) -> Result<()> {
    let missing = checked(
        shell,
        checkout,
        Some(index),
        &[
            "-c",
            "core.quotePath=true",
            "ls-files",
            "--deleted",
            "--",
            ":(glob)**/.gitignore",
        ],
    )?;
    if missing.is_empty() {
        return Ok(());
    }
    let args = ["update-index", "--skip-worktree", "--stdin"];
    let out = git_input(
        shell,
        checkout,
        Some(index),
        &args,
        Some(missing.as_bytes()),
    )?;
    crate::shell::checked("git", &args.map(String::from), out)?;
    Ok(())
}

/// The scratch index that the live checkout is listed against: `staged`, and with
/// `missing_ignores_apply`, its `.gitignore` files that the checkout lacks.
fn working_index(
    shell: &dyn Shell,
    checkout: &Path,
    scratch: &Scratch,
    staged: &str,
    missing_ignores_apply: bool,
) -> Result<std::path::PathBuf> {
    let index = scratch.0.join("working");
    checked(
        shell,
        checkout,
        Some(&index),
        &["-c", "core.sparseCheckout=false", "read-tree", staged],
    )?;
    if missing_ignores_apply {
        keep_missing_ignores(shell, checkout, &index)?;
    }
    Ok(index)
}

fn worktree_tree(
    shell: &dyn Shell,
    checkout: &Path,
    scratch: &Scratch,
    staged: &str,
    missing_ignores_apply: bool,
) -> Result<String> {
    let index = working_index(shell, checkout, scratch, staged, missing_ignores_apply)?;
    let paths = checked(
        shell,
        checkout,
        Some(&index),
        &[
            "-c",
            "core.quotePath=true",
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    )?;
    let mut removals = String::new();
    let mut entries = String::new();
    // Regular files are hashed together below: one Git process, not one per file.
    let mut files: Vec<(&str, &str)> = Vec::new();
    for quoted in paths.lines().filter(|path| !path.is_empty()) {
        let bytes = unquote_path(quoted)?;
        let path = Path::new(std::ffi::OsStr::from_bytes(&bytes));
        let absolute = checkout.join(path);
        let meta = worktree_metadata(checkout, path)?;
        let Some(meta) = meta else {
            let _ = writeln!(removals, "0 {}\t{quoted}", "0".repeat(staged.len()));
            continue;
        };
        if meta.is_dir() {
            // Keep clean submodule gitlinks, but remove files replaced by directories.
            if !absolute.join(".git").exists() {
                let _ = writeln!(removals, "0 {}\t{quoted}", "0".repeat(staged.len()));
            }
            continue;
        }
        if meta.is_symlink() {
            let target = fs::read_link(&absolute)?;
            let args = ["hash-object", "-w", "--no-filters", "--stdin"];
            let out = git_input(
                shell,
                checkout,
                None,
                &args,
                Some(target.as_os_str().as_bytes()),
            )?;
            let hash = crate::shell::checked("git", &args.map(String::from), out)?.stdout;
            let _ = writeln!(entries, "120000 {}\t{quoted}", hash.trim());
        } else if meta.is_file() {
            let mode = if meta.permissions().mode() & 0o111 == 0 {
                "100644"
            } else {
                "100755"
            };
            files.push((mode, quoted));
        } else {
            return Err(Refusal::UnsupportedFileType(absolute).into());
        }
    }
    if !files.is_empty() {
        // `--stdin-paths` reads the C-quoted names that `ls-files` printed, one per line,
        // and prints one object name per line in the same order.
        let names = files.iter().fold(String::new(), |mut names, (_, quoted)| {
            let _ = writeln!(names, "{quoted}");
            names
        });
        let args = ["hash-object", "-w", "--no-filters", "--stdin-paths"];
        let out = git_input(shell, checkout, None, &args, Some(names.as_bytes()))?;
        let hashes = crate::shell::checked("git", &args.map(String::from), out)?.stdout;
        let hashes: Vec<&str> = hashes.lines().collect();
        if hashes.len() != files.len() {
            return Err(Refusal::VerificationFailed.into());
        }
        for ((mode, quoted), hash) in files.iter().zip(hashes) {
            let _ = writeln!(entries, "{mode} {}\t{quoted}", hash.trim());
        }
    }
    // Remove directory/file conflicts before adding their replacements.
    removals.push_str(&entries);
    let entries = removals;
    let args = ["update-index", "--index-info"];
    let out = git_input(
        shell,
        checkout,
        Some(&index),
        &args,
        Some(entries.as_bytes()),
    )?;
    if !out.ok() {
        return Err(crate::error::Error::Command {
            program: "git".into(),
            args: args.join(" "),
            status: out.status.to_string(),
            stderr: out.stderr,
        }
        .into());
    }
    Ok(checked(shell, checkout, Some(&index), &["write-tree"])?
        .trim()
        .into())
}

/// Verify Git's resolved routing against the checkout's own on-disk metadata.
fn check_routing(shell: &dyn Shell, checkout: &Path) -> Result<()> {
    let root = checkout.canonicalize()?;
    let dot_git = root.join(".git");
    let git_dir = if dot_git.is_dir() {
        dot_git.canonicalize()?
    } else {
        let content = fs::read_to_string(&dot_git)?;
        let path = content
            .trim()
            .strip_prefix("gitdir: ")
            .ok_or(Refusal::Redirected)?;
        root.join(path).canonicalize()?
    };
    let common_dir = match fs::read_to_string(git_dir.join("commondir")) {
        Ok(path) => git_dir.join(path.trim()).canonicalize()?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => git_dir.clone(),
        Err(error) => return Err(error.into()),
    };
    for (arg, expected) in [
        ("--show-toplevel", &root),
        ("--git-dir", &git_dir),
        ("--git-common-dir", &common_dir),
    ] {
        let out = git(
            shell,
            checkout,
            None,
            &["rev-parse", "--path-format=absolute", arg],
        )?;
        if !out.ok() || Path::new(out.stdout.trim()).canonicalize().ok().as_ref() != Some(expected)
        {
            return Err(Refusal::Redirected.into());
        }
    }
    Ok(())
}

/// Reject content Git would omit or cannot faithfully store before capture.
fn preflight(shell: &dyn Shell, checkout: &Path) -> Result<()> {
    check_routing(shell, checkout)?;
    if !checked(shell, checkout, None, &["ls-files", "--unmerged", "-z"])?.is_empty() {
        return Err(Refusal::ConflictedIndex.into());
    }
    let entries = checked(
        shell,
        checkout,
        None,
        &["-c", "core.quotePath=true", "ls-files", "--stage"],
    )?;
    let mut submodules = Vec::new();
    for entry in entries.lines().filter(|entry| entry.starts_with("160000 ")) {
        let Some((info, path)) = entry.split_once('\t') else {
            return Err(Refusal::VerificationFailed.into());
        };
        let bytes = unquote_path(path)?;
        let relative = Path::new(std::ffi::OsStr::from_bytes(&bytes));
        if worktree_metadata(checkout, relative)?.is_none() {
            continue;
        }
        let path = checkout.join(relative);
        if path.join(".git").exists() {
            let current = head(shell, &path)?;
            let oid = info.split_whitespace().nth(1);
            if current.commit() != oid
                || !checked(
                    shell,
                    &path,
                    None,
                    &[
                        "status",
                        "--porcelain=v1",
                        "--untracked-files=all",
                        "--ignore-submodules=none",
                    ],
                )?
                .is_empty()
            {
                return Err(Refusal::DirtySubmodule(path).into());
            }
        } else if path.is_dir() && fs::read_dir(&path)?.next().is_some() {
            return Err(Refusal::DirtySubmodule(path).into());
        }
        submodules.push(path);
    }
    // Capture excludes ignored paths, so their content cannot block it. Skipping them also
    // keeps build output, such as package checkouts that are Git repositories, out of the walk.
    let ignored = checked(
        shell,
        checkout,
        None,
        &[
            "-c",
            "core.quotePath=true",
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
        ],
    )?;
    let mut skipped = submodules;
    for quoted in ignored.lines().filter(|path| !path.is_empty()) {
        let bytes = unquote_path(quoted)?;
        let relative = bytes.strip_suffix(b"/").unwrap_or(&bytes);
        skipped.push(checkout.join(std::ffi::OsStr::from_bytes(relative)));
    }
    walk(checkout, checkout, &skipped)
}

/// Check every path Git can capture. `skipped` holds submodules and ignored paths.
fn walk(root: &Path, dir: &Path, skipped: &[PathBuf]) -> Result<()> {
    let entries = fs::read_dir(dir).map_err(|_| Refusal::UnreadablePath(dir.into()))?;
    for entry in entries {
        let entry = entry.map_err(|_| Refusal::UnreadablePath(dir.into()))?;
        let path = entry.path();
        if dir == root && entry.file_name() == ".git" {
            continue;
        }
        if skipped.contains(&path) {
            continue;
        }
        if entry.file_name() == ".git" {
            return Err(Refusal::NestedRepository(dir.into()).into());
        }
        let meta =
            fs::symlink_metadata(&path).map_err(|_| Refusal::UnreadablePath(path.clone()))?;
        let kind = meta.file_type();
        if kind.is_symlink() {
            fs::read_link(&path).map_err(|_| Refusal::UnreadablePath(path.clone()))?;
        } else if kind.is_dir() {
            if meta.permissions().mode() & 0o555 == 0 {
                return Err(Refusal::UnreadablePath(path).into());
            }
            walk(root, &path, skipped)?;
        } else if kind.is_file() {
            if meta.permissions().mode() & 0o444 == 0 {
                return Err(Refusal::UnreadablePath(path).into());
            }
            let mut file =
                fs::File::open(&path).map_err(|_| Refusal::UnreadablePath(path.clone()))?;
            // Read through the file: an open alone does not prove that its contents are readable.
            std::io::copy(&mut file, &mut std::io::sink())
                .map_err(|_| Refusal::UnreadablePath(path.clone()))?;
        } else {
            return Err(Refusal::UnsupportedFileType(path).into());
        }
    }
    Ok(())
}

pub(crate) fn commit_tree(
    shell: &dyn Shell,
    checkout: &Path,
    tree: &str,
    parents: &[&str],
    message: &str,
) -> Result<String> {
    let mut args = vec![
        "-c",
        "user.name=Dogsled recovery",
        "-c",
        "user.email=recovery@dogsled.invalid",
        "commit-tree",
        tree,
    ];
    for parent in parents {
        args.extend(["-p", parent]);
    }
    args.extend(["-m", message]);
    Ok(checked(shell, checkout, None, &args)?.trim().into())
}

fn pin(shell: &dyn Shell, checkout: &Path, snapshot: &Snapshot) -> Result<()> {
    let zero = "0".repeat(snapshot.commit.len());
    let out = git(
        shell,
        checkout,
        None,
        &[
            "update-ref",
            "--no-deref",
            &snapshot.ref_name,
            &snapshot.commit,
            &zero,
        ],
    )?;
    if out.ok() {
        return Ok(());
    }
    if git(
        shell,
        checkout,
        None,
        &["show-ref", "--verify", "--quiet", &snapshot.ref_name],
    )?
    .ok()
    {
        return Err(Refusal::RefConflict(snapshot.ref_name.clone()).into());
    }
    Err(crate::error::Error::Invalid(format!("cannot pin recovery ref: {}", out.stderr)).into())
}

/// Capture and pin raw, unfiltered work without clearing anything.
/// Restore must write the captured bytes directly, without Git smudge filters.
/// Failures leave all live content intact.
pub fn snapshot(shell: &dyn Shell, checkout: &Path) -> Result<Snapshot> {
    capture(shell, checkout, &random_id()?, None)
}

/// Capture only the reserved identity. A pinned ref is immutable, including on retry.
fn capture(
    shell: &dyn Shell,
    checkout: &Path,
    id: &str,
    context: Option<RecoveryContext>,
) -> Result<Snapshot> {
    let ref_name = reference(id)?;
    preflight(shell, checkout)?;
    let protected = context
        .as_ref()
        .map(|context| -> Result<_> {
            let tree = crate::worktree::snapshot(
                shell,
                checkout.to_str().ok_or(Refusal::VerificationFailed)?,
            )?
            .ok_or(Refusal::CheckoutChanged)?;
            if tree.identity != context.checkout.identity
                || !crate::worktree::same(&tree.path, &context.checkout.path)
                || tree.branch != context.checkout.branch
                || (context.predecessors.is_empty() && tree.head != context.checkout.head)
            {
                return Err(Refusal::CheckoutChanged.into());
            }
            let directory = tree.pin()?;
            Ok((tree, directory))
        })
        .transpose()?;
    let before = observe(shell, checkout)?;
    let scratch = Scratch::new()?;
    let staged = index_tree(shell, checkout, &scratch, before.index.as_deref())?;
    let working = worktree_tree(shell, checkout, &scratch, &staged, false)?;
    let mut snapshot = Snapshot {
        ref_name,
        id: id.into(),
        commit: String::new(),
        head: before.head.clone(),
        index_tree: staged,
        worktree_tree: working,
        raw_worktree_bytes: true,
        created_ms: crate::ledger::now_ms(),
        ignored_files_captured: false,
        context,
    };
    let parents: Vec<_> = snapshot.head.commit().into_iter().collect();
    let index_commit = commit_tree(
        shell,
        checkout,
        &snapshot.index_tree,
        &parents,
        "Dogsled recovery staged index",
    )?;
    let mut parents = parents;
    parents.push(&index_commit);
    snapshot.commit = commit_tree(
        shell,
        checkout,
        &snapshot.worktree_tree,
        &parents,
        &serde_json::to_string(&snapshot.record())?,
    )?;
    if let Some((tree, directory)) = &protected {
        directory.validate(tree)?;
        crate::worktree::validate_identity(shell, tree)?;
    }
    if before != observe(shell, checkout)? {
        return Err(Refusal::CheckoutChanged.into());
    }
    pin(shell, checkout, &snapshot)?;
    crate::work::launch_test_barrier("PRESERVATION_AFTER_PIN")?;
    verify(shell, checkout, &snapshot)?;
    if before != observe(shell, checkout)? {
        return Err(Refusal::CheckoutChanged.into());
    }
    Ok(snapshot)
}

/// Verify the pinned record, both trees, and the unchanged live checkout.
/// Close proves the archive twice: right after the pin, and right before normalization
/// clears captured files. Every other step compares the live checkout with [`unchanged`].
pub fn verify(shell: &dyn Shell, checkout: &Path, snapshot: &Snapshot) -> Result<()> {
    verify_archived(shell, checkout, snapshot)?;
    unchanged(shell, checkout, snapshot)
}

/// The live checkout still holds exactly the captured HEAD, index, and working bytes, and
/// the pinned ref still names the snapshot. It does not re-read the archived objects.
fn unchanged(shell: &dyn Shell, checkout: &Path, snapshot: &Snapshot) -> Result<()> {
    preflight(shell, checkout)?;
    let before = observe(shell, checkout)?;
    let scratch = Scratch::new()?;
    let current_index = index_tree(shell, checkout, &scratch, before.index.as_deref())?;
    let current_working = worktree_tree(shell, checkout, &scratch, &current_index, false)?;
    if before.head != snapshot.head
        || current_index != snapshot.index_tree
        || current_working != snapshot.worktree_tree
    {
        return Err(Refusal::VerificationFailed.into());
    }
    if before != observe(shell, checkout)? {
        return Err(Refusal::CheckoutChanged.into());
    }
    recheck_ref(shell, checkout, snapshot)?;
    Ok(())
}

/// The live checkout is the snapshot on its way to HEAD: the pinned archive is intact, the
/// live index is the captured index or HEAD, and each live path holds its captured entry
/// or its HEAD entry. Any other content is unknown, so the checkout stays. The snapshot's
/// ignore rules decide which live paths count, because normalization can remove the
/// checkout's `.gitignore` files.
fn partially_normalized(shell: &dyn Shell, checkout: &Path, snapshot: &Snapshot) -> Result<()> {
    verify_archived(shell, checkout, snapshot)?;
    let commit = snapshot.head.commit().ok_or(Refusal::VerificationFailed)?;
    let head_tree = checked(
        shell,
        checkout,
        None,
        &["rev-parse", "--verify", &format!("{commit}^{{tree}}")],
    )?
    .trim()
    .to_owned();
    let live = observed_trees(shell, checkout, Some(&snapshot.worktree_tree))?;
    if live.head != snapshot.head
        || (live.index_tree != snapshot.index_tree && live.index_tree != head_tree)
    {
        return Err(Refusal::CheckoutChanged.into());
    }
    let known: std::collections::BTreeSet<Listed> =
        listing(shell, checkout, &snapshot.worktree_tree)?
            .into_iter()
            .chain(listing(shell, checkout, &head_tree)?)
            .collect();
    for entry in listing(shell, checkout, &live.worktree_tree)? {
        if !known.contains(&entry) {
            return Err(Refusal::CheckoutChanged.into());
        }
    }
    recheck_ref(shell, checkout, snapshot)
}

/// Exact recovery proof, constructed only by checking the pinned ref and live content.
/// It never alters ordinary branch integration evidence.
#[derive(Debug)]
pub struct VerifiedRemoval {
    tree: crate::cleanup::Tree,
    snapshot: Snapshot,
    resumed: bool,
}

impl VerifiedRemoval {
    pub fn capture(
        shell: &dyn Shell,
        tree: &crate::worktree::Linked,
        saved: &Snapshot,
    ) -> crate::error::Result<Self> {
        crate::worktree::validate_identity(shell, tree)?;
        if saved.head.commit() != Some(tree.head.as_str())
            || crate::worktree::head_sha(shell, &tree.path)? != tree.head
        {
            return Err(close_error(Refusal::CheckoutChanged.into()));
        }
        // The archive was proved after its pin; `normalize` proves it again before clearing.
        unchanged(shell, Path::new(&tree.path), saved).map_err(close_error)?;
        Ok(Self {
            tree: tree.tree(),
            snapshot: saved.clone(),
            resumed: false,
        })
    }

    /// An interrupted normalization moved some paths from their captured bytes toward HEAD.
    /// It resumes only while the pinned archive holds every captured byte, and each live
    /// path holds its captured entry, its HEAD entry, or nothing.
    pub fn resume(
        shell: &dyn Shell,
        tree: &crate::worktree::Linked,
        saved: &Snapshot,
    ) -> crate::error::Result<Self> {
        crate::worktree::validate_identity(shell, tree)?;
        if saved.head.commit() != Some(tree.head.as_str())
            || crate::worktree::head_sha(shell, &tree.path)? != tree.head
        {
            return Err(close_error(Refusal::CheckoutChanged.into()));
        }
        partially_normalized(shell, Path::new(&tree.path), saved).map_err(close_error)?;
        Ok(Self {
            tree: tree.tree(),
            snapshot: saved.clone(),
            resumed: true,
        })
    }

    /// Clear only byte-exact captured files. Leave ignored files and unknown content alone.
    /// Rebuild HEAD without filters, hooks, forced removal, or recursive directory deletion.
    /// Each step accepts the result of an interrupted run of the same normalization.
    pub fn normalize(
        &self,
        shell: &dyn Shell,
        tree: &crate::worktree::Linked,
    ) -> crate::error::Result<()> {
        let normalize = || -> Result<()> {
            if tree.tree() != self.tree {
                return Err(Refusal::CheckoutChanged.into());
            }
            crate::worktree::validate_identity(shell, tree)?;
            let pin = tree.pin()?;
            let checkout = Path::new(&tree.path);
            let saved = &self.snapshot;
            let captured = listing(shell, checkout, &saved.worktree_tree)?;
            let target = listing(
                shell,
                checkout,
                saved.head.commit().ok_or(Refusal::VerificationFailed)?,
            )?;
            // Gitlinks cannot be normalized without their own ownership and recovery proof.
            if captured
                .iter()
                .chain(&target)
                .any(|file| file.mode == "160000")
            {
                return Err(Refusal::UnsupportedFileType(checkout.into()).into());
            }
            if self.resumed {
                partially_normalized(shell, checkout, saved)?;
            } else {
                verify(shell, checkout, saved)?;
            }
            let (clear, rewrite) =
                normalization_entries(checkout, &captured, &target, self.resumed)?;
            let captured = manifest_entries(shell, checkout, clear)?;
            let target = manifest_entries(shell, checkout, rewrite)?;
            pin.validate(tree)?;
            clear_captured(tree, &pin, &captured, &target)?;
            pin.validate(tree)?;
            recheck_ref(shell, checkout, saved)?;
            checked(
                shell,
                checkout,
                None,
                &[
                    "read-tree",
                    saved.head.commit().ok_or(Refusal::VerificationFailed)?,
                ],
            )?;
            materialize_head(tree, &pin, target)?;
            pin.validate(tree)?;
            recheck_ref(shell, checkout, saved)?;
            if head(shell, checkout)? != saved.head {
                return Err(Refusal::CheckoutChanged.into());
            }
            if !crate::loss::dirty_paths(shell, &tree.path, false)?.is_empty() {
                return Err(Refusal::VerificationFailed.into());
            }
            Ok(())
        };
        normalize().map_err(close_error)
    }
}

/// Only a difference in path, mode, or object ID needs a rewrite. Older interrupted runs
/// could also have cleared an unchanged path, so restore those paths if they are missing.
fn normalization_entries(
    checkout: &Path,
    captured: &[Listed],
    target: &[Listed],
    resumed: bool,
) -> Result<(Vec<Listed>, Vec<Listed>)> {
    use std::collections::BTreeSet;
    let captured_set: BTreeSet<_> = captured.iter().collect();
    let target_set: BTreeSet<_> = target.iter().collect();
    let clear = captured
        .iter()
        .filter(|entry| !target_set.contains(entry))
        .cloned()
        .collect();
    let mut rewrite = Vec::new();
    for entry in target {
        if !captured_set.contains(&entry)
            || (resumed && worktree_metadata(checkout, &entry.path)?.is_none())
        {
            rewrite.push(entry.clone());
        }
    }
    Ok((clear, rewrite))
}

/// An interrupted normalization can leave each captured path gone, or rebuilt as its HEAD
/// entry. Such a path stays as it is. A path with other content refuses the clear. A
/// directory that the interrupted run removed is already cleared.
fn clear_captured(
    tree: &crate::worktree::Linked,
    pin: &crate::worktree::Pin,
    captured: &[FileEntry],
    target: &[FileEntry],
) -> Result<()> {
    let checkout = Path::new(&tree.path);
    let target: std::collections::BTreeMap<&Path, &FileEntry> = target
        .iter()
        .map(|file| (file.path.as_path(), file))
        .collect();
    let mut directories = std::collections::BTreeSet::new();
    for file in captured {
        pin.validate(tree)?;
        let path = checkout.join(&file.path);
        if let Some(metadata) = worktree_metadata(checkout, &file.path)? {
            if holds(&path, &metadata, file)? {
                fs::remove_file(&path)?;
            } else if let Some(head) = target.get(file.path.as_path())
                && holds(&path, &metadata, head)?
            {
                continue;
            } else {
                return Err(Refusal::CheckoutChanged.into());
            }
        }
        let mut parent = file.path.parent();
        while let Some(path) = parent.filter(|p| !p.as_os_str().is_empty()) {
            directories.insert(path.to_path_buf());
            parent = path.parent();
        }
    }
    for dir in directories.iter().rev() {
        pin.validate(tree)?;
        match fs::remove_dir(checkout.join(dir)) {
            Ok(()) => (),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::DirectoryNotEmpty | std::io::ErrorKind::NotFound
                ) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// The live path holds exactly this entry: its kind, its bytes, and its executable bit.
fn holds(path: &Path, metadata: &fs::Metadata, file: &FileEntry) -> Result<bool> {
    Ok(if file.mode == "120000" {
        metadata.is_symlink() && fs::read_link(path)?.as_os_str().as_bytes() == file.bytes
    } else {
        metadata.is_file()
            && fs::read(path)? == file.bytes
            && (metadata.permissions().mode() & 0o111 != 0) == (file.mode == "100755")
    })
}

#[cfg(test)]
std::thread_local! {
    static AFTER_NORMALIZE_WRITE: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
}

fn materialize_head(
    tree: &crate::worktree::Linked,
    pin: &crate::worktree::Pin,
    target: Vec<FileEntry>,
) -> Result<()> {
    let checkout = Path::new(&tree.path);
    let root = DirectoryPin::capture(checkout)?;
    let mut parents: BTreeMap<PathBuf, DirectoryPin> = BTreeMap::new();
    for file in target {
        pin.validate(tree)?;
        root.validate()?;
        let mut parent = checkout.to_path_buf();
        if let Some(relative) = file.path.parent() {
            for component in relative.components() {
                parent.push(component);
                match parents.entry(parent.clone()) {
                    std::collections::btree_map::Entry::Occupied(entry) => {
                        entry.get().validate()?;
                    }
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        match fs::create_dir(&parent) {
                            Ok(()) => (),
                            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                            Err(e) => return Err(e.into()),
                        }
                        entry.insert(DirectoryPin::capture(&parent)?);
                    }
                }
            }
        }
        for ancestor in parent.ancestors().take_while(|path| *path != checkout) {
            parents
                .get(ancestor)
                .ok_or(Refusal::VerificationFailed)?
                .validate()?;
        }
        let path = checkout.join(&file.path);
        // An interrupted normalization can have written this entry already.
        if let Some(metadata) = worktree_metadata(checkout, &file.path)? {
            if holds(&path, &metadata, &file)? {
                continue;
            }
            return Err(Refusal::CheckoutChanged.into());
        }
        if file.mode == "120000" {
            std::os::unix::fs::symlink(std::ffi::OsStr::from_bytes(&file.bytes), path)?;
        } else {
            use std::io::Write as _;
            let mut out = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)?;
            out.write_all(&file.bytes)?;
            out.set_permissions(fs::Permissions::from_mode(if file.mode == "100755" {
                0o755
            } else {
                0o644
            }))?;
        }
        #[cfg(test)]
        AFTER_NORMALIZE_WRITE.with(|hook| {
            if let Some(action) = hook.take() {
                action();
            }
        });
    }
    root.validate()?;
    for parent in parents.values() {
        parent.validate()?;
    }
    Ok(())
}

/// Invalid entries remain visible rather than disappearing from inspection.
#[derive(Debug, Serialize)]
pub struct Entry {
    pub id: String,
    pub commit: String,
    pub snapshot: Option<Snapshot>,
    pub error: Option<String>,
}

fn reference(id: &str) -> Result<String> {
    if id.len() != 32
        || !id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(crate::error::Error::Invalid(
            "invalid recovery ID: expected 32 lowercase hexadecimal characters".into(),
        )
        .into());
    }
    Ok(format!("refs/dogsled/recovery/{id}"))
}

pub fn list(shell: &dyn Shell, repo: &Path) -> Result<Vec<Entry>> {
    let refs = checked(
        shell,
        repo,
        None,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            "refs/dogsled/recovery/",
        ],
    )?;
    refs.lines()
        .map(|line| {
            let (name, oid) = line.split_once(' ').ok_or(Refusal::VerificationFailed)?;
            let id = name
                .strip_prefix("refs/dogsled/recovery/")
                .ok_or(Refusal::VerificationFailed)?;
            let result = read_archived(shell, repo, id, oid);
            Ok(Entry {
                id: id.into(),
                commit: oid.into(),
                snapshot: result.as_ref().ok().cloned(),
                error: result.err().map(|e| e.to_string()),
            })
        })
        .collect()
}

pub fn show(shell: &dyn Shell, repo: &Path, id: &str) -> Result<Snapshot> {
    let name = reference(id)?;
    let oid = checked(
        shell,
        repo,
        None,
        &["show-ref", "--verify", "--hash", &name],
    )?;
    let snapshot = read_archived(shell, repo, id, oid.trim())?;
    recheck_ref(shell, repo, &snapshot)?;
    Ok(snapshot)
}

fn read_archived(shell: &dyn Shell, repo: &Path, id: &str, oid: &str) -> Result<Snapshot> {
    let ref_name = reference(id)?;
    let (_, _, message) = commit_parts(shell, repo, oid)?;
    let record: Record = serde_json::from_str(&message)?;
    let snapshot = Snapshot {
        id: id.into(),
        ref_name,
        commit: oid.into(),
        head: record.head.clone(),
        index_tree: record.index_tree.clone(),
        worktree_tree: record.worktree_tree.clone(),
        raw_worktree_bytes: record.raw_worktree_bytes,
        created_ms: record.created_ms,
        ignored_files_captured: record.ignored_files_captured,
        context: record.context.clone(),
    };
    if snapshot.record() != record {
        return Err(Refusal::VerificationFailed.into());
    }
    verify_archived(shell, repo, &snapshot)?;
    Ok(snapshot)
}

fn commit_parts(
    shell: &dyn Shell,
    repo: &Path,
    oid: &str,
) -> Result<(String, Vec<String>, String)> {
    if !matches!(oid.len(), 40 | 64) || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Refusal::VerificationFailed.into());
    }
    let bytes = raw(shell, repo, &["cat-file", "commit", oid])?;
    let text = std::str::from_utf8(&bytes).map_err(|_| Refusal::VerificationFailed)?;
    let (headers, message) = text.split_once("\n\n").ok_or(Refusal::VerificationFailed)?;
    let mut trees = headers.lines().filter_map(|s| s.strip_prefix("tree "));
    let tree = trees.next().ok_or(Refusal::VerificationFailed)?.into();
    if trees.next().is_some() {
        return Err(Refusal::VerificationFailed.into());
    }
    let parents = headers
        .lines()
        .filter_map(|s| s.strip_prefix("parent ").map(str::to_owned))
        .collect();
    Ok((tree, parents, message.trim().into()))
}

fn recheck_ref(shell: &dyn Shell, repo: &Path, snapshot: &Snapshot) -> Result<()> {
    let symbolic = git(
        shell,
        repo,
        None,
        &["symbolic-ref", "-q", &snapshot.ref_name],
    )?;
    if symbolic.status != 1 {
        return Err(Refusal::VerificationFailed.into());
    }
    let oid = checked(
        shell,
        repo,
        None,
        &["show-ref", "--verify", "--hash", &snapshot.ref_name],
    )?;
    if oid.trim() != snapshot.commit {
        return Err(Refusal::RefConflict(snapshot.ref_name.clone()).into());
    }
    Ok(())
}

fn verify_archived(shell: &dyn Shell, repo: &Path, snapshot: &Snapshot) -> Result<()> {
    if reference(&snapshot.id)? != snapshot.ref_name
        || !snapshot.raw_worktree_bytes
        || snapshot.ignored_files_captured
    {
        return Err(Refusal::VerificationFailed.into());
    }
    match &snapshot.head {
        Head::Branch { name, .. } | Head::Unborn { branch: name } => {
            if !name.starts_with("refs/heads/") {
                return Err(Refusal::VerificationFailed.into());
            }
            checked(shell, repo, None, &["check-ref-format", name])?;
        }
        Head::Detached { .. } => {}
    }
    recheck_ref(shell, repo, snapshot)?;
    let (working, parents, message) = commit_parts(shell, repo, &snapshot.commit)?;
    let record: Record = serde_json::from_str(&message)?;
    let expected_head: Vec<String> = snapshot
        .head
        .commit()
        .map(str::to_owned)
        .into_iter()
        .collect();
    if parents.len() != expected_head.len() + 1
        || !parents.starts_with(&expected_head)
        || record != snapshot.record()
        || working != snapshot.worktree_tree
    {
        return Err(Refusal::VerificationFailed.into());
    }
    let staged_parent = parents.last().ok_or(Refusal::VerificationFailed)?;
    let (staged, staged_parents, message) = commit_parts(shell, repo, staged_parent)?;
    if staged != snapshot.index_tree
        || staged_parents != expected_head
        || message != "Dogsled recovery staged index"
    {
        return Err(Refusal::VerificationFailed.into());
    }
    if let Some(head) = snapshot.head.commit() {
        commit_parts(shell, repo, head)?;
    }
    for tree in [&snapshot.index_tree, &snapshot.worktree_tree] {
        manifest(shell, repo, tree)?;
    }
    Ok(())
}

struct FileEntry {
    path: PathBuf,
    mode: String,
    bytes: Vec<u8>,
}

/// Read one `<oid> blob <size>\n<content>\n` record of `git cat-file --batch` output.
/// A missing, ambiguous, or non-blob object fails verification.
fn batch_blob<'a>(output: &'a [u8], oid: &str) -> Result<(&'a [u8], &'a [u8])> {
    let end = output
        .iter()
        .position(|b| *b == b'\n')
        .ok_or(Refusal::VerificationFailed)?;
    let header = std::str::from_utf8(&output[..end]).map_err(|_| Refusal::VerificationFailed)?;
    let mut words = header.split(' ');
    let (Some(name), Some("blob"), Some(size), None) =
        (words.next(), words.next(), words.next(), words.next())
    else {
        return Err(Refusal::VerificationFailed.into());
    };
    let size: usize = size.parse().map_err(|_| Refusal::VerificationFailed)?;
    let body = &output[end + 1..];
    if name != oid || body.len() <= size || body[size] != b'\n' {
        return Err(Refusal::VerificationFailed.into());
    }
    Ok((&body[..size], &body[size + 1..]))
}

/// One `ls-tree -r` entry. A gitlink stays listed, but its object is not a blob.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Listed {
    path: PathBuf,
    mode: String,
    oid: String,
}

/// List a tree in Git's order. Refuse unsafe names, duplicates, unknown modes, and a path
/// below a file.
fn listing(shell: &dyn Shell, repo: &Path, tree: &str) -> Result<Vec<Listed>> {
    let listing = raw(shell, repo, &["ls-tree", "-r", "-z", tree])?;
    let mut entries = Vec::new();
    let mut paths = std::collections::BTreeSet::new();
    for entry in listing.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let tab = entry
            .iter()
            .position(|b| *b == b'\t')
            .ok_or(Refusal::VerificationFailed)?;
        let (info, name) = entry.split_at(tab);
        let name = name.get(1..).ok_or(Refusal::VerificationFailed)?;
        if name.is_empty()
            || name
                .split(|b| *b == b'/')
                .any(|p| p.is_empty() || p == b"." || p == b".." || p.eq_ignore_ascii_case(b".git"))
        {
            return Err(Refusal::UnsupportedPath(name.into()).into());
        }
        let info = std::str::from_utf8(info).map_err(|_| Refusal::VerificationFailed)?;
        let mut words = info.split_whitespace();
        let mode = words.next().ok_or(Refusal::VerificationFailed)?;
        let kind = words.next().ok_or(Refusal::VerificationFailed)?;
        let oid = words.next().ok_or(Refusal::VerificationFailed)?;
        match (mode, kind) {
            ("100644" | "100755" | "120000", "blob") | ("160000", "commit") => {}
            _ => return Err(Refusal::VerificationFailed.into()),
        }
        let path = PathBuf::from(std::ffi::OsStr::from_bytes(name));
        if !paths.insert(path.clone()) {
            return Err(Refusal::VerificationFailed.into());
        }
        entries.push(Listed {
            path,
            mode: mode.into(),
            oid: oid.into(),
        });
    }
    for path in &paths {
        if path
            .ancestors()
            .skip(1)
            .any(|parent| paths.contains(parent))
        {
            return Err(Refusal::VerificationFailed.into());
        }
    }
    Ok(entries)
}

fn manifest(shell: &dyn Shell, repo: &Path, tree: &str) -> Result<Vec<FileEntry>> {
    manifest_entries(shell, repo, listing(shell, repo, tree)?)
}

fn manifest_entries(
    shell: &dyn Shell,
    repo: &Path,
    entries: Vec<Listed>,
) -> Result<Vec<FileEntry>> {
    let names = entries.iter().filter(|entry| entry.mode != "160000").fold(
        String::new(),
        |mut names, entry| {
            let _ = writeln!(names, "{}", entry.oid);
            names
        },
    );
    let batch = if names.is_empty() {
        Vec::new()
    } else {
        raw_input(
            shell,
            repo,
            &["cat-file", "--batch"],
            Some(names.as_bytes()),
        )?
    };
    let mut rest = batch.as_slice();
    let mut files = Vec::with_capacity(entries.len());
    for Listed { path, mode, oid } in entries {
        let bytes = if mode == "160000" {
            Vec::new()
        } else {
            let (bytes, next) = batch_blob(rest, &oid)?;
            rest = next;
            bytes.to_vec()
        };
        files.push(FileEntry { path, mode, bytes });
    }
    if !rest.is_empty() {
        return Err(Refusal::VerificationFailed.into());
    }
    Ok(files)
}

#[derive(Debug, Serialize)]
pub struct Restored {
    pub snapshot: Snapshot,
    pub destination: PathBuf,
    pub branch: Option<String>,
}

/// Restore owns no preparation, admission, task, pane, or setup state.
pub fn restore(
    shell: &dyn Shell,
    ledger: &crate::ledger::Ledger,
    repo: &Path,
    id: &str,
    to: &Path,
    branch: Option<&str>,
) -> crate::error::Result<Restored> {
    let fail = |error: Error| {
        crate::error::Error::Invalid(format!(
            "{error}; recovery retained; destination {}",
            to.display()
        ))
    };
    let saved = show(shell, repo, id).map_err(fail)?;
    let destination = Destination::capture(to).map_err(fail)?;
    let common = PathBuf::from(
        checked(
            shell,
            repo,
            None,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
        .map_err(fail)?
        .trim(),
    )
    .canonicalize()?;
    if crate::worktree::common_dir(shell, repo)?.canonicalize()? != common {
        return Err(fail(Refusal::Redirected.into()));
    }
    let repository = DirectoryPin::capture(&common).map_err(fail)?;
    crate::worktree::with_lifecycle(shell, ledger, repo, |guard| {
        guard.check_repository(shell, repo)?;
        let operation = || -> Result<Restored> {
            repository.validate()?;
            destination.validate()?;
            recheck_ref(shell, repo, &saved)?;
            validate_branch(shell, repo, &saved, branch)?;
            let files = manifest(shell, repo, &saved.worktree_tree)?;
            let registered = raw(shell, repo, &["worktree", "list", "--porcelain", "-z"])?;
            for path in registered
                .split(|b| *b == 0)
                .filter_map(|line| line.strip_prefix(b"worktree "))
                .filter_map(|path| std::str::from_utf8(path).ok())
            {
                if crate::worktree::same(
                    path,
                    destination
                        .path
                        .to_str()
                        .ok_or(Refusal::VerificationFailed)?,
                ) {
                    return Err(Refusal::Destination(destination.path.clone()).into());
                }
            }
            destination.validate()?;
            recheck_ref(shell, repo, &saved)?;
            let root = create_checkout(shell, repo, &destination, &saved)?;
            let target = &destination.path;
            let tree = guard
                .discover(shell, target.to_str().ok_or(Refusal::VerificationFailed)?)?
                .ok_or(Refusal::VerificationFailed)?;
            let checkout_pin = tree.pin()?;
            checkout_pin.validate(&tree)?;
            if let Some(commit) = saved.head.commit() {
                restore_git(shell, target, &["update-ref", "--no-deref", "HEAD", commit])?;
            }
            if let Some(branch) = branch {
                let name = format!("refs/heads/{branch}");
                if let Some(commit) = saved.head.commit() {
                    restore_git(
                        shell,
                        target,
                        &["update-ref", &name, commit, &"0".repeat(commit.len())],
                    )?;
                }
                restore_git(shell, target, &["symbolic-ref", "HEAD", &name])?;
            }
            checkout_pin.validate(&tree)?;
            restore_git(shell, target, &["read-tree", &saved.index_tree])?;
            materialize(&destination, &root, files)?;
            root.validate()?;
            destination.validate_parent()?;
            checkout_pin.validate(&tree)?;
            repository.validate()?;
            guard.check_repository(shell, target)?;
            let observed = guard
                .observe(shell, target.to_str().ok_or(Refusal::VerificationFailed)?)?
                .ok_or(Refusal::VerificationFailed)?;
            if observed.identity != tree.identity {
                return Err(Refusal::Destination(target.clone()).into());
            }
            verify_restored(shell, target, &saved, branch)?;
            root.validate()?;
            checkout_pin.validate(&tree)?;
            recheck_ref(shell, repo, &saved)?;
            Ok(Restored {
                snapshot: saved.clone(),
                destination: target.clone(),
                branch: branch.map(str::to_owned),
            })
        };
        operation().map_err(fail)
    })
}

fn create_checkout(
    shell: &dyn Shell,
    repo: &Path,
    destination: &Destination,
    saved: &Snapshot,
) -> Result<DirectoryPin> {
    destination.validate()?;
    fs::create_dir(&destination.path)?;
    let root = DirectoryPin::capture(&destination.path)?;
    destination.validate_parent()?;
    root.validate()?;
    restore_git(
        shell,
        repo,
        &[
            "worktree",
            "add",
            "--no-checkout",
            "--detach",
            destination
                .path
                .to_str()
                .ok_or(Refusal::VerificationFailed)?,
            &saved.commit,
        ],
    )?;
    root.validate()?;
    destination.validate_parent()?;
    Ok(root)
}

fn restore_git(shell: &dyn Shell, target: &Path, args: &[&str]) -> Result<String> {
    let mut words = vec!["-c", "core.hooksPath=/dev/null"];
    words.extend_from_slice(args);
    checked(shell, target, None, &words)
}

fn verify_restored(
    shell: &dyn Shell,
    target: &Path,
    saved: &Snapshot,
    branch: Option<&str>,
) -> Result<()> {
    let expected_head = match (saved.head.commit(), branch) {
        (Some(commit), None) => Head::Detached {
            commit: commit.into(),
        },
        (Some(commit), Some(branch)) => Head::Branch {
            name: format!("refs/heads/{branch}"),
            commit: commit.into(),
        },
        (None, Some(branch)) => Head::Unborn {
            branch: format!("refs/heads/{branch}"),
        },
        (None, None) => return Err(Refusal::VerificationFailed.into()),
    };
    let index_path = checked(
        shell,
        target,
        None,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
    )?;
    let bytes = fs::read(index_path.trim())?;
    let scratch = Scratch::new()?;
    let index = index_tree(shell, target, &scratch, Some(&bytes))?;
    if head(shell, target)? != expected_head || index != saved.index_tree {
        return Err(Refusal::VerificationFailed.into());
    }
    let expected = manifest(shell, target, &saved.worktree_tree)?;
    for file in expected {
        let path = target.join(file.path);
        let metadata = fs::symlink_metadata(&path)?;
        let valid = match file.mode.as_str() {
            "120000" => {
                metadata.is_symlink() && fs::read_link(&path)?.as_os_str().as_bytes() == file.bytes
            }
            "160000" => metadata.is_dir() && fs::read_dir(&path)?.next().is_none(),
            _ => {
                metadata.is_file()
                    && fs::read(&path)? == file.bytes
                    && (metadata.permissions().mode() & 0o111 != 0) == (file.mode == "100755")
            }
        };
        if !valid {
            return Err(Refusal::VerificationFailed.into());
        }
    }
    if fs::read(index_path.trim())? != bytes || head(shell, target)? != expected_head {
        return Err(Refusal::VerificationFailed.into());
    }
    Ok(())
}

fn materialize(
    destination: &Destination,
    root: &DirectoryPin,
    files: Vec<FileEntry>,
) -> Result<()> {
    let mut directories: std::collections::BTreeMap<PathBuf, DirectoryPin> =
        std::collections::BTreeMap::new();
    for file in files {
        root.validate()?;
        destination.validate_parent()?;
        let path = destination.path.join(&file.path);
        let mut parent = destination.path.clone();
        if let Some(relative) = file.path.parent() {
            for component in relative.components() {
                root.validate()?;
                destination.validate_parent()?;
                for directory in directories.values() {
                    directory.validate()?;
                }
                parent.push(component);
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    directories.entry(parent.clone())
                {
                    fs::create_dir(&parent)?;
                    entry.insert(DirectoryPin::capture(&parent)?);
                }
            }
        }
        for directory in directories.values() {
            directory.validate()?;
        }
        match file.mode.as_str() {
            "120000" => {
                std::os::unix::fs::symlink(std::ffi::OsStr::from_bytes(&file.bytes), &path)?;
            }
            "160000" => fs::create_dir(&path)?,
            _ => {
                use std::io::Write as _;
                let mut out = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)?;
                out.write_all(&file.bytes)?;
                out.set_permissions(fs::Permissions::from_mode(if file.mode == "100755" {
                    0o755
                } else {
                    0o644
                }))?;
            }
        }
    }
    Ok(())
}

fn validate_branch(
    shell: &dyn Shell,
    repo: &Path,
    snapshot: &Snapshot,
    branch: Option<&str>,
) -> Result<()> {
    if snapshot.head.commit().is_none() && branch.is_none() {
        return Err(crate::error::Error::Invalid(
            "unborn recovery requires an explicit unused --branch".into(),
        )
        .into());
    }
    if let Some(branch) = branch {
        let name = format!("refs/heads/{branch}");
        checked(shell, repo, None, &["check-ref-format", &name])?;
        let trees = checked(shell, repo, None, &["worktree", "list", "--porcelain"])?;
        if trees
            .lines()
            .any(|line| line.strip_prefix("branch ") == Some(name.as_str()))
        {
            return Err(Refusal::RefConflict(name).into());
        }
        if git(
            shell,
            repo,
            None,
            &["show-ref", "--verify", "--quiet", &name],
        )?
        .status
            != 1
        {
            return Err(Refusal::RefConflict(name).into());
        }
    }
    Ok(())
}

struct DirectoryPin {
    path: PathBuf,
    file: fs::File,
}
impl DirectoryPin {
    fn capture(path: &Path) -> Result<Self> {
        use std::os::unix::fs::OpenOptionsExt as _;
        let pin = Self {
            path: path.into(),
            file: fs::OpenOptions::new()
                .read(true)
                .custom_flags(nix::libc::O_DIRECTORY | nix::libc::O_NOFOLLOW)
                .open(path)?,
        };
        pin.validate()?;
        Ok(pin)
    }
    fn validate(&self) -> Result<()> {
        use std::os::unix::fs::MetadataExt as _;
        let expected = self.file.metadata()?;
        let actual = fs::symlink_metadata(&self.path)?;
        if !actual.is_dir() || expected.dev() != actual.dev() || expected.ino() != actual.ino() {
            return Err(Refusal::Destination(self.path.clone()).into());
        }
        Ok(())
    }
}
struct Destination {
    path: PathBuf,
    parent: DirectoryPin,
    requested_parent: PathBuf,
}
impl Destination {
    fn validate_parent(&self) -> Result<()> {
        self.parent.validate()?;
        if self.requested_parent.canonicalize()? != self.parent.path {
            return Err(Refusal::Destination(self.path.clone()).into());
        }
        Ok(())
    }
    fn capture(to: &Path) -> Result<Self> {
        let absolute = if to.is_absolute() {
            to.into()
        } else {
            std::env::current_dir()?.join(to)
        };
        let name = absolute
            .file_name()
            .ok_or_else(|| Refusal::Destination(absolute.clone()))?;
        let requested_parent = absolute
            .parent()
            .ok_or_else(|| Refusal::Destination(absolute.clone()))?
            .to_path_buf();
        let parent = requested_parent.canonicalize()?;
        let destination = Self {
            path: parent.join(name),
            parent: DirectoryPin::capture(&parent)?,
            requested_parent,
        };
        destination.validate()?;
        Ok(destination)
    }
    fn validate(&self) -> Result<()> {
        self.validate_parent()?;
        match fs::symlink_metadata(&self.path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
            Ok(_) => Err(Refusal::Destination(self.path.clone()).into()),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::shell::System;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    struct Repo {
        scratch: Scratch,
        path: PathBuf,
    }

    impl Repo {
        fn new(committed: bool) -> Self {
            Self::new_in(Scratch::new().unwrap(), committed)
        }

        fn new_in(scratch: Scratch, committed: bool) -> Self {
            let path = scratch.0.join("repo");
            fs::create_dir(&path).unwrap();
            let repo = Self { scratch, path };
            repo.git(&["init", "-b", "main"]);
            repo.git(&["config", "user.name", "Test"]);
            repo.git(&["config", "user.email", "test@example.invalid"]);
            repo.git(&["config", "core.autocrlf", "false"]);
            if committed {
                fs::write(repo.path.join("file"), b"base\n").unwrap();
                repo.git(&["add", "."]);
                repo.git(&["commit", "-m", "base"]);
            }
            repo
        }

        fn git(&self, args: &[&str]) -> String {
            checked(&System::default(), &self.path, None, args).unwrap()
        }

        fn linked(&self, shell: &System) -> crate::worktree::Linked {
            let ledger = crate::ledger::Ledger::new(self.scratch.0.join("state"));
            crate::worktree::with_lifecycle(shell, &ledger, &self.path, |guard| {
                guard.discover(shell, self.path.to_str().unwrap())
            })
            .unwrap()
            .unwrap()
        }

        fn round_trip(&self) -> Snapshot {
            let shell = System::default();
            let before = observe(&shell, &self.path).unwrap();
            let saved = snapshot(&shell, &self.path).unwrap();
            assert_eq!(before, observe(&shell, &self.path).unwrap());
            verify(&shell, &self.path, &saved).unwrap();
            let restored = self.scratch.0.join("restored");
            let ledger = crate::ledger::Ledger::new(self.scratch.0.join("state"));
            restore(
                &shell,
                &ledger,
                &self.path,
                &saved.id,
                &restored,
                matches!(saved.head, Head::Unborn { .. }).then_some("restored-unborn"),
            )
            .unwrap();
            let scratch = Scratch::new().unwrap();
            let restored_observation = observe(&shell, &restored).unwrap();
            assert_eq!(before.status, restored_observation.status);
            assert_eq!(
                saved.index_tree,
                index_tree(
                    &shell,
                    &restored,
                    &scratch,
                    restored_observation.index.as_deref()
                )
                .unwrap()
            );
            assert_eq!(
                saved.worktree_tree,
                worktree_tree(&shell, &restored, &scratch, &saved.index_tree, false).unwrap()
            );
            let original = tree_files(&self.path);
            let restored_files = tree_files(&restored);
            assert_eq!(original, restored_files);
            saved
        }
    }

    #[test]
    fn committed_close_stages_survive_an_expired_budget_with_the_same_recovery_identity() {
        for stage in [Stage::Intent, Stage::Captured, Stage::TeardownComplete] {
            let repo = Repo::new(true);
            let mut ledger = crate::ledger::Ledger::new(repo.scratch.0.join("state"));
            let request = CloseRequest {
                item: "child".into(),
                created_ms: 1,
                owner_pane: "owner".into(),
                owner_session: Some("owner-session".into()),
                host: "local".into(),
            };
            let expected = CloseExpectation {
                pane: "child-pane".into(),
                terminal: Some("terminal".into()),
                request: Some(request.clone()),
                launch: Some(request.item.clone()),
                owners: vec![request],
                tree: crate::worktree::with_lifecycle(
                    &System::default(),
                    &ledger,
                    &repo.path,
                    |guard| {
                        Ok(guard
                            .discover(&System::default(), repo.path.to_str().unwrap())?
                            .unwrap()
                            .tree())
                    },
                )
                .unwrap(),
                mode: CloseMode::Owner,
                caller: crate::close::Caller::default(),
            };
            let mut saved = Operation::begin(&ledger, expected.clone()).unwrap();
            if stage != Stage::Intent {
                saved.capture_initial(&System::default(), &ledger).unwrap();
                saved.advance(&ledger, stage).unwrap();
            }
            ledger.budget = crate::budget::Budget::until(crate::budget::Moment::now());
            assert!(matches!(
                saved.save(&ledger),
                Err(crate::error::Error::Deadline(_))
            ));
            ledger.budget = crate::budget::Budget::default();
            let resumed = Operation::begin(&ledger, expected).unwrap();
            assert_eq!(resumed.id, saved.id);
            assert_eq!(resumed.initial_id, saved.initial_id);
            assert_eq!(resumed.stage, stage);
            assert_eq!(resumed.initial, saved.initial);
            resumed.check_retry(&CloseMode::Owner).unwrap();
            if let Some(snapshot) = &resumed.initial {
                assert_eq!(
                    show(&System::default(), &repo.path, &snapshot.id).unwrap(),
                    *snapshot
                );
            }
            let mut interrupted = resumed;
            interrupted.advance(&ledger, Stage::Normalizing).unwrap();
            interrupted.check_retry(&CloseMode::Owner).unwrap();
        }
    }

    /// A close that an unfinished operation refuses names the close that finishes it, and
    /// the failure of its last attempt, which a peer's redacted refusal cannot carry.
    #[test]
    fn a_refused_close_names_the_close_that_finishes_the_unfinished_one() {
        let repo = Repo::new(true);
        let ledger = crate::ledger::Ledger::new(repo.scratch.0.join("state"));
        let request = CloseRequest {
            item: "child".into(),
            created_ms: 1,
            owner_pane: "w1:p1".into(),
            owner_session: None,
            host: "local".into(),
        };
        let expected = CloseExpectation {
            pane: "w2:p2".into(),
            terminal: Some("terminal".into()),
            request: Some(request.clone()),
            launch: Some(request.item.clone()),
            owners: vec![request],
            tree: crate::worktree::with_lifecycle(
                &System::default(),
                &ledger,
                &repo.path,
                |guard| {
                    Ok(guard
                        .discover(&System::default(), repo.path.to_str().unwrap())?
                        .unwrap()
                        .tree())
                },
            )
            .unwrap(),
            mode: CloseMode::Owner,
            caller: crate::close::Caller::default(),
        };
        let mut saved = Operation::begin(&ledger, expected.clone()).unwrap();
        let failure = "git read-tree: index.lock: File exists";
        saved
            .record_failure(&ledger, &crate::error::Error::Invalid(failure.into()))
            .unwrap();

        let other_pane = Operation::begin(
            &ledger,
            CloseExpectation {
                pane: "w3:p3".into(),
                request: None,
                launch: None,
                owners: Vec::new(),
                ..expected.clone()
            },
        )
        .unwrap_err()
        .to_string();
        assert!(
            other_pane.contains("unfinished preservation operation of pane w2:p2")
                && other_pane.contains("`dogsled close child` on the host of its owner w1:p1")
                && other_pane.contains("dogsled recovery show")
                && other_pane.contains(&format!("last close attempt failed: {failure}")),
            "{other_pane}"
        );

        let other_caller = Operation::begin(
            &ledger,
            CloseExpectation {
                caller: crate::close::Caller {
                    pane: Some("w4:p4".into()),
                    ..Default::default()
                },
                ..expected
            },
        )
        .unwrap_err()
        .to_string();
        assert!(
            other_caller.contains("preservation close expectation changed (caller)")
                && other_caller.contains("withdraws it once pane w2:p2 is gone")
                && other_caller.contains(&format!("last close attempt failed: {failure}")),
            "{other_caller}"
        );
    }

    fn tree_files(root: &Path) -> std::collections::BTreeMap<PathBuf, (u32, Vec<u8>)> {
        fn collect(
            root: &Path,
            dir: &Path,
            out: &mut std::collections::BTreeMap<PathBuf, (u32, Vec<u8>)>,
        ) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.file_name().unwrap() == ".git" {
                    continue;
                }
                let meta = fs::symlink_metadata(&path).unwrap();
                if meta.is_dir() {
                    collect(root, &path, out);
                } else {
                    let bytes = if meta.is_symlink() {
                        fs::read_link(&path)
                            .unwrap()
                            .as_os_str()
                            .as_encoded_bytes()
                            .to_vec()
                    } else {
                        fs::read(&path).unwrap()
                    };
                    out.insert(
                        path.strip_prefix(root).unwrap().into(),
                        (meta.permissions().mode(), bytes),
                    );
                }
            }
        }
        let mut out = std::collections::BTreeMap::new();
        collect(root, root, &mut out);
        out
    }

    #[test]
    fn reserved_capture_never_rewrites_a_pinned_recovery() {
        let repo = Repo::new(true);
        fs::write(repo.path.join("file"), b"saved\n").unwrap();
        let id = "1234567890abcdef1234567890abcdef";
        let saved = capture(&System::default(), &repo.path, id, None).unwrap();
        assert_eq!(saved.id, id);
        fs::write(repo.path.join("file"), b"replacement\n").unwrap();
        assert!(capture(&System::default(), &repo.path, id, None).is_err());
        assert_eq!(show(&System::default(), &repo.path, id).unwrap(), saved);
        assert_eq!(fs::read(repo.path.join("file")).unwrap(), b"replacement\n");
    }

    #[test]
    fn git_quoted_paths_decode_byte_exactly() {
        for (quoted, expected) in [
            (r#""name-\377""#, b"name-\xff".as_slice()),
            (r#""caf\303\251""#, "café".as_bytes()),
            (r#""a\tb\nc\"d\\e""#, b"a\tb\nc\"d\\e".as_slice()),
            ("plain name", b"plain name".as_slice()),
            (r#""\a\b\v\f\r""#, b"\x07\x08\x0b\x0c\r".as_slice()),
        ] {
            assert_eq!(unquote_path(quoted).unwrap(), expected, "{quoted}");
        }
    }

    #[test]
    fn malformed_quoted_paths_refuse_instead_of_changing_names() {
        for quoted in [
            r#""\400""#,
            r#""\37""#,
            r#""\q""#,
            r#""\000""#,
            "\"unterminated",
            "café",
            "bad\0name",
        ] {
            assert!(matches!(
                unquote_path(quoted),
                Err(Error::Refused(Refusal::UnsupportedPath(_)))
            ));
        }
    }

    #[derive(Debug)]
    enum Replacement {
        Destination(PathBuf),
        Ref(PathBuf, String),
        Parent(PathBuf),
        Created(PathBuf),
    }

    #[derive(Debug)]
    struct Interleaved {
        change: std::sync::Mutex<Option<Replacement>>,
        trigger: &'static str,
    }

    impl Interleaved {
        fn replace(&self, args: &[String]) -> crate::error::Result<()> {
            if args
                .windows(2)
                .any(|pair| pair[0] == "worktree" && pair[1] == self.trigger)
                && let Some(change) = self.change.lock().unwrap().take()
            {
                match change {
                    Replacement::Destination(to) => {
                        fs::create_dir(&to)?;
                        fs::write(to.join("keep"), b"replacement")?;
                    }
                    Replacement::Ref(repo, reference) => {
                        checked(
                            &System::default(),
                            &repo,
                            None,
                            &["update-ref", &reference, "HEAD"],
                        )
                        .unwrap();
                    }
                    Replacement::Parent(parent) => {
                        fs::rename(&parent, parent.with_extension("old"))?;
                        fs::create_dir(&parent)?;
                        fs::write(parent.join("keep"), b"replacement")?;
                    }
                    Replacement::Created(to) => {
                        fs::rename(&to, to.with_extension("old"))?;
                        fs::create_dir(&to)?;
                        fs::write(to.join("keep"), b"replacement")?;
                    }
                }
            }
            Ok(())
        }
    }
    impl Shell for Interleaved {
        fn run(&self, program: &str, args: &[String]) -> crate::error::Result<Output> {
            let output = System::default().run(program, args)?;
            self.replace(args)?;
            Ok(output)
        }
        fn run_bytes_bounded(
            &self,
            program: &str,
            args: &[String],
            timeout: std::time::Duration,
            limit: usize,
        ) -> crate::error::Result<crate::shell::BytesOutput> {
            let output = System::default().run_bytes_bounded(program, args, timeout, limit)?;
            self.replace(args)?;
            Ok(output)
        }
        fn run_input_bytes_bounded(
            &self,
            program: &str,
            args: &[String],
            input: &[u8],
            timeout: std::time::Duration,
            limit: usize,
        ) -> crate::error::Result<crate::shell::BytesOutput> {
            let output =
                System::default().run_input_bytes_bounded(program, args, input, timeout, limit)?;
            self.replace(args)?;
            Ok(output)
        }
    }

    /// Records the output limit of every byte read; runs nothing.
    #[derive(Debug, Default)]
    struct Limits(std::sync::Mutex<Vec<usize>>);
    impl Shell for Limits {
        fn run(&self, _: &str, _: &[String]) -> crate::error::Result<Output> {
            unreachable!("preservation byte reads only")
        }
        fn run_bytes_bounded(
            &self,
            _: &str,
            _: &[String],
            _: std::time::Duration,
            limit: usize,
        ) -> crate::error::Result<crate::shell::BytesOutput> {
            self.0.lock().unwrap().push(limit);
            Ok(crate::shell::BytesOutput {
                status: 0,
                stdout: Vec::new(),
                stderr: String::new(),
            })
        }
        fn run_input_bytes_bounded(
            &self,
            program: &str,
            args: &[String],
            _: &[u8],
            timeout: std::time::Duration,
            limit: usize,
        ) -> crate::error::Result<crate::shell::BytesOutput> {
            self.run_bytes_bounded(program, args, timeout, limit)
        }
    }

    #[test]
    fn preservation_reads_are_not_capped_by_the_detail_limit() {
        let shell = Limits::default();
        raw(&shell, Path::new("/repo"), &["ls-tree"]).unwrap();
        raw_input(
            &shell,
            Path::new("/repo"),
            &["cat-file", "--batch"],
            Some(b"oid\n"),
        )
        .unwrap();
        assert_eq!(*shell.0.lock().unwrap(), vec![READ_LIMIT, READ_LIMIT]);
        assert_ne!(READ_LIMIT, crate::shell::OUTPUT_LIMIT);
    }

    #[test]
    fn restore_rechecks_destination_identity() {
        for phase in ["list", "add"] {
            let repo = Repo::new(true);
            let saved = snapshot(&System::default(), &repo.path).unwrap();
            let to = repo.scratch.0.join("restored");
            let change = if phase == "list" {
                Replacement::Destination(to.clone())
            } else {
                Replacement::Created(to.clone())
            };
            let shell = Interleaved {
                change: std::sync::Mutex::new(Some(change)),
                trigger: phase,
            };
            let ledger = crate::ledger::Ledger::new(repo.scratch.0.join("state"));
            let error = restore(&shell, &ledger, &repo.path, &saved.id, &to, None).unwrap_err();
            assert!(error.to_string().contains("destination"), "{error}");
            assert_eq!(fs::read(to.join("keep")).unwrap(), b"replacement");
            assert!(!to.join("file").exists());
            assert_eq!(
                repo.git(&["rev-parse", &saved.ref_name]).trim(),
                saved.commit
            );
        }
    }

    #[test]
    fn restore_rechecks_ref_before_destination_creation() {
        let repo = Repo::new(true);
        let saved = snapshot(&System::default(), &repo.path).unwrap();
        let to = repo.scratch.0.join("restored");
        let shell = Interleaved {
            change: std::sync::Mutex::new(Some(Replacement::Ref(
                repo.path.clone(),
                saved.ref_name.clone(),
            ))),
            trigger: "list",
        };
        let ledger = crate::ledger::Ledger::new(repo.scratch.0.join("state"));
        let error = restore(&shell, &ledger, &repo.path, &saved.id, &to, None).unwrap_err();
        assert!(error.to_string().contains("ref already exists"), "{error}");
        assert!(!to.exists());
    }

    #[test]
    fn restore_rechecks_parent_before_destination_creation() {
        let repo = Repo::new(true);
        let saved = snapshot(&System::default(), &repo.path).unwrap();
        let parent = repo.scratch.0.join("parent");
        fs::create_dir(&parent).unwrap();
        let to = parent.join("restored");
        let shell = Interleaved {
            change: std::sync::Mutex::new(Some(Replacement::Parent(parent.clone()))),
            trigger: "list",
        };
        let ledger = crate::ledger::Ledger::new(repo.scratch.0.join("state"));
        assert!(restore(&shell, &ledger, &repo.path, &saved.id, &to, None).is_err());
        assert_eq!(fs::read(parent.join("keep")).unwrap(), b"replacement");
        assert!(!to.exists());
    }

    #[test]
    fn destination_parent_identity_is_pinned() {
        let scratch = Scratch::new().unwrap();
        let to = scratch.0.join("restored");
        let captured = Destination::capture(&to).unwrap();
        fs::create_dir(&to).unwrap();
        fs::write(to.join("keep"), b"replacement").unwrap();
        assert!(captured.validate().is_err());
        assert_eq!(fs::read(to.join("keep")).unwrap(), b"replacement");
        fs::remove_file(to.join("keep")).unwrap();
        fs::remove_dir(&to).unwrap();
        let captured = Destination::capture(&to).unwrap();
        let moved = scratch.0.with_extension("moved");
        fs::rename(&scratch.0, &moved).unwrap();
        fs::create_dir(&scratch.0).unwrap();
        fs::write(scratch.0.join("keep"), b"new parent").unwrap();
        assert!(captured.validate().is_err());
        assert_eq!(fs::read(scratch.0.join("keep")).unwrap(), b"new parent");
        fs::remove_dir_all(moved).unwrap();
    }

    #[test]
    fn non_utf8_and_accented_names_round_trip_byte_exactly() {
        let repo = Repo::new(true);
        repo.git(&["config", "core.quotePath", "false"]);
        let mut names: Vec<&[u8]> = vec!["café".as_bytes()];
        let non_utf8 = b"name-\xff";
        match fs::write(
            repo.path.join(std::ffi::OsStr::from_bytes(non_utf8)),
            b"exact content\n",
        ) {
            Ok(()) => names.push(non_utf8),
            Err(error) => {
                assert!(
                    !cfg!(target_os = "linux")
                        && (error.kind() == std::io::ErrorKind::InvalidFilename
                            || error.raw_os_error() == Some(nix::errno::Errno::EILSEQ as i32)),
                    "creating invalid-UTF-8 filename: {error}"
                );
                // APFS cannot represent this sub-case. Skip only invalid-UTF-8
                // names, never the accented-name or other byte-exact assertions.
                // Linux must exercise the invalid-UTF-8 round trip below.
                eprintln!("skipping invalid-UTF-8 filename sub-case: {error}");
            }
        }
        for name in &names {
            fs::write(
                repo.path.join(std::ffi::OsStr::from_bytes(name)),
                b"exact content\n",
            )
            .unwrap();
        }
        repo.git(&["add", "."]);
        for name in &names {
            fs::write(
                repo.path.join(std::ffi::OsStr::from_bytes(name)),
                b"working content\n",
            )
            .unwrap();
        }
        let untracked = std::ffi::OsStr::from_bytes(if names.contains(&non_utf8.as_slice()) {
            b"untracked-\xff\t\n\"\\"
        } else {
            b"untracked-\t\n\"\\"
        });
        fs::write(repo.path.join(untracked), b"untracked bytes\0\xff").unwrap();
        let saved = snapshot(&System::default(), &repo.path).unwrap();
        verify(&System::default(), &repo.path, &saved).unwrap();
        let restored = repo.scratch.0.join("restored");
        repo.git(&[
            "worktree",
            "add",
            "--detach",
            restored.to_str().unwrap(),
            &saved.commit,
        ]);
        assert_eq!(tree_files(&repo.path), tree_files(&restored));
        for name in &names {
            assert_eq!(
                fs::read(restored.join(std::ffi::OsStr::from_bytes(name))).unwrap(),
                b"working content\n"
            );
        }
        // A quoted tracked path must also be removable without renaming it.
        for name in &names {
            fs::remove_file(repo.path.join(std::ffi::OsStr::from_bytes(name))).unwrap();
        }
        fs::remove_file(repo.path.join(untracked)).unwrap();
        let removed = snapshot(&System::default(), &repo.path).unwrap();
        assert_eq!(
            repo.git(&["ls-tree", "--name-only", &removed.commit]),
            "file\n"
        );
    }

    #[test]
    fn tracked_directory_replaced_by_regular_file_round_trips() {
        let repo = Repo::new(true);
        fs::create_dir(repo.path.join("dir")).unwrap();
        fs::write(repo.path.join("dir/file"), b"old content").unwrap();
        repo.git(&["add", "."]);
        repo.git(&["commit", "-m", "tracked directory"]);
        fs::remove_dir_all(repo.path.join("dir")).unwrap();
        fs::write(repo.path.join("dir"), b"replacement file").unwrap();
        let saved = repo.round_trip();
        let restored = repo.scratch.0.join("restored");
        assert_eq!(fs::read(restored.join("dir")).unwrap(), b"replacement file");
        assert!(!restored.join("dir/file").exists());
        assert!(
            repo.git(&["ls-tree", &saved.commit, "dir"])
                .starts_with("100644 blob ")
        );
    }

    #[test]
    fn tracked_directory_replaced_by_symlink_never_captures_outside_content() {
        let repo = Repo::new(true);
        fs::create_dir(repo.path.join("dir")).unwrap();
        fs::write(repo.path.join("dir/file"), b"old content").unwrap();
        repo.git(&["add", "."]);
        repo.git(&["commit", "-m", "tracked directory"]);
        let outside = repo.scratch.0.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("file"), b"outside secret").unwrap();
        fs::remove_dir_all(repo.path.join("dir")).unwrap();
        symlink(&outside, repo.path.join("dir")).unwrap();
        let saved = repo.round_trip();
        let entry = repo.git(&["ls-tree", "-r", &saved.commit, "dir"]);
        assert!(entry.starts_with("120000 blob "), "{entry}");
        assert_eq!(entry.lines().count(), 1);
        assert_eq!(repo.git(&["ls-tree", "-r", &saved.commit, "dir/file"]), "");
        assert_eq!(
            fs::read_link(repo.scratch.0.join("restored/dir")).unwrap(),
            outside
        );
        fs::write(outside.join("file"), b"changed outside secret").unwrap();
        verify(&System::default(), &repo.path, &saved).unwrap();
    }

    #[test]
    fn modified_tracked_file() {
        let repo = Repo::new(true);
        fs::write(repo.path.join("file"), b"working\0bytes").unwrap();
        repo.round_trip();
    }

    #[test]
    fn quoted_names_keep_their_own_bytes_in_one_batch() {
        let repo = Repo::new(true);
        let names = ["we\"ird\nname", "tab\there", "caf\u{e9}", "plain"];
        for (index, name) in names.iter().enumerate() {
            fs::write(repo.path.join(name), format!("content {index}\0")).unwrap();
        }
        let saved = repo.round_trip();
        for (index, name) in names.iter().enumerate() {
            assert_eq!(
                fs::read(repo.scratch.0.join("restored").join(name)).unwrap(),
                format!("content {index}\0").as_bytes(),
                "{name:?}"
            );
        }
        verify(&System::default(), &repo.path, &saved).unwrap();
    }

    #[test]
    fn crlf_attributes_preserve_raw_bytes() {
        let repo = Repo::new(true);
        fs::write(repo.path.join(".gitattributes"), b"* text eol=lf\n").unwrap();
        let bytes = b"working\r\nbytes\r\n";
        fs::write(repo.path.join("file"), bytes).unwrap();
        let saved = repo.round_trip();
        assert!(saved.raw_worktree_bytes);
        assert_eq!(
            repo.git(&["cat-file", "blob", &format!("{}:file", saved.commit)])
                .as_bytes(),
            bytes
        );
        fs::write(repo.path.join("file"), b"working\nbytes\n").unwrap();
        assert!(matches!(
            verify(&System::default(), &repo.path, &saved),
            Err(Error::Refused(Refusal::VerificationFailed))
        ));
    }

    #[test]
    fn clean_filter_preserves_raw_bytes() {
        let repo = Repo::new(true);
        repo.git(&["config", "filter.x.clean", "tr a-z A-Z"]);
        fs::write(repo.path.join(".gitattributes"), b"file filter=x\n").unwrap();
        fs::write(repo.path.join("file"), b"staged lowercase\n").unwrap();
        repo.git(&["add", "file"]);
        fs::write(repo.path.join("file"), b"working lowercase\n").unwrap();
        let saved = repo.round_trip();
        assert_eq!(
            repo.git(&["cat-file", "blob", &format!("{}:file", saved.commit)]),
            "working lowercase\n"
        );
        assert_eq!(
            repo.git(&["cat-file", "blob", &format!("{}:file", saved.index_tree)]),
            "STAGED LOWERCASE\n"
        );
    }

    #[test]
    fn autocrlf_preserves_raw_bytes() {
        let repo = Repo::new(true);
        repo.git(&["config", "core.autocrlf", "true"]);
        fs::write(repo.path.join("file"), b"working\r\nbytes\r\n").unwrap();
        let saved = repo.round_trip();
        assert_eq!(
            repo.git(&["cat-file", "blob", &format!("{}:file", saved.commit)])
                .as_bytes(),
            b"working\r\nbytes\r\n"
        );
    }

    #[derive(Debug)]
    struct ConfigInjected {
        other: PathBuf,
    }

    impl ConfigInjected {
        fn args(&self, program: &str, args: &[String]) -> Vec<String> {
            let mut words = vec![
                "GIT_CONFIG_COUNT=1".into(),
                "GIT_CONFIG_KEY_0=core.worktree".into(),
                format!("GIT_CONFIG_VALUE_0={}", self.other.display()),
                program.into(),
            ];
            words.extend_from_slice(args);
            words
        }
    }

    impl Shell for ConfigInjected {
        fn run_bytes_bounded(
            &self,
            program: &str,
            args: &[String],
            timeout: std::time::Duration,
            limit: usize,
        ) -> crate::error::Result<crate::shell::BytesOutput> {
            System::default().run_bytes_bounded("env", &self.args(program, args), timeout, limit)
        }

        fn run_input_bytes_bounded(
            &self,
            program: &str,
            args: &[String],
            input: &[u8],
            timeout: std::time::Duration,
            limit: usize,
        ) -> crate::error::Result<crate::shell::BytesOutput> {
            System::default().run_input_bytes_bounded(
                "env",
                &self.args(program, args),
                input,
                timeout,
                limit,
            )
        }

        fn run(&self, program: &str, args: &[String]) -> crate::error::Result<Output> {
            System::default().run("env", &self.args(program, args))
        }

        fn run_input_bounded(
            &self,
            program: &str,
            args: &[String],
            input: &[u8],
            timeout: std::time::Duration,
        ) -> crate::error::Result<Output> {
            System::default().run_input_bounded("env", &self.args(program, args), input, timeout)
        }
    }

    #[test]
    fn config_environment_cannot_redirect_capture() {
        let repo = Repo::new(true);
        let other = Repo::new(true);
        fs::write(repo.path.join("file"), b"requested checkout\n").unwrap();
        fs::write(other.path.join("file"), b"wrong checkout\n").unwrap();
        let shell = ConfigInjected {
            other: other.path.clone(),
        };
        // Prove the injection was removed, even on Git versions that resolve
        // their worktree before consulting environment-injected configuration.
        assert!(
            !git(
                &shell,
                &repo.path,
                None,
                &["config", "--get", "core.worktree"]
            )
            .unwrap()
            .ok()
        );
        let saved = snapshot(&shell, &repo.path).unwrap();
        verify(&shell, &repo.path, &saved).unwrap();
        assert_eq!(
            repo.git(&["cat-file", "blob", &format!("{}:file", saved.commit)]),
            "requested checkout\n"
        );
        assert_eq!(
            fs::read(other.path.join("file")).unwrap(),
            b"wrong checkout\n"
        );
    }

    #[test]
    fn repository_core_worktree_redirect_refuses() {
        let repo = Repo::new(true);
        let other = Repo::new(true);
        repo.git(&["config", "core.worktree", other.path.to_str().unwrap()]);
        assert!(matches!(
            snapshot(&System::default(), &repo.path),
            Err(Error::Refused(Refusal::Redirected))
        ));
        assert_eq!(fs::read(repo.path.join("file")).unwrap(), b"base\n");
        assert_eq!(fs::read(other.path.join("file")).unwrap(), b"base\n");
    }

    #[test]
    fn staged_only_change() {
        let repo = Repo::new(true);
        fs::write(repo.path.join("file"), b"staged").unwrap();
        repo.git(&["add", "file"]);
        repo.round_trip();
    }

    #[test]
    fn staged_and_unstaged_same_file() {
        let repo = Repo::new(true);
        fs::write(repo.path.join("file"), b"staged").unwrap();
        repo.git(&["add", "file"]);
        fs::write(repo.path.join("file"), b"working").unwrap();
        repo.round_trip();
    }

    #[test]
    fn new_untracked_file() {
        let repo = Repo::new(true);
        fs::write(repo.path.join("new\nfile"), b"new").unwrap();
        repo.round_trip();
    }

    #[test]
    fn deleted_file() {
        let repo = Repo::new(true);
        fs::remove_file(repo.path.join("file")).unwrap();
        repo.round_trip();
    }

    #[test]
    fn renamed_file() {
        let repo = Repo::new(true);
        repo.git(&["mv", "file", "renamed"]);
        repo.round_trip();
    }

    #[test]
    fn executable_bit() {
        let repo = Repo::new(true);
        repo.git(&["config", "core.fileMode", "false"]);
        fs::set_permissions(repo.path.join("file"), fs::Permissions::from_mode(0o755)).unwrap();
        repo.round_trip();
    }

    #[test]
    fn symlink_round_trip() {
        let repo = Repo::new(true);
        symlink("missing-target", repo.path.join("link")).unwrap();
        repo.round_trip();
    }

    #[test]
    fn detached_head() {
        let repo = Repo::new(true);
        repo.git(&["checkout", "--detach"]);
        fs::write(repo.path.join("file"), b"detached").unwrap();
        assert!(matches!(repo.round_trip().head, Head::Detached { .. }));
    }

    #[test]
    fn unborn_head() {
        let repo = Repo::new(false);
        fs::write(repo.path.join("file"), b"staged").unwrap();
        repo.git(&["add", "."]);
        fs::write(repo.path.join("file"), b"working").unwrap();
        assert!(matches!(repo.round_trip().head, Head::Unborn { .. }));
    }

    #[test]
    fn empty_unborn_head() {
        let repo = Repo::new(false);
        repo.round_trip();
    }

    #[test]
    fn conflicted_index_refuses_without_mutation() {
        let repo = Repo::new(true);
        repo.git(&["checkout", "-b", "other"]);
        fs::write(repo.path.join("file"), b"other").unwrap();
        repo.git(&["commit", "-am", "other"]);
        repo.git(&["checkout", "main"]);
        fs::write(repo.path.join("file"), b"main").unwrap();
        repo.git(&["commit", "-am", "main"]);
        assert!(
            !git(&System::default(), &repo.path, None, &["merge", "other"])
                .unwrap()
                .ok()
        );
        let before = observe(&System::default(), &repo.path).unwrap();
        assert!(matches!(
            snapshot(&System::default(), &repo.path),
            Err(Error::Refused(Refusal::ConflictedIndex))
        ));
        assert_eq!(before, observe(&System::default(), &repo.path).unwrap());
    }

    #[test]
    fn nested_repository_refuses() {
        let repo = Repo::new(true);
        fs::create_dir(repo.path.join("nested")).unwrap();
        repo.git(&["-C", "nested", "init", "-b", "main"]);
        assert!(matches!(
            snapshot(&System::default(), &repo.path),
            Err(Error::Refused(Refusal::NestedRepository(_)))
        ));
    }

    #[test]
    fn ignored_nested_repository_and_unreadable_file_do_not_refuse() {
        let repo = Repo::new(true);
        fs::write(repo.path.join(".gitignore"), b"build/\nsecret\n").unwrap();
        fs::create_dir_all(repo.path.join("build/checkouts/package")).unwrap();
        repo.git(&["-C", "build/checkouts/package", "init", "-b", "main"]);
        fs::write(repo.path.join("secret"), b"private").unwrap();
        fs::set_permissions(repo.path.join("secret"), fs::Permissions::from_mode(0o0)).unwrap();
        let result = snapshot(&System::default(), &repo.path);
        fs::set_permissions(repo.path.join("secret"), fs::Permissions::from_mode(0o644)).unwrap();
        let saved = result.unwrap();
        let tree = repo.git(&["ls-tree", "-r", "--name-only", &saved.commit]);
        assert!(!tree.contains("build/"));
        assert!(!tree.contains("secret"));
        assert!(repo.path.join("build/checkouts/package/.git").exists());
    }

    #[test]
    fn unreadable_file_refuses() {
        let repo = Repo::new(true);
        fs::set_permissions(repo.path.join("file"), fs::Permissions::from_mode(0o0)).unwrap();
        let result = snapshot(&System::default(), &repo.path);
        fs::set_permissions(repo.path.join("file"), fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(
            result,
            Err(Error::Refused(Refusal::UnreadablePath(_)))
        ));
    }

    #[test]
    fn unsupported_socket_refuses() {
        // Keep the socket inside the checkout without macOS's long $TMPDIR.
        let scratch = Scratch::new().unwrap();
        let repo = Repo::new_in(scratch, true);
        let socket = repo.path.join("socket");
        assert!(socket.as_os_str().as_bytes().len() < 100);
        let _socket = std::os::unix::net::UnixListener::bind(socket).unwrap();
        assert!(matches!(
            snapshot(&System::default(), &repo.path),
            Err(Error::Refused(Refusal::UnsupportedFileType(_)))
        ));
    }

    #[test]
    fn unsupported_fifo_refuses() {
        let repo = Repo::new(true);
        let output = System::default()
            .run("mkfifo", &[repo.path.join("fifo").display().to_string()])
            .unwrap();
        assert!(output.ok());
        assert!(matches!(
            snapshot(&System::default(), &repo.path),
            Err(Error::Refused(Refusal::UnsupportedFileType(_)))
        ));
    }

    #[test]
    fn dirty_submodule_refuses() {
        let source = Repo::new(true);
        let repo = Repo::new(true);
        repo.git(&[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            source.path.to_str().unwrap(),
            "sub",
        ]);
        repo.git(&["commit", "-am", "submodule"]);
        fs::write(repo.path.join("sub/file"), b"dirty").unwrap();
        assert!(matches!(
            snapshot(&System::default(), &repo.path),
            Err(Error::Refused(Refusal::DirtySubmodule(_)))
        ));
    }

    #[test]
    fn cas_conflict_does_not_clobber() {
        let repo = Repo::new(true);
        let mut saved = snapshot(&System::default(), &repo.path).unwrap();
        let original = saved.commit.clone();
        saved.commit = repo.git(&["rev-parse", "HEAD"]).trim().into();
        assert!(matches!(
            pin(&System::default(), &repo.path, &saved),
            Err(Error::Refused(Refusal::RefConflict(_)))
        ));
        assert_eq!(repo.git(&["rev-parse", &saved.ref_name]).trim(), original);
    }

    #[test]
    fn ignored_files_are_excluded_and_recorded() {
        let repo = Repo::new(true);
        fs::write(repo.path.join(".gitignore"), b"ignored\n").unwrap();
        fs::write(repo.path.join("ignored"), b"private").unwrap();
        let saved = snapshot(&System::default(), &repo.path).unwrap();
        assert!(!saved.ignored_files_captured);
        assert!(
            !repo
                .git(&["ls-tree", "-r", &saved.commit])
                .contains("ignored")
        );
        assert_eq!(fs::read(repo.path.join("ignored")).unwrap(), b"private");
    }

    #[derive(Debug, Clone, Copy)]
    enum Injection {
        FailPin,
        ChangeWorking,
        ChangeHead,
        ChangeIndex,
    }

    #[derive(Debug)]
    struct Injected {
        path: PathBuf,
        injection: Injection,
    }

    impl Shell for Injected {
        fn run_input_bounded(
            &self,
            program: &str,
            args: &[String],
            input: &[u8],
            timeout: std::time::Duration,
        ) -> crate::error::Result<Output> {
            System::default().run_input_bounded(program, args, input, timeout)
        }

        fn run(&self, program: &str, args: &[String]) -> crate::error::Result<Output> {
            let pinning = args.iter().any(|arg| arg == "update-ref");
            if pinning && matches!(self.injection, Injection::FailPin) {
                return Ok(Output {
                    status: 1,
                    stdout: String::new(),
                    stderr: "injected write failure".into(),
                });
            }
            let out = System::default().run(program, args)?;
            if pinning && out.ok() {
                match self.injection {
                    Injection::ChangeWorking => fs::write(self.path.join("file"), b"concurrent")?,
                    Injection::ChangeHead => {
                        checked(
                            &System::default(),
                            &self.path,
                            None,
                            &["symbolic-ref", "HEAD", "refs/heads/concurrent"],
                        )
                        .unwrap();
                    }
                    Injection::ChangeIndex => {
                        checked(
                            &System::default(),
                            &self.path,
                            None,
                            &["update-index", "--assume-unchanged", "file"],
                        )
                        .unwrap();
                    }
                    Injection::FailPin => {}
                }
            }
            Ok(out)
        }
    }

    #[test]
    fn failed_write_leaves_live_content_and_index_byte_identical() {
        let repo = Repo::new(true);
        fs::write(repo.path.join("file"), b"staged").unwrap();
        repo.git(&["add", "file"]);
        fs::write(repo.path.join("file"), b"working").unwrap();
        fs::write(repo.path.join("untracked"), b"untracked").unwrap();
        let before = observe(&System::default(), &repo.path).unwrap();
        let files = tree_files(&repo.path);
        let shell = Injected {
            path: repo.path.clone(),
            injection: Injection::FailPin,
        };
        assert!(snapshot(&shell, &repo.path).is_err());
        assert_eq!(before, observe(&System::default(), &repo.path).unwrap());
        assert_eq!(files, tree_files(&repo.path));
        assert_eq!(repo.git(&["for-each-ref", "refs/dogsled/recovery/"]), "");
    }

    #[test]
    fn concurrent_checkout_changes_refuse_without_clearing() {
        for injection in [
            Injection::ChangeWorking,
            Injection::ChangeHead,
            Injection::ChangeIndex,
        ] {
            let repo = Repo::new(true);
            let shell = Injected {
                path: repo.path.clone(),
                injection,
            };
            assert!(snapshot(&shell, &repo.path).is_err(), "{injection:?}");
            assert!(repo.path.join("file").is_file());
            assert_ne!(repo.git(&["for-each-ref", "refs/dogsled/recovery/"]), "");
        }
    }

    #[test]
    fn unreadable_directory_refuses() {
        let repo = Repo::new(true);
        let dir = repo.path.join("unreadable");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o0)).unwrap();
        let result = snapshot(&System::default(), &repo.path);
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(
            result,
            Err(Error::Refused(Refusal::UnreadablePath(_)))
        ));
    }

    #[test]
    fn clean_submodule_is_captured_as_a_gitlink() {
        let source = Repo::new(true);
        let repo = Repo::new(true);
        repo.git(&[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            source.path.to_str().unwrap(),
            "sub",
        ]);
        let saved = snapshot(&System::default(), &repo.path).unwrap();
        assert!(
            repo.git(&["ls-tree", &saved.commit, "sub"])
                .starts_with("160000 commit ")
        );
        verify(&System::default(), &repo.path, &saved).unwrap();
    }

    #[test]
    fn normalize_rewrites_only_changed_paths() {
        let shell = System::default();
        let repo = Repo::new(false);
        for path in ["a/changed", "a/unchanged", "b/unchanged"] {
            let path = repo.path.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"base\n").unwrap();
        }
        repo.git(&["add", "."]);
        repo.git(&["commit", "-m", "base"]);
        let tree = repo.linked(&shell);
        let unchanged = ["a/unchanged", "b/unchanged"].map(|path| {
            let path = repo.path.join(path);
            let original = fs::File::open(&path).unwrap();
            (path, original)
        });
        fs::write(repo.path.join("a/changed"), b"edited\n").unwrap();
        fs::write(repo.path.join("b/draft"), b"untracked\n").unwrap();
        let saved = snapshot(&shell, &repo.path).unwrap();

        VerifiedRemoval::capture(&shell, &tree, &saved)
            .unwrap()
            .normalize(&shell, &tree)
            .unwrap();

        assert_eq!(repo.git(&["status", "--porcelain"]), "");
        for (path, original) in unchanged {
            assert_eq!(
                fs::metadata(path).unwrap().ino(),
                original.metadata().unwrap().ino()
            );
        }
    }

    #[test]
    fn normalize_recreates_deleted_file_without_rewriting_sibling() {
        let shell = System::default();
        let repo = Repo::new(true);
        let sibling = repo.path.join("sibling");
        fs::write(&sibling, b"unchanged\n").unwrap();
        repo.git(&["add", "sibling"]);
        repo.git(&["commit", "-m", "sibling"]);
        let original = fs::File::open(&sibling).unwrap();
        let tree = repo.linked(&shell);
        let deleted = repo.path.join("file");
        fs::remove_file(&deleted).unwrap();
        let saved = snapshot(&shell, &repo.path).unwrap();

        VerifiedRemoval::capture(&shell, &tree, &saved)
            .unwrap()
            .normalize(&shell, &tree)
            .unwrap();

        assert_eq!(fs::read(deleted).unwrap(), b"base\n");
        assert_eq!(
            fs::metadata(sibling).unwrap().ino(),
            original.metadata().unwrap().ino()
        );
    }

    #[test]
    fn normalize_refuses_edit_to_previously_unchanged_path() {
        let shell = System::default();
        let repo = Repo::new(true);
        let tree = repo.linked(&shell);
        let draft = repo.path.join("draft");
        fs::write(&draft, b"captured\n").unwrap();
        let saved = snapshot(&shell, &repo.path).unwrap();
        let removal = VerifiedRemoval::capture(&shell, &tree, &saved).unwrap();
        let unchanged = repo.path.join("file");
        fs::write(&unchanged, b"late edit\n").unwrap();

        assert!(removal.normalize(&shell, &tree).is_err());
        assert_eq!(fs::read(unchanged).unwrap(), b"late edit\n");
        assert_eq!(fs::read(draft).unwrap(), b"captured\n");
    }

    #[test]
    fn normalize_refuses_replaced_directory_between_writes() {
        let shell = System::default();
        let repo = Repo::new(false);
        for dir in ["a", "b"] {
            let dir = repo.path.join(dir);
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("file"), b"base\n").unwrap();
        }
        repo.git(&["add", "."]);
        repo.git(&["commit", "-m", "base"]);
        let tree = repo.linked(&shell);
        let first = Path::new(&tree.path).join("a");
        let second = repo.path.join("b/file");
        fs::remove_file(first.join("file")).unwrap();
        fs::remove_file(&second).unwrap();
        let saved = snapshot(&shell, &repo.path).unwrap();
        let removal = VerifiedRemoval::capture(&shell, &tree, &saved).unwrap();
        let moved = repo.scratch.0.join("moved");
        let outside = repo.scratch.0.join("outside");
        fs::create_dir(&outside).unwrap();
        AFTER_NORMALIZE_WRITE.with(|hook| {
            let (first, moved, outside) = (first.clone(), moved.clone(), outside.clone());
            hook.replace(Some(Box::new(move || {
                fs::rename(&first, moved).unwrap();
                symlink(outside, first).unwrap();
            })));
        });

        let result = removal.normalize(&shell, &tree);
        AFTER_NORMALIZE_WRITE.with(|hook| {
            hook.take();
        });

        let error = result.unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&Refusal::Destination(first.clone()).to_string())
        );
        assert_eq!(fs::read_link(first).unwrap(), outside);
        assert_eq!(fs::read(moved.join("file")).unwrap(), b"base\n");
        assert_eq!(fs::read(second).unwrap(), b"base\n");
        assert!(!outside.join("file").exists());
    }

    #[test]
    fn normalize_resume_restores_missing_unchanged_path_only() {
        let shell = System::default();
        let repo = Repo::new(true);
        let sibling = repo.path.join("sibling");
        fs::write(&sibling, b"unchanged\n").unwrap();
        repo.git(&["add", "sibling"]);
        repo.git(&["commit", "-m", "sibling"]);
        let original = fs::File::open(&sibling).unwrap();
        let tree = repo.linked(&shell);
        let draft = repo.path.join("draft");
        fs::write(&draft, b"captured\n").unwrap();
        let saved = snapshot(&shell, &repo.path).unwrap();
        let missing = repo.path.join("file");
        fs::remove_file(&missing).unwrap();
        fs::remove_file(draft).unwrap();

        VerifiedRemoval::resume(&shell, &tree, &saved)
            .unwrap()
            .normalize(&shell, &tree)
            .unwrap();

        assert_eq!(fs::read(missing).unwrap(), b"base\n");
        assert_eq!(
            fs::metadata(sibling).unwrap().ino(),
            original.metadata().unwrap().ino()
        );
    }

    #[test]
    fn verify_detects_working_and_index_changes() {
        let repo = Repo::new(true);
        let saved = snapshot(&System::default(), &repo.path).unwrap();
        fs::write(repo.path.join("file"), b"later").unwrap();
        assert!(verify(&System::default(), &repo.path, &saved).is_err());
        repo.git(&["add", "file"]);
        assert!(verify(&System::default(), &repo.path, &saved).is_err());
    }
}
