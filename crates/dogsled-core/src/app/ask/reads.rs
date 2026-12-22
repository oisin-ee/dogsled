use dogsled_contract::{
    asks::Block,
    documents::DiffView,
    endpoints::{DiffQuery, GetHostAsk, GetHostAskDiff},
    questions::Media,
};

use super::{
    AgentKey, Cmd, Completion, Document, Model, Read, Stamp, complete, media, published, render,
    resolve, selected, session,
};
use crate::{
    api_request::{self, Body},
    live::Freshness,
    messages,
    region::{Refresh, RequestError},
    request_failure::RequestFailure,
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Evidence {
    pane: Option<String>,
    revision: Option<u64>,
    session: Option<String>,
    window: u64,
}

#[derive(Default)]
pub(super) struct DocumentRead {
    evidence: Option<Evidence>,
    stamp: Option<Stamp>,
    pub(super) value: Option<Document>,
    pub(super) refresh: Refresh,
}

impl DocumentRead {
    pub(super) fn invalidate(&mut self) {
        self.evidence = None;
        self.stamp = None;
        self.refresh = Refresh::Refreshing;
    }

    pub(super) fn confirmed_in(&self, detail_session: Option<&str>) -> bool {
        // The live detail key is opaque. It is not the producer session in Ask.
        self.refresh == Refresh::Idle
            && detail_session.is_some()
            && self.evidence.as_ref().and_then(|e| e.session.as_deref()) == detail_session
    }
}

#[derive(Default)]
pub(super) struct DiffRead {
    query: Option<DiffQuery>,
    stamp: Option<Stamp>,
    pub(super) value: Option<Result<DiffView, RequestError>>,
}

pub(super) struct Image {
    stamp: Stamp,
    pub(super) state: media::AttachmentState,
}

pub(super) fn readable(model: &Model, host: &str) -> bool {
    let lanes = &model.live.publications.lanes;
    model.session.entrance == super::Entrance::Portal
        && lanes.portal == Freshness::Current
        && lanes.board == Freshness::Current
        && resolve::reachable(model, host)
}

fn evidence(model: &Model, target: &super::Target) -> Evidence {
    let item = published(model, &target.key);
    let pane = target
        .pane
        .clone()
        .or_else(|| item.map(|item| item.pane.clone()));
    let session = pane
        .as_ref()
        .and_then(|pane| {
            resolve::detail_session(
                model,
                &AgentKey {
                    host: target.key.host.clone(),
                    pane: pane.clone(),
                },
            )
        })
        .map(str::to_owned);
    Evidence {
        pane,
        revision: item.map(|item| item.revision),
        session,
        window: model.inbox.window,
    }
}

pub(in crate::app) fn sync(model: &mut Model) -> Cmd {
    let target = selected(model);
    let changed = model.ask.target != target;
    model.ask.select(target);
    let command = sync_document(model).and(sync_diff(model));
    if changed {
        command.and(render())
    } else {
        command
    }
}

fn sync_document(model: &mut Model) -> Cmd {
    let Some(target) = model.ask.target.clone() else {
        return Cmd::done();
    };
    if !readable(model, &target.key.host) {
        if model.ask.read.evidence.is_some() {
            model.ask.read.invalidate();
            model.ask.bump();
            model.ask.images.clear();
            return render();
        }
        return Cmd::done();
    }
    let evidence = evidence(model, &target);
    if model.ask.read.evidence.as_ref() == Some(&evidence) {
        return Cmd::done();
    }
    let path = (&target.key).into();
    let stamp = model.ask.stamp(model.session.identity(), target.key);
    model.ask.read.evidence = Some(evidence);
    model.ask.read.stamp = Some(stamp.clone());
    model.ask.read.refresh = Refresh::Refreshing;
    model.ask.bump();
    api_request::portal_write::<GetHostAsk, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path,
        &(),
        move |result| complete(stamp, Completion::Loaded(result)),
    )
    .and(render())
}

