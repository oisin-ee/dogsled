//! Conservative cleanup plans. Every destructive action revalidates local state.
//!
//! One survey serves two scopes. `prune` sees every class and removes what a person confirms.
//! The `serve` sweep sees only entries whose removal loses nothing and applies them unasked.

use crate::diagnostic::{Cause, Holder, HolderKind};
use crate::error::{Error, Result};
use crate::ledger::Ledger;
use crate::node::Node;
#[cfg(test)]
use crate::node::Snapshot;
use crate::probe::{Agent, Pane};
use crate::shell::Shell;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

const DAY: u64 = 86_400_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tree {
    pub repo: String,
    pub path: String,
    pub branch: String,
    #[serde(default)]
    pub head: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<crate::worktree::Identity>,
}

/// How a tree found after the plan relates to the planned tree.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Drift {
    Same,
    /// The same repository, path, and branch at a new commit: live work, so a skip that the next
    /// survey re-plans.
    HeadMoved,
    /// Another repository, path, or branch: another tree, so a failure.
    Identity,
}

impl Tree {
    pub(crate) fn same_worktree(&self, now: &Tree) -> bool {
        crate::worktree::same(&self.repo, &now.repo)
            && crate::worktree::same(&self.path, &now.path)
            && self.identity == now.identity
    }

    /// Compare `now`, a fresh listing, with this planned tree. Every recheck uses this, so a new
    /// commit is a skip and an identity change is a failure on each path.
    pub(crate) fn drift(&self, now: &Tree) -> Drift {
        if !self.same_worktree(now) || self.branch != now.branch {
            Drift::Identity
        } else if self.head != now.head {
            Drift::HeadMoved
        } else {
            Drift::Same
        }
    }

    /// The skip reason for `Drift::HeadMoved`.
    fn head_moved(&self, subject: &str, now: &str) -> String {
        format!(
            "refuse {subject}: HEAD moved since the survey ({} -> {now})",
            self.head
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub class: String,
    pub id: String,
    pub detail: String,
    pub removable: bool,
    pub tree: Option<Tree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dirty_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dirty_count: Option<usize>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Plan {
    pub entries: Vec<Entry>,
}

impl Plan {
    /// Keep only the entries of the checkout at `path`: its linked worktree, on a branch or
    /// detached, and the build output in it. A main checkout has only build output. `same`
    /// compares two checkout paths on the surveyed host. An empty `classes` slice keeps every
    /// matching class. An empty selection is an error that includes any repository skips.
    pub fn retain_checkout(
        &mut self,
        path: &str,
        classes: &[String],
        same: impl Fn(&str, &str) -> bool,
    ) -> Result<()> {
        let skipped = self
            .entries
            .iter()
            .filter(|e| e.class == "repositories" && !e.removable)
            .map(|e| format!("doctor skipped repository {}: {}", e.id, e.detail))
            .collect::<Vec<_>>();
        self.entries.retain(|e| {
            (classes.is_empty() || classes.contains(&e.class))
                && match e.class.as_str() {
                    "worktrees" => same(&e.id, path),
                    "targets" => e.tree.as_ref().is_some_and(|t| same(&t.path, path)),
                    _ => false,
                }
        });
        if self.entries.is_empty() {
            let detail = if skipped.is_empty() {
                "dogsled doctor lists the candidates".to_owned()
            } else {
                skipped.join("; ")
            };
            return Err(Error::Invalid(format!(
                "no cleanup candidate in checkout {path}; {detail}"
            )));
        }
        Ok(())
    }
}

/// Who reads a survey. `Prune` is `doctor` and `prune`: every class, with removal after a
/// person confirms it. `Sweep` is the `serve` sweep: only entries whose removal loses nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Prune,
    Sweep,
}

/// A process and its working directory, from the host's process table.
#[derive(Debug, Clone)]
pub struct Proc {
    pub pid: u32,
    /// 0 when the parent is unknown; ancestry cannot attribute such a process.
    pub ppid: u32,
    pub cwd: std::path::PathBuf,
    pub pane: Option<PaneIdentity>,
}

/// Only the two inherited fields needed for ownership, never the rest of the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneIdentity {
    pane: String,
    socket: std::path::PathBuf,
}

impl PaneIdentity {
    fn environment<'a>(mut entries: impl DoubleEndedIterator<Item = &'a [u8]>) -> Option<Self> {
        use std::os::unix::ffi::OsStrExt as _;
        // Only non-final entries prove a terminator. Linux split keeps an empty final
        // entry for a trailing NUL; sysinfo removes delimiters, so its last entry is
        // always untrusted. A truncated pane ID or socket must never grant ownership.
        entries.next_back()?;
        let mut pane = None;
        let mut socket = None;
        for entry in entries.filter(|entry| !entry.is_empty()) {
            if let Some(value) = entry.strip_prefix(b"HERDR_PANE_ID=") {
                if pane.is_some() || value.is_empty() {
                    return None;
                }
                pane = Some(std::str::from_utf8(value).ok()?.to_owned());
            } else if let Some(value) = entry.strip_prefix(b"HERDR_SOCKET_PATH=") {
                if socket.is_some() || value.is_empty() {
                    return None;
                }
                socket = Some(Path::new(std::ffi::OsStr::from_bytes(value)).to_path_buf());
            }
        }
        Some(Self {
            pane: pane?,
            socket: socket?,
        })
    }
}

#[cfg(target_os = "macos")]
fn process_identity(pid: u32) -> Option<PaneIdentity> {
    use std::os::unix::ffi::OsStrExt as _;
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    // sysinfo 0.40.1's get_process_infos calls sysctl(3) with the full numeric MIB
    // [CTL_KERN, KERN_PROCARGS2, pid], not a name/format lookup. Its parsed environment
    // preserves spaces/newlines, unlike `ps -E`. Refresh only this pid, without CPU,
    // disk, or whole-table sampling. A fresh System cannot reuse stale environment data.
    let mut system = System::new().ok()?;
    let pid = Pid::from_u32(pid);
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_environ(UpdateKind::Always),
    );
    // EPERM, exited processes, and empty environments provide no identity evidence.
    PaneIdentity::environment(
        system
            .process(pid)?
            .environ()
            .iter()
            .map(|entry| entry.as_bytes()),
    )
}

#[cfg(not(target_os = "macos"))]
fn process_identity(pid: u32) -> Option<PaneIdentity> {
    let bytes = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    PaneIdentity::environment(bytes.split(|b| *b == 0))
}

