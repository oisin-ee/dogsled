//! Durable owner-side evidence for a lead's team, independent of live items.

use rusqlite::{OptionalExtension, Transaction, params};
use serde::Serialize;

use crate::error::Result;
use crate::items::Item;
use crate::ledger::Ledger;
use crate::rows::{integer, number, text, unsigned};
use crate::store;

pub(crate) const SCHEMA: &str = "
CREATE TABLE lead_members (
    item_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('agent', 'job')),
    host TEXT NOT NULL,
    pane TEXT NOT NULL,
    owner_pane TEXT NOT NULL,
    owner_session TEXT,
    owner_host TEXT,
    parent_id TEXT CHECK (parent_id <> item_id),
    lead_id TEXT,
    repository TEXT,
    branch TEXT,
    head TEXT CHECK (head IS NULL OR branch IS NOT NULL),
    branch_deleted_local INTEGER CHECK (branch_deleted_local IS NULL OR (branch_deleted_local IN (0, 1) AND branch IS NOT NULL)),
    created_ms INTEGER NOT NULL CHECK (created_ms >= 0),
    closed_ms INTEGER CHECK (closed_ms >= 0),
    job_ended_ms INTEGER CHECK (job_ended_ms IS NULL OR (job_ended_ms >= 0 AND kind = 'job')),
    dropped_ms INTEGER CHECK (dropped_ms >= 0),
    recorded_ms INTEGER NOT NULL CHECK (recorded_ms >= 0),
    PRIMARY KEY (item_id, kind)
) STRICT;
CREATE INDEX lead_members_team ON lead_members (lead_id, created_ms, item_id, kind);
";

const KEEP_MS: u64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Member {
    pub item_id: String,
    pub kind: String,
    pub host: String,
    pub pane: String,
    pub owner_pane: String,
    pub owner_session: Option<String>,
    pub owner_host: Option<String>,
    pub parent_id: Option<String>,
    pub lead_id: Option<String>,
    pub repository: Option<String>,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub branch_deleted_local: Option<bool>,
    pub created_ms: u64,
    pub closed_ms: Option<u64>,
    pub job_ended_ms: Option<u64>,
    pub dropped_ms: Option<u64>,
    pub recorded_ms: u64,
}

pub(crate) fn team(ledger: &Ledger, lead_id: &str) -> Result<Vec<Member>> {
    store::read(ledger, |tx| members(tx, Some(lead_id)))
}

pub(crate) fn unattributed(ledger: &Ledger) -> Result<Vec<Member>> {
    store::read(ledger, |tx| members(tx, None))
}

fn members(tx: &Transaction<'_>, lead_id: Option<&str>) -> Result<Vec<Member>> {
    let mut query = tx.prepare_cached(
        "SELECT * FROM lead_members WHERE lead_id IS ?1 ORDER BY created_ms, item_id, kind",
    )?;
    let mut rows = query.query([lead_id])?;
    let mut result = Vec::new();
    let mut positions = crate::rows::Positions::default();
    while let Some(row) = rows.next()? {
        result.push(load(&positions.row(row))?);
    }
    Ok(result)
}

