//! Explicit disposal of retained child branches and bounded missing-mark reconciliation.

use crate::done::Branch;
use crate::error::{Error, Refusal, Result};
use crate::hosts::{Fleet, Host};
use crate::items::{self, Item};
use crate::ledger::{Ledger, now_ms};
use crate::shell::Shell;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub struct Dropped {
    pub branch: String,
    pub discarded: u64,
}

impl Dropped {
    pub fn line(&self) -> String {
        format!(
            "dropped {} ({} unmerged commits discarded)\n",
            self.branch, self.discarded
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checked {
    pub item: String,
    pub branch: Branch,
}

fn validate(item: &Item) -> Result<&Branch> {
    if item.kind != "agent" || item.closed_ms.is_none() {
        return Err(Error::Invalid(format!(
            "{} is not a closed agent item",
            item.id
        )));
    }
    item.branch
        .as_ref()
        .ok_or_else(|| Error::Invalid(format!("{} has no retained branch", item.id)))
}

/// Authorization belongs to the originating item, before host transport.
pub fn drop(fleet: &Fleet<'_>, id: &str, host: Option<&str>) -> Result<Dropped> {
    let request = crate::address::request_id(fleet.ledger, id)?;
    let item = crate::store::read(fleet.ledger, |tx| {
        crate::tables::item(tx, request.as_deref().unwrap_or(id))
    })?
    .ok_or_else(|| Error::Invalid(format!("unknown item {id}")))?;
    drop_item(fleet, &item, Caller::Pane(host)).map_err(|error| match error {
        Error::Refused {
            code: Refusal::DropHeld,
            detail,
        } => Error::Invalid(detail),
        error => error,
    })
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum RecordedDropError {
    #[error("unknown item {0}")]
    UnknownItem(String),
    #[error("{id} no longer has branch {branch} on host {}", crate::hosts::LOCAL)]
    BranchMismatch { id: String, branch: String },
    #[error(transparent)]
    Resolve(Error),
    #[error(transparent)]
    Drop(#[from] Error),
}

impl From<RecordedDropError> for Error {
    fn from(error: RecordedDropError) -> Self {
        match error {
            RecordedDropError::UnknownItem(_) | RecordedDropError::BranchMismatch { .. } => {
                Self::Refused {
                    code: Refusal::DropStale,
                    detail: error.to_string(),
                }
            }
            RecordedDropError::Resolve(Self::Invalid(detail))
            | RecordedDropError::Drop(Self::Invalid(detail)) => Self::Refused {
                code: Refusal::DropRefused,
                detail,
            },
            RecordedDropError::Resolve(error) | RecordedDropError::Drop(error) => error,
        }
    }
}

/// Drop using only the recording host's ledger. A closed orphan has no writer, so there
/// is no exact-tip recheck. Git refuses a checked-out branch, and the reply reports the
/// number of discarded commits.
pub(crate) fn drop_recorded(fleet: &Fleet<'_>, id: &str, branch: &str) -> Result<Dropped> {
    drop_from_ledger(fleet, id, branch).map_err(Into::into)
}

pub(crate) fn drop_from_ledger(
    fleet: &Fleet<'_>,
    id: &str,
    branch: &str,
) -> std::result::Result<Dropped, RecordedDropError> {
    let item = crate::store::read(fleet.ledger, |tx| crate::tables::item(tx, id))?
        .ok_or_else(|| RecordedDropError::UnknownItem(id.into()))?;
    if item.branch.as_ref().map(|branch| branch.name.as_str()) != Some(branch) {
        return Err(RecordedDropError::BranchMismatch {
            id: id.into(),
            branch: branch.into(),
        });
    }
    let target =
        crate::hosts::command_host(fleet, &item.host).map_err(RecordedDropError::Resolve)?;
    drop_orphan(fleet, &item, target).map_err(Into::into)
}

/// The portal never acts as a pane, even when the server inherited a pane ID.
fn drop_orphan(fleet: &Fleet<'_>, item: &Item, target: Host) -> Result<Dropped> {
    drop_item(fleet, item, Caller::Portal(target))
}

/// The owner closed this item's lead, which authorizes dropping the lead's retained branches
/// as its own owner would. See [`crate::lead_prune`].
pub(crate) fn pruned(fleet: &Fleet<'_>, item: &Item) -> Result<Dropped> {
    let target = crate::hosts::command_host(fleet, &item.host)?;
    drop_item(fleet, item, Caller::Pruned(target))
}

enum Caller<'a> {
    Pane(Option<&'a str>),
    Portal(Host),
    Pruned(Host),
}

fn drop_item(fleet: &Fleet<'_>, item: &Item, caller: Caller<'_>) -> Result<Dropped> {
    validate(item)?;
    let owner = match caller {
        // A terminal that runs no agent is not the owner. It may still drop a proven orphan.
        Caller::Pane(_) => crate::inbox::own_pane(None).is_ok_and(|pane| pane == item.owner_pane),
        Caller::Portal(_) => false,
        Caller::Pruned(_) => true,
    };
    let id = &item.id;
    if !owner && !orphaned(fleet, item)? {
        return Err(Error::Refused {
            code: Refusal::DropHeld,
            detail: format!(
                "only owner {} can drop {id} while it holds the child",
                item.owner_pane
            ),
        });
    }
    let target = match caller {
        Caller::Pane(host) => crate::hosts::command_host(fleet, host.unwrap_or(&item.host))?,
        Caller::Portal(target) | Caller::Pruned(target) => target,
    };
    if target.id != item.host {
        return Err(Error::Invalid(format!(
            "{id} belongs to host {}",
            item.host
        )));
    }
    let dropped = if target.is_local() {
        local(fleet.shell, fleet.ledger, item)?
    } else {
        fleet.remote_setup(
            &target,
            &["drop".into(), "--item".into(), serde_json::to_string(item)?],
        )?
    };
    items::dropped(fleet.ledger, id, now_ms())?;
    Ok(dropped)
}

/// Any session may drop an orphan: the origin's custody evidence proves its custodian is
/// gone, by the rule the sweep uses. Unreadable or unprovable evidence keeps the owner rule.
fn orphaned(fleet: &Fleet<'_>, item: &Item) -> Result<bool> {
    let custody = match crate::custody::get(fleet.ledger, &item.id)? {
        Some(custody) => custody,
        None => crate::custody::ensure(fleet.ledger, item)?,
    };
    let (panes, session) =
        crate::custody::evidence(fleet.ledger, fleet.shell, &custody.custodian_pane);
    Ok(crate::custody::classify(&custody, &panes, &session) == crate::custody::Status::Orphaned)
}

pub(crate) fn git(shell: &dyn Shell, repo: &str, args: &[&str]) -> Result<crate::shell::Output> {
    shell.run(
        "git",
        &std::iter::once("-C".to_owned())
            .chain(std::iter::once(repo.to_owned()))
            .chain(args.iter().map(|s| (*s).to_owned()))
            .collect::<Vec<_>>(),
    )
}

fn git_ok(shell: &dyn Shell, repo: &str, args: &[&str]) -> Result<String> {
    let out = git(shell, repo, args)?;
    if !out.ok() {
        return Err(Error::Invalid(format!(
            "{repo}: git {}: {}",
            args.join(" "),
            out.stderr.trim()
        )));
    }
    Ok(out.stdout)
}

/// The host trusts the authorized origin request, as host close does.
pub fn local(shell: &dyn Shell, ledger: &Ledger, item: &Item) -> Result<Dropped> {
    let mut branch = validate(item)?.clone();
    if item.dropped_ms.is_some() {
        return Ok(Dropped {
            branch: branch.name,
            discarded: 0,
        });
    }
    git_ok(
        shell,
        &branch.repo,
        &["check-ref-format", "--branch", &branch.name],
    )?;
    let reference = format!("refs/heads/{}", branch.name);
    let trees = git_ok(shell, &branch.repo, &["worktree", "list", "--porcelain"])?;
    if trees
        .lines()
        .any(|line| line == format!("branch {reference}"))
    {
        return Err(Error::Invalid(format!(
            "branch {} is checked out in a worktree",
            branch.name
        )));
    }
    // Count against the origin as it is now, as close and done do: a stale default branch
    // would report landed commits as discarded.
    if let Some(warning) = crate::loss::Evidence::fetch(shell, &branch.repo).warning {
        eprintln!("{warning}");
    }
    let discarded = if crate::done::refresh_branch(shell, &mut branch)? {
        branch.ahead
    } else {
        0
    };
    let exists = git(
        shell,
        &branch.repo,
        &["show-ref", "--verify", "--quiet", &reference],
    )?;
    match exists.status {
        0 => {
            // C1: adopt the shared repository lock when close and prune implement it.
            // Git's branch guard still refuses a concurrent checkout in any worktree.
            let deleted = git(shell, &branch.repo, &["branch", "-D", &branch.name])?;
            if !deleted.ok()
                && git(
                    shell,
                    &branch.repo,
                    &["show-ref", "--verify", "--quiet", &reference],
                )?
                .status
                    != 1
            {
                return Err(Error::Invalid(format!(
                    "cannot delete branch {} (it may be checked out): {}",
                    branch.name,
                    deleted.stderr.trim()
                )));
            }
            crate::integration::forget_merged(shell, &branch.repo, &branch.name)?;
        }
        1 => (),
        _ => {
            return Err(Error::Invalid(format!(
                "cannot inspect branch {}: {}",
                branch.name,
                exists.stderr.trim()
            )));
        }
    }
    delete_origin(shell, &branch)?;
    crate::done::dropped(ledger, item, now_ms())?;
    Ok(Dropped {
        branch: branch.name,
        discarded,
    })
}

/// Git distinguishes an absent ref from an unreadable remote.
pub(crate) enum OriginHead {
    Present,
    Absent,
    Unknown(String),
}

pub(crate) fn origin_head(shell: &dyn Shell, repo: &str, reference: &str) -> Result<OriginHead> {
    let out = git(
        shell,
        repo,
        &["ls-remote", "--exit-code", "origin", reference],
    )?;
    Ok(match out.status {
        0 => OriginHead::Present,
        2 => OriginHead::Absent,
        _ => OriginHead::Unknown(out.stderr.trim().to_owned()),
    })
}

/// Remove the remote branch only after local deletion passed Git's worktree guard.
fn delete_origin(shell: &dyn Shell, branch: &Branch) -> Result<()> {
    let reference = format!("refs/heads/{}", branch.name);
    let remotes = git_ok(shell, &branch.repo, &["remote"])?;
    if remotes.lines().any(|name| name == "origin") {
        match origin_head(shell, &branch.repo, &reference)? {
            OriginHead::Present => {
                let deleted = git(
                    shell,
                    &branch.repo,
                    &["push", "origin", "--delete", &branch.name],
                )?;
                if !deleted.ok()
                    && !matches!(
                        origin_head(shell, &branch.repo, &reference)?,
                        OriginHead::Absent
                    )
                {
                    return Err(Error::Invalid(format!(
                        "cannot delete origin branch {}: {}",
                        branch.name,
                        deleted.stderr.trim()
                    )));
                }
            }
            OriginHead::Absent => (),
            OriginHead::Unknown(detail) => {
                return Err(Error::Invalid(format!(
                    "cannot inspect origin branch {}: {detail}",
                    branch.name,
                )));
            }
        }
    }
    // An already absent remote can still leave a stale tracking ref locally.
    git_ok(
        shell,
        &branch.repo,
        &[
            "update-ref",
            "-d",
            &format!("refs/remotes/origin/{}", branch.name),
        ],
    )?;
    Ok(())
}
