//! The stop gate: an owner about to end its turn hears once about its finished children with
//! branches ready to merge. A prompt line is easy to skip; a continued turn is not.
//!
//! Each owner's reminded sets live in typed database tables. The gate speaks once per distinct set,
//! even when children change back to an earlier state. Closing all owner items clears that history.

use crate::board::{Board, Group};
use crate::error::Result;
use crate::ledger::Ledger;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// A cleanup reminder has its own history, independent of the owner's open children.
#[derive(Debug)]
pub struct Notice {
    key: &'static str,
    signature: Signature,
    text: String,
}

/// The findings of one cleanup pass about work that one agent created, as `id: detail` lines.
/// Findings about work that no agent created, or that another agent created, stay in
/// `dogsled status`; they never reach an agent that did not create the work. Repository
/// warnings and failures without a target are about the host, which no agent created.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Findings {
    pub failures: BTreeSet<String>,
    pub holds: BTreeSet<String>,
    pub landed_dirty: BTreeSet<String>,
}

#[cfg(test)]
fn findings(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
    owner: &str,
    report: &crate::sweep::Report,
) -> Result<Findings> {
    let applied = &report.applied;
    if applied.failure_entries.is_empty()
        && applied.unlinked.is_empty()
        && applied.landed_dirty.is_empty()
    {
        return Ok(Findings::default());
    }
    let items = crate::items::list(ledger)?;
    let panes = crate::cleanup::current_panes(shell)?;
    let launches = crate::launch::requests(ledger)?;
    let custody = crate::custody::list(ledger)?;
    // A probe that cannot be read proves no session. The custody that names a session then
    // stays unproven, and the holder is no custodian of it.
    let session = match crate::probe::agent_list(shell) {
        Ok(agents) => agents
            .into_iter()
            .find(|agent| agent.pane == owner)
            .and_then(|agent| agent.agent_session),
        Err(_) => None,
    };
    Ok(findings_by_owner(
        [(owner, session.as_deref())],
        Some(report),
        &items,
        &panes,
        &launches,
        &custody,
    )
    .remove(owner)
    .unwrap_or_default())
}

type Owners<'a> = HashMap<&'a str, (Option<&'a str>, Findings)>;

/// Route each entry once, then give it only to the owners that hold its items or launches.
pub(crate) fn findings_by_owner<'a>(
    owners: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
    report: Option<&crate::sweep::Report>,
    items: &[crate::items::Item],
    panes: &[crate::probe::Pane],
    launches: &[crate::work::Launch],
    custody: &[crate::custody::Custody],
) -> BTreeMap<String, Findings> {
    let mut owners: Owners<'_> = owners
        .into_iter()
        .map(|(pane, session)| (pane, (session, Findings::default())))
        .collect();
    if let Some(report) = report
        && !owners.is_empty()
    {
        route_findings(
            &report.applied,
            items,
            panes,
            launches,
            custody,
            &mut owners,
        );
    }
    owners
        .into_iter()
        .map(|(pane, (_, findings))| (pane.to_owned(), findings))
        .collect()
}

fn route_findings(
    applied: &crate::cleanup::Applied,
    items: &[crate::items::Item],
    panes: &[crate::probe::Pane],
    launches: &[crate::work::Launch],
    custody: &[crate::custody::Custody],
    owners: &mut Owners<'_>,
) {
    let failures: HashSet<_> = applied.failures.iter().map(String::as_str).collect();
    let targeted = applied
        .failure_entries
        .iter()
        .filter(|failure| failures.contains(failure.detail.as_str()));
    let landed = applied
        .landed_dirty
        .iter()
        .filter_map(|entry| Some((entry, entry.tree.as_ref()?)));
    let entries = targeted
        .clone()
        .map(|failure| &failure.entry)
        .chain(&applied.unlinked)
        .chain(landed.clone().map(|(entry, _)| entry));
    if entries.clone().next().is_none() {
        return;
    }
    let paths = resolved_paths(entries, panes, launches);
    let recipients = EntryRecipients::new(items, panes, launches, custody, &paths);
    for failure in targeted {
        recipients.route(&failure.entry, owners, |findings| {
            findings.failures.insert(failure.detail.clone());
        });
    }
    for entry in &applied.unlinked {
        let detail = format!("{}: {}", entry.id, entry.detail);
        recipients.route(entry, owners, |findings| {
            findings.holds.insert(detail.clone());
        });
    }
    for (entry, tree) in landed {
        let detail = format!(
            "{} (branch {}): its commits are already in the default branch. Dirty paths ({} total): {}",
            tree.path,
            tree.branch,
            entry.dirty_count.unwrap_or(entry.dirty_paths.len()),
            entry.dirty_paths.join(", ")
        );
        recipients.route(entry, owners, |findings| {
            findings.landed_dirty.insert(detail.clone());
        });
    }
}

