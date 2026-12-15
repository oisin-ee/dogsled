//! A linked worktree, the Herdr panes that hold it, and its removal: the repository's
//! `teardown`, Git's removal checks, the branch when it is integrated, and the anchor workspace
//! after the last child. `close` and `prune` share these rules.

use crate::diagnostic::Cause;
use crate::error::{Error, Result};
use crate::ledger::Ledger;
use crate::probe::Pane;
use crate::repository::{Settings, Values};
use crate::shell::Shell;
use std::path::{Path, PathBuf};

/// The lock reason that marks an agent-owned worktree. Any other lock belongs to someone else.
pub const AGENT_LOCK: &str = "agent:worktree";

/// The lock reasons of a worktree whose removal runs its teardown without the lifecycle lock:
/// one for an agent worktree, and one for a worktree that had no lock. Other work holds the
/// worktree, as it does for any lock that is not `AGENT_LOCK`, and so do older releases. When the
/// removal stopped, the next lifecycle operation that reads the reason puts back the one before.
pub const REMOVING_LOCK: &str = "agent:removing";
const REMOVING_UNLOCKED: &str = "agent:removing-unlocked";

/// The file in the Git common directory that names the main checkout's Herdr workspace when
/// `place` opened it. The last child's removal closes that workspace.
pub const ANCHOR_FILE: &str = "agent-worktree-anchor";

/// Where a removal parks a checkout's files, in the Git common directory. Git no longer lists
/// them, and nothing else uses them, so they are deleted without the lifecycle lock. Each
/// running removal holds `<generation>.lock` here, from teardown until its files are deleted.
const REMOVING: &str = "dogsled-removing";

/// Proof that this operation holds the repository-wide lifecycle mutex.
/// The mutex address depends only on the canonical Git common directory.
#[derive(Debug)]
pub struct Guard {
    common: PathBuf,
    lock: crate::ledger::Held,
    /// Checkout files that this operation parked. They are deleted after the lock is released.
    parked: std::cell::RefCell<Vec<Parked>>,
}

/// A running removal. Its lock shows other work that the removal runs, from its teardown until
/// Git forgets the checkout, or until its parked files are deleted.
struct Removing {
    path: PathBuf,
    lock: Option<crate::ledger::Lock>,
    /// `Some` after the removal marked the checkout.
    marked: Option<Before>,
}

/// A worktree's lock before a removal marked it.
#[derive(Debug, Clone, Copy)]
enum Before {
    Agent,
    Unlocked,
}

impl Before {
    fn mark(self) -> &'static str {
        match self {
            Self::Agent => REMOVING_LOCK,
            Self::Unlocked => REMOVING_UNLOCKED,
        }
    }

    fn reason(self) -> Option<&'static str> {
        match self {
            Self::Agent => Some(AGENT_LOCK),
            Self::Unlocked => None,
        }
    }
}

impl Removing {
    /// Only tried under the lifecycle lock, never waited for.
    fn begin(guard: &Guard, tree: &Linked) -> Result<Self> {
        let generation = &tree
            .identity
            .as_ref()
            .ok_or_else(|| refuse("missing checkout identity"))?
            .generation;
        let locks = Ledger::new(guard.common.join(REMOVING));
        let lock = locks
            .try_lock(generation)?
            .ok_or_else(|| refuse("another removal is removing this checkout"))?;
        Ok(Self {
            path: locks.lock_path(generation),
            lock: Some(lock),
            marked: None,
        })
    }

    /// Replace the checkout's lock reason with a removal mark, so that other work holds the
    /// checkout while its teardown runs without the lifecycle lock.
    fn mark(&mut self, shell: &dyn Shell, tree: &Linked) -> Result<()> {
        let previous = match lock_reason(shell, &tree.checkout, &tree.path)?.as_deref() {
            None => Before::Unlocked,
            Some(AGENT_LOCK) => Before::Agent,
            Some(other) => {
                return Err(refuse(&format!(
                    "{} is locked ({other}); it is not an agent worktree",
                    tree.path
                )));
            }
        };
        self.marked = Some(previous);
        let marked = (|| {
            if previous.reason().is_some() {
                git_ok(shell, &tree.checkout, &["worktree", "unlock", &tree.path])?;
            }
            git_ok(
                shell,
                &tree.checkout,
                &["worktree", "lock", "--reason", previous.mark(), &tree.path],
            )
        })();
        if marked.is_err() {
            let _ = put_back(shell, &tree.checkout, &tree.path, previous);
        }
        marked
    }

    /// Put back the lock reason that `mark` replaced, once the removal holds the lifecycle lock
    /// again. Refuse when someone changed the lock while the teardown ran.
    fn unmark(&mut self, shell: &dyn Shell, tree: &Linked) -> Result<()> {
        let Some(previous) = self.marked.take() else {
            return Ok(());
        };
        let now = lock_reason(shell, &tree.checkout, &tree.path)?;
        if now.as_deref() != Some(previous.mark()) {
            return Err(Error::Invalid(format!(
                "{} lost its removal mark during its teardown (now {}); it stays",
                tree.path,
                now.as_deref().unwrap_or("unlocked")
            )));
        }
        put_back(shell, &tree.checkout, &tree.path, previous)
    }
}

impl Drop for Removing {
    fn drop(&mut self) {
        if let Some(lock) = self.lock.take() {
            let _ = std::fs::remove_file(&self.path);
            drop(lock);
        }
    }
}

/// Whether `reason` is a removal's mark.
pub fn removing(reason: &str) -> bool {
    before_removal(reason).is_some()
}

/// The lock reason from before a removal's mark, or any other reason as it is.
pub fn unmarked(reason: Option<&str>) -> Option<&str> {
    match reason.and_then(before_removal) {
        Some(before) => before.reason(),
        None => reason,
    }
}

/// The worktree's lock before a removal marked it, when `reason` is a removal's mark.
fn before_removal(reason: &str) -> Option<Before> {
    [Before::Agent, Before::Unlocked]
        .into_iter()
        .find(|before| before.mark() == reason)
}

/// Replace a removal's mark, or no lock, with the lock from before it. Another lock reason stays.
fn put_back(shell: &dyn Shell, checkout: &Path, path: &str, previous: Before) -> Result<()> {
    let now = lock_reason(shell, checkout, path)?;
    match now.as_deref() {
        None => (),
        Some(reason) if before_removal(reason).is_some() => {
            git_ok(shell, checkout, &["worktree", "unlock", path])?;
        }
        Some(_) => return Ok(()),
    }
    if let Some(reason) = previous.reason() {
        git_ok(
            shell,
            checkout,
            &["worktree", "lock", "--reason", reason, path],
        )?;
    }
    Ok(())
}

/// A removed checkout's files, and the lock that tells a sweep that a removal is deleting them.
#[derive(Debug)]
struct Parked {
    dir: PathBuf,
    _deleting: crate::ledger::Lock,
}

impl Parked {
    fn delete(self) {
        if let Err(error) = std::fs::remove_dir_all(&self.dir)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!(
                "dogsled: {}: {error}; the next sweep deletes it",
                self.dir.display()
            );
            return;
        }
        let _ = std::fs::remove_file(self.dir.with_extension("lock"));
    }
}

/// A Git administrative directory and its write-once checkout generation.
/// Local capture canonicalizes administrative paths; stored and peer values stay unchanged.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Identity {
    pub common: PathBuf,
    pub gitdir: PathBuf,
    pub generation: String,
}

impl Identity {
    /// Normalize a fresh host-local registration, without rediscovering its generation.
    /// Never use this for stored evidence, peer values, or stale-request validation.
    pub(crate) fn normalize_local(self) -> Result<Self> {
        Ok(Self {
            common: self.common.canonicalize()?,
            gitdir: self.gitdir.canonicalize()?,
            generation: self.generation,
        })
    }
}

const CHECKOUT_ID: &str = "dogsled-checkout-id";

