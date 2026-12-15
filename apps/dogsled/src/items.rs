//! Owner-host item records and completion reconciliation.

use crate::error::Result;
use crate::hosts::HostReport;
use crate::ledger::Ledger;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub kind: String,
    pub host: String,
    pub pane: String,
    pub owner_pane: String,
    /// The owner's harness session when the item was created. Records from before this field
    /// load with `None`, and an unrecorded session never proves the owner's session ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_session: Option<String>,
    pub name: Option<String>,
    pub created_ms: u64,
    /// Successful launch confirmation, measured on `host`, not the owner's clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_confirmed_ms: Option<u64>,
    pub closed_ms: Option<u64>,
    /// Execution-host terminal proof copied before bounded Job metadata is removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_ended_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropped_ms: Option<u64>,
    /// Last successful missing-mark branch check on the origin clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_checked_ms: Option<u64>,
    /// What was asked for. Records from before these fields load with `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// `reader` or `writer`: whether the child is expected to commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// The child's final reply, captured before the sweep closes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<Reply>,
    /// Last observed reply preserved when a stopped orphan loses its resources, not a result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orphan_reply: Option<Reply>,
    /// Resource-only closure leaves a managed unit unresolved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_closed_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_close_reason: Option<String>,
    /// A turn signal is not a final reply and never proves completion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<ItemSignal>,
    /// The item's final reply came from the native `done` handoff, so it proves the child
    /// finished. A sealed terminal receipt is a result, not a native `done`, so it never
    /// proves a handoff. Records from before this field load with `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub native_done: bool,
    /// Retained branch on the child's host, observed without a live pane or checkout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<crate::done::Branch>,
    /// Prevent an older handoff from restoring this item's retired branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_retired: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<crate::preservation::Recovery>,
}

/// The owner-side projection of a child-host turn signal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemSignal {
    pub kind: crate::lifecycle::Signal,
    pub text: String,
    pub event_id: String,
    pub recorded_ms: u64,
    /// Session that recorded this event; absent on older owner-side projections.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_ms: Option<u64>,
}

impl From<&crate::done::Signal> for ItemSignal {
    fn from(signal: &crate::done::Signal) -> Self {
        Self {
            kind: signal.kind,
            text: signal.text.clone(),
            event_id: signal.event_id.clone(),
            recorded_ms: signal.recorded_ms,
            session: Some(signal.session.clone()),
            reported_ms: None,
        }
    }
}

/// A finished child's final reply, for the completion Herdr numbered `seq`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    pub seq: u64,
    /// Immutable execution evidence uses a separate identity from turn notifications.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_id: Option<String>,
    pub text: String,
    pub captured_ms: u64,
    /// When the owner was told. A closed item with an untold reply still reports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_ms: Option<u64>,
    /// The child called `done` before this turn ended. Otherwise it waits for input.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
}

impl Item {
    /// Replay only the facts saved on the owner item, not effects of the last close.
    pub(crate) fn saved_close(&self) -> crate::close::Closed {
        crate::close::Closed {
            pane: self.pane.clone(),
            worktree: None,
            pane_closed: false,
            already_closed: true,
            retained_branch: self.branch.clone(),
            recovery: self.recovery.clone(),
        }
    }

    /// A captured reply the owner has not been told yet.
    pub fn untold(&self) -> Option<&Reply> {
        self.reply.as_ref().filter(|r| r.reported_ms.is_none())
    }

    /// The item's final reply came from the native `done` handoff. Only that provenance
    /// proves the child finished: a terminal receipt or a legacy reply does not.
    pub fn native_done_reply(&self) -> Option<&Reply> {
        if self.native_done {
            self.reply.as_ref()
        } else {
            None
        }
    }
}

fn change(ledger: &Ledger, f: impl FnOnce(&mut Vec<Item>)) -> Result<()> {
    update(ledger, |items| {
        f(items);
        Ok(((), true))
    })
}

/// Read the items, change them, and save them in one write transaction. `f` returns its
/// result and whether it changed the items.
fn update<T>(ledger: &Ledger, f: impl FnOnce(&mut Vec<Item>) -> Result<(T, bool)>) -> Result<T> {
    update_in(ledger, |_, items| f(items))
}

