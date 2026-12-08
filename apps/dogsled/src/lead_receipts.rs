//! Durable receipts from the local pull-request index, never from agent replies.

use crate::error::Result;
use crate::ledger::Ledger;
use crate::{
    rows::{integer, number, unsigned},
    store,
};
use dogsled_contract::lead_work::{LeadReceipt, PullRequestIndex, PullRequestState};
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

// A landing closes the work of its exact member: the member and everything it started,
// never the lead's other children. A member that is the lead itself has no such team.
const COUNTS: &str = "WITH RECURSIVE team(id) AS (
        SELECT ?2 WHERE ?2 <> ?1
        UNION SELECT member.item_id FROM lead_members AS member JOIN team ON member.parent_id = team.id
        WHERE member.lead_id = ?1 AND member.item_id <> ?1
    )
    SELECT count(CASE WHEN kind = 'agent' THEN 1 END),
           count(CASE WHEN kind = 'job' THEN 1 END)
    FROM lead_members WHERE lead_id = ?1 AND closed_ms IS NOT NULL AND item_id IN team";

fn counts(tx: &rusqlite::Connection, lead: &str, member: &str) -> Result<(i64, i64)> {
    Ok(tx
        .prepare_cached(COUNTS)?
        .query_row([lead, member], |row| Ok((row.get(0)?, row.get(1)?)))?)
}

type Key = (String, String, i64);

/// History expires. Losing history must not undo closure evidence already in a receipt,
/// so a receipt's counts only rise.
fn raised_counts(tx: &rusqlite::Connection) -> Result<Vec<(Key, i64, i64)>> {
    let mut query = tx.prepare_cached(
        "SELECT lead_id, repository, number, member_id, workers_closed, jobs_closed
         FROM lead_receipts",
    )?;
    let mut rows = query.query([])?;
    let mut raised = Vec::new();
    while let Some(row) = rows.next()? {
        let (lead, member): (String, String) = (row.get(0)?, row.get(3)?);
        let (workers, jobs) = counts(tx, &lead, &member)?;
        if workers > row.get(4)? || jobs > row.get(5)? {
            raised.push(((lead, row.get(1)?, row.get(2)?), workers, jobs));
        }
    }
    Ok(raised)
}

fn refresh_counts(tx: &Transaction<'_>) -> Result<usize> {
    let mut update = tx.prepare_cached(
        "UPDATE lead_receipts
         SET workers_closed = max(workers_closed, ?4), jobs_closed = max(jobs_closed, ?5)
         WHERE lead_id = ?1 AND repository = ?2 AND number = ?3",
    )?;
    let mut written = 0;
    for ((lead, repository, number), workers, jobs) in raised_counts(tx)? {
        written += update.execute(params![lead, repository, number, workers, jobs])?;
    }
    Ok(written)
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
                    new.push((repo, pull, lead, member));
                }
            }
            let changed = !raised_counts(tx)?.is_empty();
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
        let mut insert = tx.prepare_cached(
            "INSERT INTO lead_receipts (lead_id, repository, number, head_ref, merge_oid,
                 merged_ms, workers_closed, jobs_closed, recorded_ms, member_id)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10
             WHERE EXISTS (SELECT 1 FROM lead_members WHERE item_id = ?10 AND lead_id = ?1
                           AND lower(repository) = ?2 AND branch = ?4)
             ON CONFLICT (lead_id, repository, number) DO NOTHING",
        )?;
        for (repo, pull, lead, member) in new {
            let (workers, jobs) = counts(tx, lead, member)?;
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
            "SELECT * FROM lead_receipts WHERE lead_id = ?1 ORDER BY merged_ms, repository, number",
        )?;
        let mut rows = query.query([lead_id])?;
        let mut receipts = Vec::new();
        while let Some(row) = rows.next()? {
            receipts.push(receipt_row(row)?);
        }
        Ok(receipts)
    })
}

pub(crate) fn history_receipts(
    tx: &Transaction<'_>,
    lead: Option<&str>,
    after: Option<(&str, &str, u64)>,
    limit: i64,
    mut visit: impl FnMut(String, LeadReceipt, bool) -> Result<bool>,
) -> Result<()> {
    let mut statement = tx.prepare_cached(match (lead, after) {
        (None, None) => "SELECT * FROM lead_receipts ORDER BY lead_id, repository, number LIMIT ?1",
        (None, Some(_)) => {
            "SELECT * FROM lead_receipts WHERE (lead_id, repository, number) > (?1, ?2, ?3)
             ORDER BY lead_id, repository, number LIMIT ?4"
        }
        (Some(_), None) => {
            "SELECT * FROM lead_receipts WHERE lead_id = ?1
             ORDER BY lead_id, repository, number LIMIT ?2"
        }
        (Some(_), Some(_)) => {
            "SELECT * FROM lead_receipts WHERE lead_id = ?1 AND (repository, number) > (?2, ?3)
             ORDER BY lead_id, repository, number LIMIT ?4"
        }
    })?;
    let rows = match (lead, after) {
        (None, None) => statement.query([limit])?,
        (Some(lead), None) => statement.query(params![lead, limit])?,
        (lead, Some((anchor, repo, number))) => statement.query(params![
            lead.unwrap_or(anchor),
            repo,
            integer(number)?,
            limit
        ])?,
    };
    store::history_rows(
        rows,
        |row| Ok((row.get("lead_id")?, receipt_row(row)?)),
        |(lead, receipt), more| visit(lead, receipt, more),
    )
}