/// What `notices` and the owner's board read.
pub(crate) fn select() -> crate::observation::ipc::Select {
    use crate::observation::read::{BOARD, FINDINGS};
    crate::observation::ipc::Select::views(
        BOARD.into_iter().chain(FINDINGS).chain(["status_display"]),
    )
}

pub fn notices(
    ledger: &Ledger,
    published: &crate::observation::Published,
    owner: &str,
) -> Result<Vec<Notice>> {
    let display: crate::observation::display::Display =
        crate::observation::read::view(published, "status_display")?;
    let Some(cleaned_ms) = display.cleaned_ms() else {
        return Ok(Vec::new());
    };
    let Findings {
        failures,
        holds,
        landed_dirty,
    } = crate::observation::read::findings(published, owner)?;
    let mut notices = Vec::new();
    if !failures.is_empty() {
        notices.push(Notice {
            key: "failures",
            signature: failures.iter().map(|s| (s.clone(), None, false)).collect(),
            text: format!("Cleanup pass at {} ms failed:\n{}\nRead `dogsled status` for the last pass. Hand the fix to a dogsled agent. Do not bypass cleanup safeguards.", cleaned_ms, failures.into_iter().collect::<Vec<_>>().join("\n")),
        });
    }
    if !holds.is_empty() {
        notices.push(Notice {
            key: "unlinked",
            signature: holds.iter().map(|s| (s.clone(), None, false)).collect(),
            text: format!("Cleanup holds worktrees that Git can no longer remove:\n{}\nThe owner decides what happens to each directory. Report it to the user; do not delete it yourself. Never use `git worktree remove --force`, `git clean`, or `rm -rf` on it, and do not edit {} by hand.", holds.into_iter().collect::<Vec<_>>().join("\n"), ledger.dir.join("state.db").display()),
        });
    }
    if !landed_dirty.is_empty() {
        notices.push(Notice {
            key: "landed-dirty",
            signature: landed_dirty.iter().map(|s| (s.clone(), None, true)).collect(),
            text: format!("Landed worktrees still have dirty files:\n{}\nFor abandoned work, run `dogsled close <pane>` to save a verified recovery before removing its managed checkout. Recovery snapshots are not merges or task completion. Unsupported content remains with its specific hold reason. Never use `git worktree remove --force`, `git clean`, or `rm -rf` on the checkout.", landed_dirty.into_iter().collect::<Vec<_>>().join("\n")),
        });
    }
    Ok(notices)
}

fn tree_path(entry: &crate::cleanup::Entry) -> Option<&str> {
    entry
        .tree
        .as_ref()
        .map(|tree| tree.path.as_str())
        .or_else(|| (entry.class == "worktrees").then_some(entry.id.as_str()))
        .filter(|path| !path.is_empty())
}

fn local_launches(launches: &[crate::work::Launch]) -> impl Iterator<Item = &crate::work::Launch> {
    launches
        .iter()
        .filter(|launch| launch.host == crate::hosts::LOCAL)
}

fn resolved_paths<'a>(
    entries: impl Iterator<Item = &'a crate::cleanup::Entry>,
    panes: &'a [crate::probe::Pane],
    launches: &'a [crate::work::Launch],
) -> HashMap<&'a str, PathBuf> {
    let pane_paths = panes
        .iter()
        .flat_map(|pane| [pane.cwd.as_deref(), pane.foreground_cwd.as_deref()])
        .flatten();
    let launch_paths = local_launches(launches).map(|launch| launch.cwd.as_str());
    let mut paths = HashMap::new();
    for path in entries
        .filter_map(tree_path)
        .chain(pane_paths)
        .chain(launch_paths)
    {
        paths
            .entry(path)
            .or_insert_with(|| crate::worktree::resolved(Path::new(path)));
    }
    paths
}