fn update_in<T>(
    ledger: &Ledger,
    f: impl FnOnce(&rusqlite::Transaction<'_>, &mut Vec<Item>) -> Result<(T, bool)>,
) -> Result<T> {
    crate::store::write(ledger, |tx| update_tx(tx, f))
}

fn update_tx<T>(
    tx: &rusqlite::Transaction<'_>,
    f: impl FnOnce(&rusqlite::Transaction<'_>, &mut Vec<Item>) -> Result<(T, bool)>,
) -> Result<T> {
    let mut items = crate::tables::items(tx)?;
    let times = |item: &Item| (item.closed_ms, item.job_ended_ms, item.dropped_ms);
    let previous: std::collections::BTreeMap<_, _> = items
        .iter()
        .map(|item| (item.id.clone(), (times(item), item.branch.clone())))
        .collect();
    let (result, changed) = f(tx, &mut items)?;
    if changed {
        let now = crate::ledger::now_ms();
        for item in &items {
            if previous
                .get(item.id.as_str())
                .is_none_or(|(stamps, branch)| *stamps != times(item) || *branch != item.branch)
            {
                crate::lead_history::record(tx, item, &items, None, now)?;
            }
        }
        crate::tables::sync_items(tx, &items)?;
    }
    Ok(result)
}

/// Keep `reply` as `id`'s final reply.
pub fn set_reply(ledger: &Ledger, id: &str, reply: Reply) -> Result<()> {
    set_reply_with(ledger, id, reply, false)
}

/// Keep `reply` as `id`'s final reply, and record whether it came from the native `done`
/// handoff. Only that provenance proves the child finished later, when the pane is gone.
pub fn set_reply_with(ledger: &Ledger, id: &str, reply: Reply, native_done: bool) -> Result<()> {
    update(ledger, |items| {
        let Some(item) = items.iter_mut().find(|i| i.id == id) else {
            return Ok(((), false));
        };
        if let Some(saved) = &item.reply
            && saved.result_id.is_some()
        {
            if saved.result_id != reply.result_id || saved.text != reply.text {
                return Err(crate::unit_transport::conflict(
                    "correlated item reply changed",
                ));
            }
            // Keep captured_ms and reported_ms: an identical replay is not new delivery.
            if !native_done || item.native_done {
                return Ok(((), false));
            }
            item.native_done = true;
            return Ok(((), true));
        }
        item.reply = Some(reply);
        item.native_done |= native_done;
        Ok(((), true))
    })
}

/// Preserve stopped-orphan output without assigning result or native-done provenance.
/// Every sweep round recaptures the output until the orphan closes. The same output keeps
/// its first capture and whether its owner was told.
pub fn orphan_reply(ledger: &Ledger, id: &str, reply: Reply) -> Result<()> {
    update(ledger, |items| {
        let Some(item) = items.iter_mut().find(|item| item.id == id) else {
            return Ok(((), false));
        };
        if item.orphan_reply.as_ref().is_some_and(|saved| {
            (saved.seq, &saved.result_id, &saved.text) == (reply.seq, &reply.result_id, &reply.text)
        }) {
            return Ok(((), false));
        }
        item.orphan_reply = Some(reply);
        Ok(((), true))
    })
}

/// Record resource-only closure without resolving the unit binding.
pub fn orphan_closed(
    ledger: &Ledger,
    id: &str,
    now: u64,
    resource_only: bool,
    branch: Option<crate::done::Branch>,
) -> Result<()> {
    change(ledger, |items| {
        if let Some(item) = items.iter_mut().find(|item| item.id == id) {
            item.closed_ms.get_or_insert(now);
            item.signal = None;
            if let Some(branch) = branch
                && item.branch_retired.as_ref() != Some(&branch.name)
            {
                item.branch = Some(branch);
            }
            if resource_only {
                item.resource_closed_ms.get_or_insert(now);
                item.resource_close_reason = Some("resource-only close; task unresolved".into());
            }
        }
    })
}

/// Mark the replies of `ids` told.
pub fn told(ledger: &Ledger, ids: &[String], now: u64) -> Result<()> {
    change(ledger, |items| {
        for reply in items
            .iter_mut()
            .filter(|i| ids.contains(&i.id))
            .filter_map(|i| i.reply.as_mut())
        {
            reply.reported_ms.get_or_insert(now);
        }
    })
}

pub(crate) fn job_finished(ledger: &Ledger, job: &crate::jobs::Job) -> Result<()> {
    jobs_finished(ledger, std::iter::once(job))
}

pub(crate) fn jobs_finished<'a>(
    ledger: &Ledger,
    jobs: impl IntoIterator<Item = &'a crate::jobs::Job>,
) -> Result<()> {
    let jobs: std::collections::BTreeMap<_, _> = jobs
        .into_iter()
        .filter(|job| crate::jobs::terminal(job))
        .map(|job| ((job.host.as_str(), job.id.as_str()), job))
        .collect();
    if jobs.is_empty() {
        return Ok(());
    }
    update(ledger, |items| {
        let mut changed = false;
        for item in items.iter_mut().filter(|item| job_needs_completion(item)) {
            if let Some(job) = jobs.get(&(item.host.as_str(), item.id.as_str())) {
                changed |= import_job_end(item, job);
            }
        }
        Ok(((), changed))
    })
}

pub(crate) fn job_needs_completion(item: &Item) -> bool {
    item.kind == "job" && (item.closed_ms.is_none() || item.job_ended_ms.is_none())
}

pub(crate) fn job_matches(item: &Item, job: &crate::jobs::Job) -> bool {
    item.kind == "job"
        && item.id == job.id
        && item.host == job.host
        && item.pane == job.pane
        && item.owner_pane == job.owner
}

fn import_job_end(item: &mut Item, job: &crate::jobs::Job) -> bool {
    if !job_matches(item, job) || !crate::jobs::terminal(job) {
        return false;
    }
    // Replace a legacy pane-based closure with the execution host's terminal timestamp.
    let ended = item.job_ended_ms.or(job.ended_ms);
    if item.job_ended_ms.is_none() || item.closed_ms.is_none() {
        item.closed_ms = ended;
    }
    item.job_ended_ms = ended;
    item.signal = None;
    true
}

pub(crate) fn retention_ready(ledger: &Ledger, item: &Item, now: u64) -> Result<bool> {
    let Some(closed) = item.closed_ms else {
        return Ok(false);
    };
    if now.saturating_sub(closed) <= crate::jobs::RECORD_KEEP_MS
        || closed < item.created_ms
        || item.resource_closed_ms.is_some()
        || item.recovery.is_some()
        || (item.dropped_ms.is_none() && item.branch.as_ref().is_some_and(|branch| !branch.landed))
        || !crate::work::references_released(ledger, &item.id)?
    {
        return Ok(false);
    }
    if item.kind == "job" {
        return Ok(item.job_ended_ms.is_some_and(|ended| {
            ended <= closed && now.saturating_sub(ended) > crate::jobs::RECORD_KEEP_MS
        }));
    }
    Ok(item.native_done
        && item
            .reply
            .as_ref()
            .is_some_and(|reply| reply.done && reply.reported_ms.is_some()))
}

pub(crate) fn retained(ledger: &Ledger, id: &str, now: u64) -> Result<bool> {
    for item in list(ledger)?.iter().filter(|item| item.id == id) {
        if !retention_ready(ledger, item, now)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Retire only the branch record. The item still owns its reply, closure, and recovery.
pub(crate) fn retire_gone_branches(
    ledger: &Ledger,
    now: u64,
    local: Option<&crate::done::Branch>,
) -> Result<()> {
    let candidate = |item: &Item| {
        item.closed_ms.is_some()
            && item.dropped_ms.is_none()
            && item.branch.as_ref().is_some_and(|branch| match local {
                None => true,
                Some(proven) => {
                    item.host == crate::hosts::LOCAL
                        && proven.repo == branch.repo
                        && proven.name == branch.name
                }
            })
    };
    if !list(ledger)?.iter().any(candidate) {
        return Ok(());
    }
    ledger.with_lock("custody", || {
        update_in(ledger, |tx, items| {
            let mut sources = std::collections::BTreeMap::new();
            let mut changed = false;
            for item in items.iter_mut().filter(|item| candidate(item)) {
                let Some(branch) = &item.branch else { continue };
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    sources.entry(item.host.clone())
                {
                    let (fresh, marks) = if item.host == crate::hosts::LOCAL {
                        (
                            true,
                            crate::host_store::marks_rows(tx)?
                                .into_values()
                                .collect::<Vec<_>>(),
                        )
                    } else {
                        crate::host_store::peer_row(tx, &item.host)?.map_or_else(
                            || (false, Vec::new()),
                            |peer| {
                                (
                                    crate::observation::peers::cached_fresh(&peer, now),
                                    peer.handoffs,
                                )
                            },
                        )
                    };
                    entry.insert((fresh, marks));
                }
                let (fresh, marks) = &sources[&item.host];
                let mut matching = marks
                    .iter()
                    .filter(|mark| crate::observation::peers::mark_matches(item, mark));
                let proven = if let Some(mark) = matching.next() {
                    *fresh
                        && (item.host != crate::hosts::LOCAL || local.is_some())
                        && matching.next().is_none()
                        && mark.item.as_deref() == Some(item.id.as_str())
                        && mark.pane == item.pane
                        && mark
                            .session
                            .as_ref()
                            .is_some_and(|session| !session.is_empty())
                        && mark.dropped_ms.is_none()
                        && mark.closed_ms.zip(mark.branch.as_ref()).is_some_and(
                            |(closed, observed)| {
                                observed.repo == branch.repo
                                    && observed.name == branch.name
                                    && observed.gone.is_some_and(|at| {
                                        at >= closed
                                            && now
                                                .checked_sub(at)
                                                .is_some_and(|age| age <= crate::node::STALE_MS)
                                    })
                            },
                        )
                } else {
                    // Only the item's own check proves absence here, not a proof that an
                    // import copied from a mark that has since gone.
                    local.is_none()
                        && !branch.landed
                        && item
                            .closed_ms
                            .zip(branch.gone)
                            .is_some_and(|(closed, gone)| {
                                gone >= closed
                                    && gone <= now
                                    && item.branch_checked_ms == Some(gone)
                            })
                };
                if !proven
                    || !crate::work::references_released(ledger, &item.id)?
                    || crate::launch::retained_execution(ledger, &item.id)?
                {
                    continue;
                }
                item.branch_retired = Some(branch.name.clone());
                item.branch = None;
                changed = true;
            }
            Ok(((), changed))
        })
    })
}

/// Custody and child notification share this lock order. Re-read after locking.
pub(crate) fn expire(ledger: &Ledger, now: u64) -> Result<()> {
    expire_with(ledger, &crate::shell::System::default(), now)
}

pub(crate) fn expire_with(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
    now: u64,
) -> Result<()> {
    let items_due = list(ledger)?.iter().any(|item| {
        item.closed_ms
            .is_some_and(|closed| now.saturating_sub(closed) > crate::jobs::RECORD_KEEP_MS)
    });
    if !items_due && !crate::store::read(ledger, |tx| crate::lead_history::has_expired(tx, now))? {
        return Ok(());
    }
    let observations = if items_due {
        Some((
            crate::cleanup::pane_snapshot(shell)?.0,
            crate::done::list(ledger)?,
        ))
    } else {
        None
    };
    ledger.with_lock("custody", || {
        let expired = crate::store::write(ledger, |tx| {
            let expired = update_tx(tx, |tx, items| {
                let mut expired = std::collections::BTreeSet::new();
                if let Some((panes, marks)) = &observations {
                    for item in items.iter() {
                        if (item.kind == "agent"
                            && item.host == crate::hosts::LOCAL
                            && panes.iter().any(|pane| pane.pane_id == item.pane))
                            || marks
                                .iter()
                                .any(|mark| mark.item.as_deref() == Some(&item.id))
                            || !retention_ready(ledger, item, now)?
                        {
                            continue;
                        }
                        crate::lead_history::record(tx, item, items, None, now)?;
                        expired.insert(item.id.clone());
                    }
                    items.retain(|item| !expired.contains(&item.id));
                }
                let changed = !expired.is_empty();
                Ok((expired, changed))
            })?;
            crate::lead_history::expire(tx, now)?;
            Ok(expired)
        })?;
        for id in expired {
            crate::custody::forget_released(ledger, &id)?;
        }
        Ok(())
    })
}

pub fn list(ledger: &Ledger) -> Result<Vec<Item>> {
    crate::store::read(ledger, crate::tables::items)
}

/// One item by its id, without decoding the others.
pub(crate) fn get(ledger: &Ledger, id: &str) -> Result<Option<Item>> {
    crate::store::read(ledger, |tx| crate::tables::item(tx, id))
}

/// The items that are not closed.
pub(crate) fn open(ledger: &Ledger) -> Result<Vec<Item>> {
    crate::store::read(ledger, crate::tables::open_items)
}

/// The items on `host` that are not closed and name `pane`.
pub(crate) fn open_on(ledger: &Ledger, host: &str, pane: &str) -> Result<Vec<Item>> {
    crate::store::read(ledger, |tx| crate::tables::open_items_on(tx, host, pane))
}

/// One explicit close request per child on its origin host.
#[derive(Debug)]
pub(crate) struct CloseRequest {
    pub item: String,
    pub requested_ms: u64,
    pub caller: crate::close::Caller,
    pub started: bool,
    pub outcome: Option<CloseOutcome>,
}

#[derive(Debug)]
pub(crate) enum CloseOutcome {
    Closed {
        text: String,
        result: Option<Box<crate::close::Closed>>,
    },
    Held {
        text: String,
        tool_error: String,
    },
}

pub(crate) fn request_close(
    ledger: &Ledger,
    item: &str,
    caller: &crate::close::Caller,
) -> Result<Option<u64>> {
    use rusqlite::OptionalExtension as _;
    crate::store::write(ledger, |tx| {
        let open: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM items WHERE id = ?1 AND closed_ms IS NULL)",
            [item],
            |row| row.get(0),
        )?;
        if !open {
            return Ok(None);
        }
        if let Some(requested_ms) = tx
            .query_row(
                "SELECT requested_ms FROM close_requests WHERE item = ?1 AND state = 'pending'",
                [item],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
        {
            return Ok(Some(crate::rows::unsigned(requested_ms)?));
        }
        let requested_ms = tx.query_row(
            "INSERT INTO close_requests (item, requested_ms, caller_pane, caller_workspace, caller_cwd, state)
             VALUES (?1, ?2, ?3, ?4, ?5, 'pending')
             ON CONFLICT (item) DO UPDATE SET
                 requested_ms = max(requested_ms + 1, excluded.requested_ms),
                 caller_pane = excluded.caller_pane, caller_workspace = excluded.caller_workspace,
                 caller_cwd = excluded.caller_cwd, started = 0,
                 state = 'pending', outcome = NULL, result = NULL, told = 0
             RETURNING requested_ms",
            rusqlite::params![item, crate::rows::integer(crate::ledger::now_ms())?, caller.pane, caller.workspace, caller.cwd],
            |row| row.get(0),
        )?;
        Ok(Some(crate::rows::unsigned(requested_ms)?))
    })
}

pub(crate) fn close_request_pending(ledger: &Ledger, item: &str) -> Result<bool> {
    crate::store::read(ledger, |tx| {
        Ok(tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM close_requests WHERE item = ?1 AND state = 'pending')",
            [item],
            |row| row.get(0),
        )?)
    })
}