/// The socket used by the same Herdr CLI that lists these panes. Pane IDs alone are not
/// unique across servers. Failed discovery disables environment attribution, not holds.
fn pane_socket(shell: &dyn Shell) -> Option<std::path::PathBuf> {
    if let Some(path) = std::env::var_os("HERDR_SOCKET_PATH").filter(|p| !p.is_empty()) {
        return Some(path.into());
    }
    let out = shell
        .run_ok(
            "herdr",
            &["status".into(), "server".into(), "--json".into()],
        )
        .ok()?;
    let status: serde_json::Value = serde_json::from_str(&out.stdout).ok()?;
    status["socket"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(Into::into)
}

/// Every process this user can see, with its resolved working directory, or `None` when the
/// process table cannot be read. Linux reads `/proc/<pid>/cwd`; macOS asks `lsof`, with parents
/// from `ps`. Dogsled's own process is included, so the caller's directory counts as used.
pub fn process_cwds(shell: &dyn Shell) -> Option<Vec<Proc>> {
    let proc = Path::new("/proc");
    if proc.join("self/cwd").exists() {
        let entries = std::fs::read_dir(proc).ok()?;
        return Some(
            entries
                .flatten()
                .filter_map(|e| {
                    let pid = e.file_name().to_str()?.parse::<u32>().ok()?;
                    // Another user's process, or one that already exited, has no readable cwd.
                    let cwd = std::fs::read_link(e.path().join("cwd")).ok()?;
                    let stat = std::fs::read_to_string(e.path().join("stat")).unwrap_or_default();
                    // The command name may contain spaces; the parent follows its last `)`.
                    let parent = stat
                        .rsplit_once(')')
                        .and_then(|(_, rest)| rest.split_whitespace().nth(1)?.parse().ok())
                        .unwrap_or(0);
                    Some(Proc {
                        pid,
                        ppid: parent,
                        cwd,
                        pane: process_identity(pid),
                    })
                })
                .collect(),
        );
    }
    let out = shell
        .run(
            "lsof",
            &["-a".into(), "-d".into(), "cwd".into(), "-Fpn".into()],
        )
        .ok()?;
    // lsof exits 1 when some processes are unreadable; its output still lists the rest.
    if out.stdout.is_empty() {
        return None;
    }
    let parents: BTreeMap<u32, u32> = shell
        .run("ps", &["-axo".into(), "pid=,ppid=".into()])
        .ok()
        .filter(crate::shell::Output::ok)
        .map(|ps| {
            ps.stdout
                .lines()
                .filter_map(|line| {
                    let mut fields = line.split_whitespace();
                    Some((fields.next()?.parse().ok()?, fields.next()?.parse().ok()?))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut pid = 0;
    let mut table = Vec::new();
    for line in out.stdout.lines() {
        if let Some(id) = line.strip_prefix('p') {
            pid = id.parse().unwrap_or(0);
        } else if let Some(cwd) = line.strip_prefix('n') {
            table.push(Proc {
                pid,
                ppid: parents.get(&pid).copied().unwrap_or(0),
                cwd: crate::worktree::resolved(Path::new(cwd)),
                pane: process_identity(pid),
            });
        }
    }
    Some(table)
}

/// Processes in this checkout that are not owned by one of its panes.
fn processes_in<'a>(
    table: &'a [Proc],
    path: &str,
    owned: &'a BTreeSet<u32>,
) -> impl Iterator<Item = &'a Proc> {
    let root = crate::worktree::resolved(Path::new(path));
    table
        .iter()
        .filter(move |p| !owned.contains(&p.pid) && p.cwd.starts_with(&root))
}

/// The processes that belong to the holder panes, whose own busy check decides for them. An
/// agent pane owns its shell descendants and processes with its inherited pane AND server
/// socket identity, including detached tool servers. A shell owns only itself: its background
/// jobs still hold the checkout, regardless of their inherited environment.
fn pane_owned(
    shell: &dyn Shell,
    holders: &[Pane],
    table: &[Proc],
    socket: Option<&Path>,
) -> Result<BTreeSet<u32>> {
    let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for p in table {
        children.entry(p.ppid).or_default().push(p.pid);
    }
    let mut owned = BTreeSet::new();
    for pane in holders {
        let Some(info) = crate::probe::process_info(shell, &pane.pane_id)? else {
            continue;
        };
        let Some(root) = info["shell_pid"]
            .as_u64()
            .and_then(|p| u32::try_from(p).ok())
        else {
            continue;
        };
        if pane.agent.is_none() {
            owned.insert(root);
            continue;
        }
        let mut next = vec![root];
        while let Some(pid) = next.pop() {
            if owned.insert(pid) {
                next.extend(children.get(&pid).into_iter().flatten());
            }
        }
    }
    owned.extend(table.iter().filter_map(|p| {
        p.pane
            .as_ref()
            .filter(|identity| {
                socket == Some(identity.socket.as_path())
                    && holders
                        .iter()
                        .any(|pane| pane.agent.is_some() && pane.pane_id == identity.pane)
            })
            .map(|_| p.pid)
    }));
    Ok(owned)
}

/// What one survey saw of the host, shared by every worktree's finding.
struct Seen {
    panes: Vec<Pane>,
    workspaces: Vec<Workspace>,
    cwds: Option<Vec<Proc>>,
    evidence: BTreeMap<String, crate::loss::Evidence>,
    /// Agent panes that called `done` and ended that turn. Any other idle agent waits for input.
    done: BTreeSet<String>,
    agents: Vec<Agent>,
    launches: crate::launch::Survey,
}

impl Seen {
    /// Closing the last pane also closes its workspace, potentially the whole group.
    fn pane_group_hold(&self, pane: &str) -> Option<String> {
        pane_group_hold(&self.panes, &self.workspaces, pane)
    }

    fn load(
        node: &Node<'_>,
        cwds: Option<Vec<Proc>>,
        evidence: BTreeMap<String, crate::loss::Evidence>,
    ) -> Result<Self> {
        let (panes, terminals) = pane_snapshot(node.shell)?;
        let agents = crate::probe::agent_list(node.shell)?;
        let done = crate::done::finished(node.ledger, &agents)?;
        let launches = crate::launch::Survey::load(node.ledger, &panes, &terminals, &agents)?;
        Ok(Self {
            panes,
            workspaces: workspaces(node.shell)?,
            cwds,
            evidence,
            done,
            agents,
            launches,
        })
    }
}

pub fn remember(ledger: &Ledger, mut tree: Tree) -> Result<()> {
    tree.identity = tree
        .identity
        .map(crate::worktree::Identity::normalize_local)
        .transpose()?;
    crate::store::write(ledger, |tx| {
        let mut repos = crate::host_store::repositories_rows(tx)?;
        repos.insert(tree.repo.clone());
        crate::host_store::replace_repositories(tx, &repos)?;
        let mut trees = crate::host_store::trees_rows(tx)?;
        // A remembered checkout keeps its place, so remembering it again changes nothing.
        let at = trees
            .iter()
            .position(|t| crate::worktree::same(&t.path, &tree.path));
        trees.retain(|t| !crate::worktree::same(&t.path, &tree.path));
        trees.insert(at.unwrap_or(trees.len()), tree);
        crate::host_store::replace_trees(tx, &trees)
    })
}

fn git(shell: &dyn Shell, repo: &str, args: &[&str]) -> Result<crate::shell::Output> {
    shell.run(
        "git",
        &[
            vec!["-C".into(), repo.into()],
            args.iter().map(|s| (*s).into()).collect(),
        ]
        .concat(),
    )
}

#[derive(Debug, Deserialize)]
struct Workspace {
    workspace_id: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    worktree: Option<WorkspaceTree>,
}

#[derive(Debug, Deserialize)]
struct WorkspaceTree {
    repo_root: String,
    repo_key: String,
    is_linked_worktree: bool,
}

/// Herdr groups open workspace records by `repo_key`, not the Git worktree inventory.
/// A linked workspace closes alone. A primary also closes alone if another primary
/// holds the group; otherwise it requires an explicit group close, which we never do.
fn workspace_group_hold(workspaces: &[Workspace], id: &str) -> Option<String> {
    let tree = workspaces
        .iter()
        .find(|w| w.workspace_id == id)?
        .worktree
        .as_ref()
        .filter(|t| !t.is_linked_worktree)?;
    let others: Vec<_> = workspaces
        .iter()
        .filter(|w| w.workspace_id != id)
        .filter(|w| {
            w.worktree
                .as_ref()
                .is_some_and(|t| t.repo_key == tree.repo_key)
        })
        .collect();
    if others.is_empty()
        || others
            .iter()
            .any(|w| w.worktree.as_ref().is_some_and(|t| !t.is_linked_worktree))
    {
        return None;
    }
    let ids = others
        .iter()
        .map(|w| w.workspace_id.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!(
        "closing its pane would close linked workspaces {ids}"
    ))
}

/// Shared guard for an explicit close, host handoff, and the sweep's pane removal.
pub fn close_group_hold(shell: &dyn Shell, panes: &[Pane], pane: &str) -> Result<Option<String>> {
    Ok(pane_group_hold(panes, &workspaces(shell)?, pane))
}

fn pane_group_hold(panes: &[Pane], workspaces: &[Workspace], pane: &str) -> Option<String> {
    let workspace = panes
        .iter()
        .find(|p| p.pane_id == pane)?
        .workspace_id
        .as_deref()?;
    if panes
        .iter()
        .filter(|p| p.workspace_id.as_deref() == Some(workspace))
        .count()
        != 1
    {
        return None;
    }
    workspace_group_hold(workspaces, workspace)
}

fn workspaces(shell: &dyn Shell) -> Result<Vec<Workspace>> {
    let out = shell.run_ok("herdr", &["workspace".into(), "list".into()])?;
    let value: serde_json::Value = serde_json::from_str(&out.stdout)?;
    Ok(serde_json::from_value(
        value
            .pointer("/result/workspaces")
            .cloned()
            .ok_or_else(|| Error::Invalid("workspace list has no workspaces".into()))?,
    )?)
}

/// The main checkout of the repository that holds `path`, or `None` outside a repository.
pub(crate) fn main_root(shell: &dyn Shell, path: &str) -> Result<Option<String>> {
    let root = git(
        shell,
        path,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    if !root.ok() {
        return Ok(None);
    }
    let root = Path::new(root.stdout.trim());
    Ok(root
        .file_name()
        .filter(|n| *n == ".git")
        .and(root.parent())
        .map(|parent| parent.display().to_string()))
}

/// Only ENOENT is stale. Other errors and dangling symlinks remain reportable.
/// Forgetting a record deletes no data, even if an absent path is on an unmounted volume.
/// Placement remembers the path again if it returns.
fn missing(path: &str) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

/// The `kind` of a worktree entry whose directory remains but that Git can no longer remove.
pub const UNLINKED: &str = "unlinked";
const STALE_REGISTRATION: &str = "stale_registration";

fn unlinked_reason(tree: &Tree, prunable: Option<bool>) -> Option<&'static str> {
    crate::worktree::unlinked_reason(&tree.path, prunable)
}

/// A hold, never a removal: the directory may hold content that no Git check can vouch for.
/// The owner decides; once the directory is gone, the stale-registration rule drops the record.
fn unlinked(tree: &Tree, reason: &str) -> Entry {
    let mut e = entry(
        "worktrees",
        tree.path.clone(),
        format!(
            "held: {reason}; directory remains: {}. Dogsled does not delete it. Check that nothing in it is needed, then move or delete the directory yourself; the next cleanup pass then drops its registration",
            tree.path
        ),
        false,
    );
    e.kind = Some(UNLINKED.into());
    e.tree = Some(tree.clone());
    e
}

/// Registered and configured repositories, and those of live panes, Herdr workspaces, and the
/// caller. Doctor does not scan home or change registrations.
fn repositories(
    node: &Node<'_>,
    panes: &[Pane],
    workspaces: &[Workspace],
    plan: &mut Plan,
) -> Result<BTreeSet<String>> {
    let recorded: Vec<Tree> = crate::host_store::trees(node.ledger)?;
    let mut repos: BTreeSet<String> = crate::host_store::repositories(node.ledger)?;
    repos.extend(recorded.iter().map(|t| t.repo.clone()));
    repos.retain(|repo| {
        if !missing(repo) {
            return true;
        }
        plan.entries.push(entry(
            "repositories",
            repo.clone(),
            "missing remembered repository; drops stale entries from repository and worktree tables".into(),
            true,
        ));
        false
    });
    for tree in &recorded {
        if missing(&tree.path) && !missing(&tree.repo) {
            let mut stale = entry(
                "worktrees",
                tree.path.clone(),
                "missing registered worktree; drops the stale registration".into(),
                true,
            );
            if tree.identity.is_some() {
                stale.kind = Some(STALE_REGISTRATION.into());
                stale.tree = Some(tree.clone());
            }
            plan.entries.push(stale);
        }
    }
    for configured in &node.cleanup.repositories {
        configured_repository(node, configured, "cleanup.repositories", &mut repos, plan);
    }
    // A discovered Herdr repository is still a warning when its directory has vanished.
    repos.extend(
        workspaces
            .iter()
            .filter_map(|w| w.worktree.as_ref())
            .map(|w| w.repo_root.clone()),
    );
    let cwd = std::env::current_dir()?;
    for path in panes
        .iter()
        .flat_map(|p| [p.cwd.as_deref(), p.foreground_cwd.as_deref()])
        .flatten()
        .chain(
            workspaces
                .iter()
                .filter_map(|w| w.worktree.as_ref())
                .map(|t| t.repo_root.as_str()),
        )
        .chain(cwd.to_str())
    {
        match main_root(node.shell, path) {
            Ok(root) => repos.extend(root),
            Err(error) => plan.entries.push(entry(
                "repositories",
                path.into(),
                format!("discovered repository is unreadable: {error}"),
                false,
            )),
        }
    }
    // One repository reached through a symlink is still one repository.
    Ok(repos
        .into_iter()
        .map(|repo| std::fs::canonicalize(&repo).map_or(repo, |p| p.display().to_string()))
        .collect())
}

fn configured_repository(
    node: &Node<'_>,
    configured: &str,
    source: &str,
    repos: &mut BTreeSet<String>,
    plan: &mut Plan,
) {
    let path = configured.strip_prefix("~/").map_or_else(
        || configured.to_owned(),
        |rest| Path::new(node.home).join(rest).display().to_string(),
    );
    let root = if Path::new(&path).is_dir() {
        match main_root(node.shell, &path) {
            Ok(root) => root,
            Err(error) => {
                plan.entries.push(entry(
                    "repositories",
                    path,
                    format!("{source} entry is unreadable: {error}"),
                    false,
                ));
                return;
            }
        }
    } else {
        None
    };
    match root {
        Some(root) => {
            repos.insert(root);
        }
        None => plan.entries.push(entry(
            "repositories",
            path,
            format!("configured in {source} but not a Git checkout"),
            false,
        )),
    }
}

/// Linked worktrees, on a branch or detached (an empty branch). The main checkout is never a
/// cleanup candidate.
fn repository_trees(shell: &dyn Shell, repo: &str) -> Result<Vec<Tree>> {
    Ok(listed(shell, repo)?.into_iter().skip(1).collect())
}

/// Every working tree of `repo`, the main checkout first. A detached worktree has no branch.
/// A prunable entry is not a working tree any more: `git worktree remove` refuses it.
fn listed(shell: &dyn Shell, repo: &str) -> Result<Vec<Tree>> {
    Ok(porcelain(shell, repo)?
        .into_iter()
        .filter(|(_, prunable)| !prunable)
        .map(|(tree, _)| tree)
        .collect())
}

/// Every entry of `git worktree list`, with whether Git calls it prunable.
fn porcelain(shell: &dyn Shell, repo: &str) -> Result<Vec<(Tree, bool)>> {
    let mut result = Vec::new();
    let mut prunable = false;
    let output = git(shell, repo, &["worktree", "list", "--porcelain", "-z"])?;
    if !output.ok() {
        return Err(Error::Invalid(format!(
            "cannot list worktrees in {repo}: {}",
            output.stderr.trim()
        )));
    }
    let mut tree = Tree {
        repo: repo.into(),
        path: String::new(),
        branch: String::new(),
        head: String::new(),
        identity: None,
    };
    for field in output.stdout.split('\0') {
        if let Some(value) = field.strip_prefix("worktree ") {
            tree.path = value.into();
        } else if let Some(value) = field.strip_prefix("HEAD ") {
            tree.head = value.into();
        } else if let Some(value) = field.strip_prefix("branch refs/heads/") {
            tree.branch = value.into();
        } else if field == "prunable" || field.starts_with("prunable ") {
            prunable = true;
        } else if field.is_empty() && !tree.path.is_empty() {
            result.push((tree.clone(), std::mem::take(&mut prunable)));
            tree.path.clear();
            tree.branch.clear();
            tree.head.clear();
        }
    }
    // A parked checkout belongs to its removal, which a sweep finishes.
    result.retain(|(tree, _)| !crate::worktree::parked(&tree.path));
    Ok(result)
}

fn entry(class: &str, id: String, detail: String, removable: bool) -> Entry {
    Entry {
        class: class.into(),
        id,
        detail,
        removable,
        tree: None,
        kind: None,
        dirty_paths: Vec::new(),
        dirty_count: None,
    }
}

pub fn current_panes(shell: &dyn Shell) -> Result<Vec<Pane>> {
    Ok(pane_snapshot(shell)?.0)
}

/// One `herdr pane list` read: the panes, and each pane's terminal id. Cleanup and the unit
/// stop proof share it.
pub fn pane_snapshot(shell: &dyn Shell) -> Result<(Vec<Pane>, BTreeMap<String, String>)> {
    let out = shell.run_ok("herdr", &["pane".into(), "list".into()])?;
    let value: serde_json::Value = serde_json::from_str(&out.stdout)?;
    let raw = value
        .pointer("/result/panes")
        .cloned()
        .ok_or_else(|| Error::Invalid("pane list has no panes".into()))?;
    let terminals = raw
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            Some((
                p["pane_id"].as_str()?.to_owned(),
                p["terminal_id"].as_str()?.to_owned(),
            ))
        })
        .collect();
    Ok((serde_json::from_value(raw)?, terminals))
}

fn stale(agent: &Agent, now: u64) -> bool {
    matches!(agent.state.as_str(), "idle" | "done")
        && agent
            .state_since_ms
            .is_some_and(|t| now.saturating_sub(t) > DAY)
}

fn disk(node: &Node<'_>, trees: &[Tree], plan: &mut Plan) -> Result<()> {
    let free = crate::probe::disk_free_percent(node.shell, node.home)?;
    if free >= 10.0 {
        return Ok(());
    }
    let paths: BTreeSet<_> = std::iter::once(node.ledger.dir.display().to_string())
        .chain(trees.iter().map(|t| t.path.clone()))
        .collect();
    let mut sizes = Vec::new();
    for path in paths {
        if !Path::new(&path).exists() {
            plan.entries.push(entry(
                "disk",
                path,
                "missing registered path; no disk usage available".into(),
                false,
            ));
            continue;
        }
        let measured = node
            .shell
            .run_ok("du", &["-sk".into(), "--".into(), path.clone()])
            .and_then(|out| {
                out.stdout
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                    .ok_or_else(|| Error::Invalid(format!("invalid du output for {path}")))
            });
        match measured {
            Ok(size) => sizes.push((size, path)),
            Err(error) => {
                plan.entries
                    .push(entry("disk", path, format!("unreadable: {error}"), false));
            }
        }
    }
    sizes.sort_by_key(|a| std::cmp::Reverse(a.0));
    let largest = sizes
        .iter()
        .take(5)
        .map(|(size, path)| format!("{size} KiB {path}"))
        .collect::<Vec<_>>()
        .join("; ");
    plan.entries.push(entry(
        "disk",
        node.home.into(),
        format!(
            "{:.1}% used; largest dogsled-owned paths: {largest}",
            100.0 - free
        ),
        false,
    ));
    Ok(())
}

fn processes(shell: &dyn Shell, panes: &[Pane], plan: &mut Plan) -> Result<()> {
    let out = shell.run_ok("ps", &["-axo".into(), "pid=,ppid=,pcpu=,comm=".into()])?;
    let mut rows = BTreeMap::new();
    for line in out.stdout.lines() {
        let mut fields = line.split_whitespace();
        let parsed = fields
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .zip(fields.next().and_then(|s| s.parse::<u32>().ok()))
            .zip(fields.next().and_then(|s| s.parse::<f64>().ok()));
        let Some(((pid, parent), cpu)) = parsed else {
            return Err(Error::Invalid("invalid ps output".into()));
        };
        rows.insert(pid, (parent, cpu, fields.collect::<Vec<_>>().join(" ")));
    }
    if !rows.values().any(|(_, cpu, _)| *cpu > 100.0) {
        return Ok(());
    }
    let mut roots = BTreeSet::new();
    for pane in panes {
        // A pane that closed since the list has no processes left to own.
        let Some(info) = crate::probe::process_info(shell, &pane.pane_id)? else {
            continue;
        };
        if let Some(pid) = info["shell_pid"].as_u64() {
            roots.insert(pid as u32);
        }
        if let Some(children) = info["foreground_processes"].as_array() {
            for child in children {
                if let Some(pid) = child["pid"].as_u64() {
                    roots.insert(pid as u32);
                }
            }
        }
    }
    for (&pid, (_, cpu, command)) in &rows {
        if *cpu <= 100.0 {
            continue;
        }
        let mut current = pid;
        let mut seen = BTreeSet::new();
        while !roots.contains(&current) && seen.insert(current) {
            let Some((parent, ..)) = rows.get(&current) else {
                break;
            };
            current = *parent;
        }
        if !roots.contains(&current) {
            plan.entries.push(entry(
                "processes",
                pid.to_string(),
                format!("{cpu:.1}% CPU {command}; report only"),
                false,
            ));
        }
    }
    Ok(())
}

pub fn doctor(node: &Node<'_>, now: u64) -> Result<Plan> {
    let mut plan = survey(node, Scope::Prune, now)?;
    for hold in crate::holds::local(
        node.ledger,
        crate::hosts::LOCAL,
        now,
        node.thresholds.reservation_ttl_ms,
    )? {
        plan.entries.push(entry(
            "resources",
            hold.resource.clone(),
            hold.display(),
            false,
        ));
    }
    Ok(plan)
}

/// The readable repositories with their worktrees and fresh loss evidence. A missing or
/// unreadable repository becomes a warning, and the survey continues with the others. A sweep
/// also finishes removals that stopped after they parked a checkout.
fn readable(
    node: &Node<'_>,
    repos: BTreeSet<String>,
    plan: &mut Plan,
    scope: Scope,
) -> (
    BTreeSet<String>,
    Vec<Tree>,
    BTreeMap<String, crate::loss::Evidence>,
) {
    let mut usable = BTreeSet::new();
    let mut trees = Vec::new();
    let mut evidence = BTreeMap::new();
    // An unreadable registry hides no candidate: Git's list still drives removal.
    let recorded: Vec<Tree> = crate::host_store::trees(node.ledger).unwrap_or_default();
    for repo in repos {
        let discovered =
            crate::worktree::with_lifecycle(node.shell, node.ledger, Path::new(&repo), |guard| {
                if scope == Scope::Sweep {
                    finish_removals(node, guard, &repo, plan);
                }
                let mut found = porcelain(node.shell, &repo)?;
                let mut refused = BTreeSet::new();
                for (tree, prunable) in found.iter_mut().skip(1) {
                    if *prunable || unlinked_reason(tree, Some(false)).is_some() {
                        continue;
                    }
                    let saved = recorded.iter().find(|saved| {
                        crate::worktree::same(&saved.path, &tree.path) && saved.identity.is_some()
                    });
                    let captured = (|| {
                        if let Some(saved) = saved {
                            let linked = guard.observe(node.shell, &tree.path)?;
                            if linked
                                .as_ref()
                                .is_some_and(|now| saved.identity != now.identity)
                            {
                                return Err(crate::worktree::refuse("worktree identity changed"));
                            }
                            Ok(linked)
                        } else {
                            guard.discover(node.shell, &tree.path)
                        }
                    })();
                    match captured {
                        Ok(Some(linked)) => *tree = linked.tree(),
                        Ok(None) => (),
                        Err(error) => {
                            let mut warning = entry(
                                "worktrees",
                                tree.path.clone(),
                                format!("unreadable: {error}"),
                                false,
                            );
                            warning.tree = Some(tree.clone());
                            plan.entries.push(warning);
                            refused.insert(tree.path.clone());
                        }
                    }
                }
                Ok((found, refused))
            });
        match discovered {
            Ok((found, refused)) => {
                for (tree, prunable) in found.iter().skip(1) {
                    if refused.contains(&tree.path) || !Path::new(&tree.path).exists() {
                        continue;
                    }
                    match unlinked_reason(tree, Some(*prunable)) {
                        Some(reason) => plan.entries.push(unlinked(tree, reason)),
                        None => trees.push(tree.clone()),
                    }
                }
                // Dogsled made it, Git forgot it (`git worktree prune`), and its directory stays.
                for tree in recorded.iter().filter(|t| {
                    crate::worktree::same(&t.repo, &repo)
                        && !missing(&t.path)
                        && !found
                            .iter()
                            .any(|(f, _)| crate::worktree::same(&f.path, &t.path))
                }) {
                    if let Some(reason) = unlinked_reason(tree, None) {
                        plan.entries.push(unlinked(tree, reason));
                    }
                }
                let fetched = crate::loss::Evidence::fetch(node.shell, &repo);
                if let Some(warning) = &fetched.warning {
                    plan.entries
                        .push(entry("repositories", repo.clone(), warning.clone(), false));
                }
                evidence.insert(repo.clone(), fetched);
                usable.insert(repo);
            }
            Err(error) => plan.entries.push(entry(
                "repositories",
                repo.clone(),
                format!(
                    "{error}; repository entry {repo}; check {} and cleanup.repositories",
                    node.ledger.dir.join("state.db").display()
                ),
                false,
            )),
        }
    }
    (usable, trees, evidence)
}

/// Finish what stopped removals left in `repo`: put back the lock reason of a checkout whose
/// teardown stopped, and delete parked files. A failure is reported, and the survey goes on.
fn finish_removals(node: &Node<'_>, guard: &crate::worktree::Guard, repo: &str, plan: &mut Plan) {
    let checkout = Path::new(repo);
    for (what, finished) in [
        (
            "stopped teardowns",
            crate::worktree::restore_stopped(guard, node.shell, checkout),
        ),
        (
            "parked checkouts",
            crate::worktree::collect_parked(guard, node.shell, checkout),
        ),
    ] {
        if let Err(error) = finished {
            plan.entries.push(entry(
                "repositories",
                repo.into(),
                format!("{what}: {error}"),
                false,
            ));
        }
    }
}

/// Ownership evidence is loaded once per survey, then shared by all candidate lookups.
struct Ownership {
    items: Vec<crate::items::Item>,
    marks: Vec<crate::done::Mark>,
    registered: Vec<Tree>,
    requests: Vec<(crate::work::Launch, Option<Tree>)>,
}

impl Ownership {
    fn load(ledger: &Ledger) -> Result<Self> {
        let items = crate::items::list(ledger)?;
        let marks = crate::done::list(ledger)?;
        let registered = crate::host_store::trees(ledger)?;
        let requests = crate::launch::requests(ledger)?
            .into_iter()
            .filter(|request| matches!(request.action, crate::work::Action::Agent { .. }))
            .map(|request| {
                let (_, captured) = crate::launch::checkout_for_request(ledger, &request)?;
                Ok((request, captured))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            items,
            marks,
            registered,
            requests,
        })
    }

    /// Automatic removal needs recorded child ownership, not just safe Git content. Discovery
    /// can create a generation marker for any checkout, so a marker alone proves no ownership.
    fn sweep_hold(&self, tree: &Tree) -> Option<&'static str> {
        let mut closed = false;
        for (request, captured) in &self.requests {
            let Some(captured) = captured.as_ref().filter(|captured| {
                captured.identity.as_ref().is_some_and(|identity| {
                    identity.common != identity.gitdir && !identity.generation.is_empty()
                }) && crate::worktree::same(&captured.repo, &tree.repo)
                    && captured.branch == tree.branch
                    && (tree.path.is_empty()
                        || (crate::worktree::same(&captured.path, &tree.path)
                            && captured.identity == tree.identity))
            }) else {
                continue;
            };
            let item = self.items.iter().find(|item| {
                item.id == request.id && item.host == crate::hosts::LOCAL && item.kind == "agent"
            });
            let ended = item.map_or_else(
                || {
                    self.marks.iter().any(|mark| {
                        mark.item.as_deref() == Some(request.id.as_str())
                            && request.pane.as_deref() == Some(mark.pane.as_str())
                            && mark.closed_ms.is_some()
                    })
                },
                |item| item.closed_ms.is_some(),
            );
            if !ended {
                return Some("recorded child is not closed");
            }
            closed |= self
                .registered
                .iter()
                .chain(
                    request
                        .preparation
                        .iter()
                        .filter_map(|binding| binding.claim.as_ref().map(|claim| &claim.tree)),
                )
                .any(|saved| {
                    saved.identity == captured.identity
                        && crate::worktree::same(&saved.repo, &captured.repo)
                        && crate::worktree::same(&saved.path, &captured.path)
                        && saved.branch == captured.branch
                });
        }
        if tree.path.is_empty() {
            for item in self.items.iter().filter(|item| {
                item.host == crate::hosts::LOCAL
                    && item.kind == "agent"
                    && item.branch.as_ref().is_some_and(|branch| {
                        crate::worktree::same(&branch.repo, &tree.repo)
                            && branch.name == tree.branch
                    })
            }) {
                if item.closed_ms.is_none() {
                    return Some("recorded child is not closed");
                }
                closed = true;
            }
        }
        (!closed)
            .then_some("not a recorded checkout or branch of a closed child; use dogsled prune")
    }
}