fn load(row: &impl crate::rows::NamedRow) -> Result<Member> {
    Ok(Member {
        item_id: row.get("item_id")?,
        kind: row.get("kind")?,
        host: row.get("host")?,
        pane: row.get("pane")?,
        owner_pane: row.get("owner_pane")?,
        owner_session: text(row, "owner_session")?,
        owner_host: text(row, "owner_host")?,
        parent_id: text(row, "parent_id")?,
        lead_id: text(row, "lead_id")?,
        repository: text(row, "repository")?,
        branch: text(row, "branch")?,
        head: text(row, "head")?,
        branch_deleted_local: row.get("branch_deleted_local")?,
        created_ms: unsigned(row.get("created_ms")?)?,
        closed_ms: number(row, "closed_ms")?,
        job_ended_ms: number(row, "job_ended_ms")?,
        dropped_ms: number(row, "dropped_ms")?,
        recorded_ms: unsigned(row.get("recorded_ms")?)?,
    })
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum HistoryScope<'a> {
    All,
    Team(Option<&'a str>),
}

pub(crate) fn history_members(
    tx: &Transaction<'_>,
    scope: HistoryScope<'_>,
    after: Option<(u64, &str, &str)>,
    limit: i64,
    visit: impl FnMut(Member, bool) -> Result<bool>,
) -> Result<()> {
    use HistoryScope::{All, Team};
    let mut statement = tx.prepare_cached(match (scope, after) {
        (All, None) => "SELECT * FROM lead_members ORDER BY item_id, kind LIMIT ?1",
        (All, Some(_)) => {
            "SELECT * FROM lead_members
            WHERE (item_id, kind) > (?1, ?2) ORDER BY item_id, kind LIMIT ?3"
        }
        (Team(_), None) => {
            "SELECT * FROM lead_members WHERE lead_id IS ?1
            ORDER BY created_ms, item_id, kind LIMIT ?2"
        }
        (Team(_), Some(_)) => {
            "SELECT * FROM lead_members WHERE lead_id IS ?1
            AND (created_ms, item_id, kind) > (?2, ?3, ?4)
            ORDER BY created_ms, item_id, kind LIMIT ?5"
        }
    })?;
    let rows = match (scope, after) {
        (All, None) => statement.query([limit])?,
        (All, Some((_, id, kind))) => statement.query(params![id, kind, limit])?,
        (Team(lead), None) => statement.query(params![lead, limit])?,
        (Team(lead), Some((created, id, kind))) => {
            statement.query(params![lead, integer(created)?, id, kind, limit])?
        }
    };
    store::history_rows(rows, |row| load(row), visit)
}

pub(crate) fn member(tx: &Transaction<'_>, id: &str, kind: &str) -> Result<Option<Member>> {
    let mut query = tx.prepare_cached("SELECT * FROM lead_members WHERE item_id=?1 AND kind=?2")?;
    let mut rows = query.query(params![id, kind])?;
    rows.next()?
        .map(|row| load(&crate::rows::Positions::default().row(row)))
        .transpose()
}

fn by_item(tx: &Transaction<'_>, item: &Item) -> Result<Option<Member>> {
    member(tx, &item.id, &item.kind)
}

/// The validated local checkout, not branch-integration or GitHub evidence.
#[derive(Clone, Copy)]
pub(crate) struct Worktree<'a> {
    pub branch: &'a str,
    pub head: Option<&'a str>,
    pub branch_deleted_local: Option<bool>,
}

fn known(value: &str) -> Option<&str> {
    (!value.is_empty()).then_some(value)
}

fn covers(created: u64, closed: Option<u64>, at: u64) -> bool {
    created <= at && closed.is_none_or(|closed| at <= closed)
}

/// Resolve on the origin host only. A local launch/mark or a lead's saved terminal
/// must bind the observed owner session to a particular record, not just to a pane.
fn owner<'a>(
    tx: &Transaction<'_>,
    item: &Item,
    items: &'a [Item],
) -> Result<(Option<&'a Item>, Option<String>)> {
    let Some(session) = item.owner_session.as_deref().and_then(known) else {
        return Ok((None, None));
    };
    if item.owner_pane.is_empty() {
        return Ok((None, None));
    }
    let terminals = tx
        .prepare_cached(
            "SELECT DISTINCT terminal_id FROM host_snapshot_probe_agent_panes
             WHERE owner='local' AND pane=?1 AND agent_session=?2
               AND terminal_id IS NOT NULL AND terminal_id <> ''",
        )?
        .query_map(params![item.owner_pane, session], |row| {
            row.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let terminal = match terminals.as_slice() {
        [terminal] => Some(terminal.as_str()),
        _ => None,
    };
    let mut lead = None;
    if let Some(terminal) = terminal {
        for candidate in crate::lead_store::on_pane_in(tx, &item.owner_pane)? {
            if candidate.terminal.as_deref() == Some(terminal)
                && covers(candidate.created_ms, candidate.closed_ms, item.created_ms)
                && lead.replace(candidate.id).is_some()
            {
                return Ok((None, None));
            }
        }
    }
    let mut parent = None;
    for candidate in items.iter().filter(|candidate| {
        candidate.kind == "agent"
            && candidate.id != item.id
            && candidate.host == crate::hosts::LOCAL
            && candidate.pane == item.owner_pane
            && covers(candidate.created_ms, candidate.closed_ms, item.created_ms)
    }) {
        let matched: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM launch_progress WHERE id=?1 AND pane=?2 AND terminal=?4)
                 OR EXISTS (SELECT 1 FROM host_marks_entries
                     WHERE owner='local' AND item=?1 AND pane=?2 AND session=?3)",
            params![candidate.id, candidate.pane, session, terminal],
            |row| row.get(0),
        )?;
        if matched && (parent.replace(candidate).is_some() || lead.is_some()) {
            return Ok((None, None));
        }
    }
    Ok((parent, lead))
}

