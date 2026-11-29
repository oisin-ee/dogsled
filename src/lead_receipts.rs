//! Durable receipts from the local pull-request index, never from agent replies.

use crate::error::Result;
use crate::ledger::Ledger;
use crate::{
    rows::{integer, number, unsigned},
    store,
};
use portal_types::lead_work::{LeadReceipt, PullRequestIndex, PullRequestState};
use rusqlite::{Transaction, params};

pub(crate) const SCHEMA: &str = "
CREATE TABLE lead_receipts (
    lead_id TEXT NOT NULL,
    repository TEXT NOT NULL,
    number INTEGER NOT NULL CHECK (number > 0),
    member_id TEXT NOT NULL,
    head_ref TEXT NOT NULL,
    merge_oid TEXT,
    merged_ms INTEGER CHECK (merged_ms >= 0),
    branch_removed INTEGER CHECK (branch_removed IN (0, 1)),
    workers_closed INTEGER NOT NULL CHECK (workers_closed >= 0),
    jobs_closed INTEGER NOT NULL CHECK (jobs_closed >= 0),
    recorded_ms INTEGER NOT NULL CHECK (recorded_ms >= 0),
    PRIMARY KEY (lead_id, repository, number)
) STRICT;
";

// History expires. Losing history must not undo closure evidence already in a receipt.
const COUNTS: &str = "SELECT
    count(CASE WHEN kind = 'agent' THEN 1 END),
    count(CASE WHEN kind = 'job' THEN 1 END)
    FROM lead_members WHERE lead_id = ?1 AND closed_ms IS NOT NULL";

fn refresh_counts(tx: &Transaction<'_>) -> Result<usize> {
    Ok(tx
        .prepare_cached(
            "WITH counts AS (
             SELECT lead_id, count(CASE WHEN kind = 'agent' THEN 1 END) AS workers,
                             count(CASE WHEN kind = 'job' THEN 1 END) AS jobs
             FROM lead_members WHERE lead_id IS NOT NULL AND closed_ms IS NOT NULL
             GROUP BY lead_id
         )
         UPDATE lead_receipts AS receipt
         SET workers_closed = max(workers_closed, counts.workers),
             jobs_closed = max(jobs_closed, counts.jobs)
         FROM counts WHERE counts.lead_id = receipt.lead_id
             AND (counts.workers > workers_closed OR counts.jobs > jobs_closed)",
        )?
        .execute([])?)
}

// A receipt remembers the PR's exact member, not all members who used the same ref.
// Match marks on the member's execution host and pane; a pane-only mark is not proof.
const REMOVAL_PROVEN: &str = "receipt.branch_removed IS NULL AND (
    EXISTS (SELECT 1 FROM items AS item WHERE item.id = receipt.member_id
        AND (item.branch_retired = receipt.head_ref OR
             (item.branch_name = receipt.head_ref AND item.branch_gone IS NOT NULL)))
    OR EXISTS (SELECT 1 FROM lead_members AS member
        JOIN host_marks_entries AS mark ON mark.item = member.item_id AND mark.pane = member.pane
        WHERE member.item_id = receipt.member_id AND member.host = 'local' AND mark.owner = 'local'
          AND mark.branch_name = receipt.head_ref AND mark.branch_gone IS NOT NULL)
    OR EXISTS (SELECT 1 FROM lead_members AS member
        JOIN host_peer_handoffs AS mark ON mark.item = member.item_id AND mark.pane = member.pane
        WHERE member.item_id = receipt.member_id AND member.host = mark.owner
          AND mark.branch_name = receipt.head_ref AND mark.branch_gone IS NOT NULL))";

fn refresh_removals(tx: &Transaction<'_>) -> Result<()> {
    tx.prepare_cached(&format!(
        "UPDATE lead_receipts AS receipt SET branch_removed = 1 WHERE {REMOVAL_PROVEN}"
    ))?
    .execute([])?;
    Ok(())
}