/// The cleanup plan for `scope`. In `Sweep` scope a worktree that cannot be checked is skipped,
/// so one broken entry does not stop the sweep of the others.
pub fn survey(node: &Node<'_>, scope: Scope, now: u64) -> Result<Plan> {
    // Process directories first: dogsled's own Git calls below run with `-C`, not `cd`.
    let cwds = process_cwds(node.shell);
    let mut seen = Seen::load(node, cwds, BTreeMap::new())?;
    let mut plan = Plan::default();
    let repos = repositories(node, &seen.panes, &seen.workspaces, &mut plan)?;
    let (repos, trees, evidence) = readable(node, repos, &mut plan, scope);
    seen.evidence = evidence;
    let ownership = (scope == Scope::Sweep)
        .then(|| Ownership::load(node.ledger))
        .transpose()?;
    let mut closing = Closing::default();
    let found = parallel(&trees, |tree| {
        let mut found = disposition(node, tree, &seen)?;
        if let Some(reason) = ownership.as_ref().and_then(|owned| owned.sweep_hold(tree)) {
            found.removable = false;
            found.detail.push_str("; held: ");
            found.detail.push_str(reason);
        }
        Ok(found)
    });
    let mut removed = BTreeSet::new();
    let mut landed = BTreeSet::new();
    for (tree, found) in trees.iter().zip(found) {
        let found = match found {
            Ok(found) => found,
            Err(_)
                if crate::worktree::with_lifecycle(
                    node.shell,
                    node.ledger,
                    Path::new(&tree.repo),
                    |guard| Ok(gone(guard, node.shell, tree)),
                )
                .unwrap_or(false) =>
            {
                plan.entries.extend(vanished(node, tree));
                continue;
            }
            Err(error) => {
                let mut warning = entry(
                    "worktrees",
                    tree.path.clone(),
                    format!("unreadable: {error}"),
                    false,
                );
                warning.tree = Some(tree.clone());
                plan.entries.push(warning);
                continue;
            }
        };
        if found.loss.landed() {
            landed.insert(tree.path.clone());
        }
        if found.removable {
            removed.insert(tree.path.clone());
            closing.workspaces.extend(found.usage.workspace.clone());
            closing
                .panes
                .extend(found.usage.holders.iter().map(|p| p.pane_id.clone()));
        }
        let mut e = entry(
            "worktrees",
            tree.path.clone(),
            found.detail,
            found.removable,
        );
        if found.landed_dirty {
            e.kind = Some("landed_dirty".into());
            e.dirty_count = Some(found.loss.dirty.len());
            e.dirty_paths = found.loss.dirty.into_iter().take(10).collect();
        }
        e.tree = Some(tree.clone());
        plan.entries.push(e);
    }
    survey_branches(node, &repos, &seen, ownership.as_ref(), &mut plan);
    idle(node, now, &seen, &closing, &mut plan)?;
    // An unreadable disk probe cannot authorize automatic cache removal beyond landed trees.
    // Below the disk gate, every unused linked worktree qualifies without an age check.
    let all_targets = scope == Scope::Prune
        || crate::probe::disk_free_percent(node.shell, node.home)
            .is_ok_and(|free| free < node.thresholds.disk_free_min_percent);
    if all_targets || !landed.is_empty() {
        // A worktree that this plan removes takes its build output with it.
        let eligible = trees.iter().filter_map(|tree| {
            let is_landed = landed.contains(&tree.path);
            (!removed.contains(&tree.path) && (all_targets || is_landed))
                .then_some((tree, (!all_targets).then_some(now)))
        });
        targets(node, scope, &repos, &trees, eligible, &seen, &mut plan)?;
    }
    if scope == Scope::Prune {
        prune_only(node, &seen, now, &mut plan)?;
    }
    Ok(plan)
}

fn survey_branches(
    node: &Node<'_>,
    repos: &BTreeSet<String>,
    seen: &Seen,
    ownership: Option<&Ownership>,
    plan: &mut Plan,
) {
    for repo in repos {
        if let Err(error) = branches(node, repo, &seen.evidence[repo], &seen.launches, plan) {
            plan.entries.push(entry(
                "repositories",
                repo.clone(),
                format!("cannot inspect branches: {error}"),
                false,
            ));
        }
    }
    if let Some(ownership) = ownership {
        for candidate in plan.entries.iter_mut().filter(|e| e.class == "branches") {
            if let Some(tree) = &candidate.tree
                && let Some(reason) = ownership.sweep_hold(tree)
            {
                candidate.removable = false;
                candidate.detail.push_str("; held: ");
                candidate.detail.push_str(reason);
            }
        }
    }
}

/// The classes the sweep never applies: expired jobs, disk, and processes.
fn prune_only(node: &Node<'_>, seen: &Seen, now: u64, plan: &mut Plan) -> Result<()> {
    for job in crate::jobs::list(node.ledger)? {
        if crate::jobs::terminal(&job) && job.ended_ms.is_some_and(|t| now.saturating_sub(t) > DAY)
        {
            plan.entries.push(entry(
                "jobs",
                job.id.clone(),
                format!(
                    "ended; log {}",
                    crate::jobs::store(node.ledger)
                        .dir
                        .join(format!("{}.log", job.id))
                        .display()
                ),
                true,
            ));
        }
    }
    // Only registered worktrees are dogsled-owned disk paths.
    let owned = crate::host_store::trees(node.ledger)?;
    disk(node, &owned, plan)?;
    processes(node.shell, &seen.panes, plan)
}

/// The signature that Cargo, and every tool that follows the Cache Directory Tagging
/// Specification, writes at the start of `CACHEDIR.TAG`.
const CACHEDIR_SIGNATURE: &str = "Signature: 8a477f597d28d172789f06886806bc55";

fn cache_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
        && std::fs::read_to_string(path.join("CACHEDIR.TAG"))
            .is_ok_and(|tag| tag.starts_with(CACHEDIR_SIGNATURE))
}

// This kind marks sweep candidates whose age must still hold at removal.
const LANDED_CACHE: &str = "landed_cache";

fn landed_cache_idle(path: &Path, now: u64) -> std::io::Result<bool> {
    let cutoff = UNIX_EPOCH + Duration::from_millis(now) - Duration::from_millis(DAY);
    let root = std::fs::symlink_metadata(path)?;
    if !root.is_dir() || root.modified()? > cutoff {
        return Ok(false);
    }
    let mut dirs = vec![path.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for child in std::fs::read_dir(dir)? {
            // DirEntry::metadata does not follow symlinks. A cache entry cannot authorize
            // scanning files outside the cache.
            let child = child?;
            let metadata = child.metadata()?;
            if metadata.modified()? > cutoff {
                return Ok(false);
            }
            if metadata.is_dir() {
                dirs.push(child.path());
            }
        }
    }
    Ok(true)
}

/// Build output: a directory tagged with `CACHEDIR.TAG` directly under a main checkout or a
/// linked worktree, such as Rust's `target/`. Prune can remove it from either checkout.
/// Above the disk gate, the sweep considers landed linked worktrees after 24 hours without a
/// write. Below the gate, it considers every linked worktree without an age check. Both
/// modes require that nothing uses the checkout.
fn targets<'a>(
    node: &Node<'_>,
    scope: Scope,
    repos: &BTreeSet<String>,
    trees: &[Tree],
    eligible: impl Iterator<Item = (&'a Tree, Option<u64>)>,
    seen: &Seen,
    plan: &mut Plan,
) -> Result<()> {
    let mut checkouts = Vec::new();
    if scope == Scope::Prune {
        for repo in repos {
            checkouts.extend(
                listed(node.shell, repo)?
                    .into_iter()
                    .take(1)
                    .map(|tree| (tree, None)),
            );
        }
    }
    checkouts.extend(eligible.map(|(tree, idle_at)| (tree.clone(), idle_at)));
    // Work in a linked worktree uses that worktree, even when it sits inside the main checkout.
    let linked: Vec<std::path::PathBuf> = trees
        .iter()
        .map(|t| crate::worktree::resolved(Path::new(&t.path)))
        .collect();
    for (checkout, idle_at) in checkouts {
        let Ok(children) = std::fs::read_dir(&checkout.path) else {
            continue;
        };
        let mut found: Vec<_> = children
            .flatten()
            .filter_map(|child| {
                let path = child.path();
                let tagged = cache_dir(&path);
                (tagged
                    || (scope == Scope::Prune
                        && child.file_name() == "target"
                        && child.file_type().is_ok_and(|kind| kind.is_dir())))
                .then_some((path, tagged))
            })
            .collect();
        found.sort();
        let users = if found.iter().any(|(_, tagged)| *tagged) {
            checkout_users(node, &checkout, &linked, seen)?
        } else {
            Vec::new()
        };
        for (path, tagged) in found {
            // The age check reads the whole cache, so it runs only when nothing uses the
            // checkout. A cache in use is listed as refused without that read.
            if let Some(now) = idle_at
                && users.is_empty()
                && !landed_cache_idle(&path, now).unwrap_or(false)
            {
                continue;
            }
            let detail = if !tagged {
                format!(
                    "untagged build output in {}: no CACHEDIR.TAG, so dogsled never removes it; Cargo writes the tag only when it creates target/ itself",
                    checkout.path
                )
            } else if users.is_empty() {
                format!("build output in {}; nothing uses it", checkout.path)
            } else {
                format!(
                    "build output in {}; refused: {}",
                    checkout.path,
                    users.join("; ")
                )
            };
            let mut e = entry(
                "targets",
                path.display().to_string(),
                detail,
                tagged && users.is_empty(),
            );
            e.tree = Some(checkout.clone());
            if idle_at.is_some() {
                e.kind = Some(LANDED_CACHE.into());
            }
            plan.entries.push(e);
        }
    }
    Ok(())
}

/// What uses a checkout: its Herdr workspace, a pane in it, or a process working in it. Work in
/// another linked worktree nested inside it is that worktree's.
fn checkout_users(
    node: &Node<'_>,
    checkout: &Tree,
    linked: &[std::path::PathBuf],
    seen: &Seen,
) -> Result<Vec<String>> {
    let root = crate::worktree::resolved(Path::new(&checkout.path));
    let own = |path: &Path| {
        path.starts_with(&root)
            && !linked
                .iter()
                .any(|tree| *tree != root && tree.starts_with(&root) && path.starts_with(tree))
    };
    let mut users = Vec::new();
    if let Some(workspace) =
        crate::worktree::workspace(node.shell, Path::new(&checkout.repo), &checkout.path)?
    {
        users.push(format!("workspace {workspace} shows it"));
    }
    for pane in &seen.panes {
        if [pane.cwd.as_deref(), pane.foreground_cwd.as_deref()]
            .into_iter()
            .flatten()
            .any(|cwd| own(&crate::worktree::resolved(Path::new(cwd))))
        {
            users.push(format!("{} works in it", pane.pane_id));
        }
    }
    match &seen.cwds {
        None => users.push("the process table is unreadable".into()),
        Some(cwds) => {
            if let Some(process) = cwds.iter().find(|p| own(&p.cwd)) {
                users.push(format!(
                    "process {} works in {}",
                    process.pid,
                    process.cwd.display()
                ));
            }
        }
    }
    Ok(users)
}

fn remove_target(node: &Node<'_>, candidate: &Entry, scope: Scope, now: u64) -> Result<Outcome> {
    let path = &candidate.id;
    if scope == Scope::Sweep {
        // Unlike prune, the sweep applies its own survey without taking a second one.
        let checkout = candidate
            .tree
            .as_ref()
            .ok_or_else(|| Error::Invalid("a build output entry has no checkout".into()))?;
        let cwds = process_cwds(node.shell);
        let seen = Seen::load(node, cwds, BTreeMap::new())?;
        let linked: Vec<_> = repository_trees(node.shell, &checkout.repo)?
            .iter()
            .map(|tree| crate::worktree::resolved(Path::new(&tree.path)))
            .collect();
        let users = checkout_users(node, checkout, &linked, &seen)?;
        if !users.is_empty() {
            return Ok(Outcome::Skipped(format!(
                "refuse {path}: {}",
                users.join("; ")
            )));
        }
    }
    // A symlink or a directory that lost its tag is not the build output the plan saw.
    if !cache_dir(Path::new(path)) {
        return Err(Error::Invalid(format!(
            "refuse {path}: no longer a tagged cache directory"
        )));
    }
    if scope == Scope::Sweep
        && candidate.kind.as_deref() == Some(LANDED_CACHE)
        && !landed_cache_idle(Path::new(path), now).unwrap_or(false)
    {
        return Ok(Outcome::Skipped(format!(
            "refuse {path}: cannot verify 24 hours without a write"
        )));
    }
    std::fs::remove_dir_all(path)?;
    Ok(Outcome::Done(format!("removed build output {path}")))
}

/// `f` over `items` on a few threads, in order. Each item spawns Git processes, which run
/// independently.
fn parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> Result<R> + Sync) -> Vec<Result<R>> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .clamp(1, 8);
    let mut results: Vec<(usize, Result<R>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(item) = items.get(i) else {
                            return done;
                        };
                        done.push((i, f(item)));
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
            .collect()
    });
    results.sort_by_key(|(i, _)| *i);
    results.into_iter().map(|(_, r)| r).collect()
}

/// Panes and workspaces that a removable worktree's removal closes.
#[derive(Default)]
struct Closing {
    workspaces: BTreeSet<String>,
    panes: BTreeSet<String>,
}

/// Local refs without a checkout use the same loss rule as checkouts. Keep the default ref.
fn branches(
    node: &Node<'_>,
    repo: &str,
    evidence: &crate::loss::Evidence,
    launches: &crate::launch::Survey,
    plan: &mut Plan,
) -> Result<()> {
    let shell = node.shell;
    let pending = crate::prepare::pending_trees(node.ledger, launches)?;
    // Git keeps a prunable worktree's branch checked out until the entry is pruned.
    let checked_out: BTreeSet<String> = porcelain(shell, repo)?
        .into_iter()
        .map(|(t, _)| t.branch)
        .collect();
    let base = crate::integration::base(shell, repo)?;
    let default = base
        .strip_prefix("refs/remotes/origin/")
        .or_else(|| base.strip_prefix("refs/heads/"))
        .unwrap_or(&base);
    let out = git(
        shell,
        repo,
        &[
            "for-each-ref",
            "--format=%(objectname) %(refname)",
            "refs/heads/",
        ],
    )?;
    if !out.ok() {
        return Err(Error::Invalid(format!(
            "cannot list branches in {repo}: {}",
            out.stderr.trim()
        )));
    }
    let candidates: Vec<(&str, &str, &str)> = out
        .stdout
        .lines()
        .filter_map(|line| {
            let (head, reference) = line.split_once(' ')?;
            let branch = reference.strip_prefix("refs/heads/")?;
            (branch != default && !checked_out.contains(branch))
                .then_some((head, reference, branch))
        })
        .collect();
    let found = parallel(&candidates, |&(_, reference, _)| {
        evidence.assess(shell, reference, None)
    });
    for (&(head, _, branch), found) in candidates.iter().zip(found) {
        let found = found?;
        let handoff = crate::done::list(node.ledger)?.iter().any(|m| {
            m.branch
                .as_ref()
                .is_some_and(|b| crate::worktree::same(&b.repo, repo) && b.name == branch)
        });
        let held = (handoff && !found.landed())
            || pending
                .iter()
                .any(|tree| crate::worktree::same(&tree.repo, repo) && tree.branch == branch);
        let detail = format!(
            "{}{}",
            found.detail(),
            if held {
                "; retained for handoff or pending preparation"
            } else {
                ""
            }
        );
        let removable = found.loses_nothing() && !held;
        let mut e = entry("branches", format!("{repo} {branch}"), detail, removable);
        e.tree = Some(Tree {
            repo: repo.into(),
            path: String::new(),
            branch: branch.into(),
            head: head.into(),
            identity: None,
        });
        plan.entries.push(e);
    }
    Ok(())
}