fn generation(gitdir: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(gitdir.join(CHECKOUT_ID)) {
        Ok(text) => {
            let id = text.trim();
            if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(
                    refuse("malformed checkout generation").because(Cause::CheckoutUnavailable)
                );
            }
            Ok(Some(id.into()))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

impl Guard {
    /// Read an existing checkout without creating its generation marker.
    pub fn observe(&self, shell: &dyn Shell, path: &str) -> Result<Option<Linked>> {
        let Some(tree) = snapshot(shell, path)? else {
            return Ok(None);
        };
        self.check_repository(shell, &tree.checkout)?;
        validate_identity(shell, &tree)?;
        if snapshot(shell, path)?.is_none_or(|now| now.head != tree.head) {
            return Err(refuse("HEAD moved during checkout observation")
                .because(Cause::CheckoutIdentityMismatch));
        }
        self.check_removal(&tree)?;
        Ok(Some(tree))
    }

    /// Fresh discovery only. Stale validation must never create a generation marker.
    pub fn discover(&self, shell: &dyn Shell, path: &str) -> Result<Option<Linked>> {
        let Some(mut tree) = snapshot(shell, path)? else {
            return Ok(None);
        };
        self.check_repository(shell, &tree.checkout)?;
        if tree.identity.is_none() {
            tree.identity = Some(self.discover_identity(&tree.gitdir)?);
        }
        validate_identity(shell, &tree)?;
        if snapshot(shell, path)?.is_none_or(|now| now.head != tree.head) {
            return Err(refuse("HEAD moved during checkout discovery")
                .because(Cause::CheckoutIdentityMismatch));
        }
        self.check_removal(&tree)?;
        Ok(Some(tree))
    }

    /// Discovery returns only the generation; it never supplies a new HEAD expectation.
    fn discover_identity(&self, gitdir: &Path) -> Result<Identity> {
        let gitdir = gitdir.canonicalize()?;
        let id = if let Some(id) = generation(&gitdir)? {
            id
        } else {
            use std::io::Write as _;
            let mut bytes = [0u8; 16];
            getrandom::fill(&mut bytes).map_err(|error| {
                Error::Invalid(format!("checkout generation: {error}")).because(Cause::IoFailed)
            })?;
            let id = bytes
                .iter()
                .fold(String::with_capacity(32), |mut id, byte| {
                    const HEX: &[u8; 16] = b"0123456789abcdef";
                    id.push(char::from(HEX[usize::from(byte >> 4)]));
                    id.push(char::from(HEX[usize::from(byte & 15)]));
                    id
                });
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(gitdir.join(CHECKOUT_ID))
            {
                Ok(mut marker) => {
                    writeln!(marker, "{id}")?;
                    marker.sync_all()?;
                    id
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    generation(&gitdir)?.ok_or_else(|| {
                        refuse("checkout generation disappeared")
                            .because(Cause::CheckoutUnavailable)
                    })?
                }
                Err(error) => return Err(error.into()),
            }
        };
        Ok(Identity {
            common: self.common.clone(),
            gitdir,
            generation: id,
        })
    }

    /// Establish an unmarked checkout only if the pinned directory and the pre-wait
    /// observation still agree. Discovery must not replace the request's HEAD.
    pub fn discover_unmarked(
        &self,
        shell: &dyn Shell,
        before: &Linked,
        pin: &Pin,
    ) -> Result<Linked> {
        pin.validate(before)?;
        let now = linked_or_detached(shell, &before.path)?.ok_or_else(|| {
            refuse("checkout identity is unreadable").because(Cause::CheckoutUnavailable)
        })?;
        let mut expected = before.tree();
        expected.identity.clone_from(&now.identity);
        if before.identity.is_some()
            || expected.drift(&now.tree()) == crate::cleanup::Drift::Identity
            || resolved(&before.gitdir) != resolved(&now.gitdir)
        {
            return Err(
                refuse("worktree identity changed").because(Cause::CheckoutIdentityMismatch)
            );
        }
        if before.head != now.head {
            return Err(refuse("HEAD moved before close").because(Cause::CheckoutIdentityMismatch));
        }
        self.check_repository(shell, &before.checkout)?;
        pin.validate(before)?;
        let mut tree = before.clone();
        tree.identity = Some(match now.identity {
            Some(identity) => identity,
            None => self.discover_identity(&before.gitdir)?,
        });
        pin.validate(before)?;
        validate_identity(shell, &tree)?;
        if snapshot(shell, &before.path)?.is_none_or(|now| now.head != before.head) {
            return Err(refuse("HEAD moved during checkout discovery")
                .because(Cause::CheckoutIdentityMismatch));
        }
        pin.validate(before)?;
        Ok(tree)
    }

    pub fn check_repository(&self, shell: &dyn Shell, checkout: &Path) -> Result<()> {
        if !self.lock.holds() {
            return Err(refuse("the repository lifecycle lock was not taken again"));
        }
        if common_dir(shell, checkout)?.canonicalize()? != self.common {
            return Err(
                refuse("repository identity changed").because(Cause::CheckoutIdentityMismatch)
            );
        }
        Ok(())
    }

    /// Park an unlocked checkout in the Git common directory, and make Git forget it. Its files
    /// are deleted after the lifecycle lock is released. `Some` says why Git keeps the
    /// checkout; nothing changed then.
    fn park(
        &self,
        shell: &dyn Shell,
        tree: &Linked,
        removing: &mut Removing,
    ) -> Result<Option<String>> {
        // Git's own check before `git worktree remove` deletes a checkout.
        let status = git(
            shell,
            Path::new(&tree.path),
            &["status", "--porcelain", "--ignore-submodules=none"],
        )?;
        if !status.ok() {
            return Ok(Some(status.stderr.trim().into()));
        }
        if !status.stdout.is_empty() {
            return Ok(Some(format!(
                "'{}' contains modified or untracked files",
                tree.path
            )));
        }
        let dir = removing.path.with_extension("");
        std::fs::create_dir(&dir)?;
        let moved = dir.join("checkout").display().to_string();
        // Like `remove`, `move` refuses a checkout with submodules.
        let out = git(
            shell,
            &tree.checkout,
            &["worktree", "move", &tree.path, &moved],
        )?;
        if !out.ok() {
            std::fs::remove_dir(&dir)?;
            return Ok(Some(out.stderr.trim().into()));
        }
        forget_parked(shell, &tree.checkout, &dir)?;
        let deleting = removing
            .lock
            .take()
            .ok_or_else(|| refuse("the removal lost its lock"))?;
        self.parked.borrow_mut().push(Parked {
            dir,
            _deleting: deleting,
        });
        Ok(None)
    }

    /// Run `step` without the lifecycle lock, then wait for the lock again. Other lifecycle work
    /// in the repository goes on meanwhile, so the caller validates what it holds afterwards.
    fn without<T>(&self, step: impl FnOnce() -> T) -> Result<T> {
        self.lock.without(step)
    }

    /// Wait without the lifecycle lock while a removal runs the teardown of `tree`, within
    /// `budget`. `true`: a removal ran, so the caller reads its outcome again.
    pub fn await_teardown(
        &self,
        tree: &crate::cleanup::Tree,
        budget: crate::budget::Budget,
    ) -> Result<bool> {
        let Some(identity) = &tree.identity else {
            return Ok(false);
        };
        let locks = Ledger {
            budget,
            ..Ledger::new(self.common.join(REMOVING))
        };
        if !locks.lock_path(&identity.generation).exists()
            || locks.try_lock(&identity.generation)?.is_some()
        {
            return Ok(false);
        }
        self.without(|| locks.wait_lock(&identity.generation).map(drop))??;
        Ok(true)
    }

    /// The lock reason of the worktree at `path`. A removal that stopped during its teardown
    /// left its mark: this puts back the reason from before it. A running removal keeps its
    /// mark, which holds the worktree.
    pub fn lock_reason(
        &self,
        shell: &dyn Shell,
        checkout: &Path,
        path: &str,
    ) -> Result<Option<String>> {
        let reason = lock_reason(shell, checkout, path)?;
        if let Some(previous) = reason.as_deref().and_then(before_removal)
            && self.restore(shell, checkout, path, previous)?
        {
            return Ok(previous.reason().map(Into::into));
        }
        Ok(reason)
    }

    /// Put back `previous` when the removal that marked `path` stopped. `false`: it runs.
    fn restore(
        &self,
        shell: &dyn Shell,
        checkout: &Path,
        path: &str,
        previous: Before,
    ) -> Result<bool> {
        let locks = Ledger::new(self.common.join(REMOVING));
        // Without its directory or generation, the checkout has no teardown running in it.
        let stopped = match snapshot(shell, path)?.and_then(|tree| tree.identity) {
            Some(identity) => match locks.try_lock(&identity.generation)? {
                Some(lock) => Some((locks.lock_path(&identity.generation), lock)),
                None => return Ok(false),
            },
            None => None,
        };
        put_back(shell, checkout, path, previous)?;
        if let Some((file, _lock)) = stopped {
            // The stopped removal can have deleted it already.
            match std::fs::remove_file(file) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => (),
            }
        }
        Ok(true)
    }

    /// Refuse a checkout whose removal runs its teardown without the lifecycle lock.
    pub fn check_removal(&self, tree: &Linked) -> Result<()> {
        let Some(identity) = &tree.identity else {
            return Ok(());
        };
        let locks = Ledger::new(self.common.join(REMOVING));
        if locks.lock_path(&identity.generation).exists()
            && locks.try_lock(&identity.generation)?.is_none()
        {
            return Err(
                refuse(&format!("{}: a removal is running its teardown", tree.path))
                    .because(Cause::CheckoutUnavailable),
            );
        }
        Ok(())
    }
}

/// Restore the lock reason of every worktree whose removal stopped during its teardown.
pub fn restore_stopped(guard: &Guard, shell: &dyn Shell, checkout: &Path) -> Result<()> {
    for listed in list(shell, checkout)? {
        if let Some(previous) = listed.lock.as_deref().and_then(before_removal) {
            guard.restore(shell, checkout, &listed.path, previous)?;
        }
    }
    Ok(())
}

/// Make Git forget the checkout parked in `dir`. For a checkout whose directory is gone,
/// `git worktree remove` deletes only Git's record of it.
fn forget_parked(shell: &dyn Shell, checkout: &Path, dir: &Path) -> Result<()> {
    let moved = dir.join("checkout");
    if moved.exists() {
        std::fs::rename(&moved, dir.join("files"))?;
    }
    git_ok(
        shell,
        checkout,
        &["worktree", "remove", &moved.display().to_string()],
    )
}

/// Finish removals that stopped after they parked a checkout. Git forgets a parked checkout that
/// it still lists. Every parked directory that no removal is deleting is deleted after the
/// lifecycle lock is released.
pub fn collect_parked(guard: &Guard, shell: &dyn Shell, checkout: &Path) -> Result<()> {
    let root = guard.common.join(REMOVING);
    let entries = match std::fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let locks = Ledger::new(root.clone());
    for entry in entries {
        let path = entry?.path();
        let Some(name) = path.file_stem().and_then(|name| name.to_str()) else {
            continue;
        };
        let dir = root.join(name);
        // A lock file goes with its directory, or alone when its directory is gone.
        if path != dir && dir.exists() {
            continue;
        }
        let Some(deleting) = locks.try_lock(name)? else {
            continue;
        };
        if !dir.exists() {
            std::fs::remove_file(dir.with_extension("lock"))?;
            continue;
        }
        let moved = dir.join("checkout").display().to_string();
        if raw_paths(shell, checkout)?
            .iter()
            .any(|path| same(path, &moved))
        {
            forget_parked(shell, checkout, &dir)?;
        }
        guard.parked.borrow_mut().push(Parked {
            dir,
            _deleting: deleting,
        });
    }
    Ok(())
}

/// Whether Git lists `path` only because a removal parked it and stopped before Git forgot it.
/// No other work may use it.
pub fn parked(path: &str) -> bool {
    let path = Path::new(path);
    path.file_name().is_some_and(|name| name == "checkout")
        && path
            .parent()
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .is_some_and(|name| name == REMOVING)
}

pub fn with_lifecycle<T>(
    shell: &dyn Shell,
    ledger: &Ledger,
    checkout: &Path,
    operation: impl FnOnce(&Guard) -> Result<T>,
) -> Result<T> {
    let common = common_dir(shell, checkout)?.canonicalize()?;
    let lock = Ledger {
        budget: ledger.budget,
        ..Ledger::new(common.clone())
    }
    .wait_lock("dogsled-lifecycle")?;
    let guard = Guard {
        common,
        lock,
        parked: std::cell::RefCell::default(),
    };
    let result = operation(&guard);
    let Guard { lock, parked, .. } = guard;
    // Preserve an unlock error on ordinary completion; Drop also unlocks on unwind.
    let result = result.and_then(|value| lock.release().map(|()| value));
    // Deleting a checkout's ignored build output can take minutes. Other lifecycle work in the
    // repository goes on meanwhile.
    let parked = parked.take();
    if !parked.is_empty() {
        crate::work::launch_test_barrier("REMOVAL_PARKED")?;
    }
    for parked in parked {
        parked.delete();
    }
    result
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linked {
    /// The main checkout.
    pub checkout: PathBuf,
    pub path: String,
    /// Empty for a detached worktree.
    pub branch: String,
    pub head: String,
    pub gitdir: PathBuf,
    pub identity: Option<Identity>,
}

/// Open handles keep both checkout-root and administrative inodes alive during a wait.
pub struct Pin {
    root: std::fs::File,
    admin: std::fs::File,
}

impl Pin {
    pub(crate) fn validate(&self, tree: &Linked) -> Result<()> {
        use std::os::unix::fs::MetadataExt as _;
        for (file, path) in [
            (&self.root, Path::new(&tree.path)),
            (&self.admin, &tree.gitdir),
        ] {
            let original = file.metadata()?;
            let current = std::fs::metadata(path)?;
            if original.dev() != current.dev() || original.ino() != current.ino() {
                return Err(
                    refuse("worktree identity changed").because(Cause::CheckoutIdentityMismatch)
                );
            }
        }
        Ok(())
    }
}

impl Linked {
    pub(crate) fn pin(&self) -> Result<Pin> {
        Ok(Pin {
            root: std::fs::File::open(&self.path)?,
            admin: std::fs::File::open(&self.gitdir)?,
        })
    }

    /// Compare checkout location and administrative identity without recapturing HEAD.
    pub(crate) fn matches_checkout(&self, expected: &crate::cleanup::Tree) -> bool {
        same(&self.path, &expected.path)
            && expected.identity.as_ref().is_none_or(|identity| {
                resolved(&identity.gitdir) == resolved(&self.gitdir)
                    && self.identity.as_ref().is_none_or(|now| now == identity)
            })
    }

    pub fn tree(&self) -> crate::cleanup::Tree {
        crate::cleanup::Tree {
            repo: self.checkout.display().to_string(),
            path: self.path.clone(),
            branch: self.branch.clone(),
            head: self.head.clone(),
            identity: self.identity.clone(),
        }
    }
}

/// One entry of `git worktree list --porcelain`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listed {
    pub path: String,
    pub branch: Option<String>,
    pub lock: Option<String>,
    /// Git calls it prunable: it is not a working tree any more, and `remove` refuses it.
    pub prunable: bool,
}

fn git_words(dir: &Path, args: &[&str]) -> Vec<String> {
    let mut words = vec!["-C".to_string(), dir.display().to_string()];
    words.extend(args.iter().map(ToString::to_string));
    words
}

fn git(shell: &dyn Shell, dir: &Path, args: &[&str]) -> Result<crate::shell::Output> {
    shell.run("git", &git_words(dir, args))
}

/// The execution directory must exist before allocating or starting a pane.
pub fn require_execution_directory(directory: &str) -> Result<()> {
    if !Path::new(directory).is_dir() {
        return Err(refuse("execution directory disappeared")
            .because(Cause::ExecutionDirectoryMissing)
            .in_directory(directory));
    }
    Ok(())
}

pub fn refuse(message: &str) -> Error {
    Error::Invalid(format!("refuse: {message}; nothing was closed"))
}

/// A close refusal a peer can name to its caller by `code`; this host still shows `message`.
pub fn refuse_as(code: crate::error::Refusal, message: &str) -> Error {
    Error::Refused {
        code,
        detail: format!("refuse: {message}; nothing was closed"),
    }
}

/// Resolve symlinks on the longest existing ancestor, so a missing subdirectory still matches.
pub fn resolved(path: &Path) -> PathBuf {
    for ancestor in path.ancestors() {
        if let Ok(root) = ancestor.canonicalize() {
            return path
                .strip_prefix(ancestor)
                .map_or(root.clone(), |suffix| root.join(suffix));
        }
    }
    path.to_path_buf()
}

pub fn same(a: &str, b: &str) -> bool {
    a == b || resolved(Path::new(a)) == resolved(Path::new(b))
}

fn inside(cwd: &str, tree: &str) -> bool {
    resolved(Path::new(cwd)).starts_with(resolved(Path::new(tree)))
}

/// The worktree that contains `cwd`, when it is a linked worktree on a branch. A detached
/// worktree is not one: it has no branch, so it is refused here.
pub fn linked(shell: &dyn Shell, cwd: &str) -> Result<Option<Linked>> {
    let tree = linked_or_detached(shell, cwd)?;
    if let Some(tree) = &tree
        && tree.branch.is_empty()
    {
        return Err(refuse(&format!(
            "{} is a detached worktree; `dogsled prune` removes it once its commit is on a remote",
            tree.path
        )));
    }
    Ok(tree)
}

/// The commit a checkout's HEAD points at.
pub fn head_sha(shell: &dyn Shell, path: &str) -> Result<String> {
    let out = git(shell, Path::new(path), &["rev-parse", "HEAD"])?;
    if !out.ok() {
        return Err(
            Error::Invalid(format!("{path}: cannot read HEAD: {}", out.stderr.trim()))
                .because(Cause::CheckoutUnavailable),
        );
    }
    let head = out.stdout.trim().to_string();
    if head.is_empty() {
        return Err(Error::Invalid(format!("{path}: HEAD names no commit"))
            .because(Cause::CheckoutUnavailable));
    }
    Ok(head)
}

/// The linked worktree that contains `cwd`. A detached one has an empty `branch`; no branch is
/// invented for it.
pub fn linked_or_detached(shell: &dyn Shell, cwd: &str) -> Result<Option<Linked>> {
    capture(shell, cwd, true)
}

/// Read-only capture for launch validation, including the main checkout.
pub fn snapshot(shell: &dyn Shell, cwd: &str) -> Result<Option<Linked>> {
    capture(shell, cwd, false)
}

/// The request observation and handles opened against the same directory tuple.
/// Missing locations or handles are absence candidates, never permission to close.
pub(crate) enum CloseCapture {
    Observed {
        tree: Linked,
        pin: Option<Pin>,
    },
    Missing {
        common: PathBuf,
        gitdir: PathBuf,
        path: String,
    },
}

impl CloseCapture {
    /// Bind missing-location evidence to saved identity before exposing the observation.
    pub(crate) fn bind_saved(
        self,
        saved: Option<&crate::cleanup::Tree>,
    ) -> Result<CloseObservation> {
        match self {
            Self::Observed { tree, pin } => Ok(CloseObservation::Live { tree, pin }),
            Self::Missing {
                common,
                gitdir,
                path,
            } => {
                if !saved.is_some_and(|saved| {
                    same(&saved.path, &path)
                        && saved.identity.as_ref().is_some_and(|identity| {
                            resolved(&identity.common) == resolved(&common)
                                && resolved(&identity.gitdir) == resolved(&gitdir)
                        })
                }) {
                    return Err(refuse("checkout identity is unreadable"));
                }
                Ok(CloseObservation::Missing)
            }
        }
    }
}

/// A missing observation can only reconcile verified absence under the lifecycle lock.
pub(crate) enum CloseObservation {
    Live { tree: Linked, pin: Option<Pin> },
    Missing,
}

#[cfg(test)]
std::thread_local! {
    pub(crate) static BEFORE_CLOSE_STAT: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
    pub(crate) static BEFORE_CLOSE_PIN: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
}

fn directory_key(metadata: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt as _;
    (metadata.dev(), metadata.ino())
}

fn missing(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

/// Locate directories without observing HEAD. The observation is bracketed by root/admin
/// stats, and subsequently opened handles must still name that captured tuple.
pub(crate) fn capture_close(shell: &dyn Shell, cwd: &str) -> Result<Option<CloseCapture>> {
    for attempt in 0..2 {
        let out = git(
            shell,
            Path::new(cwd),
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-common-dir",
                "--git-dir",
                "--show-toplevel",
            ],
        )?;
        if !out.ok() {
            return Ok(None);
        }
        let lines: Vec<_> = out.stdout.lines().map(str::trim).collect();
        let [common, admin, root] = lines[..] else {
            return Err(refuse("cannot locate checkout directories"));
        };
        if same(common, admin) {
            return Ok(None);
        }
        let keys = || -> std::io::Result<_> {
            Ok((
                directory_key(&std::fs::metadata(root)?),
                directory_key(&std::fs::metadata(admin)?),
            ))
        };
        #[cfg(test)]
        BEFORE_CLOSE_STAT.with(|hook| {
            if let Some(hook) = hook.borrow_mut().take() {
                hook();
            }
        });
        let before = match keys() {
            Ok(keys) => keys,
            Err(error) if missing(&error) => {
                return Ok(Some(CloseCapture::Missing {
                    common: resolved(Path::new(common)),
                    gitdir: resolved(Path::new(admin)),
                    path: resolved(Path::new(root)).display().to_string(),
                }));
            }
            Err(error) => return Err(error.into()),
        };
        let Some(tree) = linked_or_detached(shell, cwd)? else {
            if attempt == 0 {
                continue;
            }
            return Err(refuse("worktree identity changed during observation"));
        };
        match keys() {
            Ok(after)
                if before == after
                    && same(root, &tree.path)
                    && same(admin, &tree.gitdir.display().to_string()) => {}
            Err(error) if missing(&error) => {
                return Ok(Some(CloseCapture::Observed { tree, pin: None }));
            }
            Err(error) => return Err(error.into()),
            _ if attempt == 0 => continue,
            _ => return Err(refuse("worktree identity changed during observation")),
        }
        #[cfg(test)]
        BEFORE_CLOSE_PIN.with(|hook| {
            if let Some(hook) = hook.borrow_mut().take() {
                hook();
            }
        });
        let pin = match tree.pin() {
            Ok(pin) => pin,
            Err(Error::Io(error)) if missing(&error) => {
                return Ok(Some(CloseCapture::Observed { tree, pin: None }));
            }
            Err(error) => return Err(error),
        };
        if (
            directory_key(&pin.root.metadata()?),
            directory_key(&pin.admin.metadata()?),
        ) != before
        {
            return Err(refuse("worktree identity changed before pinning"));
        }
        match pin.validate(&tree) {
            Ok(()) => (),
            Err(Error::Io(error)) if missing(&error) => {
                return Ok(Some(CloseCapture::Observed { tree, pin: None }));
            }
            Err(error) => return Err(error),
        }
        return Ok(Some(CloseCapture::Observed {
            tree,
            pin: Some(pin),
        }));
    }
    Err(refuse("worktree identity changed during observation"))
}

fn capture(shell: &dyn Shell, cwd: &str, linked_only: bool) -> Result<Option<Linked>> {
    if !Path::new(cwd).is_dir() {
        return Ok(None);
    }
    let out = git(
        shell,
        Path::new(cwd),
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
            "--git-dir",
            "--show-toplevel",
            "HEAD",
            "--abbrev-ref",
            "HEAD",
        ],
    )?;
    // Administrative identity exists independently of HEAD in an unborn main checkout.
    let unborn;
    let output = if out.ok() {
        &out.stdout
    } else {
        if linked_only {
            return Ok(None);
        }
        let location = git(
            shell,
            Path::new(cwd),
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-common-dir",
                "--git-dir",
                "--show-toplevel",
            ],
        )?;
        if !location.ok() {
            return Ok(None);
        }
        let branch = git(shell, Path::new(cwd), &["symbolic-ref", "--short", "HEAD"])?;
        if !branch.ok() {
            return Err(refuse("cannot read checkout HEAD").because(Cause::CheckoutUnavailable));
        }
        let tip = git(
            shell,
            Path::new(cwd),
            &["rev-parse", "--verify", "--quiet", "HEAD"],
        )?;
        let head = tip.ok().then(|| tip.stdout.trim());
        unborn = format!(
            "{}\n{}\n{}\n",
            location.stdout.trim_end(),
            head.unwrap_or_default(),
            branch.stdout.trim()
        );
        &unborn
    };
    let lines: Vec<&str> = output.lines().map(str::trim).collect();
    let [common, dir, top, head, branch] = lines[..] else {
        return Err(
            Error::Invalid(format!("git rev-parse in {cwd} returned unexpected output"))
                .because(Cause::InvalidPayload),
        );
    };
    if linked_only && same(common, dir) {
        return Ok(None);
    }
    let common = Path::new(common).canonicalize()?;
    let checkout = if common.file_name().is_some_and(|name| name == ".git") {
        common
            .parent()
            .ok_or_else(|| {
                refuse("Git common directory has no parent").because(Cause::CheckoutUnavailable)
            })?
            .to_path_buf()
    } else {
        common.clone()
    };
    let gitdir = Path::new(dir).canonicalize()?;
    // Both administrative paths are canonical at this local capture boundary.
    let identity = generation(&gitdir)?.map(|generation| Identity {
        common,
        gitdir: gitdir.clone(),
        generation,
    });
    Ok(Some(Linked {
        head: head.into(),
        gitdir,
        identity,
        checkout,
        // Keep Git's checkout spelling for listings and removal commands, separate
        // from the canonical administrative paths stored in Identity.
        path: top.into(),
        branch: if branch == "HEAD" {
            String::new()
        } else {
            branch.into()
        },
    }))
}

