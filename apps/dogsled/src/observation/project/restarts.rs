//! Each host's restarts, on the agents it lists. A pane whose Pi is away for a restart stays
//! listed as `stopped`, so its owner can follow the restart and retry a failed one.

use super::super::peers::Ownership;
use crate::hosts::HostReport;
use dogsled_contract::agents::AgentView;
use std::collections::BTreeMap;

/// The state of a pane that a restart holds while Pi does not run in it.
pub(crate) const AWAY: &str = "stopped";

/// Mark the agents of every host whose restarts are current at `now`.
pub(super) fn attach(
    agents: &mut Vec<AgentView>,
    reports: &[HostReport],
    ownership: &BTreeMap<String, Ownership>,
    now: u64,
) {
    for report in reports {
        // Another host's restarts are only as current as its report.
        if !report.host.is_local() && !report.fresh(now) {
            continue;
        }
        let Some(marks) = ownership
            .get(&report.host.id)
            .and_then(|owned| owned.restarts.as_deref())
        else {
            continue;
        };
        let host = &report.host.label;
        for mark in marks {
            let listed = agents
                .iter_mut()
                .find(|agent| agent.host == *host && agent.pane == mark.pane);
            match listed {
                Some(agent) => agent.restart = Some(mark.mark.clone()),
                None => agents.push(away(host, mark)),
            }
        }
    }
}

fn away(host: &str, mark: &crate::restart::marks::Mark) -> AgentView {
    AgentView {
        host: host.to_owned(),
        pane: mark.pane.clone(),
        name: Some(mark.name.clone()),
        title: None,
        model: None,
        effort: None,
        branch: None,
        said: None,
        agent: Some("pi".into()),
        state: AWAY.into(),
        cwd: None,
        repository: None,
        blocked: None,
        reply: None,
        launch: None,
        autonomous: None,
        decisions: None,
        ending: None,
        restart: Some(mark.mark.clone()),
    }
}
