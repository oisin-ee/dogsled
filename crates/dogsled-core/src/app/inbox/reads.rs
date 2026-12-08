//! The reads that the demand needs, issued only when their key changes, and the generation.

use crux_core::Command;
use dogsled_contract::{
    NoError,
    agents::{BlockedPrompt, DetailSession, Screen},
    endpoints::{AgentPath, GetAgentScreen, HostPath, ListHostQuestions},
    inbox::InboxKind,
    questions::{Pending, PendingList},
};

use super::{
    AgentKey, Effect, Entrance, Event, Fence, Model, QuestionKey, prompt, render,
    resolve::{self, Resolved, Wanted},
    writes::refusal,
};
use crate::{
    api_request,
    app::{Event as AppEvent, session},
    messages,
    region::{Refresh, RequestError, Submission},
    request_failure::RequestFailure,
};

/// The key of a list read: a new key reads again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ListKey {
    pub(super) host: String,
    pub(super) pane: Option<String>,
    question: Option<String>,
    pub(super) window: u64,
    /// The detail session of the pane, as the selection holds it. Unknown is `None`; it is
    /// part of the key, so a confirmation of one session is not another's.
    pub(super) session: Option<DetailSession>,
    /// The sorted `(item ID, revision)` set of the wanted questions.
    pub(super) items: Vec<(String, u64)>,
    pub(super) retry: u64,
    pub(super) settled: u64,
}

/// The last question list of one host.
pub(super) struct List {
    pub(super) key: ListKey,
    /// The read in flight: its request and its credential.
    pub(super) request: Option<(u64, u64)>,
    /// The last list that a read returned, current or retained.
    pub(super) pending: Option<Vec<Pending>>,
    /// The list is the reply of the current key.
    pub(super) confirmed: bool,
    pub(super) error: Option<RequestError>,
}

/// What a write intent's generation stands for: the detail, its current detail session, the
/// shown prompt, and whether it may write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Marker {
    detail: Resolved,
    session: Option<String>,
    question: Option<QuestionKey>,
    form: bool,
    prompt: bool,
    blocked: Option<BlockedPrompt>,
    /// A retry belongs to exactly one failed attempt. Issuing its replacement retires it.
    failed_read: bool,
}

/// Prepare the shared read window and the question list before pending selection.
pub(crate) fn sync_reads(model: &mut Model) -> Command<Effect, AppEvent> {
    if model.session.entrance != Entrance::Portal {
        return Command::done();
    }
    sync_window(model);
    sync_list(model)
}

/// After each event: issue the reads whose key changed, and move the generation when the
/// detail or its writability changed.
pub(crate) fn sync(model: &mut Model) -> Command<Effect, AppEvent> {
    if model.session.entrance != Entrance::Portal {
        return Command::done();
    }
    let target = model.live.selection().map(AgentKey::from);
    let blocked = target
        .as_ref()
        .is_some_and(|target| resolve::terminal(model, target).blocked);
    model.inbox.prompt.follow(target.as_ref(), blocked);
    let resolved = resolve::resolve(model);
    let screen = sync_screen(model, &resolved);
    prune(model);
    let screen = screen.and(super::media::sync(model));
    let pending = match &resolved {
        Resolved::Question(wanted) => resolve::find(model, wanted),
        _ => None,
    };
    let shown = match &resolved {
        Resolved::Prompt(target) => Some(target.clone()),
        _ => pending.map(|pending| AgentKey {
            host: pending.host.clone(),
            pane: pending.pane.clone(),
        }),
    };
    let marker = Marker {
        session: shown
            .as_ref()
            .and_then(|target| resolve::detail_session(model, target))
            .map(str::to_owned),
        question: pending.map(|pending| QuestionKey {
            host: pending.host.clone(),
            id: pending.id.clone(),
        }),
        form: pending.is_some_and(|pending| resolve::form_writable(model, pending)),
        prompt: matches!(&resolved, Resolved::Prompt(target)
            if model.inbox.screen_writable() && resolve::prompt_writable(model, target)),
        failed_read: failed_read(model, &resolved),
        blocked: match &resolved {
            Resolved::Prompt(target) => resolve::terminal(model, target).prompt,
            _ => None,
        },
        detail: resolved,
    };
    let inbox = &mut model.inbox;
    if inbox.marker.as_ref() == Some(&marker) {
        return screen;
    }
    inbox.marker = Some(marker);
    inbox.generation = inbox.generation.wrapping_add(1);
    screen.and(render())
}

