//! Owner metadata, exact reply receipts and the owner-initiated publication refresh.
use std::collections::BTreeSet;

pub use dogsled_contract::portal_owner::DeviceEntrance;
use dogsled_contract::{
    NoError,
    endpoints::{
        BoardAndAgents, GetBoardAndAgents, GetOwnerSession, GetReplyReceipts, MarkReplyRead,
    },
    portal_owner::{OwnerSession, PairedOn, ReplyReceipts},
};
use facet::Facet;
use serde::{Deserialize, Serialize};

use super::{AppEvent, Command, Effect, Entrance, Event, Model, ReceiptKey, project, render};
use crate::{
    api_request::{self, ObservationStamp},
    app::session,
    messages,
    region::Refresh,
    request_failure::RequestFailure,
};

type Cmd = Command<Effect, AppEvent>;
type Reply<T> = Result<T, RequestFailure<NoError>>;
const RECEIPT_POLL_MS: u64 = 15_000;

#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerIdentity {
    pub name: String,
    pub initials: String,
}

#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThisDevice {
    pub day: Option<u32>,
    pub month: Option<u32>,
    pub year: Option<i32>,
    pub entrance: DeviceEntrance,
    pub label: String,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) identity: Option<OwnerIdentity>,
    pub(super) device: Option<ThisDevice>,
    pub(super) refresh: Refresh,
    session_requested: bool,
    receipts_pending: bool,
    receipts_started: bool,
    next_poll_ms: Option<u64>,
    writes: BTreeSet<ReceiptKey>,
}

#[derive(Clone)]
pub enum Completion {
    Session(u64, Reply<OwnerSession>),
    Receipts(u64, Reply<ReplyReceipts>),
    Read(u64, ReceiptKey, Reply<ReceiptKey>),
    Refresh(u64, Reply<(BoardAndAgents, ObservationStamp)>),
}

fn event(completion: Completion) -> AppEvent {
    AppEvent::Home(Event::OwnerFinished {
        completion: Box::new(completion),
    })
}

pub(in crate::app) fn sync(model: &mut Model) -> Cmd {
    if model.session.entrance != Entrance::Portal {
        return Cmd::done();
    }
    let state = &mut model.home.owner;
    let identity = model.home.identity;
    let session = if state.session_requested {
        Cmd::done()
    } else {
        state.session_requested = true;
        api_request::portal_command::<GetOwnerSession, _, _>(
            model.session.api_url(),
            model.session.token(),
            &(),
            &(),
            move |r| event(Completion::Session(identity, r)),
        )
    };
    let poll = model.home.list_visible
        && (!model.home.owner.receipts_started
            || model
                .home
                .now_ms
                .zip(model.home.owner.next_poll_ms)
                .is_some_and(|(now, next)| now >= next));
    session.and(if poll {
        read_receipts(model)
    } else {
        Cmd::done()
    })
}

fn read_receipts(model: &mut Model) -> Cmd {
    let state = &mut model.home.owner;
    if state.receipts_pending {
        return Cmd::done();
    }
    state.receipts_pending = true;
    state.receipts_started = true;
    state.next_poll_ms = Some(
        model
            .home
            .now_ms
            .unwrap_or_default()
            .saturating_add(RECEIPT_POLL_MS),
    );
    let identity = model.home.identity;
    api_request::portal_command::<GetReplyReceipts, _, _>(
        model.session.api_url(),
        model.session.token(),
        &(),
        &(),
        move |r| event(Completion::Receipts(identity, r)),
    )
}

pub(super) fn write(model: &mut Model, key: ReceiptKey) -> Cmd {
    if model
        .home
        .seen
        .as_ref()
        .is_some_and(|seen| seen.contains(&key))
        || !model.home.owner.writes.insert(key.clone())
    {
        return Cmd::done();
    }
    let identity = model.home.identity;
    let sent = key.clone();
    api_request::portal_command::<MarkReplyRead, _, _>(
        model.session.api_url(),
        model.session.token(),
        &(),
        &key,
        move |r| event(Completion::Read(identity, sent, r)),
    )
}

