//! Host meters, the open host's details, and the peer check.
//!
//! "Check now" and a peer's retry are one command, `RetryHost`. Its 202 acknowledges the
//! request: the host's health still comes only from the live feed, so a check never changes
//! a meter, and nothing replays it.

use crux_core::Command;
use dogsled_contract::{
    BoardView, HostView, NoError,
    endpoints::{HostPath, RetryHost, RetryToken},
};

use super::{
    Check, CheckState, Event, FleetCapacity, HostCheck, HostDetails, HostFacts, HostMeter,
    HostStatus, Model, Reading, project,
};
use crate::{
    api_request,
    app::{Effect, Event as AppEvent, render, session},
    live::Freshness,
    messages,
    region::RequestError,
    request_failure::RequestFailure,
};

/// The longest host reason or diagnostic that the details show, in characters.
const DETAIL_CHARS: usize = 160;

/// A meter's ID: the stable host ID, or the label when the host has none.
fn id(host: &HostView) -> &str {
    host.host_id.as_deref().unwrap_or(&host.label)
}

fn host<'a>(board: &'a BoardView, wanted: &str) -> Option<&'a HostView> {
    board.hosts.iter().find(|host| id(host) == wanted)
}

/// Whether the board lists the host of meter `wanted`.
pub(super) fn listed(board: &BoardView, wanted: &str) -> bool {
    host(board, wanted).is_some()
}

/// The portal published a status, or the connection was lost.
const fn paused(portal: &Freshness) -> bool {
    matches!(portal, Freshness::Stale(_) | Freshness::Unavailable(_))
}

pub(super) fn meters(model: &Model) -> Vec<HostMeter> {
    let p = &model.live.publications;
    let counts = super::navigation::host_counts(model);
    p.board()
        .into_iter()
        .flat_map(|b| &b.hosts)
        .map(|host| {
            let delayed = paused(&p.lanes.portal);
            HostMeter {
                id: id(host).to_owned(),
                label: host.label.clone(),
                reading: reading(host),
                status: if delayed {
                    HostStatus::Paused
                } else if host.reachable {
                    HostStatus::Live
                } else {
                    HostStatus::Delayed
                },
                facts: Some(facts(
                    model,
                    host,
                    counts
                        .as_ref()
                        .map(|counts| counts.get(host.label.as_str()).copied().unwrap_or_default()),
                )),
                check: Some(control(model, id(host))),
            }
        })
        .collect()
}

fn facts(model: &Model, host: &HostView, counts: Option<(u32, u32)>) -> HostFacts {
    let sampled = host
        .sampled_ms
        .zip(model.home.now_ms)
        .map(|(sample, now)| sample_age(now.saturating_sub(sample)));
    let memory = host.memory_used_percent.filter(|p| p.is_finite());
    let disk = host.disk_free_percent.filter(|p| p.is_finite());
    let resources = memory
        .map(|p| format!("Memory {p:.0}%"))
        .into_iter()
        .chain(disk.map(|p| format!("Disk {p:.1}% free")))
        .collect::<Vec<_>>();
    let counts_label = counts.map(|(leads, workers)| {
        format!(
            "{leads} {} · {workers} {}",
            if leads == 1 { "lead" } else { "leads" },
            if workers == 1 { "worker" } else { "workers" }
        )
    });
    let counts_label = match (counts_label, &sampled) {
        (Some(counts), Some(sample)) => {
            Some(format!("{counts} · sampled {}", sample.to_lowercase()))
        }
        (None, Some(sample)) => Some(format!("Sampled {}", sample.to_lowercase())),
        (counts, None) => counts,
    };
    HostFacts {
        leads: counts.map(|(n, _)| n),
        workers: counts.map(|(_, n)| n),
        sampled,
        counts_label,
        memory_used_percent: memory,
        disk_free_percent: disk,
        resources_label: (!resources.is_empty()).then(|| resources.join(" · ")),
    }
}

pub(super) fn capacity(model: &Model) -> Option<FleetCapacity> {
    let board = model.live.publications.board()?;
    let (busy, cores) = board
        .hosts
        .iter()
        .filter_map(reading)
        .fold((0., 0u32), |(busy, cores), sample| {
            (busy + sample.busy, cores.saturating_add(sample.cores))
        });
    (cores != 0 && busy.is_finite()).then(|| FleetCapacity {
        busy,
        cores,
        label: format!("{busy:.0} of {cores} cores busy"),
    })
}

fn control(model: &Model, wanted: &str) -> HostCheck {
    HostCheck {
        enabled: eligible(model, wanted),
        state: model
            .home
            .checks
            .get(wanted)
            .map(|check| check.state.clone())
            .unwrap_or_default(),
    }
}

/// Only a finite reading of a host with cores is known. As the legacy meter: the text rounds
/// the busy cores, and the fill is the unrounded share, clamped to 0..100.
fn reading(host: &HostView) -> Option<Reading> {
    let busy = host
        .busy
        .filter(|busy| busy.is_finite() && host.cores != 0)?;
    Some(Reading {
        busy,
        cores: host.cores,
        value: format!("{busy:.0}/{}", host.cores),
        percent: (100.0 * busy / f64::from(host.cores)).clamp(0.0, 100.0),
    })
}