fn list_key(model: &Model, wanted: &Wanted) -> ListKey {
    let mut items: Vec<(String, u64)> = resolve::items(model)
        .iter()
        .filter(|item| {
            item.kind == InboxKind::Question
                && item.host == wanted.host
                && match (&wanted.pane, &wanted.id) {
                    (Some(pane), _) => item.pane == *pane,
                    (None, Some(id)) => item.id == *id,
                    (None, None) => false,
                }
        })
        .map(|item| (item.id.clone(), item.revision))
        .collect();
    items.sort();
    let session = wanted.pane.as_ref().and_then(|pane| {
        let target = AgentKey {
            host: wanted.host.clone(),
            pane: pane.clone(),
        };
        resolve::selected_detail(model, &target).cloned()
    });
    let inbox = &model.inbox;
    ListKey {
        host: wanted.host.clone(),
        pane: wanted.pane.clone(),
        question: wanted.id.clone(),
        window: inbox.window,
        session,
        items,
        retry: inbox.retries,
        settled: inbox.settled,
    }
}

/// The demanded host's read window: it opens again, in a new window, when the host becomes
/// readable after it was not. Every read of the old window is retired.
fn sync_window(model: &mut Model) {
    let readable = model.inbox.demand.target().is_some_and(|(host, _)| {
        if matches!(model.inbox.demand, super::Demand::RecordedReview { .. }) {
            super::super::review::recorded_readable(model, host)
        } else {
            resolve::readable(model, host)
        }
    });
    let inbox = &mut model.inbox;
    if readable && !inbox.readable {
        inbox.window = inbox.window.wrapping_add(1);
    }
    inbox.readable = readable;
}

/// Read the demanded host's list when its key changed, or when a rotation superseded the
/// credential of the read in flight. A delayed host reads nothing: its list is unconfirmed,
/// and it is read again in a new window once the host is readable. A detail session that
/// arrives, changes or leaves is another key: it reads again.
fn sync_list(model: &mut Model) -> Command<Effect, AppEvent> {
    let Some(wanted) = resolve::reading(model) else {
        model.inbox.list = None;
        return Command::done();
    };
    let readable = resolve::readable(model, &wanted.host);
    let key = list_key(model, &wanted);
    let credential = model.session.credential();
    let inbox = &mut model.inbox;
    if inbox
        .list
        .as_ref()
        .is_some_and(|list| list.key.host != key.host)
    {
        inbox.list = None;
    }
    if !readable {
        if let Some(list) = &mut inbox.list {
            list.request = None;
            list.confirmed = false;
            list.error = None;
        }
        return Command::done();
    }
    let current = inbox.list.as_ref().is_some_and(|list| {
        list.key == key
            && list
                .request
                .is_none_or(|(_, sent_with)| sent_with == credential)
    });
    if current {
        return Command::done();
    }
    let request = inbox.next_request();
    let fence = Fence {
        request,
        identity: inbox.identity,
        credential,
    };
    let window = key.window;
    let path = HostPath {
        host: key.host.clone(),
    };
    let pending = inbox.list.take().and_then(|list| list.pending);
    inbox.list = Some(List {
        key,
        request: Some((request, credential)),
        pending,
        confirmed: false,
        error: None,
    });
    api_request::portal_write::<ListHostQuestions, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path,
        &(),
        move |result| {
            AppEvent::Inbox(Event::ListRead {
                fence,
                window,
                result: Box::new(result),
            })
        },
    )
}

/// The reply of the list read in flight, for its identity and window. A gap of the host read
/// is a failure, not an empty list. Each question's host is the host read.
pub(super) fn list_read(
    model: &mut Model,
    fence: Fence,
    window: u64,
    result: Result<PendingList, RequestFailure<NoError>>,
) -> Command<Effect, AppEvent> {
    let current = model.session.credential();
    let inbox = &mut model.inbox;
    let identity = inbox.identity;
    let Some(list) = inbox.list.as_mut().filter(|list| {
        fence.identity == identity
            && fence.credential == current
            && list.request == Some((fence.request, current))
            && list.key.window == window
    }) else {
        return Command::done();
    };
    list.request = None;
    let host = list.key.host.clone();
    match result {
        Ok(reply) if reply.gaps.iter().any(|gap| gap.host == host) => {
            list.confirmed = false;
            list.error = Some(read_failed(&host));
        }
        Ok(reply) => {
            let mut pending = reply.pending;
            for question in &mut pending {
                question.host.clone_from(&host);
            }
            list.pending = Some(pending);
            list.confirmed = true;
            list.error = None;
            forget_closed(model, &host);
        }
        Err(failure) => {
            if let Some(refused) = refusal(&failure) {
                return session::refused(model, refused);
            }
            list.confirmed = false;
            list.error = Some(read_error(failure, "Could not load the question list"));
        }
    }
    render()
}