pub(crate) fn close_requests(ledger: &Ledger, pending: bool) -> Result<Vec<CloseRequest>> {
    crate::store::read(ledger, |tx| {
        let mut query = tx.prepare_cached(
            "SELECT * FROM close_requests WHERE (state = 'pending') = ?1 AND told = 0
             ORDER BY requested_ms, item",
        )?;
        let mut rows = query.query([pending])?;
        let mut requests = Vec::new();
        while let Some(row) = rows.next()? {
            requests.push(CloseRequest {
                item: row.get("item")?,
                requested_ms: crate::rows::unsigned(row.get("requested_ms")?)?,
                caller: crate::close::Caller {
                    pane: row.get("caller_pane")?,
                    workspace: row.get("caller_workspace")?,
                    cwd: row.get("caller_cwd")?,
                },
                started: row.get("started")?,
                outcome: close_outcome(row)?,
            });
        }
        Ok(requests)
    })
}

fn close_outcome(row: &rusqlite::Row<'_>) -> Result<Option<CloseOutcome>> {
    let state: String = row.get("state")?;
    Ok(match state.as_str() {
        "pending" => None,
        "closed" => Some(CloseOutcome::Closed {
            text: row.get("outcome")?,
            result: row
                .get::<_, Option<String>>("result")?
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?,
        }),
        "held" => Some(CloseOutcome::Held {
            text: row.get("outcome")?,
            tool_error: row.get("result")?,
        }),
        _ => {
            return Err(crate::error::Error::Invalid(format!(
                "unknown close request state {state}"
            )));
        }
    })
}

