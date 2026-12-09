//! Owner acknowledgements of exact inbox occurrences. A dismissal never replies to an agent.

use crux_core::Command;
use dogsled_contract::{
    NoError,
    asks::DismissBody,
    endpoints::{
        AskPath, AskRefused, DismissAsk, DismissNeed, DismissQuestion, DismissReview, QuestionPath,
        ReviewPath,
    },
    inbox::{InboxItem, InboxKind, InboxView, NeedDismissal},
};

use super::{
    DismissControl, DismissKey, DismissKind, Effect, Event, Fence, ItemKey, Model, QuestionKey,
    resolve, writes,
};
use crate::{
    api_request,
    app::{Event as AppEvent, ask, home, render, review, session},
    region::{RequestError, Submission},
    request_failure::RequestFailure,
};

pub(super) enum Write {
    Pending(Fence),
    Failed(RequestError),
    Settled,
}

/// The endpoint-specific replies are reduced only after checking what each one proves.
#[derive(Clone)]
pub enum Outcome {
    Closed,
    StaleAsk,
    Refused(RequestFailure<NoError>),
    Failed(RequestError),
}

const TITLE: &str = "Could not dismiss this item";
const UNCONFIRMED: &str =
    "The service did not confirm the dismissal. Check the item before trying again.";

impl Outcome {
    fn invalid_reply() -> RequestError {
        RequestError::InvalidReply {
            view: crate::messages::error(TITLE, UNCONFIRMED, None),
        }
    }

    fn failed<D>(failure: RequestFailure<D>, declared: impl FnOnce(D) -> RequestError) -> Self {
        if let Some(refusal) = writes::refusal(&failure) {
            return Self::Refused(refusal);
        }
        Self::Failed(crate::app::owner_error(
            failure,
            TITLE,
            "The service refused the dismissal.",
            UNCONFIRMED,
            declared,
        ))
    }
}

impl DismissKey {
    fn of(item: &InboxItem) -> Option<Self> {
        let (kind, occurrence) = match item.kind {
            InboxKind::Question => (DismissKind::Question, None),
            InboxKind::Review => (DismissKind::Review, None),
            InboxKind::Blocked | InboxKind::UnseenWorker => {
                let occurrence = item.occurrence.as_ref().filter(|value| !value.is_empty())?;
                let kind = if item.kind == InboxKind::Blocked {
                    DismissKind::Blocked
                } else {
                    DismissKind::Idle
                };
                (kind, Some(occurrence.clone()))
            }
            InboxKind::Ask => (DismissKind::Ask, None),
            InboxKind::Prompt => return None,
        };
        Some(Self {
            item: ItemKey {
                host: item.host.clone(),
                pane: item.pane.clone(),
                id: item.id.clone(),
                revision: item.revision,
            },
            kind,
            occurrence,
        })
    }
}

fn can_start(model: &Model, key: &DismissKey) -> bool {
    let item = &key.item;
    if !resolve::admitted(model)
        || !resolve::inbox_current(model)
        || !resolve::reachable(model, &item.host)
        || resolve::host_gap(model, &item.host)
        || matches!(
            model.inbox.dismissals.get(key),
            Some(Write::Pending(_) | Write::Settled)
        )
    {
        return false;
    }
    match key.kind {
        DismissKind::Question => {
            !resolve::settled(model, &item.host, &item.id)
                && !model.inbox.write.as_ref().is_some_and(|write| {
                    write.question.host == item.host && write.question.id == item.id
                })
        }
        DismissKind::Review => {
            !pending(model, key.kind, &item.host, &item.id) && review::can_dismiss(model, item)
        }
        DismissKind::Ask => {
            !pending(model, key.kind, &item.host, &item.id) && ask::can_dismiss(model, item)
        }
        DismissKind::Blocked | DismissKind::Idle => true,
    }
}