/// After a confirmed list of `host`: forget the drafts of forms that it no longer holds, and
/// the settled questions that neither it nor the inbox still names.
fn forget_closed(model: &mut Model, host: &str) {
    let items = resolve::published(&model.live);
    let inbox = &mut model.inbox;
    let listed = inbox
        .list
        .as_ref()
        .and_then(|list| list.pending.as_ref())
        .map_or(&[][..], Vec::as_slice);
    inbox.drafts.retain(|form, _| {
        form.host != host
            || listed
                .iter()
                .any(|pending| pending.id == form.id && pending.session == form.session)
    });
    inbox.resolved.retain(|key| {
        key.host != host
            || listed.iter().any(|pending| pending.id == key.id)
            || items
                .iter()
                .any(|item| item.host == key.host && item.id == key.id)
    });
}

fn read_failed(host: &str) -> RequestError {
    RequestError::Unavailable {
        view: messages::error(
            "Could not load the question",
            &format!("The questions on {host} could not be read. Try again."),
            None,
        ),
        message: String::new(),
    }
}

fn read_error(failure: RequestFailure<NoError>, title: &str) -> RequestError {
    let reason = match &failure {
        RequestFailure::Malformed { .. } => "The host returned an unreadable response.",
        RequestFailure::Transport {
            cause: crate::request_failure::TransportCause::Timeout,
        } => "The host did not respond in time.",
        RequestFailure::Transport { .. } => "The connection to the host failed.",
        RequestFailure::NotFound => "The host could not find the requested item.",
        RequestFailure::Unavailable { .. } => "The host could not complete the read.",
        RequestFailure::RateLimited { .. } => "Wait before you try again.",
        _ => "The host refused the read.",
    };
    super::super::owner_error(failure, title, reason, reason, |never| match never {})
}

fn failed_read(model: &Model, resolved: &Resolved) -> bool {
    let inbox = &model.inbox;
    inbox.readable
        && match resolved {
            Resolved::Question(_) => inbox.list.as_ref().is_some_and(|list| {
                list.key.window == inbox.window && list.error.is_some() && list.request.is_none()
            }),
            Resolved::Prompt(_) => matches!(inbox.screen_refresh, Refresh::Failed(_)),
            _ => false,
        }
}

/// The detail generation includes entry to and exit from each failed read. An old
/// control cannot retry a newer attempt, even if it failed on the same target.
pub(super) fn retry(model: &mut Model, generation: u64) -> Command<Effect, AppEvent> {
    let resolved = resolve::resolve(model);
    if generation != model.inbox.generation || !failed_read(model, &resolved) {
        return Command::done();
    }
    let inbox = &mut model.inbox;
    match resolved {
        Resolved::Question(_) => inbox.retries = inbox.retries.wrapping_add(1),
        Resolved::Prompt(_) => inbox.prompt.trigger = inbox.prompt.trigger.wrapping_add(1),
        _ => return Command::done(),
    }
    render()
}

/// The key of the screen that the shown prompt wants now: its target, read window, current
/// detail session and trigger. None while no prompt is shown, its session is not current, no
/// event asked for its screen, or its host cannot be read.
fn screen_key(model: &Model, resolved: &Resolved) -> Option<prompt::ScreenKey> {
    let Resolved::Prompt(target) = resolved else {
        return None;
    };
    let session = resolve::detail_session(model, target)?;
    let inbox = &model.inbox;
    let open = inbox.prompt.due()
        && inbox.prompt.target.as_ref() == Some(target)
        && inbox.readable
        && resolve::admitted(model)
        && resolve::reachable(model, &target.host);
    open.then(|| prompt::ScreenKey {
        target: target.clone(),
        window: inbox.window,
        session: session.to_owned(),
        trigger: inbox.prompt.trigger,
    })
}

