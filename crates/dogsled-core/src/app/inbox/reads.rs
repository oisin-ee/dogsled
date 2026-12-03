//! The reads that the demand needs, issued only when their key changes, and the generation.

use crux_core::Command;
use dogsled_contract::{
    NoError,
    agents::Screen,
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
    region::{RequestError, Submission},
    request_failure::RequestFailure,
};

/// The key of a list read: a new key reads again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ListKey {
    pub(super) host: String,
    pub(super) pane: Option<String>,
    pub(super) window: u64,
    pub(super) session: Option<String>,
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

/// What a write intent's generation stands for: the detail and whether it may write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Marker {
    detail: Resolved,
    question: Option<QuestionKey>,
    form: bool,
    prompt: bool,
    keys: bool,
}

/// After each event: issue the reads whose key changed, and move the generation when the
/// detail or its writability changed.
pub(crate) fn sync(model: &mut Model) -> Command<Effect, AppEvent> {
    if model.session.entrance != Entrance::Portal {
        return Command::done();
    }
    let list = sync_list(model);
    let target = model.live.selection().map(AgentKey::from);
    let blocked = target
        .as_ref()
        .is_some_and(|target| resolve::terminal(model, target).blocked);
    model.inbox.prompt.follow(target.as_ref(), blocked);
    let resolved = resolve::resolve(model);
    let screen = sync_screen(model, &resolved);
    prune(model);
    let pending = match &resolved {
        Resolved::Question(wanted) => resolve::find(model, wanted),
        _ => None,
    };
    let marker = Marker {
        question: pending.map(|pending| QuestionKey {
            host: pending.host.clone(),
            id: pending.id.clone(),
        }),
        form: pending.is_some_and(|pending| resolve::form_writable(model, pending)),
        prompt: matches!(&resolved, Resolved::Prompt(target)
            if resolve::prompt_writable(model, target)),
        keys: resolve::admitted(model) && resolve::inbox_current(model),
        detail: resolved,
    };
    let inbox = &mut model.inbox;
    if inbox.marker.as_ref() == Some(&marker) {
        return list.and(screen);
    }
    inbox.marker = Some(marker);
    inbox.generation = inbox.generation.wrapping_add(1);
    list.and(screen).and(render())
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
        resolve::selected_session(model, &target).map(str::to_owned)
    });
    let inbox = &model.inbox;
    ListKey {
        host: wanted.host.clone(),
        pane: wanted.pane.clone(),
        window: inbox.window,
        session,
        items,
        retry: inbox.retries,
        settled: inbox.settled,
    }
}

/// Read the demanded host's list when its key changed, or when a rotation superseded the
/// credential of the read in flight. A delayed host reads nothing: its list is unconfirmed,
/// and it is read again in a new window once the host is readable.
fn sync_list(model: &mut Model) -> Command<Effect, AppEvent> {
    let Some(wanted) = resolve::reading(model) else {
        model.inbox.list = None;
        return Command::done();
    };
    let readable = resolve::readable(model, &wanted.host);
    if readable && !model.inbox.readable {
        model.inbox.window = model.inbox.window.wrapping_add(1);
    }
    model.inbox.readable = readable;
    let mut key = list_key(model, &wanted);
    let credential = model.session.credential();
    let inbox = &mut model.inbox;
    if inbox
        .list
        .as_ref()
        .is_some_and(|list| list.key.host != key.host)
    {
        inbox.list = None;
    }
    // Learning or losing sight of the detail session is not another session: only two
    // known sessions that differ read again.
    if let Some(list) = &mut inbox.list {
        if key.session.is_none() {
            key.session.clone_from(&list.key.session);
        } else if list.key.session.is_none() {
            list.key.session.clone_from(&key.session);
        }
    }
    if !readable {
        if let Some(list) = &mut inbox.list {
            list.request = None;
            list.confirmed = false;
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
            && list
                .request
                .is_some_and(|(request, _)| request == fence.request)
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
            if let Some(refused) = refusal(&failure)
                && fence.credential == current
            {
                return session::refused(model, refused);
            }
            list.confirmed = false;
            list.error = Some(read_failed(&host));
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

/// "Try again" on a failed list: one more read, never a write.
pub(super) fn retry(model: &mut Model, generation: u64) -> Command<Effect, AppEvent> {
    let inbox = &mut model.inbox;
    let failed = inbox
        .list
        .as_ref()
        .is_some_and(|list| list.error.is_some() && list.request.is_none());
    if generation != inbox.generation || !failed {
        return Command::done();
    }
    inbox.retries = inbox.retries.wrapping_add(1);
    render()
}

/// Read the shown prompt's screen on becoming blocked or a screen change of the current
/// detail session, while its host is reachable.
fn sync_screen(model: &mut Model, resolved: &Resolved) -> Command<Effect, AppEvent> {
    let Resolved::Prompt(target) = resolved else {
        return Command::done();
    };
    let Some(session) = resolve::selected_session(model, target).map(str::to_owned) else {
        return Command::done();
    };
    if !resolve::admitted(model) || !resolve::reachable(model, &target.host) {
        return Command::done();
    }
    let credential = model.session.credential();
    let inbox = &mut model.inbox;
    let key = prompt::ScreenKey {
        target: target.clone(),
        window: inbox.window,
        session,
        trigger: inbox.prompt.trigger,
    };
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
    inbox.prompt.issued = Some(prompt::Issued {
        key,
        request: Some((request, credential)),
    });
    let path = AgentPath {
        host: target.host.clone(),
        pane: target.pane.clone(),
    };
    let target = target.clone();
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

/// The reply of the screen read in flight. Only the target's pane, in the session that the
/// read was keyed by and that is still selected, is shown.
pub(super) fn screen_read(
    model: &mut Model,
    fence: Fence,
    target: &AgentKey,
    window: u64,
    result: Result<Screen, RequestFailure<NoError>>,
) -> Command<Effect, AppEvent> {
    let current = model.session.credential();
    let selected = resolve::selected_session(model, target).map(str::to_owned);
    let inbox = &mut model.inbox;
    let identity = inbox.identity;
    let Some(issued) = inbox.prompt.issued.as_mut().filter(|issued| {
        fence.identity == identity
            && issued
                .request
                .is_some_and(|(request, _)| request == fence.request)
            && issued.key.target == *target
            && issued.key.window == window
    }) else {
        return Command::done();
    };
    issued.request = None;
    let session = issued.key.session.clone();
    match result {
        Ok(screen)
            if screen.pane == target.pane
                && screen.session == session
                && selected.as_deref() == Some(session.as_str()) =>
        {
            inbox.prompt.screen = Some(prompt::Shown {
                target: target.clone(),
                session,
                text: screen.text,
            });
        }
        Ok(_) => {}
        Err(failure) => {
            if let Some(refused) = refusal(&failure)
                && fence.credential == current
            {
                return session::refused(model, refused);
            }
        }
    }
    render()
}

/// Forget the inline key feedback of targets that no longer have a prompt item, unless it
/// is in flight, and the reply drafts of agents that the inventory no longer lists.
fn prune(model: &mut Model) {
    let items = resolve::published(&model.live);
    let agents = model.live.publications.agents.as_deref();
    let inbox = &mut model.inbox;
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
        inbox.prompt.replies.retain(|target, _| {
            agents
                .iter()
                .any(|agent| agent.host == target.host && agent.pane == target.pane)
        });
    }
}