/// The single shell rule for prune and sweep. Launch ownership is checked before other
/// reasons so unresolved ownership cannot fall through. Obsolete terminals do not own panes.
fn idle_shell(
    node: &Node<'_>,
    pane: &Pane,
    launch: crate::launch::PaneLaunch,
    since: Option<u64>,
    jobs: &[crate::jobs::Job],
    items: &[crate::items::Item],
    now: u64,
) -> Option<String> {
    if !matches!(
        crate::probe::foreground(node.shell, &pane.pane_id),
        Ok(None)
    ) {
        return None;
    }
    match launch {
        crate::launch::PaneLaunch::Final => {
            return Some("final launch; evidence retained".into());
        }
        crate::launch::PaneLaunch::Unresolved => return None,
        _ => (),
    }
    if let Some(job) = jobs
        .iter()
        .find(|j| j.pane == pane.pane_id && j.ended_ms.is_some())
    {
        return Some(format!(
            "job {} ended{}; its log keeps the output",
            job.id,
            job.exit
                .map_or(String::new(), |code| format!(" with exit {code}"))
        ));
    }
    if pane
        .cwd
        .as_deref()
        .is_some_and(|cwd| !Path::new(cwd).exists())
    {
        return Some("shell in a deleted directory".into());
    }
    let own: Vec<_> = items
        .iter()
        .filter(|i| i.host == crate::hosts::LOCAL && i.pane == pane.pane_id)
        .collect();
    if own.iter().any(|i| i.closed_ms.is_none()) {
        return None;
    }
    if own
        .iter()
        .any(|i| i.kind == "agent" && i.closed_ms.is_some())
    {
        return Some("agent item closed".into());
    }
    if launch != crate::launch::PaneLaunch::Unrecorded
        || !own.is_empty()
        || jobs.iter().any(|j| j.pane == pane.pane_id)
    {
        return None;
    }
    since
        .filter(|since| now.saturating_sub(*since) >= crate::watchdog::IDLE_SHELL)
        .map(|since| {
            format!(
                "shell idle for {}",
                crate::watchdog::age(now.saturating_sub(since))
            )
        })
}

/// Both scopes exclude the caller and focused pane. Agent cleanup still requires `done`.
fn idle_panes(node: &Node<'_>, now: u64, seen: &Seen) -> Result<BTreeMap<String, String>> {
    let panes = &seen.panes;
    let agents = &seen.agents;
    let caller = std::env::var("HERDR_PANE_ID").ok();
    // A lead and the shell it leaves behind close only explicitly. Without a terminal to
    // compare, a recorded lead pane stays protected; so does its workspace, which closes
    // only when every pane in it is idle.
    let leads = crate::lead_store::list(node.ledger)?;
    // A pane whose Pi restarts runs an idle shell until Pi starts again.
    let restarting = crate::restart::holds(node.ledger)?;
    let eligible = |pane: &Pane| {
        !pane.focused
            && caller.as_deref() != Some(pane.pane_id.as_str())
            && !crate::leads::protected(&leads, &pane.pane_id, None)
            && !restarting.iter().any(|hold| hold.pane == pane.pane_id)
    };
    let mut idle = BTreeMap::new();
    let jobs = crate::jobs::list(node.ledger)?;
    let items = crate::items::list(node.ledger)?;
    let snapshot = crate::host_store::snapshot(node.ledger)?.filter(|s| s.fresh(now));
    for pane in panes
        .iter()
        .filter(|p| eligible(p) && p.agent.is_none() && !agents.iter().any(|a| a.pane == p.pane_id))
    {
        let since = snapshot.as_ref().and_then(|s| {
            s.probe
                .panes
                .iter()
                .find(|p| p.pane_id == pane.pane_id && p.idle_shell)
                .and_then(|p| p.idle_since_ms)
        });
        if let Some(reason) = idle_shell(
            node,
            pane,
            seen.launches.pane(&pane.pane_id),
            since,
            &jobs,
            &items,
            now,
        ) {
            idle.insert(pane.pane_id.clone(), reason);
        }
    }
    let Some(snapshot) = snapshot else {
        return Ok(idle);
    };
    // An idle agent that has not called `done` waits for input, however long.
    let done = &seen.done;
    for agent in snapshot.probe.agent_panes.iter().filter(|a| {
        stale(a, now)
            && done.contains(&a.pane)
            && panes.iter().any(|p| p.pane_id == a.pane && eligible(p))
    }) {
        if agents.iter().any(|a| {
            a.pane == agent.pane
                && a.state == agent.state
                && a.transcript == agent.transcript
                && a.transcript_modified == agent.transcript_modified
        }) {
            idle.insert(
                agent.pane.clone(),
                format!(
                    "{} for {}",
                    agent.state,
                    crate::watchdog::age(now.saturating_sub(agent.state_since_ms.unwrap_or(now)))
                ),
            );
        }
    }
    Ok(idle)
}

/// Idle panes, and workspaces whose every pane is idle. A workspace closes as one entry; the
/// caller's workspace and those a worktree removal closes are not entries.
fn idle(node: &Node<'_>, now: u64, seen: &Seen, closing: &Closing, plan: &mut Plan) -> Result<()> {
    let panes = &seen.panes;
    let idle = idle_panes(node, now, seen)?;
    // Final launches close through recovery, never a whole-workspace close that skips locks.
    let launches: BTreeSet<_> = panes
        .iter()
        .filter(|p| seen.launches.pane(&p.pane_id) == crate::launch::PaneLaunch::Final)
        .map(|p| p.pane_id.clone())
        .collect();
    let caller = std::env::var("HERDR_WORKSPACE_ID").ok();
    let mut members: BTreeMap<&str, Vec<&Pane>> = BTreeMap::new();
    for pane in panes {
        if let Some(workspace) = pane.workspace_id.as_deref() {
            members.entry(workspace).or_default().push(pane);
        }
    }
    let whole = |workspace: &str| {
        caller.as_deref() != Some(workspace)
            && !closing.workspaces.contains(workspace)
            && members[workspace].iter().all(|p| {
                idle.contains_key(&p.pane_id)
                    && !closing.panes.contains(&p.pane_id)
                    && !launches.contains(&p.pane_id)
            })
    };
    for (workspace, members) in &members {
        if !whole(workspace) {
            continue;
        }
        let label = seen
            .workspaces
            .iter()
            .find(|w| w.workspace_id == *workspace)
            .map_or("", |w| w.label.as_str());
        let detail = members
            .iter()
            .map(|p| format!("{} {}", p.pane_id, idle[&p.pane_id]))
            .collect::<Vec<_>>()
            .join("; ");
        let hold = workspace_group_hold(&seen.workspaces, workspace);
        plan.entries.push(entry(
            "workspaces",
            (*workspace).into(),
            match &hold {
                Some(reason) => format!("{label}: {detail}; {reason}"),
                None => format!("{label}: {detail}"),
            },
            hold.is_none(),
        ));
    }
    for (pane, detail) in &idle {
        let workspace = panes
            .iter()
            .find(|p| &p.pane_id == pane)
            .and_then(|p| p.workspace_id.as_deref());
        if closing.panes.contains(pane)
            || workspace.is_some_and(|w| closing.workspaces.contains(w) || whole(w))
        {
            continue;
        }
        let hold = seen.pane_group_hold(pane);
        plan.entries.push(entry(
            "panes",
            pane.clone(),
            match &hold {
                Some(reason) => format!("{detail}; {reason}"),
                None => detail.clone(),
            },
            hold.is_none(),
        ));
    }
    Ok(())
}

#[derive(Clone)]
struct Hold {
    detail: String,
    holder: Holder,
}

impl Hold {
    fn new(detail: impl Into<String>, holder: Holder) -> Self {
        Self {
            detail: detail.into(),
            holder,
        }
    }

    fn summary(holds: &[Self]) -> String {
        holds
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ")
    }
}

impl std::fmt::Display for Hold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.detail)
    }
}

/// Panes associated with a checkout, and those actively in use. Removal closes idle holders.
struct Usage {
    workspace: Option<String>,
    holders: Vec<Pane>,
    in_use: Vec<Hold>,
}

fn usage(node: &Node<'_>, tree: &Tree, seen: &Seen) -> Result<Usage> {
    let checkout = Path::new(&tree.repo);
    let workspace = crate::worktree::workspace(node.shell, checkout, &tree.path)?;
    let holders: Vec<Pane> =
        crate::worktree::holders(&seen.panes, &tree.path, workspace.as_deref())
            .into_iter()
            .cloned()
            .collect();
    let mut in_use = Vec::new();
    for pane in &holders {
        if let Some(reason) = crate::worktree::busy(node.shell, pane)? {
            in_use.push(Hold::new(
                format!("{} is busy ({reason})", pane.pane_id),
                Holder::pane(HolderKind::Pane, &pane.pane_id),
            ));
        }
    }
    Ok(Usage {
        workspace,
        holders,
        in_use,
    })
}

/// Who applies the holds. Cleanup never takes an open item's checkout; `close` ends the
/// item, and an automatic close by a live owner also waits for landing. Only an explicit close
/// takes a checkout from an agent that has not called `done`.
#[derive(Clone, Copy)]
enum Decider<'a> {
    Cleanup,
    Close { guard: crate::close::Guard<'a> },
}

/// Pane ownership holds: focus, unresolved launches, and agents still waiting for input.
fn pane_holds(usage: &Usage, seen: &Seen, decider: Decider) -> Vec<Hold> {
    let mut held = usage.in_use.clone();
    for pane in &usage.holders {
        if pane.focused && matches!(decider, Decider::Cleanup) {
            held.push(Hold::new(
                format!("{} is focused", pane.pane_id),
                Holder::pane(HolderKind::Pane, &pane.pane_id),
            ));
        }
        if pane.agent.is_none() {
            let launch = seen.launches.pane(&pane.pane_id);
            let blocked = match decider {
                Decider::Cleanup => launch == crate::launch::PaneLaunch::Unresolved,
                Decider::Close {
                    guard: crate::close::Guard::Clean,
                } => false,
                Decider::Close { .. } => matches!(
                    launch,
                    crate::launch::PaneLaunch::Final | crate::launch::PaneLaunch::Unresolved
                ),
            };
            if blocked {
                held.push(Hold::new(
                    format!("{} requires launch recovery", pane.pane_id),
                    Holder::pane(HolderKind::Launch, &pane.pane_id),
                ));
            }
        }
    }
    if !matches!(
        decider,
        Decider::Close {
            guard: crate::close::Guard::Clean
        }
    ) {
        held.extend(
            usage
                .holders
                .iter()
                .filter(|p| p.agent.is_some() && !seen.done.contains(&p.pane_id))
                .filter(|p| {
                    !matches!(decider, Decider::Close {
                    guard: crate::close::Guard::StoppedOrphan { episode }
                } if episode.pane() == p.pane_id)
                })
                .map(|p| {
                    Hold::new(
                        format!("{} waits for input; it has not called done", p.pane_id),
                        Holder::pane(HolderKind::Pane, &p.pane_id),
                    )
                }),
        );
    }
    held
}

/// A shell in the checkout that the host snapshot reports idle for less than the shell rule's
/// age is still in use. `place` marks its preparation used at once, so a worktree it just made
/// holds only such a shell, and removal would race the owner's first commands. A shell with no
/// reported age is not held: that is the existing rule.
fn young_shells(node: &Node<'_>, usage: &Usage) -> Result<Vec<Hold>> {
    let now = crate::ledger::now_ms();
    let Some(snapshot) = crate::host_store::snapshot(node.ledger)?.filter(|s| s.fresh(now)) else {
        return Ok(Vec::new());
    };
    Ok(usage
        .holders
        .iter()
        .filter(|p| p.agent.is_none())
        .filter(|p| {
            snapshot
                .probe
                .panes
                .iter()
                .find(|s| s.pane_id == p.pane_id && s.idle_shell)
                .and_then(|s| s.idle_since_ms)
                .is_some_and(|since| now.saturating_sub(since) < crate::watchdog::IDLE_SHELL)
        })
        .map(|p| {
            Hold::new(
                format!(
                    "{} is a shell idle for less than {}",
                    p.pane_id,
                    crate::watchdog::age(crate::watchdog::IDLE_SHELL)
                ),
                Holder::pane(HolderKind::Pane, &p.pane_id),
            )
        })
        .collect())
}

/// Holds are independent of loss and identical in both scopes.
/// Leads working in the checkout. Reread on every check, including the final one under
/// the repository lock.
fn lead_holds(ledger: &crate::ledger::Ledger, usage: &Usage) -> Result<Vec<Hold>> {
    let leads = crate::lead_store::list(ledger)?;
    Ok(usage
        .holders
        .iter()
        .filter_map(|pane| {
            leads
                .iter()
                .find(|lead| crate::leads::protects_pane(lead, &pane.pane_id, None))
                .map(|lead| {
                    Hold::new(
                        format!("lead {} works in this checkout", lead.name),
                        Holder::pane(HolderKind::Lead, &pane.pane_id),
                    )
                })
        })
        .collect())
}

fn process_holds(
    node: &Node<'_>,
    tree: &Tree,
    usage: &Usage,
    seen: &Seen,
    decider: Decider,
) -> Result<Vec<Hold>> {
    let Some(cwds) = &seen.cwds else {
        return Ok(vec![Hold::new(
            "the process table is unreadable",
            Holder::new(HolderKind::Other),
        )]);
    };
    let socket = pane_socket(node.shell);
    let owned = pane_owned(node.shell, &usage.holders, cwds, socket.as_deref())?;
    // Cleanup and doctor keep their existing first-process summary.
    let limit = if matches!(decider, Decider::Cleanup) {
        1
    } else {
        usize::MAX
    };
    Ok(processes_in(cwds, &tree.path, &owned)
        .take(limit)
        .map(|process| {
            Hold::new(
                format!("process {} works in {}", process.pid, process.cwd.display()),
                Holder {
                    pid: Some(process.pid),
                    ..Holder::new(HolderKind::Process)
                },
            )
        })
        .collect())
}

fn caller_hold(usage: &Usage, tree: &Tree, caller: &crate::close::Caller) -> Option<Hold> {
    let in_use = usage
        .holders
        .iter()
        .any(|p| caller.pane.as_deref() == Some(&p.pane_id))
        || usage
            .workspace
            .as_ref()
            .is_some_and(|w| caller.workspace.as_ref() == Some(w))
        || caller.cwd.as_deref().is_some_and(|cwd| {
            crate::worktree::resolved(Path::new(cwd))
                .starts_with(crate::worktree::resolved(Path::new(&tree.path)))
        });
    in_use.then(|| {
        Hold::new(
            "the caller uses this checkout",
            Holder {
                pane: caller.pane.clone(),
                ..Holder::new(HolderKind::Caller)
            },
        )
    })
}

fn queued_holds(ledger: &Ledger, tree: &Tree) -> Result<Vec<Hold>> {
    let root = crate::worktree::resolved(Path::new(&tree.path));
    let mut holds = Vec::new();
    for ticket in crate::work::queue(ledger)? {
        let cwd = &ticket.request.cwd;
        if matches!(ticket.state.as_str(), "pending" | "admitting")
            && (crate::worktree::same(cwd, &tree.path)
                || crate::worktree::resolved(Path::new(cwd)).starts_with(&root))
        {
            holds.push(Hold::new(
                format!(
                    "queued request {} from {} will run in this checkout; cancel it with dogsled cancel {}",
                    ticket.id, ticket.request.owner, ticket.id
                ),
                Holder::new(HolderKind::Launch),
            ));
        }
    }
    Ok(holds)
}

fn held(
    node: &Node<'_>,
    tree: &Tree,
    usage: &Usage,
    seen: &Seen,
    loss: &crate::loss::Assessment,
    caller: &crate::close::Caller,
    decider: Decider,
) -> Result<Vec<Hold>> {
    let mut held = pane_holds(usage, seen, decider);
    held.extend(lead_holds(node.ledger, usage)?);
    if !matches!(
        decider,
        Decider::Close {
            guard: crate::close::Guard::Clean | crate::close::Guard::StoppedOrphan { .. }
        }
    ) && let Some(reason) = crate::preservation::hold(node.ledger, tree)?
    {
        held.push(Hold::new(reason, Holder::new(HolderKind::Other)));
    }
    // Reload under the final repository-protected check too, not just the survey.
    // Corrupt Job evidence propagates an error and cannot authorize removal.
    held.extend(
        crate::jobs::list(node.ledger)?
            .iter()
            .filter(|job| crate::jobs::holds(job, tree))
            .map(|job| {
                Hold::new(
                    format!("job {} owns this checkout ({})", job.id, job.state),
                    Holder {
                        job: Some(job.id.clone()),
                        ..Holder::new(HolderKind::Job)
                    },
                )
            }),
    );
    if matches!(decider, Decider::Cleanup) {
        held.extend(young_shells(node, usage)?);
    }
    held.extend(caller_hold(usage, tree, caller));
    held.extend(process_holds(node, tree, usage, seen, decider)?);
    let items: Vec<crate::items::Item> = crate::items::list(node.ledger)?
        .into_iter()
        .filter(|i| i.kind == "agent" && i.closed_ms.is_none())
        .filter(|i| usage.holders.iter().any(|p| p.pane_id == i.pane))
        .collect();
    if matches!(decider, Decider::Cleanup) {
        held.extend(items.iter().map(|i| {
            Hold::new(
                format!(
                    "open item {} for {}; close it with dogsled close",
                    i.id, i.pane
                ),
                Holder::pane(HolderKind::Pane, &i.pane),
            )
        }));
    } else if !loss.landed()
        && matches!(
            decider,
            Decider::Close {
                guard: crate::close::Guard::Clean
            }
        )
    {
        for item in items.iter().filter(|i| {
            seen.panes.iter().any(|p| p.pane_id == i.owner_pane)
                && caller.pane.as_deref() != Some(i.owner_pane.as_str())
        }) {
            held.push(Hold::new(
                format!("not landed by its owner {}", item.owner_pane),
                Holder::pane(HolderKind::Caller, &item.owner_pane),
            ));
        }
    }
    if crate::prepare::pending_trees(node.ledger, &seen.launches)?
        .iter()
        .any(|pending| crate::worktree::same(&pending.path, &tree.path))
    {
        held.push(Hold::new("about to be used by a pending preparation or launch; matching preparation disposition missing", Holder::new(HolderKind::Launch)));
    }
    if seen
        .launches
        .pending_paths
        .iter()
        .any(|path| crate::worktree::same(path, &tree.path))
    {
        held.push(Hold::new(
            "about to be used by a pending preparation or launch",
            Holder::new(HolderKind::Launch),
        ));
    }
    held.extend(queued_holds(node.ledger, tree)?);
    if let Some(lock) = crate::worktree::lock_reason(node.shell, Path::new(&tree.repo), &tree.path)?
        && lock != crate::worktree::AGENT_LOCK
    {
        held.push(Hold::new(
            format!("locked ({lock})"),
            Holder::new(HolderKind::Lock),
        ));
    }
    Ok(held)
}

