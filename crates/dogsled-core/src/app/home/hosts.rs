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
    Check, CheckState, Event, HostCheck, HostDetails, HostMeter, HostStatus, Model, Reading,
    project,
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

pub(super) fn meters(board: &BoardView, paused: bool) -> Vec<HostMeter> {
    board
        .hosts
        .iter()
        .map(|host| HostMeter {
            id: id(host).to_owned(),
            label: host.label.clone(),
            reading: reading(host),
            status: if paused {
                HostStatus::Paused
            } else if host.reachable {
                HostStatus::Live
            } else {
                HostStatus::Delayed
            },
        })
        .collect()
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
    let check = (id(host) != "local").then(|| {
        let state = model
            .home
            .checks
            .get(wanted)
            .map(|check| check.state.clone())
            .unwrap_or_default();
        HostCheck {
            enabled: eligible(model, wanted),
            state,
        }
    });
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
        check,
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

/// "Check now": one request for a current, published peer, unless one is pending.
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
            credential: model.session.credential(),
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
    wanted != "local"
        && publications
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

/// The answer of a check, for the current identity and the newest request of that host. A
/// 401 or 403 ends the identity only for the credential that is current now: a refresh may
/// have replaced the one that the request carried.
pub(super) fn finished(
    model: &mut Model,
    identity: u64,
    request: u64,
    wanted: &str,
    outcome: Result<RetryToken, RequestFailure<NoError>>,
) -> Command<Effect, AppEvent> {
    let current = model.session.credential();
    let home = &mut model.home;
    let fenced = identity == home.identity;
    let Some(check) = home
        .checks
        .get_mut(wanted)
        .filter(|check| fenced && check.request == request)
    else {
        return Command::done();
    };
    let failure = match outcome {
        // The acknowledgment is not a health result: the meter waits for the live feed.
        Ok(_) => None,
        Err(failure @ (RequestFailure::SignedOut { .. } | RequestFailure::Denied { .. })) => {
            if check.credential == current {
                return session::refused(model, failure);
            }
            // A superseded credential's refusal says nothing of the peer: settle, no replay.
            check.state = CheckState::Idle;
            project(model);
            return render();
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
