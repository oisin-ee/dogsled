//! Owner-side team evidence captured from the ledger, then published without I/O.

use super::super::{Availability, Gap, PeerSource};
use crate::error::Result;
use crate::hosts::{HostReport, LOCAL};
use crate::items::Item;
use crate::lead_history::{self, Member};
use crate::ledger::Ledger;
use dogsled_contract::{
    agents::AgentAddress,
    lead_work::{LeadTeam, TeamMember, TeamMemberKind as Kind, TeamMemberState as State},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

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

pub(super) fn merge(
    local: &HostLeadTeams,
    reports: &[HostReport],
    sources: &BTreeMap<String, PeerSource>,
    peers: &BTreeMap<String, Arc<HostLeadTeams>>,
    gaps: &mut Vec<Gap>,
) -> Option<Vec<LeadTeam>> {
    let mut merged = None;
    let mut total_unattributed = 0;
    let mut append = |value: &HostLeadTeams, host: &str| {
        if let HostLeadTeams::Ready {
            teams,
            unattributed,
        } = value
        {
            total_unattributed += unattributed;
            let out: &mut Vec<_> = merged.get_or_insert_default();
            out.extend(teams.iter().cloned().map(|mut team| {
                team.host = host.into();
                if let Some(address) = &mut team.address {
                    address.host = host.into();
                }
                for member in &mut team.members {
                    if let Some(address) = &mut member.address {
                        if address.host == LOCAL {
                            address.host = host.into();
                        } else if let Some(report) = reports.iter().find(|report| {
                            report.host.id == address.host && live_pane(report, &address.pane)
                        }) {
                            address.host.clone_from(&report.host.label);
                        } else {
                            member.address = None;
                        }
                    }
                }
                team
            }));
        }
    };
    append(local, LOCAL);
    for report in reports.iter().filter(|report| !report.host.is_local()) {
        let host = &report.host;
        let Some(source) = sources.get(&host.id) else {
            continue;
        };
        let (availability, detail) = if !report.reachable {
            (Availability::Unavailable, "host unreachable".into())
        } else if source.availability != Availability::Available {
            (source.availability.clone(), "lead teams unavailable".into())
        } else {
            match peers.get(&host.id).map(Arc::as_ref) {
                Some(ready @ HostLeadTeams::Ready { .. }) => {
                    append(ready, &host.label);
                    continue;
                }
                Some(HostLeadTeams::TooLarge) => (
                    Availability::Unavailable,
                    "lead teams too large to export".into(),
                ),
                Some(HostLeadTeams::Unavailable) => {
                    (Availability::Unavailable, "lead teams unavailable".into())
                }
                None => (
                    Availability::Unsupported,
                    format!("upgrade {} to show its lead teams", host.label),
                ),
            }
        };
        gaps.push(Gap {
            domain: format!("{DOMAIN}:{}", host.id),
            availability,
            detail,
        });
    }
    if total_unattributed > 0 {
        gaps.push(Gap {
            domain: DOMAIN.into(),
            availability: Availability::Unavailable,
            detail: format!("{total_unattributed} workers or jobs have no provable lead"),
        });
    }
    merged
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
    let agents = hosts
        .iter()
        .find(|report| report.host.is_local() && report.reachable && report.service == "up")
        .and_then(|report| report.probe.as_ref())
        .map_or(&[][..], |probe| probe.agent_panes.as_slice());
    for lead in crate::lead_store::list(ledger)? {
        let mut rows = lead_history::team(ledger, &lead.id)?;
        if let Some(current) = currently_attributed.remove(&lead.id) {
            rows.extend(current);
            rows.sort_by(|a, b| {
                (a.created_ms, &a.item_id, &a.kind).cmp(&(b.created_ms, &b.item_id, &b.kind))
            });
        }
        let address = agents
            .iter()
            .find(|agent| crate::leads::matches_agent(&lead, agent))
            .map(|agent| AgentAddress::local(agent.pane.clone()));
        teams.push(LeadTeam {
            host: LOCAL.into(),
            pane: lead.pane,
            address,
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
    // Receipts can outlive their original root record. Keep them visible as facts,
    // but do not invent a pane to route to when the record is absent.
    let receipt_only = crate::store::read(ledger, |tx| {
        let mut query = tx.prepare_cached(
            "SELECT receipt.lead_id FROM lead_receipts AS receipt
             WHERE NOT EXISTS (SELECT 1 FROM leads WHERE id = receipt.lead_id)
             GROUP BY receipt.lead_id ORDER BY max(receipt.recorded_ms) DESC, receipt.lead_id",
        )?;
        Ok(query
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    for lead_id in receipt_only {
        teams.push(LeadTeam {
            host: LOCAL.into(),
            pane: None,
            address: None,
            members: Vec::new(),
            receipts: crate::lead_receipts::list(ledger, &lead_id)?,
            lead_id,
        });
    }
    Ok(HostLeadTeams::Ready {
        teams,
        unattributed,
    })
}

fn live_pane(report: &HostReport, pane: &str) -> bool {
    report.reachable
        && report.service == "up"
        && report
            .probe
            .as_ref()
            .is_some_and(|probe| probe.panes.iter().any(|row| row.pane_id == pane))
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
            // Foreign addresses still require the execution host's live pane in compose.
            (item.host != LOCAL
                || hosts
                    .iter()
                    .any(|report| report.host.is_local() && live_pane(report, &item.pane)))
            .then(|| AgentAddress {
                host: item.host.clone(),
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
        profile_role: item.filter(|_| row.kind != "job").and_then(|item| {
            use dogsled_contract::lead_work::WorkerProfileRole;
            Some(match item.profile.as_deref()? {
                "writer" => WorkerProfileRole::Writer,
                "reviewer" => WorkerProfileRole::Reviewer,
                "scout" => WorkerProfileRole::Scout,
                "architect" => WorkerProfileRole::Architect,
                _ => return None,
            })
        }),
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