/// Every worktree of the repository at `checkout`, the main checkout first. A parked checkout
/// is not one.
pub fn list(shell: &dyn Shell, checkout: &Path) -> Result<Vec<Listed>> {
    let out = git(shell, checkout, &["worktree", "list", "--porcelain"])?;
    if !out.ok() {
        return Err(Error::Invalid(format!(
            "cannot list worktrees in {}: {}",
            checkout.display(),
            out.stderr.trim()
        ))
        .because(Cause::CheckoutUnavailable));
    }
    let mut result: Vec<Listed> = Vec::new();
    for line in out.stdout.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            result.push(Listed {
                path: path.into(),
                ..Listed::default()
            });
        } else if let Some(current) = result.last_mut() {
            if let Some(branch) = line.strip_prefix("branch refs/heads/") {
                current.branch = Some(branch.into());
            } else if let Some(reason) = line.strip_prefix("locked") {
                current.lock = Some(reason.trim().into());
            } else if line == "prunable" || line.starts_with("prunable ") {
                current.prunable = true;
            }
        }
    }
    result.retain(|listed| !parked(&listed.path));
    Ok(result)
}

/// The lock reason of `path`, if it is locked. An empty reason is a lock without one.
pub fn lock_reason(shell: &dyn Shell, checkout: &Path, path: &str) -> Result<Option<String>> {
    Ok(list(shell, checkout)?
        .into_iter()
        .find(|w| same(&w.path, path))
        .and_then(|w| w.lock))
}