/// Close uses the same holds, including owner context supplied by a remote automatic close.
pub fn close_holds(
    shell: &dyn Shell,
    ledger: &Ledger,
    linked: &crate::worktree::Linked,
    caller: &crate::close::Caller,
    guard: crate::close::Guard,
    loss: &crate::loss::Assessment,
) -> Result<()> {
    let cleanup = crate::config::Cleanup::default();
    let node = Node {
        shell,
        ledger,
        thresholds: crate::config::Thresholds::from(&crate::config::Policy::default()),
        home: "",
        cleanup: &cleanup,
    };
    let tree = Tree {
        repo: linked.checkout.display().to_string(),
        path: linked.path.clone(),
        branch: linked.branch.clone(),
        head: linked.head.clone(),
        identity: linked.identity.clone(),
    };
    let seen = Seen::load(&node, process_cwds(shell), BTreeMap::new())?;
    let usage = usage(&node, &tree, &seen)?;
    let holds = held(
        &node,
        &tree,
        &usage,
        &seen,
        loss,
        caller,
        Decider::Close { guard },
    )?;
    if !holds.is_empty() {
        return Err(crate::worktree::refuse_as(
            crate::error::Refusal::CloseHeld,
            &format!("{}: held: {}", tree.path, Hold::summary(&holds)),
        )
        .with_diagnostic(crate::diagnostic::Diagnostic::close(
            Cause::CheckoutHeld,
            holds.into_iter().map(|hold| hold.holder).collect(),
        )));
    }
    Ok(())
}

struct Disposition {
    detail: String,
    removable: bool,
    usage: Usage,
    loss: crate::loss::Assessment,
    landed_dirty: bool,
}

fn disposition(node: &Node<'_>, tree: &Tree, seen: &Seen) -> Result<Disposition> {
    let usage = usage(node, tree, seen)?;
    let tip = if tree.branch.is_empty() {
        tree.head.clone()
    } else {
        format!("refs/heads/{}", tree.branch)
    };
    let evidence = seen
        .evidence
        .get(&tree.repo)
        .ok_or_else(|| Error::Invalid(format!("{}: missing pass evidence", tree.repo)))?;
    let loss = evidence.assess(node.shell, &tip, Some(&tree.path))?;
    let held = held(
        node,
        tree,
        &usage,
        seen,
        &loss,
        &crate::close::Caller::from_env(),
        Decider::Cleanup,
    )?;
    let landed_dirty = loss.landed() && !loss.dirty.is_empty() && held.is_empty();
    let name = if tree.branch.is_empty() {
        format!("detached at {}", &tree.head[..tree.head.len().min(10)])
    } else {
        format!("branch {}", tree.branch)
    };
    Ok(Disposition {
        detail: format!(
            "{name} {}; {}",
            loss.detail(),
            if held.is_empty() {
                "no holds".into()
            } else {
                format!("held: {}", Hold::summary(&held))
            }
        ),
        removable: loss.loses_nothing() && held.is_empty(),
        usage,
        loss,
        landed_dirty,
    })
}

/// What one planned entry did when no error stopped it.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// The entry was removed, closed, or reported.
    Done(String),
    /// The recheck found that the state changed since the plan: the checkout is now dirty,
    /// held, or not landed, or the pane is now busy. The entry stays. This is the safeguard
    /// working, not a failure. A changed or missing identity, a command error, and unreadable
    /// evidence are errors instead.
    Skipped(String),
}

/// Another actor removed `tree` after this pass listed it: a fresh listing no longer has it and
/// its path is absent. The removal goal holds. A path that Git no longer lists but that still
/// exists is not gone, because it may hold content. A failed listing proves nothing.
fn gone(guard: &crate::worktree::Guard, shell: &dyn Shell, tree: &Tree) -> bool {
    crate::worktree::verified_absent(guard, shell, tree)
}

/// A Git error inside a listed worktree that has since gone is the race, not a failure:
/// `None` then. Any other error stays an error.
fn unless_gone<T>(
    guard: &crate::worktree::Guard,
    shell: &dyn Shell,
    tree: &Tree,
    result: Result<T>,
) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(_) if gone(guard, shell, tree) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The survey's entry for a worktree that went during the survey: the same registration drop
/// that a later survey plans for a missing registered worktree. An unregistered one needs no
/// entry.
fn vanished(node: &Node<'_>, tree: &Tree) -> Option<Entry> {
    let recorded: Vec<Tree> = crate::host_store::trees(node.ledger).unwrap_or_default();
    recorded
        .into_iter()
        .find(|t| crate::worktree::same(&t.path, &tree.path))
        .map(|_| {
            let mut vanished = entry(
                "worktrees",
                tree.path.clone(),
                "removed during the survey; drops the stale registration".into(),
                true,
            );
            vanished.kind = Some(STALE_REGISTRATION.into());
            vanished.tree = Some(tree.clone());
            vanished
        })
}

/// The apply-time recheck of a planned worktree.
enum Recheck {
    Removable(Usage, crate::loss::Evidence),
    /// The refusal and its reason, as `refuse <path>: <detail>`.
    Refused(String),
    /// Another actor removed it after the survey: Git no longer lists it and its path is
    /// absent. A path that Git no longer lists but that still exists is refused, because it
    /// may hold content.
    Gone,
}

fn validate_tree(
    guard: &crate::worktree::Guard,
    node: &Node<'_>,
    planned: &Tree,
) -> Result<Recheck> {
    // A close or another prune can be running this checkout's teardown without the lifecycle
    // lock. Its outcome is not a failure: wait for it, then read what it left.
    guard.await_teardown(planned, node.ledger.budget)?;
    let mut current = repository_trees(node.shell, &planned.repo)?
        .into_iter()
        .find(|t| crate::worktree::same(&t.path, &planned.path));
    if gone(guard, node.shell, planned) {
        return Ok(Recheck::Gone);
    }
    // Git lost it after the survey: the next survey holds it; this pass touches nothing.
    let reason = unlinked_reason(planned, current.as_ref().map(|_| false));
    if let Some(current) = current.as_mut() {
        current.identity = guard
            .observe(node.shell, &current.path)?
            .and_then(|linked| linked.identity);
    }
    let (Some(current), None) = (current, reason) else {
        return Err(Error::Invalid(format!(
            "refuse {}: {}; directory remains",
            planned.path,
            reason.unwrap_or_default()
        )));
    };
    let Some(repo) = unless_gone(
        guard,
        node.shell,
        planned,
        crate::prepare::main_checkout(node.shell, &current.path),
    )?
    else {
        return Ok(Recheck::Gone);
    };
    let drift = planned.drift(&current);
    if planned.identity.is_none()
        || drift == Drift::Identity
        || crate::worktree::resolved(&repo) != crate::worktree::resolved(Path::new(&planned.repo))
        || current.head.is_empty()
    {
        return Err(Error::Invalid(format!(
            "refuse {}: planned worktree identity changed",
            planned.path
        )));
    }
    // A new commit on the same branch is live work, like "not landed": a skip that the next
    // survey re-plans, not an identity change.
    if drift == Drift::HeadMoved {
        return Ok(Recheck::Refused(
            planned.head_moved(&planned.path, &current.head),
        ));
    }
    let evidence = crate::loss::Evidence::fetch(node.shell, &current.repo);
    if let Some(warning) = &evidence.warning {
        eprintln!("{warning}");
    }
    let seen = Seen::load(
        node,
        process_cwds(node.shell),
        BTreeMap::from([(current.repo.clone(), evidence)]),
    )?;
    // Another actor can remove it between this listing and the checks inside it.
    let Some(found) = unless_gone(
        guard,
        node.shell,
        planned,
        disposition(node, &current, &seen),
    )?
    else {
        return Ok(Recheck::Gone);
    };
    if !found.removable {
        return Ok(Recheck::Refused(format!(
            "refuse {}: no longer safe to remove: {}",
            current.path, found.detail
        )));
    }
    let evidence = seen
        .evidence
        .into_values()
        .next()
        .ok_or_else(|| Error::Invalid("missing loss evidence".into()))?;
    Ok(Recheck::Removable(found.usage, evidence))
}

/// Reconcile only the registration of the checkout that this operation captured.
pub fn forget_matching(ledger: &Ledger, tree: &Tree) -> Result<()> {
    crate::store::write(ledger, |tx| {
        let mut recorded = crate::host_store::trees_rows(tx)?;
        recorded.retain(|record| {
            !crate::worktree::same(&record.path, &tree.path)
                || record.identity != tree.identity
                || !crate::worktree::same(&record.repo, &tree.repo)
                || record.branch != tree.branch
        });
        crate::host_store::replace_trees(tx, &recorded)
    })
}

fn forget_absent(node: &Node<'_>, tree: &Tree) -> Result<Outcome> {
    forget_matching(node.ledger, tree)?;
    Ok(Outcome::Done(format!(
        "{} was already removed; dropped its registration",
        tree.path
    )))
}

fn remove_tree(
    guard: &crate::worktree::Guard,
    node: &Node<'_>,
    tree: &Tree,
    scope: Scope,
) -> Result<Outcome> {
    if scope == Scope::Sweep
        && let Some(reason) = Ownership::load(node.ledger)?.sweep_hold(tree)
    {
        return Ok(Outcome::Skipped(format!("refuse {}: {reason}", tree.path)));
    }
    let (held, evidence) = match validate_tree(guard, node, tree)? {
        Recheck::Removable(held, evidence) => (held, evidence),
        Recheck::Refused(reason) => return Ok(Outcome::Skipped(reason)),
        Recheck::Gone => return forget_absent(node, tree),
    };
    let linked = crate::worktree::Linked {
        checkout: tree.repo.clone().into(),
        path: tree.path.clone(),
        branch: tree.branch.clone(),
        head: tree.head.clone(),
        gitdir: tree
            .identity
            .as_ref()
            .map(|identity| identity.gitdir.clone())
            .ok_or_else(|| Error::Invalid("missing administrative identity".into()))?,
        identity: tree.identity.clone(),
    };
    let mut holders = Vec::new();
    for pane in &held.holders {
        let launch = crate::launch::final_pane(node.ledger, node.shell, &pane.pane_id)?;
        match launch {
            crate::launch::PaneLaunch::Final if pane.agent.is_none() => holders.push(pane),
            crate::launch::PaneLaunch::Final | crate::launch::PaneLaunch::Unresolved => {
                return Err(Error::Invalid(format!(
                    "{}: unresolved launch ownership",
                    pane.pane_id
                )));
            }
            _ => holders.push(pane),
        }
    }
    let removed = crate::worktree::remove(
        node.shell,
        node.ledger,
        &linked,
        crate::worktree::Removal {
            guard,
            workspace: held.workspace.as_deref(),
            holders: &holders,
            caller_workspace: std::env::var("HERDR_WORKSPACE_ID").ok().as_deref(),
            evidence: &evidence,
        },
    )?;
    let closed = holders
        .iter()
        .map(|p| p.pane_id.as_str())
        .chain(held.workspace.as_deref())
        .collect::<Vec<_>>();
    Ok(Outcome::Done(format!(
        "removed {}{}{}{}",
        tree.path,
        if closed.is_empty() {
            String::new()
        } else {
            format!(" and closed {}", closed.join(", "))
        },
        if removed.branch_deleted {
            "; branch deleted"
        } else {
            ""
        },
        removed
            .anchor_closed
            .map_or(String::new(), |anchor| format!("; closed anchor {anchor}"))
    )))
}

fn drop_repository(node: &Node<'_>, repo: &str) -> Result<String> {
    crate::store::write(node.ledger, |tx| {
        if !missing(repo) {
            return Err(Error::Invalid(format!(
                "refuse {repo}: the repository is no longer missing"
            )));
        }
        let mut repos: BTreeSet<String> = crate::host_store::repositories_rows(tx)?;
        let mut trees = crate::host_store::trees_rows(tx)?;
        repos.remove(repo);
        // An existing worktree may still hold content even when its main checkout is gone.
        trees.retain(|tree| !crate::worktree::same(&tree.repo, repo) || !missing(&tree.path));
        crate::host_store::replace_trees(tx, &trees)?;
        crate::host_store::replace_repositories(tx, &repos)
    })?;
    Ok(format!("dropped stale repository registration {repo}"))
}

fn drop_registration(node: &Node<'_>, path: &str) -> Result<String> {
    crate::store::write(node.ledger, |tx| {
        let mut trees = crate::host_store::trees_rows(tx)?;
        if !missing(path) {
            return Err(Error::Invalid(format!(
                "refuse {path}: the worktree is no longer missing"
            )));
        }
        trees.retain(|t| !crate::worktree::same(&t.path, path));
        crate::host_store::replace_trees(tx, &trees)
    })?;
    Ok(format!("dropped the stale registration of {path}"))
}

fn remove_job(node: &Node<'_>, id: &str, now: u64) -> Result<String> {
    crate::jobs::validate_id(id)?;
    let now = crate::jobs::advance_clock(node.ledger, now)?;
    if crate::jobs::expire_one(node.ledger, id, now)? == crate::jobs::Expiry::Keep {
        return Err(Error::Invalid(format!("refuse {id}: job is not expired")));
    }
    Ok(format!("expired job {id} output or record"))
}

/// Delete a branch the plan found integrated or pushed, at the planned commit.
fn delete_branch(shell: &dyn Shell, tree: &Tree) -> Result<Outcome> {
    let reference = format!("refs/heads/{}", tree.branch);
    let evidence = crate::loss::Evidence::fetch(shell, &tree.repo);
    if let Some(warning) = &evidence.warning {
        eprintln!("{warning}");
    }
    let current = git(shell, &tree.repo, &["rev-parse", &reference])?;
    if !current.ok() {
        return Err(Error::Invalid(format!(
            "refuse {}: branch identity changed",
            tree.branch
        )));
    }
    // A new commit on the branch is live work, like "not landed": a skip, not an identity change.
    if current.stdout.trim() != tree.head {
        return Ok(Outcome::Skipped(
            tree.head_moved(&tree.branch, current.stdout.trim()),
        ));
    }
    let loss = evidence.assess(shell, &reference, None)?;
    if !loss.loses_nothing() {
        return Ok(Outcome::Skipped(format!(
            "refuse {}: {}",
            tree.branch,
            loss.detail()
        )));
    }
    let out = git(shell, &tree.repo, &["branch", "-D", &tree.branch])?;
    if !out.ok() {
        return Err(Error::Invalid(format!(
            "cannot delete branch {} in {}: {}",
            tree.branch,
            tree.repo,
            out.stderr.trim()
        )));
    }
    crate::integration::forget_merged(shell, &tree.repo, &tree.branch)?;
    Ok(Outcome::Done(format!(
        "deleted branch {} in {}",
        tree.branch, tree.repo
    )))
}

/// A failed action keeps its target identity for recipient routing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Failure {
    pub entry: Entry,
    pub detail: String,
}

/// What prune did. Each entry is independent, so one failure does not stop the others.
/// `skipped` lists entries whose apply-time recheck refused them because their state changed
/// after the plan; they stay, and they are not failures.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Applied {
    pub results: Vec<String>,
    pub failures: Vec<String>,
    #[serde(default)]
    pub skipped: Vec<String>,
    /// Preserve the target identity for recipient routing; strings remain the status API.
    #[serde(default)]
    pub failure_entries: Vec<Failure>,
    #[serde(default)]
    pub repositories: Vec<Entry>,
    #[serde(default)]
    pub landed_dirty: Vec<Entry>,
    /// Worktrees held because Git can no longer remove them while their directories remain.
    #[serde(default)]
    pub unlinked: Vec<Entry>,
}

impl Applied {
    fn failed(&mut self, entry: &Entry, detail: String) {
        self.failures.push(detail.clone());
        self.failure_entries.push(Failure {
            entry: entry.clone(),
            detail,
        });
    }

    pub fn render(&self) -> String {
        self.results
            .iter()
            .cloned()
            .chain(self.skipped.iter().map(|s| format!("skipped: {s}")))
            .chain(self.failures.iter().map(|f| format!("failed: {f}")))
            .map(|line| line + "\n")
            .collect()
    }
}

