use super::{AgentKey, Model, gap, home::navigation::pull_state};
use crate::app::inventory;
use dogsled_contract::{
    ObservationAvailability as Availability,
    lead_work::{LeadTeam, PullRequestChecks as Checks, PullRequestRow},
};
use facet::Facet;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRow {
    pub url_key: String,
    pub member_id: Option<String>,
    pub number: u64,
    pub title: String,
    pub state: String,
    pub attribution: String,
    pub link: Option<String>,
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pulls {
    pub rows: Vec<PullRow>,
    pub notice: Option<String>,
    /// The notice says that the first read from GitHub is in progress.
    pub reading: bool,
}
type Attributed<'a> = (&'a str, Option<&'a str>);
type Observation<'a> = (&'a PullRequestRow, Option<u64>);
struct Sample<'a> {
    rows: BTreeMap<Attributed<'a>, Observation<'a>>,
    known: bool,
    notice: Option<String>,
    reading: bool,
}
fn sample<'a>(model: &'a Model, target: &AgentKey, lead: Option<&LeadTeam>) -> Sample<'a> {
    let mut sample = Sample {
        rows: BTreeMap::new(),
        known: false,
        notice: None,
        reading: false,
    };
    let reading = "Reading pull requests from GitHub";
    let unavailable = |detail: Option<String>| {
        detail.map_or_else(
            || "Pull requests unavailable.".into(),
            |d| format!("Pull requests unavailable: {d}"),
        )
    };
    let Some(snapshot) = model.live.publications.snapshot.as_ref() else {
        sample.notice = Some(reading.into());
        sample.reading = true;
        return sample;
    };
    let Some((index, lead)) = snapshot.pull_requests.as_ref().zip(lead) else {
        sample.notice = Some(unavailable(gap(model, "pull_requests")));
        return sample;
    };
    let slug =
        inventory(model, target).and_then(|a| a.repository.as_deref()?.strip_prefix("github.com/"));
    let mut first = false;
    let mut incomplete = false;
    let mut fetched = false;
    let mut oldest = None::<u64>;
    for repo in &index.repositories {
        let mut matched = false;
        for row in repo
            .pulls
            .iter()
            .filter(|r| r.lead_id.as_ref() == Some(&lead.lead_id))
        {
            matched = true;
            let entry = sample
                .rows
                .entry((row.url.as_str(), row.member_id.as_deref()))
                .or_insert((row, repo.fetched_ms));
            if repo.fetched_ms > entry.1 {
                *entry = (row, repo.fetched_ms)
            }
        }
        if !matched && !slug.is_some_and(|s| s.eq_ignore_ascii_case(&repo.repository)) {
            continue;
        }
        fetched |= repo.fetched_ms.is_some();
        match (&repo.availability, repo.fetched_ms) {
            (Availability::Available, _) => {}
            (_, Some(ms)) => oldest = Some(oldest.map_or(ms, |p| p.min(ms))),
            (Availability::Unavailable, None) if repo.error.is_none() => first = true,
            _ => incomplete = true,
        }
    }
    let problem = gap(model, "pull_requests").or_else(|| {
        if fetched || first {
            return None;
        }
        snapshot
            .gaps
            .iter()
            .find(|g| {
                g.domain
                    .strip_prefix("pull_requests:")
                    .is_some_and(|h| !h.contains('/'))
            })
            .map(|g| g.detail.clone())
    });
    incomplete |= problem.is_some();
    sample.known = !sample.rows.is_empty() || fetched || !(first || incomplete || oldest.is_some());
    sample.notice = if let Some(ms) = oldest {
        let seconds = model
            .home
            .now_ms
            .unwrap_or(snapshot.published_ms)
            .max(snapshot.published_ms)
            .saturating_sub(ms)
            / 1000;
        let age = match seconds {
            0..60 => format!("{seconds}s"),
            60..3600 => format!("{}m", seconds / 60),
            3600..86400 => format!("{}h", seconds / 3600),
            _ => format!("{}d", seconds / 86400),
        };
        Some(format!(
            "Last read {age} ago. GitHub did not answer; retrying."
        ))
    } else if incomplete {
        Some(unavailable(problem))
    } else if first && !fetched && sample.rows.is_empty() {
        sample.reading = true;
        Some(reading.into())
    } else if first {
        Some("Pull requests are not yet available for all of this lead’s work.".into())
    } else if sample.rows.is_empty() {
        Some("No pull requests yet. The lead opens one when its work is ready.".into())
    } else {
        None
    };
    sample
}
pub(in crate::app) fn count(
    model: &Model,
    target: &AgentKey,
    team: Option<&LeadTeam>,
) -> Option<u64> {
    let sample = sample(model, target, team);
    sample.known.then_some(sample.rows.len() as u64)
}
pub(super) fn view(model: &Model, target: &AgentKey, team: Option<&LeadTeam>) -> Pulls {
    let sample = sample(model, target, team);
    let mut rows: Vec<_> = sample.rows.into_values().map(|(r, _)| r).collect();
    rows.sort_by_key(|r| (r.member_id.is_some(), std::cmp::Reverse(r.number)));
    Pulls {
        rows: rows
            .into_iter()
            .map(|r| {
                let checks = match r.checks {
                    Checks::Expected => "expected",
                    Checks::Pending => "running",
                    Checks::Success => "pass",
                    Checks::Error => "errored",
                    Checks::Failure => "failed",
                    Checks::Unknown => "unknown",
                };
                let member = r.member_id.as_ref().map_or("The lead", |id| {
                    team.and_then(|t| t.members.iter().find(|m| &m.item_id == id))
                        .map_or("Team member", |m| &m.name)
                });
                let mut attribution = format!("{member} · Checks {checks}");
                if let Some(author) = &r.author {
                    attribution.push_str(" · ");
                    attribution.push_str(author);
                }
                PullRow {
                    url_key: r.url.clone(),
                    member_id: r.member_id.clone(),
                    number: r.number,
                    title: r.title.clone(),
                    state: pull_state(r.state).into(),
                    attribution,
                    link: r
                        .url
                        .starts_with("https://github.com/")
                        .then(|| r.url.clone()),
                }
            })
            .collect(),
        notice: sample.notice,
        reading: sample.reading,
    }
}