/// The details of the host that the shell opened, if it is still on the board.
pub(super) fn details(model: &Model) -> Option<HostDetails> {
    let wanted = model.home.detail_host.as_deref()?;
    let publications = &model.live.publications;
    let board = publications.board()?;
    let host = host(board, wanted)?;
    let paused = paused(&publications.lanes.portal);
    let delayed = paused || !host.reachable;
    let now = model.home.now_ms;
    let mut details: Vec<String> = host.reason.iter().map(|reason| bounded(reason)).collect();
    let ownership = format!("ownership:{}", id(host));
    let snapshot = publications.snapshot.as_deref();
    details.extend(
        snapshot
            .iter()
            .flat_map(|snapshot| &snapshot.gaps)
            .filter(|gap| gap.domain == ownership)
            .map(|gap| bounded(&gap.detail)),
    );
    if publications
        .inbox
        .iter()
        .flat_map(|inbox| &inbox.gaps)
        .any(|gap| gap.host == host.label)
    {
        details.push("Inbox: items on this host could not be read.".to_owned());
    }
    Some(HostDetails {
        id: wanted.to_owned(),
        state: if paused {
            "Live updates paused"
        } else if delayed {
            "Updates delayed"
        } else {
            "Live"
        }
        .to_owned(),
        sampled: host
            .sampled_ms
            .zip(now)
            .map(|(sampled, now)| sample_age(now.saturating_sub(sampled))),
        next_check: host
            .retry_ms
            .filter(|_| !paused && !host.reachable)
            .zip(now)
            .map(
                |(retry, now)| match retry.saturating_sub(now).div_ceil(1000) {
                    0 => "Due now".to_owned(),
                    seconds => format!("In {seconds}s"),
                },
            ),
        stale_warning: delayed
            .then(|| "Readings are last known. Some work may be out of date.".to_owned()),
        details,
        check: Some(control(model, wanted)),
    })
}

fn bounded(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    let mut bounded: String = line.chars().take(DETAIL_CHARS).collect();
    if line.chars().nth(DETAIL_CHARS).is_some() {
        bounded.push('…');
    }
    bounded
}

/// "Just now", then whole seconds, minutes and hours.
fn sample_age(ms: u64) -> String {
    match ms / 1000 {
        0 => "Just now".to_owned(),
        seconds @ 1..60 => format!("{seconds}s ago"),
        seconds @ 60..3600 => format!("{}m ago", seconds / 60),
        seconds => format!("{}h ago", seconds / 3600),
    }
}

/// "Check now": one request for a current, published host, unless one is pending.
pub(super) fn check(model: &mut Model, wanted: String) -> Command<Effect, AppEvent> {
    if !eligible(model, &wanted) {
        return Command::done();
    }
    let home = &mut model.home;
    home.requests = home.requests.wrapping_add(1);
    let request = home.requests;
    let identity = home.identity;
    home.checks.insert(
        wanted.clone(),
        Check {
            request,
            state: CheckState::Requesting,
        },
    );
    project(model);
    let path = HostPath {
        host: wanted.clone(),
    };
    api_request::portal_command::<RetryHost, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path,
        &(),
        move |result| {
            AppEvent::Home(Event::CheckFinished {
                identity,
                request,
                id: wanted,
                outcome: Box::new(result),
            })
        },
    )
    .and(render())
}

/// A check may go to a published peer of a current board, while the portal is live and no
/// check of that peer is pending.
fn eligible(model: &Model, wanted: &str) -> bool {
    let publications = &model.live.publications;
    publications
        .board()
        .is_some_and(|board| host(board, wanted).is_some())
        && !paused(&publications.lanes.portal)
        && publications.lanes.board == Freshness::Current
        && model
            .home
            .checks
            .get(wanted)
            .is_none_or(|check| check.state != CheckState::Requesting)
}

/// Why a check failed, in the core's words. The reply body is never read.
fn check_failed(label: &str, failure: &RequestFailure<NoError>) -> RequestError {
    let title = format!("Could not check {label}");
    match failure {
        RequestFailure::Transport { .. } => RequestError::Offline {
            view: messages::error(&title, "Check your connection and try again.", None),
        },
        RequestFailure::Malformed { .. } => RequestError::InvalidReply {
            view: messages::error(&title, "The service returned an unreadable response.", None),
        },
        _ => RequestError::Unavailable {
            view: messages::error(
                &title,
                "The peer observer is unavailable or does not know this host.",
                None,
            ),
            message: String::new(),
        },
    }
}

/// Only the newest check of the current identity can settle or refuse access.
pub(super) fn finished(
    model: &mut Model,
    identity: u64,
    request: u64,
    wanted: &str,
    outcome: Result<RetryToken, RequestFailure<NoError>>,
) -> Command<Effect, AppEvent> {
    if identity != model.home.identity
        || model
            .home
            .checks
            .get(wanted)
            .is_none_or(|check| check.request != request)
    {
        return Command::done();
    }
    let failure = match outcome {
        // The acknowledgment is not a health result: the meter waits for the live feed.
        Ok(_) => None,
        Err(failure @ (RequestFailure::SignedOut { .. } | RequestFailure::Denied { .. })) => {
            return session::refused(model, failure);
        }
        Err(failure) => Some(failure),
    };
    let label = model
        .live
        .publications
        .board()
        .and_then(|board| host(board, wanted))
        .map_or(wanted, |host| host.label.as_str());
    let state = failure.map_or(CheckState::Requested, |failure| {
        CheckState::Failed(check_failed(label, &failure))
    });
    if let Some(check) = model.home.checks.get_mut(wanted) {
        check.state = state;
    }
    project(model);
    render()
}