fn root(
    tx: &Transaction<'_>,
    item: &Item,
    items: &[Item],
) -> Result<(Option<String>, Option<String>)> {
    let (parent, lead) = owner(tx, item, items)?;
    let Some(parent) = parent else {
        return Ok((None, lead));
    };
    let mut cursor = parent;
    let mut visited = std::collections::BTreeSet::from([item.id.as_str()]);
    while visited.insert(cursor.id.as_str()) {
        if let Some(saved) = by_item(tx, cursor)?.and_then(|member| member.lead_id) {
            return Ok((Some(parent.id.clone()), Some(saved)));
        }
        let (next, lead) = owner(tx, cursor, items)?;
        let Some(next) = next else {
            return Ok((Some(parent.id.clone()), lead));
        };
        cursor = next;
    }
    Ok((None, None))
}

/// Resolve current owner chains first; a recorded attribution survives an expired parent.
pub(crate) fn item_leads(
    ledger: &Ledger,
    items: &[Item],
) -> Result<std::collections::BTreeMap<(String, String), String>> {
    store::read(ledger, |tx| {
        let mut leads = std::collections::BTreeMap::new();
        for item in items
            .iter()
            .filter(|item| matches!(item.kind.as_str(), "agent" | "job"))
        {
            let saved = by_item(tx, item)?;
            let foreign_owner = saved
                .as_ref()
                .and_then(|row| row.owner_host.as_deref())
                .is_some_and(|host| host != crate::inbox::hostname());
            let current = if foreign_owner {
                None
            } else {
                root(tx, item, items)?.1
            };
            if let Some(lead) = current.or_else(|| saved.and_then(|row| row.lead_id)) {
                leads.insert((item.id.clone(), item.kind.clone()), lead);
            }
        }
        Ok(leads)
    })
}