/// Read the shown prompt's screen when an event of its current detail session asks for it,
/// while its host is readable. When the window closes, the read in flight is retired: its
/// late reply, a refusal included, changes nothing.
fn sync_screen(model: &mut Model, resolved: &Resolved) -> Command<Effect, AppEvent> {
    let Some(key) = screen_key(model, resolved) else {
        model.inbox.prompt.issued = None;
        model.inbox.screen_refresh = Refresh::Idle;
        return Command::done();
    };
    let credential = model.session.credential();
    let inbox = &mut model.inbox;
    if inbox.prompt.issued.as_ref().is_some_and(|issued| {
        issued.key == key
            && issued
                .request
                .is_none_or(|(_, sent_with)| sent_with == credential)
    }) {
        return Command::done();
    }
    let request = inbox.next_request();
    let fence = Fence {
        request,
        identity: inbox.identity,
        credential,
    };
    let window = key.window;
    let target = key.target.clone();
    let refresh = inbox
        .prompt
        .screen
        .as_ref()
        .is_some_and(|s| s.target == target && s.session == key.session)
        || (inbox.screen_refresh != Refresh::Idle
            && inbox
                .prompt
                .issued
                .as_ref()
                .is_some_and(|i| i.key.target == target && i.key.session == key.session));
    inbox.screen_refresh = if refresh {
        Refresh::Refreshing
    } else {
        Refresh::Idle
    };
    inbox.prompt.issued = Some(prompt::Issued {
        key,
        request: Some((request, credential)),
    });
    let path = AgentPath {
        host: target.host.clone(),
        pane: target.pane.clone(),
    };
    api_request::portal_write::<GetAgentScreen, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path,
        &(),
        move |result| {
            AppEvent::Inbox(Event::ScreenRead {
                fence,
                target,
                window,
                result: Box::new(result),
            })
        },
    )
}

/// The reply of the screen read in flight. It is used only while the screen key that it was
/// sent for is still current and it was sent with the current credential. Only the target's
/// pane, in the session that the read was keyed by, is shown.
pub(super) fn screen_read(
    model: &mut Model,
    fence: Fence,
    target: &AgentKey,
    window: u64,
    result: Result<Screen, RequestFailure<NoError>>,
) -> Command<Effect, AppEvent> {
    let current = model.session.credential();
    let wanted = screen_key(model, &resolve::resolve(model));
    let inbox = &mut model.inbox;
    let identity = inbox.identity;
    let Some(issued) = inbox.prompt.issued.as_mut().filter(|issued| {
        fence.identity == identity
            && fence.credential == current
            && issued
                .request
                .is_some_and(|(request, _)| request == fence.request)
            && issued.key.target == *target
            && issued.key.window == window
            && wanted.as_ref() == Some(&issued.key)
    }) else {
        return Command::done();
    };
    issued.request = None;
    let session = issued.key.session.clone();
    match result {
        Ok(screen) if screen.pane == target.pane && screen.session == session => {
            inbox.screen_refresh = Refresh::Idle;
            inbox.prompt.screen = Some(prompt::Shown {
                target: target.clone(),
                session,
                text: screen.text,
            });
        }
        Ok(_) => {
            inbox.screen_refresh = Refresh::Failed(RequestError::InvalidReply {
                view: messages::error(
                    "Could not load the agent screen",
                    "The screen did not match this agent session.",
                    None,
                ),
            });
        }
        Err(failure) => {
            if let Some(refused) = refusal(&failure) {
                return session::refused(model, refused);
            }
            inbox.screen_refresh =
                Refresh::Failed(read_error(failure, "Could not load the agent screen"));
        }
    }
    render()
}

/// Forget the inline key feedback of targets that no longer have a prompt item, unless it
/// is in flight; the reply drafts and the panel key of agents that the inventory no longer
/// lists; and those of another session of the selected agent, once its current one is known.
fn prune(model: &mut Model) {
    let items = resolve::published(&model.live);
    let agents = model.live.publications.agents.as_deref();
    let current = model
        .live
        .selection()
        .map(AgentKey::from)
        .and_then(|target| super::writes::instance(model, &target));
    let inbox = &mut model.inbox;
    let replaced = |instance: &prompt::Instance| {
        current.as_ref().is_some_and(|current| {
            current.target == instance.target && current.session != instance.session
        })
    };
    inbox
        .prompt
        .replies
        .retain(|instance, _| !replaced(instance));
    if inbox
        .prompt
        .reply_failure
        .as_ref()
        .is_some_and(|(instance, _)| replaced(instance))
    {
        inbox.prompt.reply_failure = None;
    }
    if inbox
        .prompt
        .key
        .as_ref()
        .is_some_and(|write| write.state != Submission::Pending && replaced(&write.instance))
    {
        inbox.prompt.key = None;
    }
    inbox.keys.retain(|target, write| {
        write.state == Submission::Pending
            || items.iter().any(|item| {
                item.kind == InboxKind::Prompt
                    && item.host == target.host
                    && item.pane == target.pane
            })
            || inbox.prompt.target.as_ref() == Some(target)
    });
    if let Some(agents) = agents {
        inbox.prompt.replies.retain(|instance, _| {
            agents.iter().any(|agent| {
                agent.host == instance.target.host && agent.pane == instance.target.pane
            })
        });
    }
}