struct PanePaths<'a> {
    pane: &'a crate::probe::Pane,
    cwds: [Option<&'a Path>; 2],
}

impl PanePaths<'_> {
    fn holds(&self, entry: &crate::cleanup::Entry, tree: Option<&Path>) -> bool {
        match entry.class.as_str() {
            "panes" => self.pane.pane_id == entry.id,
            "workspaces" => self.pane.workspace_id.as_deref() == Some(entry.id.as_str()),
            _ => {
                tree.is_some_and(|tree| self.cwds.iter().flatten().any(|cwd| cwd.starts_with(tree)))
            }
        }
    }
}

/// Facts shared by every owner, built from scratch for this findings capture.
struct EntryRecipients<'a> {
    paths: &'a HashMap<&'a str, PathBuf>,
    panes: Vec<PanePaths<'a>>,
    live_items: HashMap<&'a str, Vec<crate::inbox::Custodian>>,
    launches: HashMap<&'a Path, Vec<crate::inbox::Custodian>>,
}

impl<'a> EntryRecipients<'a> {
    fn new(
        items: &'a [crate::items::Item],
        panes: &'a [crate::probe::Pane],
        launches: &[crate::work::Launch],
        custody: &[crate::custody::Custody],
        paths: &'a HashMap<&'a str, PathBuf>,
    ) -> Self {
        // Preserve the first match of both former linear lookups.
        let mut custody_by_item = HashMap::new();
        for record in custody {
            custody_by_item
                .entry(record.item.as_str())
                .or_insert(record);
        }
        let custodian = |item: &crate::items::Item| {
            let records = custody_by_item
                .get(item.id.as_str())
                .copied()
                .map(std::slice::from_ref)
                .unwrap_or_default();
            crate::inbox::custodian_of(records, item)
        };
        let mut items_by_id = HashMap::new();
        let mut live_items: HashMap<_, Vec<_>> = HashMap::new();
        for item in items {
            items_by_id.entry(item.id.as_str()).or_insert(item);
            if item.closed_ms.is_none() && item.host == crate::hosts::LOCAL {
                live_items
                    .entry(item.pane.as_str())
                    .or_default()
                    .push(custodian(item));
            }
        }
        let panes = panes
            .iter()
            .map(|pane| PanePaths {
                pane,
                cwds: [pane.cwd.as_deref(), pane.foreground_cwd.as_deref()]
                    .map(|cwd| cwd.and_then(|cwd| paths.get(cwd).map(PathBuf::as_path))),
            })
            .collect();
        let mut launches_by_tree: HashMap<_, Vec<_>> = HashMap::new();
        for launch in local_launches(launches) {
            if let Some(path) = paths.get(launch.cwd.as_str()) {
                let recipient = items_by_id.get(launch.id.as_str()).map_or_else(
                    || crate::inbox::Custodian {
                        pane: launch.owner.clone(),
                        session: None,
                    },
                    |item| custodian(item),
                );
                launches_by_tree
                    .entry(path.as_path())
                    .or_default()
                    .push(recipient);
            }
        }
        Self {
            paths,
            panes,
            live_items,
            launches: launches_by_tree,
        }
    }

    fn route(
        &self,
        entry: &crate::cleanup::Entry,
        owners: &mut Owners<'_>,
        mut add: impl FnMut(&mut Findings),
    ) {
        let tree = tree_path(entry).and_then(|path| self.paths.get(path).map(PathBuf::as_path));
        let holders = self
            .panes
            .iter()
            .filter(|pane| pane.holds(entry, tree))
            .filter_map(|pane| self.live_items.get(pane.pane.pane_id.as_str()))
            .flatten();
        // Like worktree::same: identical spellings share one resolution, and different
        // spellings match when they resolve to the same path, even for missing worktrees.
        let requested = tree
            .and_then(|tree| self.launches.get(tree))
            .into_iter()
            .flatten();
        for custodian in holders.chain(requested) {
            let pane = custodian.pane.as_str();
            if let Some((session, findings)) = owners.get_mut(pane)
                && crate::inbox::holds(custodian, pane, *session)
            {
                add(findings);
            }
        }
    }
}