pub(crate) fn record(
    tx: &Transaction<'_>,
    item: &Item,
    items: &[Item],
    worktree: Option<Worktree<'_>>,
    now: u64,
) -> Result<()> {
    if !matches!(item.kind.as_str(), "agent" | "job") {
        return Ok(());
    }
    let saved = by_item(tx, item)?;
    let request = crate::tables::ticket_by_request(tx, &item.id)?
        .map(|ticket| ticket.request)
        .filter(|request| {
            request.owner == item.owner_pane
                && matches!(
                    (&request.action, item.kind.as_str()),
                    (crate::work::Action::Agent { .. }, "agent")
                        | (crate::work::Action::Job { .. }, "job"),
                )
        });
    let mut owner_host = request
        .as_ref()
        .and_then(|request| request.owner_host.clone());
    if item.kind == "job" && owner_host.is_none() && item.host == crate::hosts::LOCAL {
        owner_host = tx
            .query_row(
                "SELECT owner_host FROM job_validity WHERE id=?1 AND owner=?2",
                params![item.id, item.owner_pane],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
    }
    let (parent_id, lead_id) = if saved.as_ref().is_some_and(|row| row.lead_id.is_some())
        || owner_host
            .as_deref()
            .is_some_and(|host| host != crate::inbox::hostname())
    {
        (None, None)
    } else {
        root(tx, item, items)?
    };
    let repository = request
        .as_ref()
        .and_then(|request| crate::checkout::identity(&request.repository.as_ref()?.origin));
    let requested_branch = request.and_then(|request| request.branch);
    let mut row = saved.clone().unwrap_or_else(|| Member {
        item_id: item.id.clone(),
        kind: item.kind.clone(),
        host: item.host.clone(),
        pane: item.pane.clone(),
        owner_pane: item.owner_pane.clone(),
        owner_session: None,
        owner_host: None,
        parent_id: None,
        lead_id: None,
        repository: None,
        branch: None,
        head: None,
        branch_deleted_local: None,
        created_ms: item.created_ms,
        closed_ms: None,
        job_ended_ms: None,
        dropped_ms: None,
        recorded_ms: now,
    });
    // A replayed registration rebuilds the item with a new `created_ms`, so the first
    // recorded time stays and is not part of the identity.
    if row.host != item.host || row.pane != item.pane || row.owner_pane != item.owner_pane {
        return Err(crate::error::Error::Invalid(format!(
            "lead history identity changed for {}",
            item.id
        )));
    }
    row.owner_session = row
        .owner_session
        .take()
        .or_else(|| item.owner_session.clone());
    row.owner_host = row.owner_host.take().or(owner_host);
    if row.parent_id.is_none() || row.parent_id == parent_id {
        row.parent_id = row.parent_id.take().or(parent_id);
        row.lead_id = row.lead_id.take().or(lead_id);
    }
    row.repository = row.repository.take().or(repository);
    merge_branch(&mut row, item, worktree, requested_branch);
    row.closed_ms = row.closed_ms.or(item.closed_ms);
    row.job_ended_ms = row.job_ended_ms.or(item.job_ended_ms);
    row.dropped_ms = row.dropped_ms.or(item.dropped_ms);
    if saved.as_ref() != Some(&row) {
        save(tx, &row)?;
    }
    Ok(())
}

/// Keep HEAD and local deletion tied to the branch that produced that evidence.
fn merge_branch(
    row: &mut Member,
    item: &Item,
    worktree: Option<Worktree<'_>>,
    requested: Option<String>,
) {
    let have_close_evidence = row.head.is_some() || row.branch_deleted_local.is_some();
    if let Some(tree) = worktree.filter(|tree| !tree.branch.is_empty()) {
        if !have_close_evidence || row.branch.as_deref() == Some(tree.branch) {
            row.branch = Some(tree.branch.into());
            row.head = row
                .head
                .take()
                .or_else(|| tree.head.and_then(known).map(str::to_owned));
            row.branch_deleted_local = row.branch_deleted_local.max(tree.branch_deleted_local);
        }
    } else if !have_close_evidence {
        row.branch = item
            .branch
            .as_ref()
            .and_then(|branch| known(&branch.name))
            .map(str::to_owned)
            .or(row.branch.take())
            .or(requested.filter(|branch| !branch.is_empty()));
    }
}

fn save(tx: &Transaction<'_>, row: &Member) -> Result<()> {
    tx.prepare_cached(
        "INSERT INTO lead_members (item_id,kind,host,pane,owner_pane,owner_session,owner_host,
             parent_id,lead_id,repository,branch,head,branch_deleted_local,created_ms,closed_ms,
             job_ended_ms,dropped_ms,recorded_ms)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)
         ON CONFLICT (item_id,kind) DO UPDATE SET owner_session=excluded.owner_session,
             owner_host=excluded.owner_host,parent_id=excluded.parent_id,lead_id=excluded.lead_id,
             repository=excluded.repository,branch=excluded.branch,head=excluded.head,
             branch_deleted_local=excluded.branch_deleted_local,closed_ms=excluded.closed_ms,
             job_ended_ms=excluded.job_ended_ms,dropped_ms=excluded.dropped_ms",
    )?
    .execute(params![
        row.item_id,
        row.kind,
        row.host,
        row.pane,
        row.owner_pane,
        row.owner_session,
        row.owner_host,
        row.parent_id,
        row.lead_id,
        row.repository,
        row.branch,
        row.head,
        row.branch_deleted_local,
        integer(row.created_ms)?,
        row.closed_ms.map(integer).transpose()?,
        row.job_ended_ms.map(integer).transpose()?,
        row.dropped_ms.map(integer).transpose()?,
        integer(row.recorded_ms)?
    ])?;
    Ok(())
}

pub(crate) fn backfill(tx: &Transaction<'_>, now: u64) -> Result<()> {
    let items = crate::tables::items(tx)?;
    for item in &items {
        record(tx, item, &items, None, now)?;
    }
    Ok(())
}

const EXPIRED: &str = "(lead_id IN (SELECT id FROM leads WHERE closed_ms <= ?1)
    OR (lead_id IS NULL AND max(closed_ms, coalesce(dropped_ms, closed_ms)) <= ?1))";

pub(crate) fn has_expired(tx: &Transaction<'_>, now: u64) -> Result<bool> {
    let Some(cutoff) = now.checked_sub(KEEP_MS) else {
        return Ok(false);
    };
    Ok(tx
        .prepare_cached(&format!(
            "SELECT EXISTS (SELECT 1 FROM lead_members WHERE {EXPIRED})"
        ))?
        .query_row([integer(cutoff)?], |row| row.get(0))?)
}