pub(crate) fn close_request_outcome(
    ledger: &Ledger,
    item: &str,
    requested_ms: u64,
) -> Result<Option<CloseOutcome>> {
    crate::store::read(ledger, |tx| {
        let mut query = tx.prepare_cached(
            "SELECT state, outcome, result FROM close_requests WHERE item = ?1 AND requested_ms = ?2",
        )?;
        let mut rows = query.query(rusqlite::params![item, crate::rows::integer(requested_ms)?])?;
        match rows.next()? {
            Some(row) => close_outcome(row),
            None => Ok(None),
        }
    })
}

/// Record entry before effects. The service lock and its children lane are the only runner.
/// If they stop after entry, the next service reports a held request instead of retrying it.
pub(crate) fn start_close_request(ledger: &Ledger, request: &CloseRequest) -> Result<bool> {
    crate::store::write(ledger, |tx| {
        Ok(tx.execute(
            "UPDATE close_requests SET started = 1
             WHERE item = ?1 AND requested_ms = ?2 AND state = 'pending' AND started = 0",
            rusqlite::params![request.item, crate::rows::integer(request.requested_ms)?],
        )? == 1)
    })
}

pub(crate) fn finish_close_request(
    ledger: &Ledger,
    request: &CloseRequest,
    outcome: &CloseOutcome,
) -> Result<()> {
    let (state, text, result) = match outcome {
        CloseOutcome::Closed { text, result } => (
            "closed",
            text,
            result.as_ref().map(serde_json::to_string).transpose()?,
        ),
        CloseOutcome::Held { text, tool_error } => ("held", text, Some(tool_error.clone())),
    };
    crate::store::write(ledger, |tx| {
        tx.execute(
            "UPDATE close_requests SET state = ?3, outcome = ?4, result = ?5
             WHERE item = ?1 AND requested_ms = ?2 AND state = 'pending'",
            rusqlite::params![
                request.item,
                crate::rows::integer(request.requested_ms)?,
                state,
                text,
                result
            ],
        )?;
        Ok(())
    })
}

pub(crate) fn tell_close_request(ledger: &Ledger, request: &CloseRequest) -> Result<()> {
    crate::store::write(ledger, |tx| {
        tx.execute(
            "UPDATE close_requests SET told = 1 WHERE item = ?1 AND requested_ms = ?2 AND state != 'pending'",
            rusqlite::params![request.item, crate::rows::integer(request.requested_ms)?],
        )?;
        Ok(())
    })
}

/// A request whose child item is no longer recorded has nothing to close and nobody to tell.
/// Read first: a write on each service pass would wake the observation loop each time.
pub(crate) fn forget_close_requests_without_items(ledger: &Ledger) -> Result<()> {
    const STALE: &str = "FROM close_requests WHERE item NOT IN (SELECT id FROM items)";
    let stale: bool = crate::store::read(ledger, |tx| {
        Ok(
            tx.query_row(&format!("SELECT EXISTS (SELECT 1 {STALE})"), [], |row| {
                row.get(0)
            })?,
        )
    })?;
    if !stale {
        return Ok(());
    }
    crate::store::write(ledger, |tx| {
        tx.execute(&format!("DELETE {STALE}"), [])?;
        Ok(())
    })
}

pub(crate) fn saved_or_missing_close(
    ledger: &Ledger,
    item: &str,
    pane: &str,
) -> Result<crate::close::Closed> {
    Ok(list(ledger)?
        .iter()
        .find(|saved| saved.id == item)
        .map_or_else(
            || {
                Item {
                    pane: pane.to_owned(),
                    ..Item::default()
                }
                .saved_close()
            },
            Item::saved_close,
        ))
}