pub(crate) fn history_receipt(
    tx: &Transaction<'_>,
    lead: &str,
    repo: &str,
    number: u64,
) -> Result<Option<LeadReceipt>> {
    let mut statement = tx.prepare_cached(
        "SELECT * FROM lead_receipts WHERE lead_id = ?1 AND repository = ?2 AND number = ?3",
    )?;
    let mut rows = statement.query(params![lead, repo, integer(number)?])?;
    rows.next()?.map(receipt_row).transpose()
}

fn receipt_row(row: &rusqlite::Row<'_>) -> Result<LeadReceipt> {
    Ok(LeadReceipt {
        repository: row.get("repository")?,
        number: unsigned(row.get("number")?)?,
        head_ref: row.get("head_ref")?,
        merge_oid: row.get("merge_oid")?,
        merged_ms: number(row, "merged_ms")?,
        branch_removed: row.get("branch_removed")?,
        workers_closed: unsigned(row.get("workers_closed")?)?,
        jobs_closed: unsigned(row.get("jobs_closed")?)?,
        recorded_ms: unsigned(row.get("recorded_ms")?)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dogsled_contract::lead_work::{PullRequestChecks, PullRequestRow, RepositoryPulls};

    const LEAD: &str = "lead";
    const REPO: &str = "github.com/owner/repo";

    fn member(ledger: &Ledger, id: &str, kind: &str, parent: &str, branch: Option<&str>) {
        store::write(ledger, |tx| {
            tx.execute(
                "INSERT INTO lead_members (item_id, kind, host, pane, owner_pane, parent_id,
                     lead_id, repository, branch, created_ms, closed_ms, recorded_ms)
                 VALUES (?1, ?2, 'local', ?1, ?3, ?3, ?4, ?5, ?6, 1, NULL, 1)",
                params![id, kind, parent, LEAD, REPO, branch],
            )?;
            Ok(())
        })
        .unwrap();
    }

    fn close(ledger: &Ledger, id: &str) {
        store::write(ledger, |tx| {
            tx.execute(
                "UPDATE lead_members SET closed_ms = 2 WHERE item_id = ?1",
                [id],
            )?;
            Ok(())
        })
        .unwrap();
    }

    fn merged(number: u64, branch: &str, member: &str) -> PullRequestRow {
        PullRequestRow {
            lead_id: Some(LEAD.into()),
            member_id: Some(member.into()),
            number,
            title: format!("PR {number}"),
            url: format!("https://github.com/owner/repo/pull/{number}"),
            state: PullRequestState::Merged,
            checks: PullRequestChecks::Success,
            author: None,
            head_repository: "owner/repo".into(),
            head_ref: branch.into(),
            head_oid: format!("{member}-tip"),
            base_ref: "main".into(),
            merged_ms: Some(3),
            merge_oid: Some(format!("{member}-merge")),
        }
    }

    fn closed(ledger: &Ledger) -> Vec<(u64, u64, u64)> {
        list(ledger, LEAD)
            .unwrap()
            .into_iter()
            .map(|receipt| (receipt.number, receipt.workers_closed, receipt.jobs_closed))
            .collect()
    }

    #[test]
    fn a_receipt_counts_what_its_member_closed_not_the_leads_running_total() {
        let ledger = Ledger::temporary();
        member(&ledger, "one", "agent", LEAD, Some("one"));
        member(&ledger, "one-job", "job", "one", None);
        member(&ledger, "two", "agent", LEAD, Some("two"));
        member(&ledger, "two-sub", "agent", "two", Some("two-sub"));
        member(&ledger, "two-sub-job", "job", "two-sub", None);
        member(&ledger, "two-job", "job", "two", None);
        member(&ledger, "three", "agent", LEAD, Some("three"));
        member(&ledger, "other", "agent", LEAD, None);
        member(&ledger, "lead-job", "job", LEAD, None);
        for id in [
            "one",
            "one-job",
            "two",
            "two-sub",
            "two-sub-job",
            "other",
            "lead-job",
        ] {
            close(&ledger, id);
        }
        let index = PullRequestIndex {
            repositories: vec![RepositoryPulls {
                repository: "owner/repo".into(),
                revision: 1,
                fetched_ms: Some(3),
                availability: dogsled_contract::ObservationAvailability::Available,
                error: None,
                pulls: vec![
                    merged(1, "one", "one"),
                    merged(2, "two", "two"),
                    merged(3, "three", "three"),
                ],
            }],
        };
        assert_eq!(refresh(&ledger, Some(&index), 4).unwrap(), 3);
        // The lead's other children and its own jobs belong to no landing.
        assert_eq!(closed(&ledger), [(1, 1, 1), (2, 2, 1), (3, 0, 0)]);

        close(&ledger, "three");
        close(&ledger, "two-job");
        assert_eq!(refresh(&ledger, Some(&index), 5).unwrap(), 0);
        assert_eq!(closed(&ledger), [(1, 1, 1), (2, 2, 2), (3, 1, 0)]);

        // Expired history does not lower a count already recorded.
        store::write(&ledger, |tx| {
            tx.execute("DELETE FROM lead_members WHERE item_id <> 'three'", [])?;
            Ok(())
        })
        .unwrap();
        assert_eq!(refresh(&ledger, None, 6).unwrap(), 0);
        assert_eq!(closed(&ledger), [(1, 1, 1), (2, 2, 2), (3, 1, 0)]);
    }
}