pub(crate) fn refresh(
    ledger: &Ledger,
    index: Option<&PullRequestIndex>,
    now: u64,
) -> Result<usize> {
    let merges = index
        .into_iter()
        .flat_map(|index| &index.repositories)
        .flat_map(|repo| {
            repo.pulls.iter().filter_map(move |pull| {
                (pull.state == PullRequestState::Merged).then_some((
                    repo.repository.as_str(),
                    pull,
                    pull.lead_id.as_deref()?,
                    pull.member_id.as_deref()?,
                ))
            })
        });
    // Most samples have nothing to record. First check with a read transaction to avoid
    // acquiring the store's write lock on every sample, even on hosts without a store.
    let (new, counts_changed, removals_changed) =
        store::read(ledger, |tx| {
            let mut missing = tx.prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM lead_members
                WHERE item_id = ?1 AND lead_id = ?2 AND lower(repository) = ?3 AND branch = ?4)
             AND NOT EXISTS (SELECT 1 FROM lead_receipts
                WHERE lead_id = ?2 AND repository = ?3 AND number = ?5)",
            )?;
            let mut new = Vec::new();
            for (slug, pull, lead, member) in merges {
                let repo = format!("github.com/{slug}");
                if missing.query_row(
                    params![member, lead, repo, pull.head_ref, integer(pull.number)?],
                    |row| row.get(0),
                )? {
                    new.push((repo, pull, lead));
                }
            }
            let changed = tx
                .prepare_cached(
                    "SELECT EXISTS (SELECT 1 FROM lead_receipts AS receipt WHERE
                workers_closed < (SELECT count(*) FROM lead_members WHERE lead_id = receipt.lead_id
                    AND kind = 'agent' AND closed_ms IS NOT NULL) OR
                jobs_closed < (SELECT count(*) FROM lead_members WHERE lead_id = receipt.lead_id
                    AND kind = 'job' AND closed_ms IS NOT NULL))",
                )?
                .query_row([], |row| row.get::<_, bool>(0))?;
            let removals = !new.is_empty() || tx.prepare_cached(&format!(
            "SELECT EXISTS (SELECT 1 FROM lead_receipts AS receipt WHERE {REMOVAL_PROVEN})"
        ))?.query_row([], |row| row.get::<_, bool>(0))?;
            Ok((new, changed, removals))
        })?;
    if new.is_empty() && !counts_changed && !removals_changed {
        return Ok(0);
    }
    store::write(ledger, |tx| {
        let mut written = 0;
        let mut counts = tx.prepare_cached(COUNTS)?;
        let mut insert = tx.prepare_cached(
            "INSERT INTO lead_receipts (lead_id, repository, number, head_ref, merge_oid,
                 merged_ms, workers_closed, jobs_closed, recorded_ms, member_id)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10
             WHERE EXISTS (SELECT 1 FROM lead_members WHERE item_id = ?10 AND lead_id = ?1
                           AND lower(repository) = ?2 AND branch = ?4)
             ON CONFLICT (lead_id, repository, number) DO NOTHING",
        )?;
        for (repo, pull, lead) in new {
            let (workers, jobs): (i64, i64) =
                counts.query_row([lead], |row| Ok((row.get(0)?, row.get(1)?)))?;
            written += insert.execute(params![
                lead,
                repo,
                integer(pull.number)?,
                pull.head_ref,
                pull.merge_oid,
                pull.merged_ms.map(integer).transpose()?,
                workers,
                jobs,
                integer(now)?,
                pull.member_id
            ])?;
        }
        if counts_changed {
            refresh_counts(tx)?;
        }
        if removals_changed {
            refresh_removals(tx)?;
        }
        Ok(written)
    })
}

pub(crate) fn list(ledger: &Ledger, lead_id: &str) -> Result<Vec<LeadReceipt>> {
    store::read(ledger, |tx| {
        let mut query = tx.prepare_cached(
            "SELECT repository, number, head_ref, merge_oid, merged_ms, branch_removed,
                 workers_closed, jobs_closed, recorded_ms
             FROM lead_receipts WHERE lead_id = ?1 ORDER BY merged_ms, repository, number",
        )?;
        let mut rows = query.query([lead_id])?;
        let mut receipts = Vec::new();
        while let Some(row) = rows.next()? {
            receipts.push(LeadReceipt {
                repository: row.get(0)?,
                number: unsigned(row.get(1)?)?,
                head_ref: row.get(2)?,
                merge_oid: row.get(3)?,
                merged_ms: number(row, "merged_ms")?,
                branch_removed: row.get(5)?,
                workers_closed: unsigned(row.get(6)?)?,
                jobs_closed: unsigned(row.get(7)?)?,
                recorded_ms: unsigned(row.get(8)?)?,
            });
        }
        Ok(receipts)
    })
}