/// Read-only incarnation validation, including after a setup or teardown hook.
pub fn validate_identity(shell: &dyn Shell, tree: &Linked) -> Result<()> {
    let now = snapshot(shell, &tree.path)?;
    if tree.identity.is_none()
        || now.as_ref().is_none_or(|now| {
            now.identity != tree.identity
                || !same(&now.path, &tree.path)
                || now.branch != tree.branch
                || resolved(&now.checkout) != resolved(&tree.checkout)
        })
    {
        return Err(refuse(&format!("{}: worktree identity changed", tree.path))
            .because(Cause::CheckoutIdentityMismatch));
    }
    Ok(())
}

/// A pane can move independently of the repository mutex. Its cwd is comparison-only:
/// it must never select a different checkout for removal.
pub(crate) fn validate_pane_checkout(shell: &dyn Shell, pane: &Pane, tree: &Linked) -> Result<()> {
    let current = pane
        .cwd
        .as_deref()
        .map(|cwd| snapshot(shell, cwd))
        .transpose()?
        .flatten();
    if current.as_ref().is_none_or(|now| {
        resolved(&now.gitdir) != resolved(&tree.gitdir) || !now.matches_checkout(&tree.tree())
    }) {
        return Err(refuse("pane moved to another checkout"));
    }
    Ok(())
}