pub(crate) fn expire(tx: &Transaction<'_>, now: u64) -> Result<()> {
    if let Some(cutoff) = now.checked_sub(KEEP_MS) {
        tx.prepare_cached(&format!("DELETE FROM lead_members WHERE {EXPIRED}"))?
            .execute([integer(cutoff)?])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{close, host_store, items, lead_store};
    use serde_json::json;

    fn item(id: &str, kind: &str, owner: &str, session: Option<&str>, created_ms: u64) -> Item {
        Item {
            id: id.into(),
            kind: kind.into(),
            host: crate::hosts::LOCAL.into(),
            pane: id.into(),
            owner_pane: owner.into(),
            owner_session: session.map(str::to_owned),
            created_ms,
            ..Item::default()
        }
    }

    fn lead(ledger: &Ledger) -> Result<()> {
        lead_store::insert(
            ledger,
            &serde_json::from_value(json!({
                "id":"lead-one", "name":"lead-one", "pane":"lead-pane", "terminal":"lead-terminal",
                "repository":{"path":"/repo","origin":"git@github.com:org/repo.git","relative":"repo","working_root":"/repo"},
                "prompt":"task", "validity":{"version":1,"created_ms":10},
                "phase":"ready", "created_ms":10, "updated_ms":10
            }))?,
        )?;
        host_store::put_snapshot(
            ledger,
            &serde_json::from_value(json!({
                "sampled_ms":15, "probe":{
                    "host":"local", "label":"local", "load1":0, "cores":1, "memory":{"total_bytes":0,"used_bytes":0},
                    "disk_free_percent":100, "agents":{"total":0,"by_agent":{},"by_status":{}},
                    "agent_panes":[{"pane":"lead-pane","terminal_id":"lead-terminal","agent_session":"lead-session","state":"working"}],
                    "reservations":[], "panes":[]
                }
            }))?,
        )
    }

    fn shell_without_panes() -> crate::shell::Fake {
        let shell = crate::shell::Fake::new();
        shell.on("herdr pane list", r#"{"result":{"panes":[]}}"#);
        shell
    }

    #[test]
    fn team_outlives_its_items_and_expires_on_the_leads_clock() -> Result<()> {
        let ledger = Ledger::temporary();
        lead(&ledger)?;
        let worker = Item {
            native_done: true,
            reply: Some(items::Reply {
                done: true,
                reported_ms: Some(40),
                ..Default::default()
            }),
            ..item("worker", "agent", "lead-pane", Some("lead-session"), 16)
        };
        items::record(&ledger, worker)?;
        items::record(
            &ledger,
            item("job", "job", "worker", Some("worker-session"), 30),
        )?;
        let worker_mark = serde_json::from_value(json!({
            "item":"worker", "pane":"worker", "session":"worker-session", "marked_ms":35
        }))?;
        host_store::put_marks(&ledger, &[("worker".into(), worker_mark)].into())?;
        let end = serde_json::from_value(json!({
            "id":"job", "cmd":["true"], "cwd":"/repo", "host":"local", "owner":"worker",
            "pane":"job", "state":"idle", "started_ms":20, "ended_ms":40
        }))?;
        items::job_finished(&ledger, &end)?;
        let closed = close::Closed {
            pane: "worker".into(),
            pane_closed: true,
            already_closed: false,
            retained_branch: None,
            recovery: None,
            worktree: Some(close::Worktree {
                path: "/repo/feature".into(),
                branch: "feature".into(),
                workspace: None,
                branch_deleted: true,
                anchor_closed: None,
            }),
        };
        items::close_result(&ledger, crate::hosts::LOCAL, &closed, 50)?;
        host_store::put_marks(&ledger, &std::collections::BTreeMap::new())?;
        let before = team(&ledger, "lead-one")?;
        assert_eq!(before.len(), 2);
        let worker = &before[0];
        assert_eq!(worker.closed_ms, Some(50));
        assert_eq!(worker.branch.as_deref(), Some("feature"));
        assert_eq!(worker.branch_deleted_local, Some(true));
        let job = &before[1];
        assert_eq!(job.parent_id.as_deref(), Some("worker"));
        assert_eq!(job.closed_ms, Some(40));
        assert_eq!(job.job_ended_ms, Some(40));
        assert_eq!(job.lead_id.as_deref(), Some("lead-one"));

        let shell = shell_without_panes();
        items::expire_with(&ledger, &shell, 51 + crate::jobs::RECORD_KEEP_MS)?;
        assert!(items::list(&ledger)?.is_empty());
        assert_eq!(team(&ledger, "lead-one")?, before);

        lead_store::update(&ledger, "lead-one", |record| {
            record.closed_ms = Some(60);
            Ok(())
        })?;
        items::expire_with(&ledger, &shell, 59 + KEEP_MS)?;
        assert_eq!(team(&ledger, "lead-one")?, before);
        items::expire_with(&ledger, &shell, 60 + KEEP_MS)?;
        assert_eq!(team(&ledger, "lead-one")?, []);
        assert!(lead_store::get(&ledger, "lead-one")?.is_some());
        Ok(())
    }

    #[test]
    fn missing_identity_or_lifetime_does_not_attribute_a_member() -> Result<()> {
        let ledger = Ledger::temporary();
        lead(&ledger)?;
        items::record(
            &ledger,
            item("early", "agent", "lead-pane", Some("lead-session"), 9),
        )?;
        items::record(
            &ledger,
            item(
                "missing",
                "agent",
                "missing-pane",
                Some("missing-session"),
                16,
            ),
        )?;
        items::record(
            &ledger,
            item(
                "reused",
                "agent",
                "lead-pane",
                Some("different-session"),
                16,
            ),
        )?;
        items::record(&ledger, item("unknown-job", "job", "lead-pane", None, 20))?;
        items::close(&ledger, crate::hosts::LOCAL, "unknown-job", 30)?;
        items::dropped(&ledger, "unknown-job", 60)?;
        assert_eq!(team(&ledger, "lead-one")?, []);
        assert_eq!(unattributed(&ledger)?.len(), 4);
        assert!(
            unattributed(&ledger)?
                .iter()
                .all(|row| row.parent_id.is_none())
        );
        let shell = shell_without_panes();
        items::expire_with(&ledger, &shell, 59 + KEEP_MS)?;
        assert_eq!(unattributed(&ledger)?.len(), 4);
        items::expire_with(&ledger, &shell, 60 + KEEP_MS)?;
        assert_eq!(unattributed(&ledger)?.len(), 3);
        assert_eq!(
            items::list(&ledger)?.len(),
            4,
            "history expiry cannot remove a held item"
        );
        Ok(())
    }

    #[test]
    fn a_replayed_registration_keeps_the_first_history_row() -> Result<()> {
        let ledger = Ledger::temporary();
        lead(&ledger)?;
        items::record(
            &ledger,
            item("worker", "agent", "lead-pane", Some("lead-session"), 16),
        )?;
        let first = team(&ledger, "lead-one")?;
        assert_eq!(first.len(), 1);
        crate::store::write(&ledger, |tx| crate::tables::sync_items(tx, &[]))?;
        items::record(
            &ledger,
            item("worker", "agent", "lead-pane", Some("lead-session"), 18),
        )?;
        assert_eq!(team(&ledger, "lead-one")?, first);

        crate::store::write(&ledger, |tx| crate::tables::sync_items(tx, &[]))?;
        let moved = Item {
            pane: "other-pane".into(),
            ..item("worker", "agent", "lead-pane", Some("lead-session"), 18)
        };
        let error = items::record(&ledger, moved).unwrap_err().to_string();
        assert!(error.contains("lead history identity changed"), "{error}");
        Ok(())
    }

    #[test]
    fn version_ten_backfills_without_replacing_leads_or_items() -> Result<()> {
        let ledger = Ledger::temporary();
        lead(&ledger)?;
        items::record(
            &ledger,
            item("worker", "agent", "lead-pane", Some("lead-session"), 17),
        )?;
        store::release();
        let old = rusqlite::Connection::open(ledger.dir.join("state.db"))?;
        store::remove_revision_12(&old)?;
        old.execute_batch(
            "DROP TABLE lead_members;
             DROP TABLE store_revision; PRAGMA user_version=10;",
        )?;
        drop(old);
        let saved = team(&ledger, "lead-one")?;
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].item_id, "worker");
        assert_eq!(items::list(&ledger)?.len(), 1);
        assert!(lead_store::get(&ledger, "lead-one")?.is_some());
        Ok(())
    }
}