pub(in crate::app) fn pending(model: &Model, kind: DismissKind, host: &str, id: &str) -> bool {
    model.inbox.dismissals.iter().any(|(key, write)| {
        key.kind == kind
            && key.item.host == host
            && key.item.id == id
            && matches!(write, Write::Pending(_))
    })
}

pub(in crate::app) fn control(model: &Model, item: &InboxItem) -> Option<DismissControl> {
    if hidden(model, item) {
        return None;
    }
    let key = DismissKey::of(item)?;
    refresh_control(model, key)
}

pub(in crate::app) fn refresh_control(model: &Model, key: DismissKey) -> Option<DismissControl> {
    let state = match model.inbox.dismissals.get(&key) {
        Some(Write::Pending(_)) => Submission::Pending,
        Some(Write::Failed(error)) => Submission::Failed(error.clone()),
        Some(Write::Settled) => return None,
        None => Submission::Idle,
    };
    Some(DismissControl {
        allowed: can_start(model, &key),
        key,
        state,
    })
}

pub(in crate::app) fn detail(
    model: &Model,
    kind: InboxKind,
    host: &str,
    pane: &str,
    id: &str,
) -> Option<DismissControl> {
    resolve::items(model)
        .iter()
        .find(|item| item.kind == kind && item.host == host && item.pane == pane && item.id == id)
        .and_then(|item| control(model, item))
}

pub(in crate::app) fn hidden(model: &Model, item: &InboxItem) -> bool {
    ask::hidden(model, item)
        || DismissKey::of(item)
            .is_some_and(|key| matches!(model.inbox.dismissals.get(&key), Some(Write::Settled)))
}

pub(super) fn prune(inbox: &mut super::Inbox, published: &InboxView) {
    inbox.dismissals.retain(|key, state| {
        matches!(state, Write::Pending(_))
            || published.gaps.iter().any(|gap| gap.host == key.item.host)
            || published
                .items
                .iter()
                .any(|item| DismissKey::of(item).as_ref() == Some(key))
    });
}