/// Check only cwd-based holders; workspace siblings can legitimately work elsewhere.
fn validate_holder_checkouts(shell: &dyn Shell, tree: &Linked, holders: &[&Pane]) -> Result<()> {
    let panes = crate::cleanup::current_panes(shell)?;
    for original in holders.iter().filter(|pane| {
        pane.cwd
            .as_deref()
            .is_some_and(|cwd| inside(cwd, &tree.path))
    }) {
        if let Some(current) = panes.iter().find(|pane| pane.pane_id == original.pane_id) {
            validate_pane_checkout(shell, current, tree)?;
        }
    }
    Ok(())
}

/// Absence needs a readable original repository, an unfiltered Git listing, and ENOENT
/// for both the checkout and its recorded administrative directory. Symlinks are not absent.
pub fn verified_absent(guard: &Guard, shell: &dyn Shell, tree: &crate::cleanup::Tree) -> bool {
    let Some(identity) = &tree.identity else {
        return false;
    };
    let missing = |path: &Path| {
        std::fs::symlink_metadata(path)
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    };
    resolved(&identity.common) == resolved(&guard.common)
        && guard.check_repository(shell, Path::new(&tree.repo)).is_ok()
        && raw_paths(shell, Path::new(&tree.repo)).is_ok_and(|listed| {
            !listed.iter().any(|path| {
                same(path, &tree.path)
                    || linked_or_detached(shell, path)
                        .ok()
                        .flatten()
                        .and_then(|live| live.identity)
                        .is_some_and(|live| live == *identity)
            })
        })
        && missing(Path::new(&tree.path))
        && missing(&identity.gitdir)
}

/// An unmarked request can prove disappearance from its captured root/admin locations.
/// This is read-only and cannot bless a replacement with a new generation.
pub(crate) fn verified_absent_unmarked(guard: &Guard, shell: &dyn Shell, tree: &Linked) -> bool {
    tree.identity.is_none()
        && guard.check_repository(shell, &tree.checkout).is_ok()
        && raw_paths(shell, &tree.checkout)
            .is_ok_and(|listed| !listed.iter().any(|path| same(path, &tree.path)))
        && [Path::new(&tree.path), &tree.gitdir]
            .into_iter()
            .all(|path| {
                std::fs::symlink_metadata(path)
                    .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
            })
}

fn raw_paths(shell: &dyn Shell, checkout: &Path) -> Result<Vec<String>> {
    let out = git(shell, checkout, &["worktree", "list", "--porcelain", "-z"])?;
    if !out.ok() {
        return Err(refuse("cannot list worktrees for absence verification"));
    }
    Ok(out
        .stdout
        .split('\0')
        .filter_map(|field| field.strip_prefix("worktree ").map(str::to_owned))
        .collect())
}

/// Why `git worktree remove` cannot remove `path` although its directory remains: Git no
/// longer lists it, calls it prunable, or its `.git` file is gone. `None` when Git still links
/// it or the directory is absent.
pub fn unlinked(shell: &dyn Shell, checkout: &Path, path: &str) -> Result<Option<&'static str>> {
    if !Path::new(path).exists() {
        return Ok(None);
    }
    let found = list(shell, checkout)?
        .into_iter()
        .find(|w| same(&w.path, path));
    Ok(unlinked_reason(path, found.map(|w| w.prunable)))
}

/// Why Git cannot remove the existing directory `path`, from Git's entry for it: `None` when Git
/// does not list it, otherwise whether Git calls it prunable.
pub fn unlinked_reason(path: &str, prunable: Option<bool>) -> Option<&'static str> {
    match prunable {
        None => Some("worktree unregistered by git"),
        Some(true) => Some("git marks the worktree prunable; git cannot remove it"),
        Some(false)
            if std::fs::symlink_metadata(Path::new(path).join(".git"))
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
        {
            Some("worktree has no .git file; git cannot remove it")
        }
        Some(false) => None,
    }
}

/// Herdr's view of the repository's worktrees: each path and its open workspace.
fn herdr_worktrees(shell: &dyn Shell, checkout: &Path) -> Result<Vec<serde_json::Value>> {
    let out = shell.run_ok(
        "herdr",
        &[
            "worktree".into(),
            "list".into(),
            "--cwd".into(),
            checkout.display().to_string(),
        ],
    )?;
    let value: serde_json::Value = serde_json::from_str(&out.stdout)?;
    Ok(value
        .pointer("/result/worktrees")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default())
}

/// The Herdr workspace that shows `path`, if one is open.
pub fn workspace(shell: &dyn Shell, checkout: &Path, path: &str) -> Result<Option<String>> {
    Ok(herdr_worktrees(shell, checkout)?
        .iter()
        .find(|w| w["path"].as_str().is_some_and(|p| same(p, path)))
        .and_then(|w| w["open_workspace_id"].as_str())
        .map(ToString::to_string))
}

/// Where a new tab for work in a directory belongs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Home {
    /// Not in a repository: the caller's workspace.
    Outside,
    /// The Herdr workspace that shows the repository.
    Shown(String),
    /// A repository that no Herdr workspace shows.
    Unshown,
}

/// The workspace that shows the repository at `cwd`: the workspace of the worktree that
/// contains `cwd`, else the main checkout's.
pub fn home(shell: &dyn Shell, cwd: &str) -> Result<Home> {
    let out = git(shell, Path::new(cwd), &["rev-parse", "--show-toplevel"])?;
    if !out.ok() {
        return Ok(Home::Outside);
    }
    let top = out.stdout.trim();
    let listed = herdr_worktrees(shell, Path::new(cwd))?;
    let open = |w: &serde_json::Value| w["open_workspace_id"].as_str().map(ToString::to_string);
    let own = listed
        .iter()
        .find(|w| w["path"].as_str().is_some_and(|p| same(p, top)))
        .and_then(open);
    let main = || {
        listed
            .iter()
            .find(|w| w["is_linked_worktree"] == false)
            .and_then(open)
    };
    Ok(own.or_else(main).map_or(Home::Unshown, Home::Shown))
}

/// Every pane that works in `path` or sits in the workspace that shows it.
pub fn holders<'a>(panes: &'a [Pane], path: &str, workspace: Option<&str>) -> Vec<&'a Pane> {
    panes
        .iter()
        .filter(|p| {
            (workspace.is_some() && p.workspace_id.as_deref() == workspace)
                || [p.cwd.as_deref(), p.foreground_cwd.as_deref()]
                    .into_iter()
                    .flatten()
                    .any(|cwd| inside(cwd, path))
        })
        .collect()
}

/// Why `pane` is busy, or `None` when closing it loses nothing: an idle or done agent, or a
/// shell with no foreground command. A working, blocked, or unknown agent is busy.
pub fn busy(shell: &dyn Shell, pane: &Pane) -> Result<Option<String>> {
    if let Some(agent) = &pane.agent {
        let status = pane.agent_status.as_deref().unwrap_or("unknown");
        return Ok((!matches!(status, "idle" | "done")).then(|| format!("{agent} {status}")));
    }
    Ok(crate::probe::foreground(shell, &pane.pane_id)?.map(|name| format!("running {name}")))
}

/// The Git common directory of the repository at `checkout`.
pub fn common_dir(shell: &dyn Shell, checkout: &Path) -> Result<PathBuf> {
    let out = git(
        shell,
        checkout,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    let dir = out.stdout.trim();
    if !out.ok() || dir.is_empty() {
        return Err(Error::Invalid(format!(
            "{} is not a Git checkout: {}",
            checkout.display(),
            out.stderr.trim()
        ))
        .because(Cause::CheckoutUnavailable));
    }
    Ok(dir.into())
}

/// Record `workspace` as the anchor that `place` opened for the main checkout.
pub fn record_anchor(shell: &dyn Shell, checkout: &Path, workspace: &str) -> Result<()> {
    std::fs::write(
        common_dir(shell, checkout)?.join(ANCHOR_FILE),
        format!("{workspace}\n"),
    )?;
    Ok(())
}

/// What removal did besides removing the worktree.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Removed {
    /// The branch is gone: it was integrated, so removal deleted it, or it was already gone.
    pub branch_deleted: bool,
    /// The anchor workspace closed after its last child.
    pub anchor_closed: Option<String>,
}