pub(super) fn refresh(model: &mut Model) -> Cmd {
    if model.session.entrance != Entrance::Portal || model.home.owner.refresh == Refresh::Refreshing
    {
        return Cmd::done();
    }
    model.home.owner.refresh = Refresh::Refreshing;
    project(model);
    let identity = model.home.identity;
    api_request::portal_projection::<GetBoardAndAgents, _, _>(
        model.session.api_url(),
        model.session.token(),
        move |r| event(Completion::Refresh(identity, r)),
    )
    .and(read_receipts(model))
    .and(render())
}

fn failure<T>(result: &Reply<T>) -> Option<RequestFailure<NoError>> {
    match result {
        Err(RequestFailure::SignedOut { message }) => Some(RequestFailure::SignedOut {
            message: message.clone(),
        }),
        Err(RequestFailure::Denied { message }) => Some(RequestFailure::Denied {
            message: message.clone(),
        }),
        _ => None,
    }
}

pub(super) fn finished(model: &mut Model, completion: Completion) -> Cmd {
    let (identity, refused) = match &completion {
        Completion::Session(i, r) => (*i, failure(r)),
        Completion::Receipts(i, r) => (*i, failure(r)),
        Completion::Read(i, _, r) => (*i, failure(r)),
        Completion::Refresh(i, r) => (*i, failure(r)),
    };
    if identity != model.home.identity {
        return Cmd::done();
    }
    if let Some(refused) = refused {
        return session::refused(model, refused);
    }
    match completion {
        Completion::Session(_, result) => {
            if let Ok(result) = result {
                model.home.owner.identity = result.display_name.and_then(owner);
                model.home.owner.device = Some(device(result.entrance, result.paired_on));
            }
        }
        Completion::Receipts(_, result) => {
            model.home.owner.receipts_pending = false;
            if let Ok(result) = result {
                // A concurrent POST can settle before this GET. Preserve successful reads.
                model
                    .home
                    .seen
                    .get_or_insert_with(BTreeSet::new)
                    .extend(result.entries);
            }
        }
        Completion::Read(_, key, result) => {
            if !model.home.owner.writes.remove(&key) {
                return Cmd::done();
            }
            if result.is_ok_and(|saved| saved == key) {
                model
                    .home
                    .seen
                    .get_or_insert_with(BTreeSet::new)
                    .insert(key.clone());
                model.home.accepted = Some(key);
            }
        }
        Completion::Refresh(_, result) => {
            model.home.owner.refresh = match result {
                Ok((data, stamp)) => {
                    if model.live.publications.read_board_and_agents(data, &stamp) {
                        crate::app::show_board(model);
                    }
                    Refresh::Idle
                }
                Err(error) => Refresh::Failed(messages::board_error(error)),
            };
        }
    }
    project(model);
    render()
}

fn owner(name: String) -> Option<OwnerIdentity> {
    let name = name.trim();
    let initials: String = name
        .split_whitespace()
        .filter_map(|word| word.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .flat_map(char::to_uppercase)
        .collect();
    (!name.is_empty()).then(|| OwnerIdentity {
        name: name.into(),
        initials,
    })
}

fn device(entrance: DeviceEntrance, date: Option<PairedOn>) -> ThisDevice {
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let paired = date.and_then(|date| {
        let month = months.get(usize::try_from(date.month.checked_sub(1)?).ok()?)?;
        (1..=31)
            .contains(&date.day)
            .then(|| format!("Paired {} {month} · ", date.day))
    });
    let route = match entrance {
        DeviceEntrance::Direct if paired.is_some() => "direct entrance",
        DeviceEntrance::Direct => "Direct entrance",
        DeviceEntrance::Local => "Local entrance",
    };
    ThisDevice {
        day: date.map(|d| d.day),
        month: date.map(|d| d.month),
        year: date.map(|d| d.year),
        entrance,
        label: format!("{}{route}", paired.as_deref().unwrap_or_default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_and_pairing_labels_come_from_wire_facts() {
        assert_eq!(owner(" Oisín Casey ".into()).expect("owner").initials, "OC");
        let d = device(
            DeviceEntrance::Direct,
            Some(PairedOn {
                day: 8,
                month: 12,
                year: 2026,
            }),
        );
        assert_eq!(device(DeviceEntrance::Local, None).label, "Local entrance");
        assert_eq!(d.label, "Paired 8 Dec · direct entrance");
    }
}