/// Historical panes are replayable only for their owner and when the host is unambiguous.
pub(crate) fn closed_child_on_pane<'a>(
    items: &'a [Item],
    pane: &str,
    host: Option<&str>,
    holds: impl Fn(&Item) -> bool,
) -> Option<&'a Item> {
    let matching = || {
        items
            .iter()
            .filter(|item| item.pane == pane && host.is_none_or(|host| host == item.host))
    };
    let first = matching().next()?;
    if matching().any(|item| item.host != first.host || item.closed_ms.is_none()) {
        return None;
    }
    matching()
        .filter(|item| item.kind == "agent" && holds(item))
        .max_by_key(|item| item.created_ms)
}

pub fn record(ledger: &Ledger, item: Item) -> Result<()> {
    update(ledger, |items| {
        if items.iter().any(|i| {
            i.id == item.id || (i.closed_ms.is_none() && i.host == item.host && i.pane == item.pane)
        }) {
            return Ok(((), false));
        }
        items.push(item);
        Ok(((), true))
    })
}

/// Persist the saved resource reference before setting any item closure timestamp.
pub fn saved_close(ledger: &Ledger, host: &str, closed: &crate::close::Closed) -> Result<()> {
    saved_close_with(ledger, host, closed, false, None)
}

/// Local removal supplies stronger evidence than a generic close receipt. A receipt
/// that merely reconciles an absent checkout also carries `branch_deleted: false`.
pub(crate) fn saved_close_with(
    ledger: &Ledger,
    host: &str,
    closed: &crate::close::Closed,
    removed_here: bool,
    head: Option<&str>,
) -> Result<()> {
    update_in(ledger, |tx, items| {
        let matches = |item: &Item| {
            item.host == host
                && item.pane == closed.pane
                && closed
                    .recovery
                    .as_ref()
                    .and_then(|recovery| recovery.item.as_ref())
                    .map_or(item.closed_ms.is_none(), |id| item.id == *id)
        };
        if let Some(tree) = closed
            .worktree
            .as_ref()
            .filter(|tree| removed_here || tree.branch_deleted || head.is_some())
        {
            let now = crate::ledger::now_ms();
            for item in items.iter().filter(|item| matches(item)) {
                crate::lead_history::record(
                    tx,
                    item,
                    items,
                    Some(crate::lead_history::Worktree {
                        branch: &tree.branch,
                        head,
                        branch_deleted_local: (removed_here || tree.branch_deleted)
                            .then_some(tree.branch_deleted),
                    }),
                    now,
                )?;
            }
        }
        for item in items.iter_mut().filter(|item| matches(item)) {
            if let Some(recovery) = &closed.recovery {
                item.recovery = Some(recovery.clone());
            }
            item.resource_close_reason = None;
            if let Some(branch) = &closed.retained_branch
                && item.branch_retired.as_ref() != Some(&branch.name)
            {
                item.branch = Some(branch.clone());
            }
        }
        Ok(((), true))
    })
}

pub fn close_blocker(ledger: &Ledger, id: &str, reason: &str) -> Result<()> {
    change(ledger, |items| {
        if let Some(item) = items
            .iter_mut()
            .find(|item| item.id == id && item.closed_ms.is_none())
        {
            item.resource_close_reason = Some(reason.into());
        }
    })
}

/// A replayed preservation result closes only its captured item, never a replacement.
pub fn close_result(
    ledger: &Ledger,
    host: &str,
    closed: &crate::close::Closed,
    now: u64,
) -> Result<()> {
    saved_close(ledger, host, closed)?;
    if let Some(recovery) = &closed.recovery {
        change(ledger, |items| {
            for item in items.iter_mut().filter(|item| {
                item.host == host
                    && item.pane == closed.pane
                    && recovery.item.as_deref() == Some(item.id.as_str())
            }) {
                item.closed_ms.get_or_insert(now);
                item.signal = None;
            }
        })
    } else {
        close(ledger, host, &closed.pane, now).map(|_| ())
    }
}

/// End every open item on `host`'s `pane`, after `dogsled close` removed it.
pub fn close(ledger: &Ledger, host: &str, pane: &str, now: u64) -> Result<usize> {
    update(ledger, |items| {
        let mut count = 0;
        for item in items
            .iter_mut()
            .filter(|i| i.closed_ms.is_none() && i.host == host && i.pane == pane)
        {
            item.closed_ms = Some(now);
            item.signal = None;
            count += 1;
        }
        Ok((count, count > 0))
    })
}

/// Settle an explicitly discarded branch on the origin.
pub fn dropped(ledger: &Ledger, id: &str, now: u64) -> Result<()> {
    change(ledger, |items| {
        if let Some(item) = items.iter_mut().find(|i| i.id == id) {
            item.dropped_ms.get_or_insert(now);
            if let Some(branch) = &mut item.branch {
                branch.landed = true;
                branch.ahead = 0;
            }
        }
    })
}

/// Import one successful batch without replacing a newer or different branch observation.
pub fn checked(
    ledger: &Ledger,
    host: &str,
    checked: &[crate::drop::Checked],
    now: u64,
) -> Result<bool> {
    update_in(ledger, |tx, items| {
        let mut changed = false;
        for check in checked {
            if let Some(item) = items
                .iter_mut()
                .find(|i| i.id == check.item && i.host == host)
                && item.closed_ms.is_some()
                && item.dropped_ms.is_none()
                && check.branch.gone.is_none_or(|gone| !check.branch.landed && gone == now)
                && (host != crate::hosts::LOCAL || tx.query_row(
                    "SELECT NOT EXISTS (SELECT 1 FROM host_marks_entries WHERE owner='local' AND (item=?1 OR (item IS NULL AND pane=?2)) AND closed_ms IS NOT NULL AND dropped_ms IS NULL AND branch_present=1)",
                    rusqlite::params![item.id, item.pane], |row| row.get::<_, bool>(0),
                )?)
                && let Some(branch) = &mut item.branch
                && branch.repo == check.branch.repo
                && branch.name == check.branch.name
                && !branch.landed
                && item.branch_checked_ms.is_none_or(|t| t <= now)
            {
                changed |= *branch != check.branch || item.branch_checked_ms != Some(now);
                branch.ahead = check.branch.ahead;
                branch.landed = check.branch.landed;
                branch.gone = check.branch.gone;
                item.branch_checked_ms = Some(now);
            }
        }
        Ok((changed, changed))
    })
}

