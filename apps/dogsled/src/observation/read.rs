//! Reader-only selection from one immutable publication. No observation capabilities.

use super::{Gap, Published, project::View};
use crate::error::{Error, Result};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::BTreeMap;

/// The views that each reader function below reads. A caller selects what it reads, so
/// its reply does not grow with the rest of the publication.
pub(crate) const BOARD: [&str; 3] = ["board", "boards", "empty_board"];
pub(crate) const SIDEBAR: [&str; 2] = ["sidebars", "empty_sidebar"];
pub(crate) const FINDINGS: [&str; 1] = ["findings"];
pub(crate) const JOB_HISTORY: [&str; 2] = ["job_history", "empty_job_history"];
pub(crate) const INVENTORY: [&str; 3] = ["inventories", "inventory", "empty_inventory"];
pub(crate) const HOSTS: [&str; 4] = ["hosts", "jobs", "handoffs", "holds"];
pub(crate) const STATUS: [&str; 5] = ["status", "hosts", "jobs", "handoffs", "holds"];

fn missing(domain: &str) -> Error {
    Error::Invalid(format!(
        "observation unavailable: {domain} was not published"
    ))
}

/// One gap as a reader shows it.
pub(crate) fn describe(gap: &Gap) -> String {
    format!("{}: {:?}: {}", gap.domain, gap.availability, gap.detail)
}

/// A one-shot command reports the gaps of the publication it printed on stderr, once each.
/// Selection stays silent: a full-screen reader such as the sidebar owns its terminal and
/// shows gaps in its own layout, and a stray stderr line would draw over it.
pub(crate) fn report(published: &Published, domain: Option<&str>) {
    let lines: std::collections::BTreeSet<_> = published
        .gaps
        .iter()
        .filter(|gap| domain.is_none_or(|domain| gap.domain == domain))
        .map(describe)
        .collect();
    for line in lines {
        eprintln!("observation gap: {line}");
    }
}

pub(crate) fn projected<T: DeserializeOwned>(
    published: &Published,
    domain: &str,
) -> Result<View<T>> {
    Ok(View::deserialize(
        published.views.get(domain).ok_or_else(|| missing(domain))?,
    )?)
}

pub(crate) fn view<T: DeserializeOwned>(published: &Published, domain: &str) -> Result<T> {
    let value = projected(published, domain)?;
    value.data.ok_or_else(|| {
        if value.gaps.is_empty() {
            missing(domain)
        } else {
            Error::Invalid(format!(
                "observation unavailable: {domain}; gaps: {}",
                value
                    .gaps
                    .iter()
                    .map(describe)
                    .collect::<Vec<_>>()
                    .join("; ")
            ))
        }
    })
}

/// The host reports with their history. The hosts view has the facts that change with every
/// sample; jobs, handoffs and holds have their own views, so they keep their bytes until
/// they change. Each job names its host.
pub(crate) fn hosts(published: &Published) -> Result<Vec<crate::hosts::HostReport>> {
    let mut reports: Vec<crate::hosts::HostReport> = view(published, "hosts")?;
    let mut jobs = BTreeMap::<String, Vec<crate::jobs::Job>>::new();
    for job in view::<Vec<crate::jobs::Job>>(published, "jobs")? {
        jobs.entry(job.host.clone()).or_default().push(job);
    }
    let mut handoffs: BTreeMap<String, Vec<crate::done::Mark>> = view(published, "handoffs")?;
    let mut holds: BTreeMap<String, Vec<crate::holds::Hold>> = view(published, "holds")?;
    for report in &mut reports {
        let id = &report.host.id;
        report.jobs = jobs.remove(id).unwrap_or_default();
        report.handoffs = handoffs.remove(id).unwrap_or_default();
        report.holds = holds.remove(id).unwrap_or_default();
    }
    Ok(reports)
}

/// The fleet status: the status view with the host reports of the hosts views.
pub(crate) fn status(published: &Published) -> Result<crate::commands::Status> {
    let mut status: crate::commands::Status = view(published, "status")?;
    status.hosts = hosts(published)?;
    Ok(status)
}

pub(crate) fn local<T: DeserializeOwned>(published: &Published, domain: &str) -> Result<T> {
    Ok(serde_json::from_value(
        published
            .local
            .get(domain)
            .ok_or_else(|| missing(domain))?
            .clone(),
    )?)
}

fn owned<T: DeserializeOwned>(
    published: &Published,
    domain: &str,
    owner: Option<&str>,
    all: &str,
    empty: &str,
) -> Result<T> {
    let Some(owner) = owner else {
        return view(published, all);
    };
    let owners: std::collections::BTreeMap<String, Option<Value>> = view(published, domain)?;
    match owners.get(owner) {
        Some(Some(value)) => Ok(serde_json::from_value(value.clone())?),
        Some(None) => Err(missing(domain)),
        None => view(published, empty),
    }
}

pub(crate) fn board(published: &Published, owner: Option<&str>) -> Result<crate::board::Board> {
    owned(published, "boards", owner, "board", "empty_board")
}

pub(crate) fn sidebar(published: &Published, owner: &str) -> Result<crate::sidebar::model::Data> {
    owned(
        published,
        "sidebars",
        Some(owner),
        "empty_sidebar",
        "empty_sidebar",
    )
}

pub(crate) fn findings(published: &Published, owner: &str) -> Result<crate::gate::Findings> {
    let mut findings: std::collections::BTreeMap<String, crate::gate::Findings> =
        view(published, "findings")?;
    Ok(findings.remove(owner).unwrap_or_default())
}

/// The owner's jobs, finished ones included, with the host identities that label them.
pub(crate) fn job_history(published: &Published, owner: &str) -> Result<Value> {
    owned(
        published,
        "job_history",
        Some(owner),
        "empty_job_history",
        "empty_job_history",
    )
}

pub(crate) fn inventory(published: &Published, owner: Option<&str>) -> Result<Value> {
    owned(
        published,
        "inventories",
        owner,
        "inventory",
        "empty_inventory",
    )
}