pub fn apply(node: &Node<'_>, plan: &Plan, now: u64) -> Result<Applied> {
    let mut applied = Applied::default();
    // Checkout requests carry stale identity. Validate them read-only under the repository
    // mutex before any fresh discovery can bind a generation to a replacement.
    let mut actual = None;
    for requested in &plan.entries {
        let outcome = if requested.class == "worktrees" && requested.tree.is_some() {
            apply_one(node, &Plan::default(), requested, now)
        } else {
            if actual.is_none() {
                actual = Some(doctor(node, now)?);
            }
            apply_one(
                node,
                actual
                    .as_ref()
                    .ok_or_else(|| Error::Invalid("missing cleanup survey".into()))?,
                requested,
                now,
            )
        };
        applied.record(requested, outcome);
    }
    Ok(applied)
}

impl Applied {
    fn record(&mut self, entry: &Entry, outcome: Result<Outcome>) {
        match outcome {
            Ok(Outcome::Done(result)) => self.results.push(result),
            Ok(Outcome::Skipped(reason)) => self.skipped.push(reason),
            Err(e) => self.failed(entry, e.to_string()),
        }
    }
}

/// The classes the sweep applies. Everything else waits for `prune`.
pub const SWEPT: [&str; 6] = [
    "worktrees",
    "branches",
    "workspaces",
    "panes",
    "repositories",
    "targets",
];

/// The `serve` sweep: survey in `Sweep` scope and apply each removable entry with the same
/// checks as `prune`. Each entry is independent, so one failure does not stop the others.
pub fn sweep(node: &Node<'_>, now: u64) -> Result<Applied> {
    let plan = survey(node, Scope::Sweep, now)?;
    Ok(apply_survey(node, &plan, now))
}

/// Apply each removable entry of a sweep survey. Each removal rechecks its entry first, because
/// live work can change a checkout after the survey.
pub(crate) fn apply_survey(node: &Node<'_>, plan: &Plan, now: u64) -> Applied {
    let mut applied = Applied {
        repositories: plan
            .entries
            .iter()
            .filter(|e| e.class == "repositories" && !e.removable)
            .cloned()
            .collect(),
        landed_dirty: plan
            .entries
            .iter()
            .filter(|e| e.kind.as_deref() == Some("landed_dirty"))
            .cloned()
            .collect(),
        unlinked: plan
            .entries
            .iter()
            .filter(|e| e.kind.as_deref() == Some(UNLINKED))
            .cloned()
            .collect(),
        ..Applied::default()
    };
    for entry in plan
        .entries
        .iter()
        .filter(|e| e.removable && SWEPT.contains(&e.class.as_str()))
    {
        applied.record(entry, apply_scoped(node, plan, entry, now, Scope::Sweep));
    }
    applied
}

fn apply_one(node: &Node<'_>, actual: &Plan, requested: &Entry, now: u64) -> Result<Outcome> {
    apply_scoped(node, actual, requested, now, Scope::Prune)
}

fn apply_scoped(
    node: &Node<'_>,
    actual: &Plan,
    requested: &Entry,
    now: u64,
    scope: Scope,
) -> Result<Outcome> {
    if requested.removable
        && requested.class == "worktrees"
        && let Some(tree) = &requested.tree
    {
        return crate::worktree::with_lifecycle(
            node.shell,
            node.ledger,
            Path::new(&tree.repo),
            |guard| {
                // A stale registration is never an instruction to remove a checkout.
                if requested.kind.as_deref() == Some(STALE_REGISTRATION) {
                    if !gone(guard, node.shell, tree) {
                        return Ok(Outcome::Skipped(format!(
                            "refuse {}: cannot verify checkout absence; kept its registration",
                            tree.path
                        )));
                    }
                    return forget_absent(node, tree);
                }
                remove_tree(guard, node, tree, scope)
            },
        );
    }
    if matches!(requested.class.as_str(), "disk" | "processes") {
        return Ok(Outcome::Done(format!(
            "{} {}: report only",
            requested.class, requested.id
        )));
    }
    // A refused entry stays: the plan shows why, and prune removes only eligible entries.
    if !requested.removable {
        return Ok(Outcome::Done(format!(
            "{} {}: kept",
            requested.class, requested.id
        )));
    }
    let same = |e: &&Entry| e.class == requested.class && e.id == requested.id;
    let Some(current) = actual
        .entries
        .iter()
        .filter(same)
        .find(|e| e.removable)
        .or_else(|| actual.entries.iter().find(same))
    else {
        // The survey lists panes and workspaces only while they are idle: absence means busy.
        if matches!(requested.class.as_str(), "panes" | "workspaces") {
            return Ok(Outcome::Skipped(format!(
                "refuse {} {}: no longer safe to remove: no longer listed as idle",
                requested.class, requested.id
            )));
        }
        return Err(Error::Invalid(format!(
            "refuse {} {}: no longer in the survey",
            requested.class, requested.id
        )));
    };
    let identity = || {
        Error::Invalid(format!(
            "refuse {}: planned worktree identity changed",
            requested.id
        ))
    };
    match (&requested.tree, &current.tree) {
        (None, None) => {}
        (Some(planned), Some(now)) => match planned.drift(now) {
            Drift::Same => {}
            // A new commit after the plan is live work, as in the removal recheck.
            Drift::HeadMoved => {
                return Ok(Outcome::Skipped(
                    planned.head_moved(&requested.id, &now.head),
                ));
            }
            Drift::Identity => return Err(identity()),
        },
        _ => return Err(identity()),
    }
    // The fresh survey refuses it now: its state changed after the plan.
    if !current.removable {
        return Ok(Outcome::Skipped(format!(
            "refuse {} {}: no longer safe to remove: {}",
            requested.class, requested.id, current.detail
        )));
    }
    let candidate = current;
    match candidate.class.as_str() {
        "worktrees" => match &requested.tree {
            Some(_) => Err(Error::Invalid(
                "checkout removal requires repository protection".into(),
            )),
            None => drop_registration(node, &candidate.id).map(Outcome::Done),
        },
        "branches" => match &requested.tree {
            Some(tree) => remove_branch(node, tree, scope),
            None => Err(Error::Invalid("a branch entry has no branch".into())),
        },
        "workspaces" => close_workspace(node, &candidate.id, now),
        "panes" => close_pane(node, &candidate.id, now),
        "repositories" => drop_repository(node, &candidate.id).map(Outcome::Done),
        "jobs" => remove_job(node, &candidate.id, now).map(Outcome::Done),
        "targets" => remove_target(node, candidate, scope, now),
        _ => Err(Error::Invalid("unknown cleanup class".into())),
    }
}

fn remove_branch(node: &Node<'_>, tree: &Tree, scope: Scope) -> Result<Outcome> {
    crate::worktree::with_lifecycle(node.shell, node.ledger, Path::new(&tree.repo), |_| {
        if scope == Scope::Sweep
            && let Some(reason) = Ownership::load(node.ledger)?.sweep_hold(tree)
        {
            return Ok(Outcome::Skipped(format!(
                "refuse {}: {reason}",
                tree.branch
            )));
        }
        delete_branch(node.shell, tree)
    })
}

/// Re-check a planned workspace close against a fresh survey under the cleanup lock.
fn close_workspace(node: &Node<'_>, id: &str, now: u64) -> Result<Outcome> {
    let seen = Seen::load(node, None, BTreeMap::new())?;
    if let Some(reason) = workspace_group_hold(&seen.workspaces, id) {
        return Ok(Outcome::Skipped(format!("refuse {id}: {reason}")));
    }
    let idle = idle_panes(node, now, &seen)?;
    for pane in seen
        .panes
        .iter()
        .filter(|p| p.workspace_id.as_deref() == Some(id))
    {
        if !idle.contains_key(&pane.pane_id)
            || crate::launch::final_pane(node.ledger, node.shell, &pane.pane_id)?
                == crate::launch::PaneLaunch::Final
        {
            return Ok(Outcome::Skipped(format!(
                "refuse {id}: workspace is no longer idle"
            )));
        }
    }
    match node
        .shell
        .run_ok("herdr", &["workspace".into(), "close".into(), id.into()])
    {
        Ok(_) => (),
        // Herdr closes a workspace with its last pane, so it may be gone already: the goal holds.
        Err(error) if refused_with(&error, "workspace_not_found") => {
            return Ok(Outcome::Done(format!("workspace {id} was already closed")));
        }
        Err(error) => return Err(error),
    }
    Ok(Outcome::Done(format!("closed workspace {id}")))
}

/// Whether Herdr refused a command with this error code.
fn refused_with(error: &Error, code: &str) -> bool {
    let Error::Command { stderr, .. } = error.root() else {
        return false;
    };
    serde_json::from_str::<serde_json::Value>(stderr)
        .ok()
        .and_then(|v| v.pointer("/error/code")?.as_str().map(str::to_owned))
        .as_deref()
        == Some(code)
}

/// Re-check a planned pane close against a fresh survey under the cleanup lock.
fn close_pane(node: &Node<'_>, id: &str, now: u64) -> Result<Outcome> {
    let seen = Seen::load(node, None, BTreeMap::new())?;
    if let Some(reason) = seen.pane_group_hold(id) {
        return Ok(Outcome::Skipped(format!("refuse {id}: {reason}")));
    }
    if !idle_panes(node, now, &seen)?.contains_key(id) {
        return Ok(Outcome::Skipped(format!(
            "refuse {id}: pane is no longer idle"
        )));
    }
    match crate::launch::final_pane(node.ledger, node.shell, id)? {
        crate::launch::PaneLaunch::Final
            if crate::launch::close_final(node.ledger, node.shell, id)? =>
        {
            return Ok(Outcome::Done(format!("closed pane {id}")));
        }
        crate::launch::PaneLaunch::Final | crate::launch::PaneLaunch::Unresolved => {
            return Err(Error::Invalid(format!(
                "refuse {id}: unresolved launch ownership"
            )));
        }
        _ => (),
    }
    let agents = crate::probe::agent_list(node.shell)?;
    let idle = if agents.iter().any(|a| a.pane == id) {
        crate::done::finished(node.ledger, &agents)?.contains(id)
    } else {
        crate::probe::foreground(node.shell, id)?.is_none()
    };
    if !idle {
        return Ok(Outcome::Skipped(format!(
            "refuse {id}: pane is busy, or its agent has not called done"
        )));
    }
    node.shell
        .run_ok("herdr", &["pane".into(), "close".into(), id.into()])?;
    Ok(Outcome::Done(format!("closed pane {id}")))
}