/// Import durable child-host handoffs, including after pane closure or owner downtime.
pub fn handoffs(ledger: &Ledger, hosts: &[HostReport]) -> Result<()> {
    change(ledger, |items| merge_handoffs(items, hosts))
}

pub fn merge_handoffs(items: &mut [Item], hosts: &[HostReport]) {
    for item in items {
        if item.closed_ms.is_some() {
            item.signal = None;
        } else if let Some(host) = hosts.iter().find(|h| h.host.id == item.host)
            && host.reachable
            && host.failure.is_none()
            && host.service == "up"
        {
            let live = host.agent(&item.pane);
            if item.signal.as_ref().is_some_and(|s| {
                s.session.as_ref().is_some_and(|session| {
                    live.and_then(|a| a.agent_session.as_ref())
                        .is_some_and(|current| current != session)
                })
            }) {
                item.signal = None;
            }
            let signal_mark = host
                .handoffs
                .iter()
                .filter(|m| m.pane == item.pane && m.item.as_deref().is_none_or(|id| id == item.id))
                .filter(|m| m.signal.is_some())
                .filter(|m| live.is_none_or(|a| m.session == a.agent_session))
                .max_by_key(|m| m.marked_ms);
            if let Some(mark) = signal_mark {
                let next = mark
                    .signal
                    .as_ref()
                    .filter(|s| s.cleared_ms.is_none())
                    .map(ItemSignal::from);
                if item.signal.as_ref().map(|s| &s.event_id) != next.as_ref().map(|s| &s.event_id) {
                    item.signal = next;
                } else if let (Some(saved), Some(next)) = (&mut item.signal, next) {
                    // Backfill identity without resetting an unchanged event's delivery stamp.
                    if saved.session.is_none() {
                        saved.session = next.session;
                    }
                }
            }
            // Missing marks, including failed reads with cached agents, prove no clearance.
        }
        let Some(mark) = hosts.iter().find(|h| h.host.id == item.host).and_then(|h| {
            h.handoffs
                .iter()
                .find(|m| m.pane == item.pane && m.item.as_deref().is_none_or(|id| id == item.id))
        }) else {
            continue;
        };
        if let Some(reply) = &mark.reply {
            // Preserve the owner's delivery stamp and immutable unit evidence.
            if item
                .reply
                .as_ref()
                .is_none_or(|r| r.result_id.is_none() && (r.seq != reply.seq || !r.done))
            {
                item.reply = Some(reply.clone());
            }
            // The mark knows whether its reply came from the native `done` handoff. The
            // item keeps that provenance, so a gone pane still proves the handoff.
            item.native_done |= mark.native_done;
        }
        if let Some(closed) = mark.closed_ms {
            item.closed_ms.get_or_insert(closed);
            item.signal = None;
        }
        if let Some(dropped) = mark.dropped_ms {
            item.dropped_ms.get_or_insert(dropped);
        }
        // Only a closed mark is probed again, so an open mark's branch is the snapshot from
        // its done turn. It never replaces the item's own later check. The import keeps the
        // gone proof for readers; retirement still reads the mark itself.
        if let Some(branch) = &mark.branch
            && item.dropped_ms.is_none()
            && item.branch_retired.as_ref() != Some(&branch.name)
            && (mark.closed_ms.is_some() || item.branch_checked_ms.is_none())
        {
            item.branch = Some(branch.clone());
        }
    }
}

/// Deliver nonterminal child events through the same live-custodian route as replies.
pub fn deliver_signals(fleet: &crate::hosts::Fleet, hosts: &[HostReport], now: u64) -> Result<()> {
    handoffs(fleet.ledger, hosts)?;
    for item in list(fleet.ledger)? {
        let Some(signal) = item.signal.as_ref().filter(|s| s.reported_ms.is_none()) else {
            continue;
        };
        crate::custody::ensure(fleet.ledger, &item)?;
        let child = crate::inbox::ChildIdentity::capture(fleet.ledger, &item)?;
        if crate::inbox::notify_child(
            fleet,
            hosts,
            &child,
            &format!("signal-{}-{}", item.id, signal.event_id),
            signal.kind.as_str(),
            signal.text.clone(),
            now,
        )? {
            change(fleet.ledger, |items| {
                if let Some(saved) = items
                    .iter_mut()
                    .find(|i| i.id == item.id)
                    .and_then(|i| i.signal.as_mut())
                    .filter(|s| s.event_id == signal.event_id)
                {
                    saved.reported_ms.get_or_insert(now);
                }
            })?;
        }
    }
    Ok(())
}

/// An open agent item whose agent called `done` and ended that turn: its result is ready, and
/// its host is completing the guarded handoff.
pub fn finished(item: &Item, hosts: &[HostReport]) -> bool {
    item.closed_ms.is_none()
        && item.kind == "agent"
        && hosts
            .iter()
            .filter(|h| h.host.id == item.host)
            .filter_map(|h| h.agent(&item.pane))
            .any(|a| a.done)
}

/// The lifecycle state of an item, from the same owner the board reads. The result and the
/// resource closure stay separate facts: this returns only the agent's state.
pub fn lifecycle(item: &Item, hosts: &[HostReport]) -> crate::lifecycle::Derived {
    let (evidence, _) = crate::lifecycle::evidence(item, hosts);
    crate::lifecycle::classify(&evidence)
}

/// The exact command that closes `item`, naming its host by label.
pub fn close_command(item: &Item, hosts: &[HostReport]) -> String {
    let host = hosts
        .iter()
        .find(|h| h.host.id == item.host)
        .map_or(item.host.as_str(), |h| h.host.label.as_str());
    format!(
        "`dogsled close {} --host {}`",
        crate::shell::quote(&item.pane),
        crate::shell::quote(host)
    )
}