/// Remove `tree`: run the repository's `teardown` in it, close its holders and workspace,
/// unlock it, and remove it from Git with the checks of `git worktree remove` without force.
/// Its files are deleted after the lifecycle lock is released. A teardown failure keeps everything.
/// Then delete its branch when `integration::check` finds it integrated, and close the anchor
/// workspace when no linked worktree shows in Herdr any more. The caller has already refused a
/// dirty, foreign-locked, or busy worktree.
#[derive(Clone, Copy)]
pub struct Removal<'a> {
    pub guard: &'a Guard,
    pub workspace: Option<&'a str>,
    pub holders: &'a [&'a Pane],
    pub caller_workspace: Option<&'a str>,
    pub evidence: &'a crate::loss::Evidence,
}

pub fn remove(
    shell: &dyn Shell,
    ledger: &Ledger,
    tree: &Linked,
    removal: Removal<'_>,
) -> Result<Removed> {
    remove_inner(shell, ledger, tree, removal, None, None)
}

/// Only explicit owner/stopped-orphan close supplies a durable preservation operation.
/// Ordinary cleanup and native handoff retain the original clean-only contract.
pub fn remove_preserved(
    shell: &dyn Shell,
    ledger: &Ledger,
    tree: &Linked,
    removal: Removal<'_>,
    operation: &mut crate::preservation::Operation,
    original: &Pin,
) -> Result<Removed> {
    original.validate(tree)?;
    remove_inner(
        shell,
        ledger,
        tree,
        removal,
        Some(operation),
        Some(original),
    )
}

fn remove_inner(
    shell: &dyn Shell,
    ledger: &Ledger,
    tree: &Linked,
    removal: Removal<'_>,
    operation: Option<&mut crate::preservation::Operation>,
    original: Option<&Pin>,
) -> Result<Removed> {
    if operation.is_none()
        && let Some(reason) = crate::preservation::hold(ledger, &tree.tree())?
    {
        return Err(refuse(&reason));
    }
    let Removal { guard, holders, .. } = removal;
    // Git cannot remove it, and its content is unknown: close nothing, unlock nothing.
    if let Some(reason) = unlinked(shell, &tree.checkout, &tree.path)? {
        return Err(refuse(&format!(
            "{}: {reason}; directory remains",
            tree.path
        )));
    }
    guard.check_repository(shell, &tree.checkout)?;
    validate_identity(shell, tree)?;
    validate_holder_checkouts(shell, tree, holders)?;
    if let Some(original) = original {
        original.validate(tree)?;
    }
    let mut removing = Removing::begin(guard, tree)?;
    remove_held(
        shell,
        ledger,
        tree,
        removal,
        operation,
        original,
        &mut removing,
    )
}

/// The removal, while it holds its removal lock. An error keeps the checkout.
fn remove_held(
    shell: &dyn Shell,
    ledger: &Ledger,
    tree: &Linked,
    removal: Removal<'_>,
    mut operation: Option<&mut crate::preservation::Operation>,
    original: Option<&Pin>,
    removing: &mut Removing,
) -> Result<Removed> {
    use crate::preservation::Stage;
    let Removal {
        guard,
        workspace,
        holders,
        evidence,
        ..
    } = removal;
    let pin = tree.pin()?;
    run_teardown(
        removal,
        shell,
        ledger,
        tree,
        operation.as_deref_mut(),
        removing,
    )?;
    if verified_absent(guard, shell, &tree.tree()) {
        if let Some(operation) = operation.as_deref_mut() {
            operation.advance(ledger, Stage::Removed)?;
        }
        crate::cleanup::forget_matching(ledger, &tree.tree())?;
        return Ok(Removed::default());
    }
    pin.validate(tree)?;
    if let Some(original) = original {
        original.validate(tree)?;
    }
    validate_identity(shell, tree)?;
    if let Some(operation) = operation.as_deref_mut() {
        normalize_preserved(shell, ledger, tree, &pin, operation)?;
    } else if Path::new(&tree.path).is_dir() {
        // Native handoff and ordinary cleanup must still refuse teardown-generated dirt.
        recheck_loss(shell, tree, evidence)?;
        evidence.restore_deletions(shell, &tree.path)?;
    }
    pin.validate(tree)?;
    validate_holder_checkouts(shell, tree, holders)?;
    if let Some(operation) = operation.as_deref_mut() {
        let saved = operation
            .latest
            .as_ref()
            .ok_or_else(|| operation.refusal("missing final snapshot"))?;
        if head_sha(shell, &tree.path)? != saved.head.commit().unwrap_or_default()
            || !crate::loss::dirty_paths(shell, &tree.path, false)?.is_empty()
        {
            return Err(operation.refusal("normalized checkout changed before removal"));
        }
    }
    // Invariant: all hold checks (including final preservation capture/normalization)
    // run before any holder pane closes. Environment-attributed detached tool processes
    // lose their live holder after this point; do not rediscover ownership afterwards.
    // Leave their lifecycle alone: closing their clients does not authorize signalling them.
    close_holders(shell, ledger, workspace, holders)?;
    remove_git(shell, ledger, tree, removal, operation, original, removing)
}

fn remove_git(
    shell: &dyn Shell,
    ledger: &Ledger,
    tree: &Linked,
    removal: Removal<'_>,
    mut operation: Option<&mut crate::preservation::Operation>,
    original: Option<&Pin>,
    removing: &mut Removing,
) -> Result<Removed> {
    use crate::preservation::Stage;
    let Removal {
        guard,
        caller_workspace,
        evidence,
        ..
    } = removal;
    let pin = tree.pin()?;
    let lock = lock_reason(shell, &tree.checkout, &tree.path)?;
    match lock.as_deref() {
        None => (),
        Some(AGENT_LOCK) => {
            git_ok(shell, &tree.checkout, &["worktree", "unlock", &tree.path])?;
        }
        Some(other) => {
            return Err(Error::Invalid(format!(
                "{} is locked ({other}) after its panes closed; it is not an agent worktree",
                tree.path
            )));
        }
    }
    if let Some(operation) = operation.as_deref_mut() {
        pin.validate(tree)?;
        validate_identity(shell, tree)?;
        let saved = operation
            .latest
            .as_ref()
            .ok_or_else(|| operation.refusal("missing final snapshot"))?;
        if head_sha(shell, &tree.path)? != saved.head.commit().unwrap_or_default()
            || !crate::loss::dirty_paths(shell, &tree.path, false)?.is_empty()
        {
            return Err(operation.refusal("checkout changed after panes closed; removal refused"));
        }
    }
    if let Some(original) = original {
        original.validate(tree)?;
    }
    let kept = if same_device(Path::new(&tree.path), &guard.common)? {
        guard.park(shell, tree, removing)?
    } else {
        // Git cannot move a checkout to another file system, so it deletes the files while the
        // lock is held. Removing ignored build output can take as long as creating the checkout.
        let out = shell.run_setup(
            "git",
            &git_words(&tree.checkout, &["worktree", "remove", &tree.path]),
        )?;
        (!out.ok()).then(|| out.stderr.trim().to_string())
    };
    if let Some(reason) = kept {
        if verified_absent(guard, shell, &tree.tree()) {
            crate::cleanup::forget_matching(ledger, &tree.tree())?;
            return Ok(Removed::default());
        }
        validate_identity(shell, tree)?;
        if lock.is_some() && Path::new(&tree.path).exists() {
            git_ok(
                shell,
                &tree.checkout,
                &["worktree", "lock", "--reason", AGENT_LOCK, &tree.path],
            )?;
        }
        return Err(Error::Invalid(format!(
            "git worktree remove kept {} after its panes closed: {reason}",
            tree.path
        )));
    }
    if !verified_absent(guard, shell, &tree.tree()) {
        return Err(Error::Invalid(format!(
            "git worktree remove exited 0 but {} is still a worktree",
            tree.path
        )));
    }
    if let Some(operation) = operation {
        operation.advance(ledger, Stage::Removed)?;
        crate::work::launch_test_barrier("PRESERVATION_AFTER_REMOVE")?;
    }
    crate::cleanup::forget_matching(ledger, &tree.tree())?;
    let branch_deleted =
        !evidence.keeps_branch() && !tree.branch.is_empty() && delete_held(shell, tree, evidence)?;
    let anchor_closed = close_anchor(shell, &tree.checkout, caller_workspace)?;
    Ok(Removed {
        branch_deleted,
        anchor_closed,
    })
}

