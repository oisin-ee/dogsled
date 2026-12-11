//! The restarts a host publishes for the portal, in its `host` observation domain.
//!
//! Only the pane's host knows where its restart is. It publishes each open operation, and
//! each pane's newest failed one while that pane runs no agent: the owner sees its cause and
//! can press Restart again. Peers carry the extension unchanged; older readers ignore it.

use super::{Operation, Phase, store};
use crate::error::Result;
use crate::ledger::Ledger;
use dogsled_contract::agents::{RestartMark, RestartPhase};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The key of the extension in the `host` domain.
pub(crate) const EXTENSION: &str = "restarts";
const VERSION: u64 = 1;
/// The portal shows the end of a failed start's output; the ledger keeps all of it.
const OUTPUT_LINES: usize = 20;

/// One pane's restart as its host publishes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Mark {
    pub pane: String,
    /// The Herdr agent name that Pi gets again.
    pub name: String,
    #[serde(flatten)]
    pub mark: RestartMark,
}

impl Operation {
    fn mark(&self) -> Option<Mark> {
        let phase = match self.phase {
            Phase::Requested => RestartPhase::Requested,
            Phase::Quitting => RestartPhase::Quitting,
            Phase::Starting => RestartPhase::Starting,
            Phase::Failed => RestartPhase::Failed,
            Phase::Done | Phase::Abandoned => return None,
        };
        Some(Mark {
            pane: self.pane.clone(),
            name: self.name.clone(),
            mark: RestartMark {
                phase,
                attempts: self.attempts,
                error: self.error.clone(),
                output: self.output.as_deref().map(tail),
                resume: self.resume_command(),
            },
        })
    }
}

/// The last lines of Pi's output that show anything.
fn tail(output: &str) -> String {
    let lines: Vec<&str> = output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    lines[lines.len().saturating_sub(OUTPUT_LINES)..].join("\n")
}

/// The extension value for this host's `host` domain. `probe` is the host's own sample: a
/// failed restart shows only while its pane is listed and runs no agent.
pub(crate) fn publish(ledger: &Ledger, probe: Option<&crate::probe::Probe>) -> Value {
    let away = |pane: &str| {
        probe.is_some_and(|probe| runs_no_agent(&probe.panes, &probe.agent_panes, pane))
    };
    match marks(ledger, away) {
        Ok(panes) => json!({"version": VERSION, "status": "ready", "panes": panes}),
        // Do not export database or path details in a diagnostic.
        Err(_) => json!({"version": VERSION, "status": "unavailable"}),
    }
}

fn runs_no_agent(panes: &[crate::probe::Pane], agents: &[crate::probe::Agent], pane: &str) -> bool {
    panes.iter().any(|listed| listed.pane_id == pane)
        && !agents
            .iter()
            .any(|agent| agent.pane == pane && agent.agent.is_some())
}

fn marks(ledger: &Ledger, away: impl Fn(&str) -> bool) -> Result<Vec<Mark>> {
    let (open, failed) = crate::store::read(ledger, |tx| {
        Ok((store::open(tx)?, store::failed_latest(tx)?))
    })?;
    Ok(open
        .iter()
        .chain(failed.iter().filter(|op| away(&op.pane)))
        .filter_map(Operation::mark)
        .collect())
}

/// The restarts a host published, or `None` when it published none that this reader knows.
pub(crate) fn decode(host: &Value) -> Option<Vec<Mark>> {
    let value = host.get(EXTENSION)?;
    if value.get("version")?.as_u64() != Some(VERSION)
        || value.get("status")?.as_str() != Some("ready")
    {
        return None;
    }
    serde_json::from_value(value.get("panes")?.clone()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::{Agent, Pane};

    /// Whether `pane` runs no agent on a host with panes `w1:p1` and `w1:p2`, where Pi runs
    /// in `agents`.
    fn away(agents: &[&str]) -> impl Fn(&str) -> bool {
        let panes: Vec<Pane> = ["w1:p1", "w1:p2"]
            .into_iter()
            .map(|pane| serde_json::from_value(json!({"pane_id": pane})).unwrap())
            .collect();
        let agents: Vec<Agent> = agents
            .iter()
            .map(|pane| {
                serde_json::from_value(json!({"pane": pane, "agent": "pi", "state": "idle"}))
                    .unwrap()
            })
            .collect();
        move |pane| runs_no_agent(&panes, &agents, pane)
    }

    fn published(ledger: &Ledger, away: impl Fn(&str) -> bool) -> Vec<Mark> {
        let panes = marks(ledger, away).unwrap();
        let value = json!({ EXTENSION: {"version": VERSION, "status": "ready", "panes": panes} });
        decode(&value).unwrap()
    }

    fn failed(ledger: &Ledger, id: &str, pane: &str, created: u64) {
        let mut op = super::super::tests::open(ledger, Phase::Requested);
        crate::store::write(ledger, |tx| {
            tx.execute("DELETE FROM restarts WHERE id = ?1", [&op.id])?;
            Ok(())
        })
        .unwrap();
        op.id = id.into();
        op.pane = pane.into();
        op.created_ms = created;
        op.phase = Phase::Failed;
        op.error = Some("Pi did not start".into());
        op.output = Some(
            (0..30)
                .map(|n| format!("line {n}"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        op.finished_ms = Some(created);
        crate::store::write(ledger, |tx| store::insert(tx, &op)).unwrap();
    }

    #[test]
    fn a_failed_restart_shows_only_while_its_pane_runs_no_agent() {
        let ledger = Ledger::temporary();
        failed(&ledger, "r-old", "w1:p1", 1);
        failed(&ledger, "r-new", "w1:p1", 2);
        failed(&ledger, "r-other", "w1:p2", 3);
        let marks = published(&ledger, away(&["w1:p2"]));
        // Only the pane's newest restart counts, and a pane that runs Pi again shows none.
        assert_eq!(marks.len(), 1);
        let mark = &marks[0];
        assert_eq!(mark.pane, "w1:p1");
        assert_eq!(mark.mark.phase, RestartPhase::Failed);
        assert_eq!(mark.mark.error.as_deref(), Some("Pi did not start"));
        let output = mark.mark.output.as_deref().unwrap();
        assert_eq!(output.lines().count(), OUTPUT_LINES);
        assert!(output.ends_with("line 29"));
        assert!(mark.mark.resume.starts_with("pi --session "));
        // Without its own sample, the host cannot tell that the pane runs no agent.
        let unsampled = decode(&json!({ EXTENSION: publish(&ledger, None) })).unwrap();
        assert_eq!(unsampled, Vec::<Mark>::new());
    }

    #[test]
    fn an_open_restart_shows_while_pi_still_runs() {
        let ledger = Ledger::temporary();
        super::super::tests::open(&ledger, Phase::Quitting);
        let marks = published(&ledger, away(&["w1:p1"]));
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].mark.phase, RestartPhase::Quitting);
        assert_eq!(marks[0].name, "lead");
    }
}