/// A job item ends with its job. An agent item stays open while its pane exists, so the
/// owner keeps hearing about a finished child until `dogsled close` removes it.
pub fn reconcile(ledger: &Ledger, hosts: &[HostReport], now: u64) -> Result<()> {
    update(ledger, |items| {
        let mut changed = false;
        for item in items
            .iter_mut()
            .filter(|i| i.closed_ms.is_none() || job_needs_completion(i))
        {
            let Some(host) = hosts
                .iter()
                .find(|h| h.host.id == item.host && h.fresh(now))
            else {
                continue;
            };
            if item.kind == "job" {
                if let Some(job) = host.jobs.iter().find(|job| job.id == item.id) {
                    changed |= import_job_end(item, job);
                }
                continue;
            }
            let Some(probe) = &host.probe else {
                continue;
            };
            // A missing pane proves only that a sample taken after the pane existed lacks it.
            // Admission time is earlier than the pane: a launch can take many seconds.
            let after_launch = if let Some(confirmed) = item.launch_confirmed_ms {
                // Both timestamps belong to the child host. Equality cannot prove ordering.
                host.sampled_ms.is_some_and(|sampled| sampled > confirmed)
            } else {
                // Old items without launch evidence keep the creation-time rule.
                host.sampled_ms
                    .is_some_and(|sampled| sampled >= item.created_ms)
            };
            let gone = after_launch && !probe.panes.iter().any(|p| p.pane_id == item.pane);
            if gone {
                item.closed_ms = Some(now);
                item.signal = None;
                changed = true;
            }
        }
        Ok(((), changed))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_closed_handoff_import_keeps_branch_and_reply_delivery_stamp() {
        let mut item = Item {
            id: "launch".into(),
            host: "remote".into(),
            pane: "w2:p1".into(),
            ..Item::default()
        };
        let mut host: HostReport = serde_json::from_value(serde_json::json!({
            "id":"remote","label":"remote","target":"remote-dev",
            "service":"up","reachable":true,"sampled_ms":1,"probe":null,
            "headroom":null,"error":null,"jobs":[],"handoffs":[{
                "pane":"w2:p1","item":"launch","session":"session","marked_ms":1,
                "sealed":0,"closed_ms":2,
                "reply":{"seq":0,"text":"final reply","captured_ms":2,"done":true},
                "branch":{"repo":"/repo","name":"feature","ahead":3,"landed":false}
            }]
        }))
        .unwrap();
        merge_handoffs(std::slice::from_mut(&mut item), &[host.clone()]);
        assert_eq!(item.closed_ms, Some(2));
        assert_eq!(item.branch.as_ref().unwrap().ahead, 3);
        item.reply.as_mut().unwrap().reported_ms = Some(3);
        host.handoffs[0].branch.as_mut().unwrap().landed = true;
        merge_handoffs(std::slice::from_mut(&mut item), &[host]);
        assert_eq!(item.reply.unwrap().reported_ms, Some(3));
        assert!(item.branch.unwrap().landed);
    }

    #[test]
    fn handoff_import_keeps_gone_proof_and_an_open_mark_never_replaces_a_check() {
        let mut item = Item {
            id: "launch".into(),
            host: "remote".into(),
            pane: "w2:p1".into(),
            closed_ms: Some(1),
            ..Item::default()
        };
        let host = |closed: serde_json::Value, gone: serde_json::Value| -> HostReport {
            serde_json::from_value(serde_json::json!({
                "id":"remote","label":"remote","target":"remote-dev",
                "service":"up","reachable":true,"sampled_ms":1,"probe":null,
                "headroom":null,"error":null,"jobs":[],"handoffs":[{
                    "pane":"w2:p1","item":"launch","session":"session","marked_ms":1,
                    "closed_ms":closed,
                    "branch":{"repo":"/repo","name":"feature","ahead":3,"landed":false,"gone":gone}
                }]
            }))
            .unwrap()
        };
        merge_handoffs(std::slice::from_mut(&mut item), &[host(2.into(), 5.into())]);
        assert_eq!(item.branch.as_ref().unwrap().gone, Some(5));
        assert!(
            !crate::board::visible_item(&item),
            "a gone branch is not to land"
        );
        let branch = item.branch.as_mut().unwrap();
        branch.gone = None;
        branch.ahead = 9;
        item.branch_checked_ms = Some(9);
        merge_handoffs(
            std::slice::from_mut(&mut item),
            &[host(serde_json::Value::Null, serde_json::Value::Null)],
        );
        assert_eq!(item.branch.unwrap().ahead, 9);
    }

    #[test]
    fn recapturing_the_same_orphan_output_changes_nothing() -> Result<()> {
        use std::os::unix::net::UnixDatagram;
        let ledger = Ledger::temporary();
        record(
            &ledger,
            Item {
                id: "orphan".into(),
                kind: "agent".into(),
                host: "local".into(),
                pane: "w1:p2".into(),
                created_ms: 1,
                ..Item::default()
            },
        )?;
        let reply = |captured_ms| Reply {
            seq: 7,
            text: "last output".into(),
            captured_ms,
            ..Reply::default()
        };
        orphan_reply(&ledger, "orphan", reply(10))?;
        let wakes = UnixDatagram::bind(ledger.dir.join("observation-wake.sock")).unwrap();
        wakes.set_nonblocking(true).unwrap();
        orphan_reply(&ledger, "orphan", reply(20))?;
        assert_eq!(
            wakes.recv(&mut [0; 16]).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert_eq!(
            list(&ledger)?[0].orphan_reply.as_ref().unwrap().captured_ms,
            10
        );
        drop(wakes);
        std::fs::remove_dir_all(ledger.dir).unwrap();
        Ok(())
    }

    #[test]
    fn remote_gone_proof_requires_a_current_matching_handoff() -> Result<()> {
        let ledger = Ledger::temporary();
        let now = 60_000;
        let wire = |pane: &str, sampled: u64| -> crate::node::SnapshotReport {
            serde_json::from_value(serde_json::json!({
                "running":true,"sampled_ms":sampled,"probe":{
                    "host":"remote","label":"remote","load1":0.0,"cores":1,
                    "memory":{"used_bytes":1,"total_bytes":2},"disk_free_percent":50.0,
                    "panes":[],"agents":{"total":0,"by_status":{}},"agent_panes":[],"reservations":[]
                },
                "handoffs":[{
                    "item":"launch","pane":pane,"session":"session","marked_ms":1,
                    "closed_ms":2,"branch":{"repo":"/repo","name":"feature","ahead":3,"landed":false,"gone":now}
                }]
            })).unwrap()
        };
        let report = wire("w2:p1", now);
        let mut branch = report.handoffs[0].branch.clone().unwrap();
        branch.gone = None;
        record(
            &ledger,
            Item {
                id: "launch".into(),
                kind: "agent".into(),
                host: "remote".into(),
                pane: "w2:p1".into(),
                created_ms: 1,
                closed_ms: Some(2),
                branch: Some(branch.clone()),
                ..Item::default()
            },
        )?;
        let cache = |report: crate::node::SnapshotReport, reachable| {
            crate::host_store::put_peer(
                &ledger,
                "remote",
                &crate::hosts::Cached {
                    available: true,
                    reachable,
                    running: report.running,
                    snapshot: report.snapshot,
                    handoffs: report.handoffs,
                    ..Default::default()
                },
            )
        };
        for (pane, time, reachable) in [
            ("w2:p1", 1, true),
            ("w2:p1", now, false),
            ("another", now, true),
        ] {
            cache(wire(pane, time), reachable)?;
            retire_gone_branches(&ledger, now, None)?;
            assert_eq!(list(&ledger)?[0].branch.as_ref(), Some(&branch));
        }
        cache(report, true)?;
        retire_gone_branches(&ledger, now, None)?;
        assert!(list(&ledger)?[0].branch.is_none());
        assert_eq!(list(&ledger)?[0].branch_retired.as_deref(), Some("feature"));
        let old = serde_json::from_value(serde_json::json!({
            "id":"remote","label":"remote","target":"remote-dev",
            "service":"up","reachable":true,"sampled_ms":now,"probe":null,
            "headroom":null,"error":null,"jobs":[],"handoffs":[{
                "item":"launch","pane":"w2:p1","session":"session","marked_ms":1,
                "closed_ms":2,"branch":branch
            }]
        }))
        .unwrap();
        handoffs(&ledger, &[old])?;
        assert!(list(&ledger)?[0].branch.is_none());
        Ok(())
    }

    /// A record from before the owner session existed has none. The session-ended rule
    /// needs a recorded identity, so it never applies to that item.
    #[test]
    fn a_record_without_the_owner_session_loads_and_records_none() {
        let item: Item = serde_json::from_value(serde_json::json!({
            "id":"a","kind":"agent","host":"local","pane":"w1:p1","owner_pane":"w1:p2",
            "name":null,"created_ms":1,"closed_ms":null
        }))
        .unwrap();
        assert_eq!(item.owner_session, None);
        let text = serde_json::to_string(&item).unwrap();
        assert!(!text.contains("owner_session"), "{text}");
    }

    /// An item from before the native `done` provenance existed has none. It never proves
    /// a handoff, and the old record still decodes.
    #[test]
    fn an_item_without_the_provenance_loads_and_proves_no_handoff() {
        let item: Item = serde_json::from_value(serde_json::json!({
            "id":"a","kind":"agent","host":"local","pane":"w1:p1","owner_pane":"w1:p2",
            "name":null,"created_ms":1,"closed_ms":null,
            "reply":{"seq":0,"text":"the final reply","captured_ms":2,"done":true}
        }))
        .unwrap();
        assert!(!item.native_done);
        assert!(item.native_done_reply().is_none());
        let text = serde_json::to_string(&item).unwrap();
        assert!(!text.contains("native_done"), "{text}");
    }

    /// The mark the child host kept carries the native `done` provenance, and the owner
    /// imports it into the item.
    #[test]
    fn the_native_done_provenance_survives_the_handoff_import() {
        let mut item = Item {
            id: "launch".into(),
            host: "remote".into(),
            pane: "w2:p1".into(),
            ..Item::default()
        };
        let host: HostReport = serde_json::from_value(serde_json::json!({
            "id":"remote","label":"remote","target":"remote-dev",
            "service":"up","reachable":true,"sampled_ms":1,"probe":null,
            "headroom":null,"error":null,"jobs":[],"handoffs":[{
                "pane":"w2:p1","item":"launch","session":"session","marked_ms":1,
                "sealed":0,"closed_ms":2,
                "native_done":true,
                "reply":{"seq":0,"text":"final reply","captured_ms":2,"done":true},
                "branch":{"repo":"/repo","name":"feature","ahead":3,"landed":false}
            }]
        }))
        .unwrap();
        merge_handoffs(std::slice::from_mut(&mut item), std::slice::from_ref(&host));
        assert!(item.native_done_reply().is_some());
        // A reply that is already there keeps the owner's stamp and gains the provenance.
        item.reply.as_mut().unwrap().reported_ms = Some(3);
        merge_handoffs(std::slice::from_mut(&mut item), std::slice::from_ref(&host));
        assert_eq!(item.reply.as_ref().unwrap().reported_ms, Some(3));
        assert!(item.native_done_reply().is_some());
    }

    /// A mark without the native `done` provenance never proves a handoff, even when it
    /// keeps a reply.
    #[test]
    fn a_mark_without_the_provenance_proves_no_handoff() {
        let mut item = Item {
            id: "launch".into(),
            host: "remote".into(),
            pane: "w2:p1".into(),
            ..Item::default()
        };
        let host: HostReport = serde_json::from_value(serde_json::json!({
            "id":"remote","label":"remote","target":"remote-dev",
            "service":"up","reachable":true,"sampled_ms":1,"probe":null,
            "headroom":null,"error":null,"jobs":[],"handoffs":[{
                "pane":"w2:p1","item":"launch","session":"session","marked_ms":1,
                "sealed":0,
                "reply":{"seq":0,"text":"final reply","captured_ms":2,"done":true}
            }]
        }))
        .unwrap();
        merge_handoffs(std::slice::from_mut(&mut item), &[host]);
        assert!(item.native_done_reply().is_none());
    }

    /// The local handoff keeps the native `done` provenance on the item it writes.
    #[test]
    fn the_local_handoff_keeps_the_native_done_provenance() {
        let ledger = Ledger::temporary();
        let item = Item {
            id: "launch".into(),
            host: "local".into(),
            pane: "w2:p1".into(),
            ..Item::default()
        };
        crate::items::record(&ledger, item).unwrap();
        let reply = Reply {
            seq: 0,
            result_id: None,
            text: "the final reply".into(),
            captured_ms: 2,
            reported_ms: None,
            done: true,
        };
        set_reply_with(&ledger, "launch", reply.clone(), true).unwrap();
        let items = list(&ledger).unwrap();
        assert!(items[0].native_done_reply().is_some());
        // A plain reply carries no provenance.
        set_reply_with(&ledger, "launch", reply, false).unwrap();
        let items = list(&ledger).unwrap();
        assert!(items[0].native_done_reply().is_some());
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }
}