pub(super) fn start(model: &mut Model, item: DismissKey) -> Command<Effect, AppEvent> {
    if !can_start(model, &item)
        || !resolve::items(model)
            .iter()
            .any(|published| DismissKey::of(published).as_ref() == Some(&item))
    {
        return Command::done();
    }
    let derived = match item.kind {
        DismissKind::Blocked => Some(InboxKind::Blocked),
        DismissKind::Idle => Some(InboxKind::UnseenWorker),
        DismissKind::Question | DismissKind::Review | DismissKind::Ask => None,
    }
    .zip(item.occurrence.clone())
    .map(|(kind, occurrence)| NeedDismissal {
        host: item.item.host.clone(),
        kind,
        id: item.item.id.clone(),
        occurrence,
    });
    let fence = Fence {
        request: model.inbox.next_request(),
        identity: model.inbox.identity,
        credential: model.session.identity(),
    };
    let path = &item.item;
    let id = path.id.clone();
    let url = model.session.api_url();
    let token = model.session.token();
    let reply_item = item.clone();
    let complete = move |result| {
        AppEvent::Inbox(Event::Dismissed {
            fence,
            item: reply_item,
            result: Box::new(result),
        })
    };
    let command = match (item.kind, derived) {
        (DismissKind::Question, _) => api_request::portal_write::<DismissQuestion, _, _>(
            url,
            token,
            &QuestionPath {
                host: path.host.clone(),
                id: id.clone(),
            },
            &(),
            move |result| {
                complete(match result {
                    Ok(response) if response.id == id && response.dismissed => Outcome::Closed,
                    Err(RequestFailure::Declared(_) | RequestFailure::NotFound) => Outcome::Closed,
                    Ok(_) => Outcome::Failed(Outcome::invalid_reply()),
                    Err(error) => Outcome::failed(error, |_| Outcome::invalid_reply()),
                })
            },
        ),
        (DismissKind::Review, _) => api_request::portal_write::<DismissReview, _, _>(
            url,
            token,
            &ReviewPath {
                host: path.host.clone(),
                id: id.clone(),
            },
            &(),
            move |result| {
                complete(match result {
                    Ok(response)
                        if response.id == id
                            && (response.dismissed_ms.is_some() || response.decision.is_some()) =>
                    {
                        Outcome::Closed
                    }
                    Err(RequestFailure::NotFound) => Outcome::Closed,
                    Ok(_) => Outcome::Failed(Outcome::invalid_reply()),
                    Err(error) => Outcome::failed(error, |never| match never {}),
                })
            },
        ),
        (DismissKind::Ask, _) => {
            let Ok(revision) = u32::try_from(path.revision) else {
                return Command::done();
            };
            let pane = path.pane.clone();
            api_request::portal_write::<DismissAsk, _, _>(
                url,
                token,
                &AskPath {
                    host: path.host.clone(),
                    id: id.clone(),
                },
                &DismissBody { revision },
                move |result| {
                    complete(match result {
                        Ok(response)
                            if response.id == id
                                && response.pane == pane
                                && response.latest().is_some_and(|latest| latest.n == revision)
                                && response.is_closed() =>
                        {
                            Outcome::Closed
                        }
                        Err(
                            RequestFailure::Declared(AskRefused::Gone | AskRefused::Closed)
                            | RequestFailure::NotFound,
                        ) => Outcome::Closed,
                        Err(RequestFailure::Declared(AskRefused::Stale)) => Outcome::StaleAsk,
                        Ok(_) => Outcome::Failed(Outcome::invalid_reply()),
                        Err(error) => Outcome::failed(error, |_| Outcome::invalid_reply()),
                    })
                },
            )
        }
        (_, Some(body)) => {
            api_request::portal_write::<DismissNeed, _, _>(url, token, &(), &body, move |result| {
                complete(match result {
                    Ok(()) => Outcome::Closed,
                    Err(error) => Outcome::failed(error, |never| match never {}),
                })
            })
        }
        (_, None) => return Command::done(),
    };
    model.inbox.dismissals.insert(item, Write::Pending(fence));
    command.and(render())
}

pub(super) fn complete(
    model: &mut Model,
    fence: Fence,
    item: DismissKey,
    result: Outcome,
) -> Command<Effect, AppEvent> {
    if fence.identity != model.inbox.identity
        || fence.credential != model.session.identity()
        || !matches!(model.inbox.dismissals.get(&item), Some(Write::Pending(active)) if *active == fence)
    {
        return Command::done();
    }
    match result {
        Outcome::Refused(refusal) => return session::refused(model, refusal),
        Outcome::Closed => {
            let path = &item.item;
            match item.kind {
                DismissKind::Question => {
                    let inbox = &mut model.inbox;
                    let question = QuestionKey {
                        host: path.host.clone(),
                        id: path.id.clone(),
                    };
                    inbox
                        .drafts
                        .retain(|form, _| form.host != path.host || form.id != path.id);
                    inbox.resolved.insert(question);
                    inbox.settled = inbox.settled.wrapping_add(1);
                }
                DismissKind::Review => review::settle_dismissal(model, path),
                DismissKind::Ask => ask::settle_dismissal(model, path),
                DismissKind::Blocked | DismissKind::Idle => {}
            }
            model.inbox.dismissals.insert(item, Write::Settled);
        }
        Outcome::StaleAsk => {
            ask::stale_dismissal(model, &item.item);
            model.inbox.dismissals.insert(
                item,
                Write::Failed(RequestError::BadInput {
                    view: crate::messages::error(
                        TITLE,
                        "A newer revision is available. Nothing was dismissed.",
                        None,
                    ),
                    message: String::new(),
                }),
            );
        }
        Outcome::Failed(error) => {
            model.inbox.dismissals.insert(item, Write::Failed(error));
            return render();
        }
    }
    home::project(model);
    render()
}
