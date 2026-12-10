//! The reads that the demand needs, issued only when their key changes, and the generation.

use crux_core::Command;
use dogsled_contract::{
    NoError,
    agents::{BlockedPrompt, Screen},
    endpoints::{AgentPath, GetAgentScreen},
    inbox::InboxKind,
};

use super::{
    AgentKey, Effect, Entrance, Event, Fence, Model, prompt, render,
    resolve::{self, Resolved},
    writes::refusal,
};
use crate::{
    api_request,
    app::{Event as AppEvent, session},
    messages,
    region::{Refresh, RequestError, Submission},
    request_failure::RequestFailure,
};

/// What a write intent's generation stands for: the detail, its current detail session, the
/// shown prompt, and whether it may write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Marker {
    detail: Resolved,
    session: Option<String>,
    prompt: bool,
    blocked: Option<BlockedPrompt>,
    /// A retry belongs to exactly one failed attempt. Issuing its replacement retires it.
    failed_read: bool,
}

/// Prepare the shared read window before pending selection.
pub(crate) fn sync_reads(model: &mut Model) -> Command<Effect, AppEvent> {
    if model.session.entrance == Entrance::Portal {
        sync_window(model);
    }
    Command::done()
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
    let marker = Marker {
        session: match &resolved {
            Resolved::Prompt(target) => resolve::detail_session(model, target).map(str::to_owned),
            _ => None,
        },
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

/// The demanded host's read window: it opens again, in a new window, when the host becomes
/// readable after it was not. Every read of the old window is retired.
fn sync_window(model: &mut Model) {
    let readable = model
        .inbox
        .demand
        .target()
        .is_some_and(|(host, _)| resolve::readable(model, host));
    let inbox = &mut model.inbox;
    if readable && !inbox.readable {
        inbox.window = inbox.window.wrapping_add(1);
    }
    inbox.readable = readable;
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
        && matches!(resolved, Resolved::Prompt(_))
        && matches!(inbox.screen_refresh, Refresh::Failed(_))
}

/// The detail generation includes entry to and exit from each failed read. An old
/// control cannot retry a newer attempt, even if it failed on the same target.
pub(super) fn retry(model: &mut Model, generation: u64) -> Command<Effect, AppEvent> {
    let resolved = resolve::resolve(model);
    if generation != model.inbox.generation || !failed_read(model, &resolved) {
        return Command::done();
    }
    let inbox = &mut model.inbox;
    inbox.prompt.trigger = inbox.prompt.trigger.wrapping_add(1);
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
    let credential = model.session.identity();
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
    let current = model.session.identity();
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