fn run_teardown(
    removal: Removal<'_>,
    shell: &dyn Shell,
    ledger: &Ledger,
    tree: &Linked,
    mut operation: Option<&mut crate::preservation::Operation>,
    removing: &mut Removing,
) -> Result<()> {
    use crate::preservation::Stage;
    if let Some(operation) = operation.as_deref() {
        operation.check_retry(&operation.expectation.mode)?;
        if matches!(
            operation.stage,
            Stage::TeardownComplete
                | Stage::FinalCaptured
                | Stage::Normalizing
                | Stage::Normalized
                | Stage::Removed
                | Stage::Finished
        ) {
            return Ok(());
        }
    }
    let settings = crate::repository::load(&tree.checkout)?;
    if let Some(operation) = operation.as_deref_mut() {
        let saved = operation
            .initial
            .as_ref()
            .ok_or_else(|| operation.refusal("missing initial capture"))?;
        crate::preservation::VerifiedRemoval::capture(shell, tree, saved)?;
        crate::close::validate_preservation(shell, ledger, operation, tree)?;
        operation.blocker = None;
        operation.advance(ledger, Stage::TeardownEntered)?;
        crate::work::launch_test_barrier("PRESERVATION_TEARDOWN_ENTERED")?;
    }
    // Teardown can take minutes, so other lifecycle work in the repository goes on meanwhile.
    // The removal's mark and lock hold the checkout until the removal has the lifecycle lock
    // again. A removal that stops keeps its mark, which the next operation puts back.
    let torn = if settings.worktree.teardown.is_empty() {
        Ok(())
    } else {
        removing.mark(shell, tree)?;
        let torn = removal.guard.without(|| {
            crate::work::launch_test_barrier("REMOVAL_TEARDOWN")?;
            teardown(shell, &settings, tree)
        })?;
        removing.unmark(shell, tree)?;
        torn
    };
    if let Err(error) = torn {
        return Err(if let Some(operation) = operation.as_deref_mut() {
            operation.blocker = Some(format!(
                "{}{error}; fix its cause, then close again to rerun it",
                crate::preservation::TEARDOWN_FAILED
            ));
            operation.save(ledger)?;
            operation.refusal(error)
        } else {
            error
        });
    }
    if let Some(operation) = operation {
        operation.advance(ledger, Stage::TeardownComplete)?;
        crate::work::launch_test_barrier("PRESERVATION_TEARDOWN_COMPLETE")?;
    }
    Ok(())
}

fn normalize_preserved(
    shell: &dyn Shell,
    ledger: &Ledger,
    tree: &Linked,
    pin: &Pin,
    operation: &mut crate::preservation::Operation,
) -> Result<()> {
    use crate::preservation::Stage;
    if operation.stage == Stage::Normalized {
        crate::close::validate_preservation(shell, ledger, operation, tree)?;
        return Ok(());
    }
    operation.capture_final(shell, ledger)?;
    let saved = operation
        .latest
        .as_ref()
        .ok_or_else(|| operation.refusal("missing final capture"))?;
    let now =
        snapshot(shell, &tree.path)?.ok_or_else(|| operation.refusal("checkout disappeared"))?;
    // An interrupted normalization resumes from the snapshot that it pinned.
    let resumed = operation.stage == Stage::Normalizing;
    let proof = if resumed {
        crate::preservation::VerifiedRemoval::resume(shell, &now, saved).map_err(|e| {
            operation.refusal(format!(
                "normalization was interrupted and cannot resume: {e}"
            ))
        })?
    } else {
        crate::preservation::VerifiedRemoval::capture(shell, &now, saved)?
    };
    let recovery = operation.recovery()?;
    if let Some(result) = &mut operation.result {
        result.recovery = Some(recovery);
        if !now.branch.is_empty() {
            let mut branch = crate::done::Branch {
                repo: now.checkout.display().to_string(),
                name: now.branch.clone(),
                ahead: 0,
                landed: false,
                gone: None,
            };
            crate::done::refresh_branch(shell, &mut branch)?;
            result.retained_branch = (!branch.landed).then_some(branch);
        }
    }
    operation.save(ledger)?;
    crate::work::launch_test_barrier("PRESERVATION_BEFORE_NORMALIZE")?;
    crate::close::validate_preservation(shell, ledger, operation, &now)?;
    pin.validate(tree)?;
    if !resumed {
        operation.advance(ledger, Stage::Normalizing)?;
        crate::work::launch_test_barrier("PRESERVATION_NORMALIZING")?;
    }
    proof
        .normalize(shell, &now)
        .map_err(|e| operation.refusal(e))?;
    operation.advance(ledger, Stage::Normalized)?;
    crate::work::launch_test_barrier("PRESERVATION_NORMALIZED")?;
    Ok(())
}

/// Pane and launch recovery effects begin only after teardown and incarnation validation.
fn close_holders(
    shell: &dyn Shell,
    ledger: &Ledger,
    workspace: Option<&str>,
    holders: &[&Pane],
) -> Result<()> {
    let open = crate::cleanup::current_panes(shell)?;
    for pane in holders {
        // Recovery can close a final shell only after teardown and incarnation validation.
        if pane.agent.is_none()
            && matches!(
                crate::launch::final_pane(ledger, shell, &pane.pane_id)?,
                crate::launch::PaneLaunch::Final
            )
        {
            if !crate::launch::close_final(ledger, shell, &pane.pane_id)? {
                return Err(refuse("launch changed before removal"));
            }
            continue;
        }
        let outside = workspace.is_none() || pane.workspace_id.as_deref() != workspace;
        if outside && open.iter().any(|p| p.pane_id == pane.pane_id) {
            shell.run_ok(
                "herdr",
                &["pane".into(), "close".into(), pane.pane_id.clone()],
            )?;
        }
    }
    if let Some(workspace) = workspace {
        shell.run_ok(
            "herdr",
            &["workspace".into(), "close".into(), workspace.into()],
        )?;
    }
    Ok(())
}

/// The loss rule, once more, after the repository's `teardown`. Teardown runs after the
/// callers' check, so it can leave a commit or content that no ref holds. The checkout, its
/// lock, its panes, and its item stay when it does.
fn recheck_loss(shell: &dyn Shell, tree: &Linked, evidence: &crate::loss::Evidence) -> Result<()> {
    // The commit the checkout holds now. The teardown can commit, and can detach HEAD, so the
    // branch tip the callers assessed is not always the tip now.
    let tip = head_sha(shell, &tree.path)?;
    let loss = evidence.assess(shell, &tip, Some(&tree.path))?;
    if !loss.loses_nothing() {
        return Err(refuse(&format!(
            "{}: the teardown left unsaved work ({}); the checkout, its lock, and its panes stay",
            tree.path,
            loss.detail()
        )));
    }
    Ok(())
}

fn same_device(a: &Path, b: &Path) -> Result<bool> {
    use std::os::unix::fs::MetadataExt as _;
    Ok(std::fs::metadata(a)?.dev() == std::fs::metadata(b)?.dev())
}

fn git_ok(shell: &dyn Shell, dir: &Path, args: &[&str]) -> Result<()> {
    let out = git(shell, dir, args)?;
    if out.ok() {
        Ok(())
    } else {
        Err(Error::Invalid(format!(
            "git {} in {}: {}",
            args.join(" "),
            dir.display(),
            out.stderr.trim()
        )))
    }
}

/// The repository's `teardown` commands, in the worktree.
fn teardown(shell: &dyn Shell, settings: &Settings, tree: &Linked) -> Result<()> {
    crate::repository::run(
        shell,
        "teardown",
        &settings.worktree.teardown,
        Values {
            main: &tree.checkout,
            path: &tree.path,
            branch: &tree.branch,
        },
    )
    .map_err(|e| Error::Invalid(format!("{e}; {} and its panes stay", tree.path)))
}

/// Delete the branch of a removed worktree when its work is in the default branch. A squash
/// merge is not an ancestor, so this is `-D` after dogsled's own check, not `-d`.
fn delete_held(shell: &dyn Shell, tree: &Linked, evidence: &crate::loss::Evidence) -> Result<bool> {
    let loss = evidence.assess(shell, &format!("refs/heads/{}", tree.branch), None)?;
    if !loss.loses_nothing() {
        return Ok(false);
    }
    git_ok(shell, &tree.checkout, &["branch", "-D", &tree.branch])?;
    crate::integration::forget_merged(shell, &tree.checkout.to_string_lossy(), &tree.branch)?;
    Ok(true)
}