fn error(failure: RequestFailure<dogsled_contract::NoError>) -> RequestError {
    super::super::owner_error(
        failure,
        "Could not load this ask",
        "The ask could not be read.",
        "Check the connection and try again.",
        |never| match never {},
    )
}

pub(super) fn invalid_reply() -> RequestError {
    RequestError::InvalidReply {
        view: messages::error(
            "Could not load this ask",
            "The service returned an unexpected reply.",
            None,
        ),
    }
}

pub(super) fn loaded(model: &mut Model, stamp: &Stamp, result: Read<Document>) -> Cmd {
    if model.ask.read.stamp.as_ref() != Some(stamp) {
        return Cmd::done();
    }
    model.ask.read.stamp = None;
    let result = match result {
        Ok(doc) if valid_document(model, &stamp.key, &doc) => Ok(doc),
        Ok(_) => Err(invalid_reply()),
        Err(failure) => {
            if let Some(refusal) = session::auth_refusal(&model.session, stamp.credential, &failure)
            {
                return session::refused(model, refusal);
            }
            Err(error(failure))
        }
    };
    match result {
        Ok(doc) => {
            let changed = model
                .ask
                .read
                .value
                .as_ref()
                .is_none_or(|old| !same_revision(old, &doc));
            if changed || doc.is_closed() {
                model.ask.draft = super::drafts::Draft::from_document(&doc);
                model.ask.images.clear();
            } else {
                model.ask.draft.update_saved(&doc);
            }
            if doc.is_closed() {
                remember_closed(model, stamp, &doc);
            }
            model.ask.read.value = Some(doc);
            model.ask.read.refresh = Refresh::Idle;
        }
        Err(failure) => {
            if failure.confirms_absence() {
                model.ask.read.value = None;
                model.ask.draft = super::drafts::Draft::default();
                model.ask.images.clear();
                if let Some(revision) = model.ask.read.evidence.as_ref().and_then(|e| e.revision) {
                    model.ask.closed.insert(stamp.key.clone(), revision);
                    super::super::home::project(model);
                }
            }
            model.ask.read.refresh = Refresh::Failed(failure);
        }
    }
    model.ask.bump();
    render()
}

pub(super) fn same_revision(a: &Document, b: &Document) -> bool {
    a.pane == b.pane && a.session == b.session && a.latest() == b.latest()
}

pub(super) fn valid_document(model: &Model, key: &super::AskKey, doc: &Document) -> bool {
    let Some(target) = model
        .ask
        .target
        .as_ref()
        .filter(|target| &target.key == key)
    else {
        return false;
    };
    let published = published(model, key);
    doc.id == key.id
        && !doc.pane.is_empty()
        && !doc.session.is_empty()
        && target.pane.as_ref().is_none_or(|pane| pane == &doc.pane)
        && published.is_none_or(|item| item.pane == doc.pane)
        && doc.latest().is_some_and(|revision| {
            revision.n > 0 && published.is_none_or(|item| item.revision <= u64::from(revision.n))
        })
}

pub(super) fn remember_closed(model: &mut Model, stamp: &Stamp, doc: &Document) {
    let Some(revision) = doc.latest() else {
        return;
    };
    model
        .ask
        .closed
        .insert(stamp.key.clone(), u64::from(revision.n));
    super::super::home::project(model);
}

fn sync_diff(model: &mut Model) -> Cmd {
    let Some(target) = model.ask.target.as_ref() else {
        return Cmd::done();
    };
    let revisions = model
        .ask
        .read
        .value
        .as_ref()
        .filter(|doc| doc.is_plan())
        .map(|doc| doc.revisions.as_slice())
        .unwrap_or_default();
    let [.., previous, latest] = revisions else {
        model.ask.diff = DiffRead::default();
        return Cmd::done();
    };
    if model.ask.tab != super::Tab::Changes || !readable(model, &target.key.host) {
        return Cmd::done();
    }
    let query = DiffQuery {
        from: previous.n,
        to: latest.n,
    };
    if model.ask.diff.query == Some(query) {
        return Cmd::done();
    }
    let path = (&target.key).into();
    let stamp = model
        .ask
        .stamp(model.session.identity(), target.key.clone());
    model.ask.diff = DiffRead {
        query: Some(query),
        stamp: Some(stamp.clone()),
        value: None,
    };
    api_request::portal_request::<GetHostAskDiff, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path,
        &query,
        Body::Json(&()),
        move |result| complete(stamp, Completion::Diffed(result)),
    )
    .and(render())
}