pub fn render(plan: &Plan) -> String {
    use std::fmt::Write as _;
    if plan.entries.is_empty() {
        return "No cleanup candidates.\n".into();
    }
    let mut output = String::new();
    for e in &plan.entries {
        let class = match (&e.kind, &e.tree) {
            (Some(kind), Some(tree)) => format!("{} {kind} repo={}", e.class, tree.repo),
            _ => e.class.clone(),
        };
        let _ = writeln!(
            output,
            "{} {}: {} [{}]",
            class,
            e.id,
            e.detail,
            if e.removable {
                "remove"
            } else {
                "report/refuse"
            }
        );
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::Fake;
    use serde_json::json;

    fn pane_identity() -> PaneIdentity {
        PaneIdentity {
            pane: "w2:p1".into(),
            socket: "/server/herdr.sock".into(),
        }
    }

    #[test]
    fn detached_agent_process_requires_matching_pane_and_server_environment() {
        let shell = Fake::new();
        shell.on(
            "herdr pane process-info --pane w2:p1",
            r#"{"result":{"process_info":{"shell_pid":10}}}"#,
        );
        let mut pane = Pane {
            pane_id: "w2:p1".into(),
            agent: Some("pi".into()),
            ..Pane::default()
        };
        let mut table = vec![
            Proc {
                pid: 10,
                ppid: 1,
                cwd: "/tree".into(),
                pane: None,
            },
            Proc {
                pid: 11,
                ppid: 10,
                cwd: "/tree".into(),
                pane: None,
            },
            Proc {
                pid: 42,
                ppid: 1,
                cwd: "/tree/nested".into(),
                pane: Some(pane_identity()),
            },
        ];
        let socket = Some(Path::new("/server/herdr.sock"));
        assert_eq!(
            pane_owned(&shell, &[pane.clone()], &table, socket).unwrap(),
            BTreeSet::from([10, 11, 42])
        );
        table[2].pane.as_mut().unwrap().socket = "/other/herdr.sock".into();
        let owned = pane_owned(&shell, &[pane.clone()], &table, socket).unwrap();
        assert_eq!(owned, BTreeSet::from([10, 11]));
        let holder = processes_in(&table, "/tree", &owned).next().unwrap();
        assert_eq!(holder.pid, 42);
        assert_eq!(holder.cwd, Path::new("/tree/nested"));
        table[2].pane = None; // unreadable environment never grants detached ownership
        assert_eq!(
            pane_owned(&shell, &[pane.clone()], &table, socket).unwrap(),
            owned
        );
        table[2].pane = Some(pane_identity());
        assert_eq!(
            pane_owned(&shell, &[pane.clone()], &table, None).unwrap(),
            owned
        );
        pane.agent = None;
        assert_eq!(
            pane_owned(&shell, &[pane], &table, socket).unwrap(),
            BTreeSet::from([10])
        );
    }

    #[test]
    fn pane_environment_is_exact_complete_and_unambiguous() {
        let bytes = b"IGNORED=a value\nwith lines\0HERDR_PANE_ID=w2:p1\0HERDR_SOCKET_PATH=/server/herdr.sock\0";
        assert_eq!(
            PaneIdentity::environment(bytes.split(|b| *b == 0)),
            Some(pane_identity())
        );
        for bytes in [
            &b"HERDR_PANE_ID=w2:p1\0"[..],
            &b"HERDR_PANE_ID=w2:p1\0HERDR_SOCKET_PATH=/server/herdr.sock"[..],
            &b"HERDR_PANE_ID=w2:p1\0HERDR_PANE_ID=w2:p1\0HERDR_SOCKET_PATH=/server/herdr.sock\0"[..],
            &b"HERDR_PANE_ID=\0HERDR_SOCKET_PATH=/server/herdr.sock\0"[..],
        ] {
            assert_eq!(PaneIdentity::environment(bytes.split(|b| *b == 0)), None);
        }
    }

    #[test]
    fn pane_environment_never_trusts_the_final_entry() {
        let pane = &b"HERDR_PANE_ID=w2:p1"[..];
        let socket = &b"HERDR_SOCKET_PATH=/server/herdr.sock"[..];
        // sysinfo's ordered entries omit delimiters. Either required key in last place
        // is unknown, including a truncated w2:p12 that would otherwise match w2:p1.
        assert_eq!(
            PaneIdentity::environment([pane, socket, b"OTHER=value"].into_iter()),
            Some(pane_identity())
        );
        for entries in [vec![], vec![pane, socket], vec![socket, pane]] {
            assert_eq!(PaneIdentity::environment(entries.into_iter()), None);
        }
        // Linux retains the trailing empty split only for a complete final entry.
        let full = b"HERDR_SOCKET_PATH=/server/herdr.sock\0HERDR_PANE_ID=w2:p12\0";
        let prefix = &full[..full.len() - 2];
        assert_eq!(PaneIdentity::environment(prefix.split(|b| *b == 0)), None);
        assert_eq!(PaneIdentity::environment(b"".split(|b| *b == 0)), None);
    }

    fn planned_branch() -> Tree {
        Tree {
            repo: "/r".into(),
            path: String::new(),
            branch: "feature".into(),
            head: "abc".into(),
            identity: None,
        }
    }

    #[test]
    fn main_checkout_cache_entry_needs_no_linked_administrative_identity() {
        let rig = Rig::new(json!([]));
        let repo = rig.ledger.dir.join("repo");
        let target = repo.join("target");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(
            target.join("CACHEDIR.TAG"),
            "Signature: 8a477f597d28d172789f06886806bc55\n",
        )
        .unwrap();
        let mut candidate = entry(
            "targets",
            target.display().to_string(),
            "unused cache".into(),
            true,
        );
        candidate.tree = Some(Tree {
            repo: repo.display().to_string(),
            path: repo.display().to_string(),
            branch: "main".into(),
            head: "abc".into(),
            identity: None,
        });
        let plan = Plan {
            entries: vec![candidate.clone()],
        };
        assert!(matches!(
            apply_one(&rig.node(), &plan, &candidate, 100).unwrap(),
            Outcome::Done(_)
        ));
        assert!(!target.exists());
        assert!(repo.exists());
    }

    /// Keep a survey inside its disposable repositories and supply an empty Herdr view.
    #[derive(Debug)]
    struct CacheSurveyShell {
        herdr: Fake,
        root: std::path::PathBuf,
    }

    impl Shell for CacheSurveyShell {
        fn run(&self, program: &str, args: &[String]) -> Result<crate::shell::Output> {
            match program {
                "herdr" => self.herdr.run(program, args),
                // The survey discovers the test runner's cwd as well as the saved repository.
                "git"
                    if !args
                        .get(1)
                        .is_some_and(|p| Path::new(p).starts_with(&self.root)) =>
                {
                    Err(Error::Invalid("outside the disposable repository".into()))
                }
                _ => crate::shell::System::default().run(program, args),
            }
        }
    }

    fn cache_survey_repo(root: &Path) -> std::path::PathBuf {
        let repo = root.join("repo");
        std::fs::create_dir(&repo).unwrap();
        let run_git = |cwd: &Path, args: &[&str]| {
            let out = crate::shell::command("git")
                .current_dir(cwd)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .args([
                    "-c",
                    "user.name=Dogsled",
                    "-c",
                    "user.email=test@example.com",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        run_git(&repo, &["init", "-q", "-b", "main", "--template="]);
        run_git(&repo, &["commit", "-qm", "initial", "--allow-empty"]);
        std::fs::create_dir_all(repo.join(".git/info")).unwrap();
        std::fs::write(repo.join(".git/info/exclude"), "/target/\n").unwrap();
        for branch in ["landed", "unlanded", "untagged"] {
            let tree = root.join(branch);
            run_git(
                &repo,
                &["worktree", "add", "-qb", branch, tree.to_str().unwrap()],
            );
            if branch != "untagged" {
                std::fs::write(tree.join(branch), branch).unwrap();
                run_git(&tree, &["add", "--", branch]);
                run_git(&tree, &["commit", "-qm", branch]);
            }
            if branch == "landed" {
                run_git(&repo, &["merge", "--ff-only", "--quiet", branch]);
            }
            let target = tree.join("target");
            std::fs::create_dir(&target).unwrap();
            if branch != "untagged" {
                std::fs::write(target.join("CACHEDIR.TAG"), CACHEDIR_SIGNATURE).unwrap();
            }
        }
        let main_target = repo.join("target");
        std::fs::create_dir(&main_target).unwrap();
        std::fs::write(main_target.join("CACHEDIR.TAG"), CACHEDIR_SIGNATURE).unwrap();
        repo
    }

    #[test]
    fn sweep_plans_tagged_build_output_by_landing_disk_and_last_write() {
        let ledger = Ledger::temporary();
        let root = ledger.dir.parent().unwrap().canonicalize().unwrap();
        let repo = cache_survey_repo(&root);
        let landed = root.join("landed/target");
        let nested = landed.join("debug/deps");
        std::fs::create_dir_all(&nested).unwrap();
        let artifact = nested.join("output");
        std::fs::write(&artifact, "first build").unwrap();
        let written_at = DAY;
        for path in [
            landed.clone(),
            landed.join("CACHEDIR.TAG"),
            landed.join("debug"),
            nested,
            artifact.clone(),
        ] {
            std::fs::File::open(path)
                .unwrap()
                .set_modified(UNIX_EPOCH + Duration::from_millis(written_at))
                .unwrap();
        }

        let shell = CacheSurveyShell {
            herdr: Fake::new(),
            root: root.clone(),
        };
        let repo = repo.display().to_string();
        shell
            .herdr
            .on("herdr pane list", r#"{"result":{"panes":[]}}"#)
            .on("herdr agent list", r#"{"result":{"agents":[]}}"#)
            .on("herdr workspace list", r#"{"result":{"workspaces":[]}}"#)
            .on(
                &format!("herdr worktree list --cwd {repo}"),
                r#"{"result":{"worktrees":[]}}"#,
            );
        crate::host_store::put_repositories(&ledger, &BTreeSet::from([repo])).unwrap();
        let policy = crate::config::Policy::default();
        let sweep_at = |home: &Path, floor, now| {
            let mut node = Node::new(&shell, &ledger, &policy, home.to_str().unwrap());
            node.thresholds.disk_free_min_percent = floor;
            survey(&node, Scope::Sweep, now).unwrap()
        };
        let targets = |plan: &Plan| {
            plan.entries
                .iter()
                .filter(|e| e.class == "targets")
                .map(|e| {
                    assert!(e.removable, "{}", e.detail);
                    e.id.clone()
                })
                .collect::<BTreeSet<_>>()
        };
        let target = |branch| root.join(branch).join("target").display().to_string();
        let cutoff = written_at + DAY;
        assert!(targets(&sweep_at(&root, 0.0, cutoff - 1)).is_empty());
        assert_eq!(
            targets(&sweep_at(&root, 101.0, cutoff - 1)),
            BTreeSet::from([target("landed"), target("unlanded")])
        );
        let plan = sweep_at(&root, 0.0, cutoff);
        let landed_only = BTreeSet::from([target("landed")]);
        assert_eq!(targets(&plan), landed_only);
        assert_eq!(
            targets(&sweep_at(&root.join("missing"), 101.0, cutoff)),
            landed_only
        );
        assert_eq!(
            targets(&sweep_at(&root, 101.0, cutoff)),
            BTreeSet::from([target("landed"), target("unlanded")])
        );

        std::fs::write(&artifact, "next build").unwrap();
        let node = Node::new(&shell, &ledger, &policy, root.to_str().unwrap());
        let candidate = plan.entries.iter().find(|e| e.class == "targets").unwrap();
        assert!(matches!(
            apply_scoped(&node, &plan, candidate, cutoff, Scope::Sweep).unwrap(),
            Outcome::Skipped(reason) if reason.contains("24 hours without a write")
        ));
        assert!(artifact.exists());
        assert!(targets(&sweep_at(&root, 0.0, cutoff)).is_empty());
    }

    #[test]
    fn branch_tip_moved_after_the_plan_is_a_skip() {
        let shell = Fake::new();
        shell.on("git -C /r rev-parse refs/heads/feature", "def\n");
        let outcome = delete_branch(&shell, &planned_branch()).unwrap();
        assert_eq!(
            outcome,
            Outcome::Skipped("refuse feature: HEAD moved since the survey (abc -> def)".into())
        );
    }

    #[test]
    fn branch_missing_after_the_plan_is_an_identity_failure() {
        let shell = Fake::new();
        shell.on_output(
            "git -C /r rev-parse refs/heads/feature",
            crate::shell::Output {
                status: 128,
                stdout: String::new(),
                stderr: "unknown revision".into(),
            },
        );
        let error = delete_branch(&shell, &planned_branch()).unwrap_err();
        assert!(error.to_string().contains("branch identity changed"));
    }

    struct Rig {
        shell: Fake,
        ledger: Ledger,
        cleanup: crate::config::Cleanup,
    }

    impl Rig {
        fn new(workspaces: serde_json::Value) -> Self {
            let mut response = json!({"result":{}});
            response["result"]["workspaces"] = workspaces;
            let rig = Self {
                shell: Fake::new(),
                ledger: Ledger::temporary(),
                cleanup: crate::config::Cleanup::default(),
            };
            rig.shell
                .on("herdr workspace list", &response.to_string())
                .on("herdr agent list", r#"{"result":{"agents":[]}}"#);
            rig.panes(&[("wVR:p1", "wVR", true)]);
            rig
        }

        fn node(&self) -> Node<'_> {
            Node {
                shell: &self.shell,
                ledger: &self.ledger,
                thresholds: crate::config::Thresholds::from(&crate::config::Policy::default()),
                home: "/",
                cleanup: &self.cleanup,
            }
        }

        fn panes(&self, panes: &[(&str, &str, bool)]) {
            let panes: Vec<_> = panes.iter().map(|(id, workspace, idle)| {
                self.shell.on(
                    &format!("herdr pane process-info --pane {id}"),
                    // An idle shell is its own foreground process. A busy pane runs another
                    // program in front of the shell.
                    if *idle { r#"{"result":{"process_info":{"shell_pid":1,"foreground_processes":[{"pid":1,"name":"zsh","argv":["zsh"]}]}}}"# }
                    else { r#"{"result":{"process_info":{"shell_pid":1,"foreground_processes":[{"pid":2,"name":"pi","argv":["pi"]}]}}}"# },
                );
                json!({"pane_id":id,"workspace_id":workspace,"idle_shell":idle,"idle_since_ms":1})
            }).collect();
            self.shell.on(
                "herdr pane list",
                &json!({"result":{"panes":panes}}).to_string(),
            );
            let snapshot = Snapshot {
                sampled_ms: 2_000_000,
                probe: crate::probe::Probe {
                    host: "local".into(),
                    label: "local".into(),
                    load1: 0.0,
                    cores: 1,
                    cpu_ticks: None,
                    busy: None,
                    memory: crate::probe::Memory::default(),
                    disk_free_percent: 90.0,
                    agents: crate::probe::AgentCounts::default(),
                    agent_panes: vec![],
                    reservations: vec![],
                    panes: serde_json::from_value(json!(panes)).unwrap(),
                },
                jobs: vec![],
            };
            crate::host_store::put_snapshot(&self.ledger, &snapshot).unwrap();
        }

        fn plan(&self) -> Plan {
            let node = self.node();
            let seen = Seen::load(&node, None, BTreeMap::new()).unwrap();
            let mut plan = Plan::default();
            idle(&node, 2_000_000, &seen, &Closing::default(), &mut plan).unwrap();
            plan
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.ledger.dir);
        }
    }

    fn workspace(id: &str, linked: bool) -> serde_json::Value {
        json!({"workspace_id":id,"label":"jalgpall","worktree":{
            "repo_root":"/repo","repo_key":"/repo/.git","is_linked_worktree":linked
        }})
    }

    #[test]
    fn missing_remembered_repository_is_removable_but_configuration_is_not() {
        let mut rig = Rig::new(json!([]));
        let missing = rig.ledger.dir.join("missing").display().to_string();
        remember(
            &rig.ledger,
            Tree {
                repo: missing.clone(),
                path: format!("{missing}/tree"),
                branch: "feature".into(),
                head: String::new(),
                identity: None,
            },
        )
        .unwrap();
        rig.cleanup.repositories.push(missing.clone());
        let mut plan = Plan::default();
        let repos = repositories(&rig.node(), &[], &[], &mut plan).unwrap();
        assert!(!repos.contains(&missing));
        let stale = plan
            .entries
            .iter()
            .find(|e| e.class == "repositories" && e.id == missing && e.removable)
            .unwrap();
        assert!(plan.entries.iter().any(|e| e.class == "repositories"
            && e.id == missing
            && !e.removable
            && e.detail.contains("cleanup.repositories")));
        // Surveying must not change registrations; only applying the candidate may do so.
        assert_eq!(
            crate::host_store::repositories(&rig.ledger).unwrap(),
            BTreeSet::from([missing.clone()])
        );
        apply_one(&rig.node(), &plan, stale, 100).unwrap();
        assert!(
            crate::host_store::repositories(&rig.ledger)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            crate::host_store::trees(&rig.ledger).unwrap(),
            [] as [Tree; 0]
        );
        let mut next = Plan::default();
        repositories(&rig.node(), &[], &[], &mut next).unwrap();
        let configured: Vec<_> = next.entries.iter().filter(|e| e.id == missing).collect();
        assert_eq!(configured.len(), 1);
        assert!(!configured[0].removable);
        assert_eq!(rig.cleanup.repositories, [missing]);
    }

    #[test]
    fn remembering_a_registered_checkout_again_changes_nothing() {
        let rig = Rig::new(json!([]));
        let tree = |name: &str| Tree {
            repo: "/repo".into(),
            path: format!("/repo/.worktrees/{name}"),
            branch: name.into(),
            head: String::new(),
            identity: None,
        };
        remember(&rig.ledger, tree("first")).unwrap();
        remember(&rig.ledger, tree("second")).unwrap();
        let before = crate::host_store::trees(&rig.ledger).unwrap();
        remember(&rig.ledger, tree("first")).unwrap();
        assert_eq!(crate::host_store::trees(&rig.ledger).unwrap(), before);
    }

    #[test]
    fn sweep_forgets_missing_registrations_but_keeps_configured_and_discovered_warnings() {
        let mut rig = Rig::new(json!([]));
        rig.panes(&[]);
        let repo = rig
            .ledger
            .dir
            .join("deleted-fixture/repo")
            .display()
            .to_string();
        let tree = Tree {
            repo: repo.clone(),
            path: format!("{repo}/tree"),
            branch: "feature".into(),
            head: String::new(),
            identity: None,
        };
        remember(&rig.ledger, tree).unwrap();
        rig.cleanup.repositories.push(repo.clone());
        rig.shell
            .on("df -Pk /", "FS 1000 500 400 60% /\n")
            .on("ps -axo pid=,ppid=,pcpu=,comm=", "")
            .on_output(
                &format!("git -C {repo} rev-parse --path-format=absolute --git-common-dir"),
                crate::shell::Output {
                    status: 128,
                    stdout: String::new(),
                    stderr: "No such file or directory".into(),
                },
            );
        rig.shell.on(
            "herdr workspace list",
            &json!({"result":{"workspaces":[{"workspace_id":"external","worktree":{
                "repo_root":repo,"repo_key":"external","is_linked_worktree":false
            }}]}})
            .to_string(),
        );
        let planned = doctor(&rig.node(), 100).unwrap();
        assert!(planned.entries.iter().any(|e| e.id == repo && e.removable));
        assert_eq!(crate::host_store::trees(&rig.ledger).unwrap().len(), 1);
        let applied = sweep(&rig.node(), 100).unwrap();
        assert!(applied.failures.is_empty(), "{:?}", applied.failures);
        assert!(applied.results.iter().any(|result| result.contains(&repo)));
        let warnings: Vec<_> = applied
            .repositories
            .iter()
            .filter(|e| e.id == repo)
            .collect();
        assert_eq!(warnings.len(), 2);
        assert!(warnings.iter().all(|e| !e.removable));
        assert!(
            warnings
                .iter()
                .any(|e| e.detail.contains("cleanup.repositories"))
        );
        assert_eq!(
            crate::host_store::trees(&rig.ledger).unwrap(),
            [] as [Tree; 0]
        );
        assert!(
            crate::host_store::repositories(&rig.ledger)
                .unwrap()
                .is_empty()
        );
        assert_eq!(rig.cleanup.repositories, [repo]);
    }

    #[test]
    fn stale_registry_removal_rechecks_absence_and_keeps_other_records() {
        let rig = Rig::new(json!([]));
        let repo = rig.ledger.dir.join("gone").display().to_string();
        let surviving = rig.ledger.dir.join("surviving").display().to_string();
        std::fs::create_dir_all(&surviving).unwrap();
        let live_tree = Tree {
            repo: surviving.clone(),
            path: surviving.clone(),
            branch: "main".into(),
            head: String::new(),
            identity: None,
        };
        remember(&rig.ledger, live_tree.clone()).unwrap();
        remember(
            &rig.ledger,
            Tree {
                repo: repo.clone(),
                path: format!("{repo}/tree"),
                branch: "feature".into(),
                head: String::new(),
                identity: None,
            },
        )
        .unwrap();
        let mut plan = Plan::default();
        repositories(&rig.node(), &[], &[], &mut plan).unwrap();
        let stale = plan.entries.iter().find(|e| e.id == repo).unwrap();
        std::fs::create_dir_all(&repo).unwrap();
        assert!(apply_one(&rig.node(), &plan, stale, 100).is_err());
        assert_eq!(crate::host_store::trees(&rig.ledger).unwrap().len(), 2);
        std::fs::remove_dir(&repo).unwrap();
        apply_one(&rig.node(), &plan, stale, 100).unwrap();
        assert_eq!(
            crate::host_store::repositories(&rig.ledger).unwrap(),
            BTreeSet::from([surviving])
        );
        assert_eq!(crate::host_store::trees(&rig.ledger).unwrap(), [live_tree]);
    }

    #[test]
    fn missing_repository_does_not_forget_an_existing_worktree() {
        let rig = Rig::new(json!([]));
        let path = rig.ledger.dir.join("surviving-tree");
        std::fs::create_dir_all(&path).unwrap();
        let tree = Tree {
            repo: rig.ledger.dir.join("gone-repo").display().to_string(),
            path: path.display().to_string(),
            branch: "feature".into(),
            head: String::new(),
            identity: None,
        };
        remember(&rig.ledger, tree.clone()).unwrap();
        drop_repository(&rig.node(), &tree.repo).unwrap();
        assert!(path.is_dir());
        assert_eq!(crate::host_store::trees(&rig.ledger).unwrap(), [tree]);
    }

    #[test]
    fn unreadable_and_existing_repository_paths_are_report_only() {
        let rig = Rig::new(json!([]));
        let directory = rig.ledger.dir.join("directory");
        std::fs::create_dir_all(&directory).unwrap();
        let file = rig.ledger.dir.join("file");
        std::fs::write(&file, "not a checkout").unwrap();
        let symlink = rig.ledger.dir.join("dangling");
        std::os::unix::fs::symlink(rig.ledger.dir.join("absent"), &symlink).unwrap();
        // ENOTDIR is not evidence that a registration is safe to forget.
        let paths: BTreeSet<String> = [directory, file.join("child"), file, symlink]
            .into_iter()
            .map(|path| path.display().to_string())
            .collect();
        crate::host_store::put_repositories(&rig.ledger, &paths).unwrap();
        let mut plan = Plan::default();
        let repos = repositories(&rig.node(), &[], &[], &mut plan).unwrap();
        let resolved: BTreeSet<_> = paths
            .iter()
            .map(|path| {
                std::fs::canonicalize(path)
                    .map_or_else(|_| path.clone(), |p| p.display().to_string())
            })
            .collect();
        assert!(resolved.is_subset(&repos));
        readable(&rig.node(), repos, &mut plan, Scope::Prune);
        for path in &resolved {
            assert!(plan.entries.iter().any(|e| e.id == *path && !e.removable));
            assert!(!plan.entries.iter().any(|e| e.id == *path && e.removable));
        }
        assert_eq!(crate::host_store::repositories(&rig.ledger).unwrap(), paths);
    }

    #[test]
    fn unreadable_parent_keeps_repository_and_worktree_registrations() {
        use std::os::unix::fs::PermissionsExt as _;

        let rig = Rig::new(json!([]));
        let parent = rig.ledger.dir.join("unreadable");
        std::fs::create_dir_all(&parent).unwrap();
        let tree = Tree {
            repo: parent.join("repo").display().to_string(),
            path: parent.join("tree").display().to_string(),
            branch: "feature".into(),
            head: String::new(),
            identity: None,
        };
        remember(&rig.ledger, tree.clone()).unwrap();
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o000)).unwrap();
        let denied = std::fs::symlink_metadata(&tree.repo);
        let mut plan = Plan::default();
        let result = repositories(&rig.node(), &[], &[], &mut plan);
        // Restore before assertions so the fixture can always be removed.
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            denied.unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert!(result.unwrap().contains(&tree.repo));
        assert!(plan.entries.iter().all(|e| !e.removable));
        assert_eq!(crate::host_store::trees(&rig.ledger).unwrap(), [tree]);
    }

    #[test]
    fn missing_worktree_registration_is_rechecked_without_removing_existing_paths() {
        let rig = Rig::new(json!([]));
        let repo = rig.ledger.dir.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let tree = Tree {
            repo: repo.display().to_string(),
            path: repo.join("tree").display().to_string(),
            branch: "feature".into(),
            head: String::new(),
            identity: None,
        };
        remember(&rig.ledger, tree.clone()).unwrap();
        let mut plan = Plan::default();
        repositories(&rig.node(), &[], &[], &mut plan).unwrap();
        let stale = plan.entries.iter().find(|e| e.id == tree.path).unwrap();
        assert!(stale.removable);
        std::fs::create_dir(&tree.path).unwrap();
        assert!(apply_one(&rig.node(), &plan, stale, 100).is_err());
        assert_eq!(
            crate::host_store::trees(&rig.ledger).unwrap(),
            std::slice::from_ref(&tree)
        );
        std::fs::remove_dir(&tree.path).unwrap();
        apply_one(&rig.node(), &plan, stale, 100).unwrap();
        assert_eq!(
            crate::host_store::trees(&rig.ledger).unwrap(),
            [] as [Tree; 0]
        );
        assert!(repo.is_dir());
    }

    #[test]
    fn planned_worktree_removed_by_another_actor_is_reconciled_not_failed() {
        let rig = Rig::new(json!([]));
        let repo = rig.ledger.dir.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let repo = std::fs::canonicalize(repo).unwrap().display().to_string();
        let tree = Tree {
            repo: repo.clone(),
            path: format!("{repo}/.worktrees/tiers-case"),
            branch: "tiers-case".into(),
            head: "abc".into(),
            identity: Some(crate::worktree::Identity {
                common: Path::new(&repo).join(".git"),
                gitdir: Path::new(&repo).join(".git/worktrees/tiers-case"),
                generation: "0123456789abcdef0123456789abcdef".into(),
            }),
        };
        let admin = tree.identity.as_ref().unwrap().gitdir.clone();
        std::fs::create_dir_all(&admin).unwrap();
        remember(&rig.ledger, tree.clone()).unwrap();
        // The survey planned the removal; then the worktree left Git's list before apply.
        std::fs::remove_dir(&admin).unwrap();
        rig.shell.on(
            &format!("git -C {repo} rev-parse --path-format=absolute --git-common-dir"),
            &format!("{repo}/.git\n"),
        );
        rig.shell.on(
            &format!("git -C {repo} worktree list --porcelain"),
            &format!("worktree {repo}\n\n"),
        );
        rig.shell.on(
            &format!("git -C {repo} worktree list --porcelain -z"),
            &format!("worktree {repo}\0HEAD abc\0branch refs/heads/main\0\0"),
        );
        let mut planned = entry("worktrees", tree.path.clone(), "no holds".into(), true);
        planned.tree = Some(tree.clone());
        let plan = Plan {
            entries: vec![planned.clone()],
        };
        let registered = || crate::host_store::trees(&rig.ledger).unwrap();

        // Unlisted but still on disk: it may hold content, so the refusal stays.
        std::fs::create_dir_all(&tree.path).unwrap();
        let refused = apply_one(&rig.node(), &plan, &planned, 100).unwrap_err();
        assert!(
            refused
                .to_string()
                .contains("worktree unregistered by git; directory remains"),
            "{refused}"
        );
        assert_eq!(registered(), std::slice::from_ref(&tree));
        assert!(Path::new(&tree.path).is_dir());

        // Gone from Git and disk: the pass succeeds and forgets the record.
        std::fs::remove_dir(&tree.path).unwrap();
        let Outcome::Done(result) = apply_one(&rig.node(), &plan, &planned, 100).unwrap() else {
            panic!("a vanished worktree is not a skip");
        };
        assert!(result.contains("already removed"), "{result}");
        assert_eq!(registered(), [] as [Tree; 0]);
        assert!(Path::new(&repo).is_dir());
    }

    #[test]
    fn primary_with_open_linked_workspace_is_kept_with_its_idle_pane() {
        let rig = Rig::new(json!([workspace("wVR", false), workspace("wVS", true)]));
        rig.panes(&[("wVR:p1", "wVR", true), ("wVS:p1", "wVS", false)]);
        let plan = rig.plan();
        assert_eq!(plan.entries.len(), 1);
        let primary = &plan.entries[0];
        assert_eq!(
            (&*primary.class, &*primary.id, primary.removable),
            ("workspaces", "wVR", false)
        );
        let rendered = render(&plan);
        assert!(
            rendered.contains("closing its pane would close linked workspaces wVS"),
            "{rendered}"
        );
        assert!(rendered.contains("closing its pane would close linked workspaces"));
        assert!(rendered.contains("[report/refuse]"));
        let calls = rig.shell.calls.lock().unwrap();
        assert_eq!(
            calls
                .iter()
                .filter(|c| *c == "herdr workspace list")
                .count(),
            1
        );
        assert!(
            !calls
                .iter()
                .any(|c| c.starts_with("herdr worktree ") || c.contains(" close "))
        );
    }

    fn gone_workspace_rig() -> Rig {
        let rig = Rig::new(json!([workspace("wVR", false)]));
        rig.shell.on_output(
            "herdr workspace close wVR",
            crate::shell::Output {
                status: 1,
                stdout: String::new(),
                stderr: r#"{"error":{"code":"workspace_not_found","message":"workspace wVR not found"}}"#.into(),
            },
        );
        rig
    }

    #[test]
    fn closing_a_workspace_that_is_already_gone_counts_as_closed() {
        let rig = gone_workspace_rig();
        let outcome = close_workspace(&rig.node(), "wVR", 2_000_000).unwrap();
        assert!(
            matches!(&outcome, Outcome::Done(m) if m.contains("already closed")),
            "{outcome:?}"
        );
    }

    #[test]
    fn another_workspace_close_failure_still_fails() {
        let rig = gone_workspace_rig();
        rig.shell.on_output(
            "herdr workspace close wVR",
            crate::shell::Output {
                status: 1,
                stdout: String::new(),
                stderr: r#"{"error":{"code":"server_unavailable","message":"down"}}"#.into(),
            },
        );
        assert!(close_workspace(&rig.node(), "wVR", 2_000_000).is_err());
    }

    #[test]
    fn primary_without_open_group_is_still_removable() {
        let rig = Rig::new(json!([workspace("wVR", false)]));
        let plan = rig.plan();
        assert_eq!(plan.entries.len(), 1);
        assert_eq!(plan.entries[0].id, "wVR");
        assert!(plan.entries[0].removable);
    }

    #[test]
    fn linked_workspace_closed_later_in_a_pass_releases_primary_on_next_survey() {
        // wVR failed before the same sweep closed wVS. A checkout remaining on disk
        // without an open workspace does not hold the group on the next survey.
        let rig = Rig::new(json!([workspace("wVR", false), workspace("wVS", true)]));
        rig.panes(&[("wVR:p1", "wVR", true), ("wVS:p1", "wVS", true)]);
        let first = rig.plan();
        assert!(
            !first
                .entries
                .iter()
                .find(|e| e.id == "wVR")
                .unwrap()
                .removable
        );
        assert!(
            first
                .entries
                .iter()
                .find(|e| e.id == "wVS")
                .unwrap()
                .removable
        );
        rig.shell.on(
            "herdr workspace list",
            &json!({"result":{"workspaces":[workspace("wVR", false)]}}).to_string(),
        );
        rig.panes(&[("wVR:p1", "wVR", true)]);
        assert!(rig.plan().entries[0].removable);
    }

    #[test]
    fn duplicate_primary_can_close_without_closing_the_group() {
        let rig = Rig::new(json!([
            workspace("wVR", false),
            workspace("wVS", true),
            workspace("wOther", false)
        ]));
        assert!(rig.plan().entries[0].removable);
    }

    #[test]
    fn group_added_after_plan_is_rechecked_before_workspace_or_last_pane_close() {
        let rig = Rig::new(json!([workspace("wVR", false)]));
        let plan = rig.plan();
        rig.shell.on(
            "herdr workspace list",
            &json!({"result":{"workspaces":[workspace("wVR", false), workspace("wVS", true)]}})
                .to_string(),
        );
        // A hold that appeared after the plan is a skip: the entry stays, and it is no failure.
        let skipped = |outcome: Result<Outcome>| match outcome.unwrap() {
            Outcome::Skipped(reason) => reason,
            Outcome::Done(result) => panic!("not skipped: {result}"),
        };
        assert!(
            skipped(apply_one(&rig.node(), &plan, &plan.entries[0], 2_000_000))
                .contains("closing its pane would close linked workspaces")
        );
        let panes = Plan {
            entries: vec![entry("panes", "wVR:p1".into(), String::new(), true)],
        };
        assert!(
            skipped(apply_one(&rig.node(), &panes, &panes.entries[0], 2_000_000))
                .contains("closing its pane would close linked workspaces")
        );
        assert!(
            !rig.shell
                .calls
                .lock()
                .unwrap()
                .iter()
                .any(|c| c.contains(" close "))
        );
    }

    #[test]
    fn grouped_primary_can_still_lose_an_idle_pane_when_another_pane_is_busy() {
        let rig = Rig::new(json!([workspace("wVR", false), workspace("wVS", true)]));
        rig.panes(&[("wVR:p1", "wVR", true), ("wVR:p2", "wVR", false)]);
        let plan = rig.plan();
        assert_eq!(plan.entries.len(), 1);
        assert_eq!(plan.entries[0].class, "panes");
        assert_eq!(plan.entries[0].id, "wVR:p1");
        assert!(plan.entries[0].removable);
    }

    /// Herdr reports the root process of a pane. An idle shell is its own foreground
    /// process; a shell that runs a command is one with a command argument.
    fn root_process(runs_a_command: bool) -> String {
        let process = if runs_a_command {
            r#"{"pid":1,"name":"sh","argv":["sh","-c","sleep 60"]}"#
        } else {
            r#"{"pid":1,"name":"zsh","argv":["zsh"]}"#
        };
        format!(
            r#"{{"result":{{"process_info":{{"shell_pid":1,"foreground_processes":[{process}]}}}}}}"#
        )
    }

    #[test]
    fn a_pane_that_starts_a_command_after_the_plan_is_skipped_not_closed() {
        let rig = Rig::new(json!([]));
        // wVR:p2 runs a program, so the workspace is not idle as a whole and its idle
        // pane wVR:p1 is a removal candidate of its own.
        rig.panes(&[("wVR:p1", "wVR", true), ("wVR:p2", "wVR", false)]);
        rig.shell.on("herdr pane close wVR:p1", r#"{"result":{}}"#);
        let plan = rig.plan();
        let pane = plan
            .entries
            .iter()
            .find(|e| e.class == "panes")
            .expect("the idle pane is a candidate");
        assert_eq!(pane.id, "wVR:p1");
        assert!(pane.removable, "{}", pane.detail);
        // The pane's root process starts a command after the survey.
        rig.shell
            .on("herdr pane process-info --pane wVR:p1", &root_process(true));
        let outcome = apply_one(&rig.node(), &plan, pane, 2_000_000).unwrap();
        match outcome {
            Outcome::Skipped(reason) => {
                assert!(reason.contains("no longer idle"), "{reason}");
            }
            Outcome::Done(result) => panic!("not skipped: {result}"),
        }
        assert!(
            !rig.shell
                .calls
                .lock()
                .unwrap()
                .iter()
                .any(|c| c.contains("pane close wVR:p1")),
            "the pane was closed"
        );
    }

    #[test]
    fn lead_shell_survives_cleanup() {
        let rig = Rig::new(json!([]));
        rig.panes(&[("wVR:p1", "wVR", true), ("wVR:p2", "wVR", true)]);
        rig.shell
            .on("herdr pane close wVR:p1", r#"{"result":{}}"#)
            .on("herdr workspace close wVR", r#"{"result":{}}"#);
        let lead = crate::leads::Record {
            id: "lead".into(),
            name: "lead-lead".into(),
            repository: crate::checkout::Repository {
                path: "/repo".into(),
                origin: "https://example.org/repo.git".into(),
                relative: "repo".into(),
                working_root: "/repo".into(),
            },
            prompt: "first".into(),
            validity: crate::jobs::Validity::new(1),
            created_ms: 1,
            phase: crate::leads::Phase::Ready,
            pane: Some("wVR:p1".into()),
            terminal: Some("lead-terminal".into()),
            workspace: Some("wVR".into()),
            updated_ms: 1,
            error: None,
            close_requested_ms: None,
            closed_ms: None,
        };
        crate::lead_store::insert(&rig.ledger, &lead).unwrap();
        // The lead's exited shell is old and idle, and its workspace holds only idle shells.
        let plan = rig.plan();
        assert!(
            plan.entries
                .iter()
                .all(|e| e.id != "wVR:p1" && e.id != "wVR"),
            "{plan:?}"
        );
        // A plan made before the lead existed is rechecked and closes neither.
        for (class, id) in [("panes", "wVR:p1"), ("workspaces", "wVR")] {
            let stale = entry(class, id.into(), "idle".into(), true);
            let plan = Plan {
                entries: vec![stale.clone()],
            };
            let outcome = apply_one(&rig.node(), &plan, &stale, 2_000_000).unwrap();
            assert!(matches!(outcome, Outcome::Skipped(_)), "{outcome:?}");
        }
        assert!(
            !rig.shell
                .calls
                .lock()
                .unwrap()
                .iter()
                .any(|c| c.contains("close wVR")),
            "the lead's shell or workspace was closed"
        );
    }

    #[test]
    fn an_idle_shell_after_the_plan_is_still_closed() {
        let rig = Rig::new(json!([]));
        rig.panes(&[("wVR:p1", "wVR", true), ("wVR:p2", "wVR", false)]);
        rig.shell.on("herdr pane close wVR:p1", r#"{"result":{}}"#);
        let plan = rig.plan();
        let pane = plan
            .entries
            .iter()
            .find(|e| e.class == "panes")
            .expect("the idle pane is a candidate");
        let outcome = apply_one(&rig.node(), &plan, pane, 2_000_000).unwrap();
        assert!(
            matches!(&outcome, Outcome::Done(result) if result.contains("closed pane wVR:p1")),
            "{outcome:?}"
        );
        assert!(
            rig.shell
                .calls
                .lock()
                .unwrap()
                .iter()
                .any(|c| c.contains("pane close wVR:p1"))
        );
    }

    #[test]
    fn checkout_selection_keeps_one_worktree_and_its_build_output() {
        let tree = |path: &str| Tree {
            repo: "/repo".into(),
            path: path.into(),
            branch: "work".into(),
            head: "abc".into(),
            identity: None,
        };
        let mut target = entry(
            "targets",
            "/repo/.worktrees/a/target".into(),
            String::new(),
            true,
        );
        target.tree = Some(tree("/repo/.worktrees/a"));
        let mut main_target = entry("targets", "/repo/target".into(), String::new(), true);
        main_target.tree = Some(tree("/repo"));
        let mut branch = entry("branches", "/repo work".into(), String::new(), true);
        branch.tree = Some(tree(""));
        let plan = || Plan {
            entries: vec![
                entry(
                    "worktrees",
                    "/repo/.worktrees/a".into(),
                    String::new(),
                    true,
                ),
                entry(
                    "worktrees",
                    "/repo/.worktrees/b".into(),
                    String::new(),
                    true,
                ),
                target.clone(),
                main_target.clone(),
                branch.clone(),
                entry("panes", "w1:p1".into(), String::new(), true),
            ],
        };
        let same = |a: &str, b: &str| a == b;
        let ids = |plan: &Plan| {
            plan.entries
                .iter()
                .map(|e| e.id.clone())
                .collect::<Vec<_>>()
        };

        let mut one = plan();
        one.retain_checkout("/repo/.worktrees/a", &[], same)
            .unwrap();
        assert_eq!(
            ids(&one),
            ["/repo/.worktrees/a", "/repo/.worktrees/a/target"]
        );

        let mut main = plan();
        main.retain_checkout("/repo", &[], same).unwrap();
        assert_eq!(ids(&main), ["/repo/target"]);

        let error = plan().retain_checkout("/elsewhere", &[], same).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("no cleanup candidate in checkout /elsewhere")
        );

        let mut skipped = plan();
        skipped.entries.push(entry(
            "repositories",
            "/repo".into(),
            "deadline reached: lock /repo/.git/dogsled-lifecycle.lock".into(),
            false,
        ));
        let error = skipped
            .retain_checkout("/repo/.worktrees/c", &[], same)
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("doctor skipped repository /repo: deadline reached")
        );

        let error = plan()
            .retain_checkout("/repo/.worktrees/a", &["branches".into()], same)
            .unwrap_err();
        assert!(error.to_string().contains("no cleanup candidate"));
    }
}
