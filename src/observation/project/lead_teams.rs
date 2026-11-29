//! Owner-side team evidence captured from the ledger, then published without I/O.

use crate::error::Result;
use crate::hosts::{HostReport, LOCAL};
use crate::items::Item;
use crate::lead_history::{self, Member};
use crate::ledger::Ledger;
use portal_types::{
    agents::AgentAddress,
    lead_work::{LeadTeam, TeamMember, TeamMemberKind as Kind, TeamMemberState as State},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(in crate::observation) const DOMAIN: &str = "lead_teams";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "data", rename_all = "snake_case")]
pub(in crate::observation) enum HostLeadTeams {
    Ready {
        teams: Vec<LeadTeam>,
        unattributed: usize,
    },
    #[default]
    Unavailable,
    TooLarge,
}

impl HostLeadTeams {
    pub(super) fn teams(&self) -> &[LeadTeam] {
        match self {
            Self::Ready { teams, .. } => teams,
            _ => &[],
        }
    }
}

pub(in crate::observation) fn capture(
    ledger: &Ledger,
    hosts: &[HostReport],
) -> Result<HostLeadTeams> {
    let items = crate::items::list(ledger)?;
    let live_leads = lead_history::item_leads(ledger, &items)?;
    let items: BTreeMap<_, _> = items
        .iter()
        .map(|item| ((item.id.as_str(), item.kind.as_str()), item))
        .collect();
    let mut teams = Vec::new();
    let mut currently_attributed = BTreeMap::<_, Vec<_>>::new();
    let mut unattributed = 0;
    for row in lead_history::unattributed(ledger)? {
        if let Some(lead) = live_leads.get(&(row.item_id.clone(), row.kind.clone())) {
            currently_attributed.entry(lead).or_default().push(row);
        } else {
            unattributed += 1;
        }
    }
    for lead in crate::lead_store::list(ledger)? {
        let mut rows = lead_history::team(ledger, &lead.id)?;
        if let Some(current) = currently_attributed.remove(&lead.id) {
            rows.extend(current);
            rows.sort_by(|a, b| {
                (a.created_ms, &a.item_id, &a.kind).cmp(&(b.created_ms, &b.item_id, &b.kind))
            });
        }
        teams.push(LeadTeam {
            receipts: crate::lead_receipts::list(ledger, &lead.id)?,
            lead_id: lead.id,
            members: rows
                .into_iter()
                .map(|row| {
                    let item = items
                        .get(&(row.item_id.as_str(), row.kind.as_str()))
                        .copied();
                    member(row, item, hosts)
                })
                .collect(),
        });
    }
    Ok(HostLeadTeams::Ready {
        teams,
        unattributed,
    })
}

fn member(row: Member, item: Option<&Item>, hosts: &[HostReport]) -> TeamMember {
    let state = if row.dropped_ms.is_some() {
        State::Dropped
    } else if row.job_ended_ms.is_some() {
        State::Ended
    } else if row.closed_ms.is_some() {
        State::Closed
    } else {
        item.map_or(State::Working, |item| {
            crate::board::member_state(item, hosts)
        })
    };
    let address = item
        .filter(|item| item.closed_ms.is_none() && item.dropped_ms.is_none())
        .and_then(|item| {
            let report = hosts.iter().find(|report| {
                report.host.id == item.host && report.service == "up" && report.reachable
            })?;
            let probe = report.probe.as_ref()?;
            probe
                .panes
                .iter()
                .any(|pane| pane.pane_id == item.pane)
                .then(|| AgentAddress {
                    host: if report.host.is_local() {
                        LOCAL.into()
                    } else {
                        report.host.label.clone()
                    },
                    pane: item.pane.clone(),
                })
        });
    TeamMember {
        item_id: row.item_id,
        kind: if row.kind == "job" {
            Kind::Job
        } else {
            Kind::Agent
        },
        address,
        name: item
            .and_then(|item| item.name.clone())
            .or_else(|| row.branch.clone())
            .unwrap_or(row.pane),
        state,
        branch: item
            .and_then(|item| item.branch.as_ref().map(|branch| branch.name.clone()))
            .or(row.branch),
        closed_ms: row.closed_ms,
    }
}