pub(super) fn diffed(model: &mut Model, stamp: &Stamp, result: Read<DiffView>) -> Cmd {
    if model.ask.diff.stamp.as_ref() != Some(stamp) {
        return Cmd::done();
    }
    model.ask.diff.stamp = None;
    model.ask.diff.value = Some(match result {
        Ok(diff)
            if model.ask.diff.query
                == Some(DiffQuery {
                    from: diff.from,
                    to: diff.to,
                }) =>
        {
            Ok(diff)
        }
        Ok(_) => Err(invalid_reply()),
        Err(failure) => {
            if let Some(refusal) = session::auth_refusal(&model.session, stamp.credential, &failure)
            {
                return session::refused(model, refusal);
            }
            Err(error(failure))
        }
    });
    render()
}

pub(super) fn filename(path: &str) -> Option<&str> {
    path.rsplit('/')
        .next()
        .filter(|name| !matches!(*name, "" | "." | ".."))
}

pub(super) fn named(model: &Model, name: &str) -> bool {
    let Some(doc) = model.ask.read.value.as_ref() else {
        return false;
    };
    let matches = |path: &String| filename(path) == Some(name);
    let attachment = |src: &str| src.strip_prefix(super::form::ATTACHMENT_PREFIX) == Some(name);
    doc.latest().into_iter().flat_map(|revision| revision.questions()).any(|question| {
        matches!(&question.media, Some(Media::Image { src, .. }) if attachment(src))
    }) || doc.latest().into_iter().flat_map(|revision| &revision.blocks).any(|block| {
        matches!(block, Block::Prose { images, .. } if images.iter().any(|image| attachment(&image.attachment)))
    }) || doc.notes.iter().chain(model.ask.draft.editor.iter().map(|editor| &editor.note))
        .flat_map(|note| &note.images).any(matches)
        || model.ask.draft.answers.iter().filter_map(|answer| answer.attachments.as_ref()).flatten().any(matches)
}

pub(super) fn show(model: &mut Model, name: String) -> Cmd {
    let Some(target) = model.ask.target.as_ref() else {
        return Cmd::done();
    };
    if !readable(model, &target.key.host)
        || filename(&name) != Some(name.as_str())
        || !named(model, &name)
        || model
            .ask
            .images
            .get(&name)
            .is_some_and(|image| !matches!(image.state, media::AttachmentState::Failed(_)))
    {
        return Cmd::done();
    }
    let key = target.key.clone();
    let stamp = model.ask.stamp(model.session.identity(), key.clone());
    model.ask.images.insert(
        name.clone(),
        Image {
            stamp: stamp.clone(),
            state: media::AttachmentState::Loading,
        },
    );
    let reply_name = name.clone();
    media::get(model, &key.host, &name, move |result| {
        complete(stamp, Completion::Image(reply_name, result))
    })
    .and(render())
}

pub(super) fn fetched(model: &mut Model, stamp: &Stamp, name: &str, result: media::Fetched) -> Cmd {
    if !named(model, name) {
        return Cmd::done();
    }
    let Some(image) = model
        .ask
        .images
        .get_mut(name)
        .filter(|image| &image.stamp == stamp)
    else {
        return Cmd::done();
    };
    image.state = match result {
        media::Fetched::Image {
            content_type,
            bytes,
        } => media::AttachmentState::Ready {
            content_type,
            bytes,
        },
        media::Fetched::SignedOut => return session::require_pair(model),
        media::Fetched::Denied => return session::deny(model),
        media::Fetched::Failed => media::AttachmentState::Failed(RequestError::Unavailable {
            view: messages::error("Image not available", "", None),
            message: String::new(),
        }),
    };
    render()
}
