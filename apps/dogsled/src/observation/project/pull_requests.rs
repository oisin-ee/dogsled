//! Pull-request views are merged from the local cache and held host extensions.

use super::super::{Availability, Gap, PeerSource};
use crate::hosts::{HostReport, LOCAL};
use dogsled_contract::lead_work::PullRequestIndex;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

use super::super::pull_requests::DOMAIN;

pub(in crate::observation) type PeerPullRequests = BTreeMap<String, Arc<HostPullRequests>>;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "index", rename_all = "snake_case")]
pub(in crate::observation) enum HostPullRequests {
    Ready(PullRequestIndex),
    #[default]
    Unavailable,
    TooLarge,
}

fn extend(
    merged: &mut Option<PullRequestIndex>,
    index: &PullRequestIndex,
    host: &str,
    gaps: &mut Vec<Gap>,
) {
    for repo in &index.repositories {
        if repo.availability != Availability::Available {
            gaps.push(Gap {
                domain: format!("{DOMAIN}:{host}/{}", repo.repository),
                availability: repo.availability.clone(),
                detail: repo
                    .error
                    .clone()
                    .unwrap_or_else(|| "pull requests not fetched yet".into()),
            });
        }
    }
    merged
        .get_or_insert_default()
        .repositories
        .extend(index.repositories.iter().cloned());
}

pub(super) fn merge(
    local: &HostPullRequests,
    reports: &[HostReport],
    sources: &BTreeMap<String, PeerSource>,
    peers: &PeerPullRequests,
    gaps: &mut Vec<Gap>,
) -> Option<PullRequestIndex> {
    let mut merged = None;
    if let HostPullRequests::Ready(index) = local {
        extend(&mut merged, index, LOCAL, gaps);
    } else {
        gaps.push(Gap {
            domain: DOMAIN.into(),
            availability: Availability::Unavailable,
            detail: "pull requests unavailable".into(),
        });
    }
    for report in reports.iter().filter(|report| !report.host.is_local()) {
        let host = &report.host;
        let Some(source) = sources.get(&host.id) else {
            continue;
        };
        let (availability, detail) = if !report.reachable {
            (
                Availability::Unavailable,
                report
                    .error
                    .clone()
                    .unwrap_or_else(|| "host unreachable".into()),
            )
        } else if source.availability != Availability::Available {
            (
                source.availability.clone(),
                "pull requests unavailable".into(),
            )
        } else {
            match peers.get(&host.id).map(Arc::as_ref) {
                Some(HostPullRequests::Ready(index)) => {
                    extend(&mut merged, index, &host.label, gaps);
                    continue;
                }
                Some(HostPullRequests::Unavailable) => (
                    Availability::Unavailable,
                    "pull requests unavailable".into(),
                ),
                Some(HostPullRequests::TooLarge) => (
                    Availability::Unavailable,
                    "pull requests too large to export".into(),
                ),
                None => (
                    Availability::Unsupported,
                    format!("upgrade {} to show its pull requests", host.label),
                ),
            }
        };
        gaps.push(Gap {
            domain: format!("{DOMAIN}:{}", host.id),
            availability,
            detail,
        });
    }
    merged
}