/// The children to land, as one comparable value: each item with its commits and dirt.
type Signature = BTreeSet<(String, Option<u64>, bool)>;

fn signature(board: &Board) -> Signature {
    board
        .rows
        .iter()
        .filter(|r| r.group == Group::ToLand)
        .map(|r| (r.id.clone(), r.ahead, r.dirty))
        .collect()
}

/// Deliver a reminder, then record it. The same set never blocks twice, even across process
/// restarts. A failed output write leaves the set eligible for the next stop.
pub fn deliver(
    ledger: &Ledger,
    board: &Board,
    owner: &str,
    notices: &[Notice],
    emit: impl FnOnce(Option<&str>) -> Result<()>,
) -> Result<()> {
    crate::store::write(ledger, |tx| {
        let mut heard = crate::host_store::gate(tx)?;
        let current = signature(board);
        let mut messages = Vec::new();
        for notice in notices {
            let sets = heard
                .entry(format!("cleanup:{}:{owner}", notice.key))
                .or_default();
            if sets.insert(notice.signature.clone()) {
                messages.push(notice.text.clone());
            }
        }
        if board.rows.is_empty() {
            heard.remove(owner);
        }
        if let Some(names) = board.land_names()
            && heard.entry(owner.to_owned()).or_default().insert(current)
        {
            messages.push(format!(
            "Before you stop: your finished children have branches ready to merge: {names}. \
             Review each child's result with `dogsled read`. \
             Ask children with uncommitted changes to finish and commit their work. \
             Integrate approved commits. Do not discard uncommitted changes or close a working child. \
             Closing a child keeps its branch. Land each branch, or run `dogsled drop <id>` \
             when its work is not needed; `dogsled board` shows each id. \
             This reminder appears once for this set of children and commit/dirty states."
            ));
        }
        let text = messages.join("\n\n");
        emit((!text.is_empty()).then_some(text.as_str()))?;
        crate::host_store::replace_gate(tx, &heard)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Row;

    fn reminder(ledger: &Ledger, board: &Board, owner: &str) -> Result<Option<String>> {
        let mut text = None;
        deliver(ledger, board, owner, &[], |value| {
            text = value.map(str::to_owned);
            Ok(())
        })?;
        Ok(text)
    }

    fn row(id: &str, group: Group, ahead: Option<u64>, dirty: bool) -> Row {
        Row {
            holds: Vec::new(),
            group,
            kind: "agent".into(),
            id: id.into(),
            lead_id: None,
            name: id.into(),
            what: "pi".into(),
            host: "local".into(),
            pane: None,
            owner_pane: None,
            owner_host: None,
            title: None,
            cleanup: None,
            unseen: false,
            state: match group {
                Group::ToLand => "done",
                Group::Running => "working",
                Group::Attention => "blocked",
                Group::Waiting => "queued",
                Group::Held => "held",
            }
            .into(),
            activity: String::new(),
            age_ms: 0,
            quiet_ms: None,
            ahead,
            dirty,
            repository: None,
        }
    }

    fn board(rows: Vec<Row>) -> Board {
        Board {
            hosts: Vec::new(),
            rows,
        }
    }

    #[test]
    fn the_gate_names_unlanded_children_once_per_set_and_per_owner() {
        let ledger = Ledger::temporary();
        let first = board(vec![
            row("web", Group::ToLand, Some(2), false),
            row("api", Group::ToLand, None, true),
            row("busy", Group::Running, Some(1), true),
        ]);
        let text = reminder(&ledger, &first, "w1:p1").unwrap().unwrap();
        assert!(
            text.contains("branches ready to merge: web (+2), api (uncommitted)."),
            "{text}"
        );
        assert!(
            text.contains(
                "Closing a child keeps its branch. Land each branch, or run `dogsled drop <id>`"
            ),
            "{text}"
        );
        assert!(!text.contains("deferral"), "{text}");
        assert!(!text.contains("busy"), "{text}");
        // The same children: the turn ends. Another owner hears about its own.
        assert_eq!(reminder(&ledger, &first, "w1:p1").unwrap(), None);
        assert!(reminder(&ledger, &first, "w2:p1").unwrap().is_some());
        // A new commit changes the set, so the owner hears again.
        let more = board(vec![
            row("web", Group::ToLand, Some(3), false),
            row("api", Group::ToLand, None, true),
        ]);
        assert!(reminder(&ledger, &more, "w1:p1").unwrap().is_some());
        // Returning to a previous set does not start a continuation loop.
        assert_eq!(reminder(&ledger, &first, "w1:p1").unwrap(), None);
        // Reordering rows is not a new set.
        let mut reversed = first.clone();
        reversed.rows.reverse();
        assert_eq!(reminder(&ledger, &reversed, "w1:p1").unwrap(), None);
        // A child resuming work does not reset deduplication.
        let working = board(vec![row("web", Group::Running, Some(3), false)]);
        assert_eq!(reminder(&ledger, &working, "w1:p1").unwrap(), None);
        assert_eq!(reminder(&ledger, &more, "w1:p1").unwrap(), None);
        // No open owner items forgets the set; new work is named again.
        assert_eq!(
            reminder(&ledger, &board(Vec::new()), "w1:p1").unwrap(),
            None
        );
        assert!(reminder(&ledger, &more, "w1:p1").unwrap().is_some());
        // A failed delivery must not consume the reminder.
        assert!(
            deliver(&ledger, &first, "failed", &[], |_| {
                Err(crate::error::Error::Invalid("write failed".into()))
            })
            .is_err()
        );
        assert!(reminder(&ledger, &first, "failed").unwrap().is_some());
        std::fs::remove_dir_all(&ledger.dir).unwrap();
    }

    #[test]
    fn finishing_and_waiting_children_with_commits_do_not_trigger_the_gate() {
        let ledger = Ledger::temporary();
        for state in [
            crate::lifecycle::State::Finishing,
            crate::lifecycle::State::Waiting,
        ] {
            let mut child = row("busy", Group::Running, Some(3), false);
            child.state = crate::lifecycle::display(state).into();
            let mut working = board(vec![child]);
            let owner = state.as_str();
            assert_eq!(reminder(&ledger, &working, owner).unwrap(), None);
            working.rows[0].ahead = Some(4);
            working.rows[0].dirty = true;
            assert_eq!(reminder(&ledger, &working, owner).unwrap(), None);

            working
                .rows
                .push(row("ready", Group::ToLand, Some(2), false));
            let text = reminder(&ledger, &working, owner).unwrap().unwrap();
            assert!(
                text.contains("branches ready to merge: ready (+2)."),
                "{text}"
            );
            assert!(!text.contains("busy"), "{text}");
            // Changes to WORKING rows do not change the reminded set.
            working.rows[0].ahead = Some(5);
            assert_eq!(reminder(&ledger, &working, owner).unwrap(), None);
            working.rows[1].ahead = Some(3);
            assert!(reminder(&ledger, &working, owner).unwrap().is_some());
        }
        std::fs::remove_dir_all(&ledger.dir).unwrap();
    }

    #[test]
    fn hidden_children_still_change_the_signature() {
        let ledger = Ledger::temporary();
        let mut many = board(
            (0..6)
                .map(|i| row(&format!("child-{i}"), Group::ToLand, None, true))
                .collect(),
        );
        let text = reminder(&ledger, &many, "owner").unwrap().unwrap();
        assert!(text.contains("and 1 more (see `dogsled board`)"));
        assert!(!text.contains("child-5"));
        many.rows[5].ahead = Some(1);
        assert!(reminder(&ledger, &many, "owner").unwrap().is_some());
        std::fs::remove_dir_all(&ledger.dir).unwrap();
    }

    /// A child of `owner`.
    fn item(id: &str, owner: &str) -> crate::items::Item {
        crate::items::Item {
            id: id.into(),
            kind: "agent".into(),
            host: crate::hosts::LOCAL.into(),
            pane: "w1:p3".into(),
            owner_pane: owner.into(),
            name: Some(id.into()),
            created_ms: 1,
            closed_ms: None,
            ..crate::items::Item::default()
        }
    }

    fn custody(
        item: &crate::items::Item,
        pane: &str,
        session: Option<&str>,
    ) -> crate::custody::Custody {
        crate::custody::Custody {
            item: item.id.clone(),
            host: crate::hosts::LOCAL.into(),
            owner_pane: item.owner_pane.clone(),
            owner_session: None,
            custodian_pane: pane.into(),
            custodian_session: session.map(str::to_owned),
            revision: 1,
            claims: Vec::new(),
        }
    }

    /// A pane list that holds the child's pane, in a worktree. The agents in `w1:p1` and
    /// `w1:p2` run the sessions the names say.
    fn shell_in_tree(sessions: &[(&str, &str)]) -> crate::shell::Fake {
        let shell = crate::shell::Fake::new();
        shell.on(
            "herdr pane list",
            r#"{"result":{"panes":[{"pane_id":"w1:p3","cwd":"/t"}]}}"#,
        );
        let agents: Vec<serde_json::Value> = sessions
            .iter()
            .map(|(pane, session)| {
                serde_json::json!({"pane_id":pane,"agent":"pi",
                    "agent_session":{"kind":"path","value":session}})
            })
            .collect();
        shell.on(
            "herdr agent list",
            &serde_json::json!({"result":{"agents":agents}}).to_string(),
        );
        shell
    }

    /// The entry of a worktree the child's pane holds.
    fn worktree_entry() -> crate::cleanup::Entry {
        crate::cleanup::Entry {
            class: "worktrees".into(),
            id: "/t".into(),
            detail: "the worktree cannot be removed".into(),
            removable: true,
            tree: Some(crate::cleanup::Tree {
                repo: "/repo".into(),
                path: "/t".into(),
                branch: "feat/x".into(),
                head: "h".into(),
                identity: None,
            }),
            kind: None,
            dirty_paths: Vec::new(),
            dirty_count: None,
        }
    }

    /// The findings of one failed pass, for the agent that asks.
    fn findings_for(ledger: &Ledger, shell: &crate::shell::Fake, owner: &str) -> Findings {
        let report = crate::sweep::Report {
            ts_ms: 1,
            started_ms: 1,
            finished_ms: 2,
            applied: crate::cleanup::Applied {
                results: Vec::new(),
                failures: vec!["the worktree cannot be removed".into()],
                skipped: Vec::new(),
                failure_entries: vec![crate::cleanup::Failure {
                    entry: worktree_entry(),
                    detail: "the worktree cannot be removed".into(),
                }],
                repositories: Vec::new(),
                landed_dirty: Vec::new(),
                unlinked: Vec::new(),
            },
        };
        findings(ledger, shell, owner, &report).unwrap()
    }

    #[test]
    fn the_gate_finds_the_work_of_the_current_custodian() {
        let ledger = Ledger::temporary();
        let child = item("child", "w1:p1");
        crate::items::record(&ledger, child.clone()).unwrap();
        // The custody moved to another pane: the origin owner hears nothing about it.
        crate::host_store::put_custodies(
            &ledger,
            &[custody(&child, "w1:p2", Some("custodian-session"))],
        )
        .unwrap();
        let shell = shell_in_tree(&[("w1:p1", "origin-session"), ("w1:p2", "custodian-session")]);
        assert!(
            findings_for(&ledger, &shell, "w1:p1").failures.is_empty(),
            "the origin owner must hear nothing"
        );
        assert_eq!(findings_for(&ledger, &shell, "w1:p2").failures.len(), 1);
        // Another session in the custodian's pane is another agent: it hears nothing.
        let reused = shell_in_tree(&[("w1:p1", "origin-session"), ("w1:p2", "another-session")]);
        assert!(
            findings_for(&ledger, &reused, "w1:p2").failures.is_empty(),
            "a reused pane id must not inherit the custody"
        );
        std::fs::remove_dir_all(&ledger.dir).unwrap();
    }

    fn launch(id: &str, cwd: &Path, owner: &str) -> crate::work::Launch {
        crate::work::Launch {
            id: id.into(),
            cwd: cwd.display().to_string(),
            owner: owner.into(),
            host: crate::hosts::LOCAL.into(),
            action: crate::work::Action::Place,
            validity: None,
            preparation_protocol: None,
            preparation: None,
            unit: None,
            pane: None,
            terminal: None,
            workspace: None,
            workspace_name: None,
            owner_host: None,
        }
    }

    #[test]
    fn cleanup_findings_route_paths_and_custody_to_the_right_owners() {
        use crate::cleanup::{Applied, Failure};
        use serde_json::{json, to_value};
        use std::fs::{create_dir_all, remove_dir};

        let temp = crate::temporary::Directory::new().unwrap();
        let root = temp.path();
        let real = root.join("real");
        create_dir_all(&real).unwrap();
        let alias = root.join("alias");
        std::os::unix::fs::symlink(&real, &alias).unwrap();
        let dirty = real.join("dirty");
        create_dir_all(dirty.join("subdir")).unwrap();
        let removed = real.join("removed");
        create_dir_all(&removed).unwrap();
        remove_dir(&removed).unwrap();
        let failed = real.join("failed");
        create_dir_all(&failed).unwrap();

        let entry = |path: &std::path::Path| {
            let mut entry = worktree_entry();
            entry.id = path.display().to_string();
            entry.tree.as_mut().unwrap().path.clone_from(&entry.id);
            entry
        };
        let mut landed_dirty = entry(&dirty);
        landed_dirty.dirty_paths = vec!["notes.txt".into()];
        landed_dirty.dirty_count = Some(2);
        let mut unlinked = entry(&alias.join("removed"));
        unlinked.tree = None;
        unlinked.detail = "directory held".into();
        let report = crate::sweep::Report {
            ts_ms: 1,
            started_ms: 1,
            finished_ms: 2,
            applied: Applied {
                failures: vec!["remove failed".into(), "host warning".into()],
                failure_entries: vec![Failure {
                    entry: entry(&failed),
                    detail: "remove failed".into(),
                }],
                landed_dirty: vec![landed_dirty],
                unlinked: vec![unlinked],
                ..Applied::default()
            },
        };
        let panes = [crate::probe::Pane {
            pane_id: "w1:p3".into(),
            cwd: Some(root.display().to_string()),
            foreground_cwd: Some(alias.join("dirty/subdir").display().to_string()),
            ..Default::default()
        }];
        let live = item("live", "gamma");
        let stale = item("stale", "gamma");
        let mut closed = item("closed", "alpha");
        closed.closed_ms = Some(1);
        let custody = [
            custody(&live, "alpha", Some("live-session")),
            custody(&live, "gamma", None), // First custody wins.
            custody(&stale, "beta", Some("old-session")),
            custody(&closed, "beta", None),
        ];
        let items = [live, stale, closed];
        let launches = [
            launch("no-child", &removed, "gamma"),
            launch("closed", &alias.join("failed"), "alpha"),
        ];
        let owners = [
            ("alpha", Some("live-session")),
            ("beta", Some("new-session")),
            ("gamma", None),
        ];
        let findings =
            findings_by_owner(owners, Some(&report), &items, &panes, &launches, &custody);
        assert_eq!(
            to_value(findings).unwrap(),
            json!({
                "alpha": {
                    "failures": [],
                    "holds": [],
                    "landed_dirty": [format!("{} (branch feat/x): its commits are already in the default branch. Dirty paths (2 total): notes.txt", dirty.display())],
                },
                "beta": {"failures": ["remove failed"], "holds": [], "landed_dirty": []},
                "gamma": {
                    "failures": [],
                    "holds": [format!("{}: directory held", alias.join("removed").display())],
                    "landed_dirty": [],
                },
            })
        );
    }

    #[test]
    fn the_gate_finds_the_work_of_the_origin_owner_without_a_custody_record() {
        let ledger = Ledger::temporary();
        crate::items::record(&ledger, item("child", "w1:p1")).unwrap();
        let shell = shell_in_tree(&[("w1:p1", "origin-session"), ("w1:p2", "other-session")]);
        // No custody record: the origin owner answers for the child.
        assert_eq!(findings_for(&ledger, &shell, "w1:p1").failures.len(), 1);
        assert!(
            findings_for(&ledger, &shell, "w1:p2").failures.is_empty(),
            "another pane must hear nothing"
        );
        std::fs::remove_dir_all(&ledger.dir).unwrap();
    }
}