/// Close the anchor workspace that `place` recorded, once no linked worktree is open in Herdr,
/// while it is unfocused, is not the caller's, and has one pane with no agent. A record that no
/// longer names the main checkout's workspace is dropped.
fn close_anchor(
    shell: &dyn Shell,
    checkout: &Path,
    caller_workspace: Option<&str>,
) -> Result<Option<String>> {
    let file = common_dir(shell, checkout)?.join(ANCHOR_FILE);
    let anchor = match std::fs::read_to_string(&file) {
        Ok(text) => text.trim().to_string(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let worktrees = herdr_worktrees(shell, checkout)?;
    let main = worktrees
        .iter()
        .find(|w| w["is_linked_worktree"] == false)
        .and_then(|w| w["open_workspace_id"].as_str());
    if anchor.is_empty() || main != Some(anchor.as_str()) {
        std::fs::remove_file(&file)?;
        return Ok(None);
    }
    let children = worktrees
        .iter()
        .any(|w| w["is_linked_worktree"] == true && w["open_workspace_id"].is_string());
    if children || caller_workspace == Some(anchor.as_str()) {
        return Ok(None);
    }
    let out = shell.run_ok("herdr", &["workspace".into(), "list".into()])?;
    let value: serde_json::Value = serde_json::from_str(&out.stdout)?;
    let idle = value
        .pointer("/result/workspaces")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .find(|w| w["workspace_id"] == anchor.as_str())
        .is_some_and(|w| w["focused"] == false && w["pane_count"] == 1);
    let agentless = crate::cleanup::current_panes(shell)?
        .iter()
        .filter(|p| p.workspace_id.as_deref() == Some(anchor.as_str()))
        .all(|p| p.agent.is_none());
    if !idle || !agentless {
        return Ok(None);
    }
    shell.run_ok(
        "herdr",
        &["workspace".into(), "close".into(), anchor.clone()],
    )?;
    std::fs::remove_file(&file)?;
    Ok(Some(anchor))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::Output;

    /// Real Git, outside any hook environment, and a Herdr with nothing open.
    #[derive(Debug, Default)]
    struct RealGit;

    impl Shell for RealGit {
        fn run(&self, program: &str, args: &[String]) -> Result<Output> {
            if program == "herdr" {
                return Ok(Output {
                    status: 0,
                    stdout: r#"{"result":{"panes":[],"worktrees":[]}}"#.into(),
                    stderr: String::new(),
                });
            }
            let mut command = std::process::Command::new(program);
            for (key, _) in std::env::vars_os() {
                if key.to_string_lossy().starts_with("GIT_") {
                    command.env_remove(key);
                }
            }
            let out = command.args(args).output()?;
            Ok(Output {
                status: out.status.code().unwrap_or(-1),
                stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            })
        }
    }

    fn aliased_registration() -> (Ledger, crate::cleanup::Tree) {
        let root = std::env::temp_dir().join(crate::ledger::new_id());
        let repo = root.join("repo");
        let admin = repo.join(".git/worktrees/feature");
        std::fs::create_dir_all(&admin).unwrap();
        // A registration must retain its supplied generation, not adopt the current marker.
        std::fs::write(
            admin.join(CHECKOUT_ID),
            "ffffffffffffffffffffffffffffffff\n",
        )
        .unwrap();
        let home = root.join("home");
        std::os::unix::fs::symlink(&repo, &home).unwrap();
        let tree = crate::cleanup::Tree {
            repo: home.display().to_string(),
            path: home.join(".worktrees/feature").display().to_string(),
            branch: "feature".into(),
            head: "head".into(),
            identity: Some(Identity {
                common: home.join(".git"),
                gitdir: home.join(".git/worktrees/feature"),
                generation: "0123456789abcdef0123456789abcdef".into(),
            }),
        };
        (Ledger::new(root), tree)
    }

    #[test]
    fn identity_equality_compares_recorded_fields_without_resolving_aliases() {
        let (ledger, tree) = aliased_registration();
        let aliased = tree.identity.unwrap();
        let canonical = aliased.clone().normalize_local().unwrap();
        let decoded: Identity =
            serde_json::from_value(serde_json::to_value(&aliased).unwrap()).unwrap();
        assert_eq!(decoded.common, aliased.common);
        assert_eq!(decoded.gitdir, aliased.gitdir);
        assert_eq!(decoded, aliased);
        for identity in [
            Identity {
                common: aliased.common.clone(),
                ..canonical.clone()
            },
            Identity {
                gitdir: aliased.gitdir.clone(),
                ..canonical.clone()
            },
            Identity {
                generation: "ffffffffffffffffffffffffffffffff".into(),
                ..canonical.clone()
            },
        ] {
            assert_ne!(canonical, identity);
        }
        assert_ne!(canonical, aliased);
        std::fs::remove_file(ledger.dir.join("home")).unwrap();
        assert_eq!(decoded, aliased);
        assert_ne!(canonical, aliased);
        std::os::unix::fs::symlink(&ledger.dir, ledger.dir.join("home")).unwrap();
        assert_eq!(decoded, aliased);
        assert_ne!(canonical, aliased);
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn local_registration_normalizes_paths_but_preserves_generation_and_spelling() {
        let (ledger, tree) = aliased_registration();
        let expected = crate::cleanup::Tree {
            identity: Some(tree.identity.clone().unwrap().normalize_local().unwrap()),
            ..tree.clone()
        };
        let pending = crate::prepare::Pending {
            request_id: "request".into(),
            tree,
        };
        crate::cleanup::remember(&ledger, pending.tree.clone()).unwrap();
        crate::preparation_store::record_pending(&ledger, &pending).unwrap();
        assert_eq!(
            crate::host_store::trees(&ledger).unwrap(),
            std::slice::from_ref(&expected)
        );
        let records = crate::preparation_store::pending(&ledger).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].request_id, pending.request_id);
        assert_eq!(records[0].tree, expected);
        std::fs::remove_file(ledger.dir.join("home")).unwrap();
        assert!(crate::cleanup::remember(&ledger, pending.tree.clone()).is_err());
        assert!(crate::preparation_store::record_pending(&ledger, &pending).is_err());
        assert_eq!(crate::host_store::trees(&ledger).unwrap(), [expected]);
        assert_eq!(crate::preparation_store::pending(&ledger).unwrap(), records);
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn generic_identity_storage_preserves_recorded_paths_after_alias_disappears() {
        let (ledger, tree) = aliased_registration();
        let pending = crate::prepare::Pending {
            request_id: "request".into(),
            tree: tree.clone(),
        };
        crate::host_store::put_trees(&ledger, std::slice::from_ref(&tree)).unwrap();
        crate::preparation_store::put_pending(&ledger, std::slice::from_ref(&pending)).unwrap();
        assert_eq!(
            crate::host_store::trees(&ledger).unwrap(),
            std::slice::from_ref(&tree)
        );
        assert_eq!(
            crate::preparation_store::pending(&ledger).unwrap(),
            std::slice::from_ref(&pending)
        );
        std::fs::remove_file(ledger.dir.join("home")).unwrap();
        assert_eq!(crate::host_store::trees(&ledger).unwrap(), [tree]);
        assert_eq!(
            crate::preparation_store::pending(&ledger).unwrap(),
            [pending]
        );
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn a_sweep_finishes_removals_that_stopped() {
        let shell = RealGit;
        let checkout = std::env::temp_dir()
            .join(crate::ledger::new_id())
            .join("repo");
        std::fs::create_dir_all(&checkout).unwrap();
        let checkout = checkout.canonicalize().unwrap();
        let repo = checkout.display().to_string();
        let path = format!("{repo}/.worktrees/x");
        let torn = format!("{repo}/.worktrees/y");
        let removing = checkout.join(".git").join(REMOVING);
        std::fs::create_dir_all(removing.join("moved")).unwrap();
        let moved = removing.join("moved/checkout").display().to_string();
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec![
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "init",
            ],
            vec!["worktree", "add", "-q", "-b", "x", &path],
            // One removal stopped after Git moved its checkout.
            vec!["worktree", "move", &path, &moved],
            // Another stopped during its teardown.
            vec!["worktree", "add", "-q", "-b", "y", &torn],
            vec!["worktree", "lock", "--reason", REMOVING_LOCK, &torn],
        ] {
            git_ok(&shell, &checkout, &args).unwrap();
        }
        // Another stopped after Git forgot its checkout.
        std::fs::create_dir_all(removing.join("forgotten/files/node_modules")).unwrap();
        // A third is still deleting its files.
        std::fs::create_dir_all(removing.join("deleting/files")).unwrap();
        let deleting = Ledger::new(removing.clone())
            .try_lock("deleting")
            .unwrap()
            .unwrap();
        assert!(raw_paths(&shell, &checkout).unwrap().contains(&moved));
        assert!(
            list(&shell, &checkout)
                .unwrap()
                .iter()
                .all(|w| w.path != moved)
        );
        let ledger = Ledger::new(checkout.join("state"));
        with_lifecycle(&shell, &ledger, &checkout, |guard| {
            restore_stopped(guard, &shell, &checkout)?;
            collect_parked(guard, &shell, &checkout)
        })
        .unwrap();
        assert_eq!(
            lock_reason(&shell, &checkout, &torn).unwrap().as_deref(),
            Some(AGENT_LOCK)
        );
        assert!(!raw_paths(&shell, &checkout).unwrap().contains(&moved));
        let mut left = std::fs::read_dir(&removing)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect::<Vec<_>>();
        left.sort();
        assert_eq!(left, ["deleting", "deleting.lock"]);
        drop(deleting);
        std::fs::remove_dir_all(checkout.parent().unwrap()).unwrap();
    }
}
