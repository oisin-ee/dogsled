//! Keyed list, document and diff reads. Closing a window retires its outstanding replies.
use super::{
    AgentKey, Cmd, Completion, Demand, DiffView, Entrance, Key, Model, Reply, Review, ReviewList,
    ReviewSummary, Stamp, State, Tab, Target, complete, editor, pane, permit, render, resolve,
    selected, summary,
};
use crate::{
    api_request::{self, Body},
    live::Freshness,
    region::RequestError,
    request_failure::RequestFailure,
};
use dogsled_contract::{
    agents::DetailSession,
    endpoints::{
        DiffQuery, GetHostReview, GetHostReviewDiff, HostPath, ListHostReviews, ReviewPath,
    },
    inbox::InboxKind,
};

#[derive(Default, Debug, PartialEq)]
pub(super) enum Phase {
    #[default]
    Waiting,
    Loading,
    Ready,
    Failed(RequestError),
}
impl Phase {
    pub(super) fn error(&self) -> Option<&RequestError> {
        match self {
            Self::Failed(error) => Some(error),
            _ => None,
        }
    }
    fn failed(title: &str, failure: RequestFailure<dogsled_contract::NoError>) -> Self {
        Self::Failed(crate::app::owner_error(
            failure,
            title,
            "Try the read again.",
            "Try the read again.",
            |never| match never {},
        ))
    }
    fn invalid(title: &str) -> Self {
        Self::Failed(RequestError::InvalidReply {
            view: crate::messages::error(title, "Try the read again.", None),
        })
    }
}
pub(super) struct Read<K, V> {
    pub(super) key: Option<K>,
    stamp: Option<Stamp>,
    pub(super) phase: Phase,
    pub(super) value: Option<V>,
}
impl<K, V> Default for Read<K, V> {
    fn default() -> Self {
        Self {
            key: None,
            stamp: None,
            phase: Phase::Waiting,
            value: None,
        }
    }
}
impl<K: PartialEq, V> Read<K, V> {
    pub(super) fn current(&self) -> bool {
        self.phase == Phase::Ready
    }
    fn due(&mut self, key: &K, readable: bool, credential: u64) -> bool {
        if !readable {
            self.phase = Phase::Waiting;
            return false;
        }
        self.key.as_ref() != Some(key)
            || self.phase == Phase::Waiting
            || self
                .stamp
                .as_ref()
                .is_none_or(|s| s.credential != credential)
    }
    fn start(&mut self, key: K, stamp: Stamp) {
        self.key = Some(key);
        self.stamp = Some(stamp);
        self.phase = Phase::Loading;
    }
    fn accepts(&self, stamp: &Stamp) -> bool {
        self.phase == Phase::Loading && self.stamp.as_ref() == Some(stamp)
    }
    pub(super) fn serial(&self) -> Option<u64> {
        self.stamp.as_ref().map(|s| s.sequence)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ListKey {
    pub(super) host: String,
    pane: Option<String>,
    detail: Option<DetailSession>,
    window: u64,
    attempt: u64,
    items: Vec<(String, u64)>,
}
pub(super) type List = Read<ListKey, Vec<ReviewSummary>>;
impl List {
    pub(super) fn confirmed_for(&self, host: &str) -> bool {
        self.current() && self.key.as_ref().is_some_and(|k| k.host == host)
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DocKey {
    target: Target,
    window: u64,
    detail: Option<DetailSession>,
    published: Option<u64>,
    listed: Option<(String, usize)>,
    attempt: u64,
}
pub(super) type Document = Read<DocKey, Review>;
pub(super) type Changes = Read<(u64, DiffQuery), DiffView>;
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Marker {
    list: Option<u64>,
    document: Option<u64>,
    credential: u64,
    permitted: bool,
}

pub(super) fn readable(model: &Model, host: &str, recorded: bool) -> bool {
    let lanes = &model.live.publications.lanes;
    model.session.entrance == Entrance::Portal
        && lanes.portal == Freshness::Current
        && lanes.board == Freshness::Current
        && resolve::reachable(model, host)
        && (recorded
            || (resolve::admitted(model)
                && resolve::inbox_current(model)
                && !resolve::host_gap(model, host)))
}
fn detail(model: &Model, host: &str, pane: Option<&String>) -> Option<DetailSession> {
    resolve::selected_detail(
        model,
        &AgentKey {
            host: host.to_owned(),
            pane: pane?.clone(),
        },
    )
    .cloned()
}
fn list_key(model: &Model) -> Option<ListKey> {
    let (host, pane, id) = match &model.inbox.demand {
        Demand::Lead(t) | Demand::Conversation { target: t, .. } => {
            (&t.host, Some(t.pane.clone()), None)
        }
        Demand::Review { host, id, pane: p } => {
            (host, pane(model, host, id, p.as_deref()), Some(id))
        }
        Demand::Question { host, pane, id } if !matches!(resolve::resolve(model), resolve::Resolved::Question(w) if w.id.as_ref()==Some(id)) => {
            (host, pane.clone(), None)
        }
        _ => return None,
    };
    let mut items: Vec<_> = resolve::items(model)
        .iter()
        .filter(|i| {
            i.host == *host
                && i.kind == InboxKind::Review
                && (pane.as_ref() == Some(&i.pane) || id == Some(&i.id))
        })
        .map(|i| (i.id.clone(), i.revision))
        .collect();
    items.sort();
    Some(ListKey {
        host: host.clone(),
        detail: detail(model, host, pane.as_ref()),
        pane,
        window: model.inbox.window,
        attempt: model.review.attempt,
        items,
    })
}
/// First evidence narrows an unknown field. A change to known evidence must still
/// compare unequal in `Read::due`, so the obsolete request is retired.
fn bind_first<T: Clone>(field: &mut Option<T>, evidence: &Option<T>) {
    if field.is_none() {
        field.clone_from(evidence);
    }
}
fn sync_list(model: &mut Model) -> Cmd {
    let Some(key) = list_key(model) else {
        model.review.list = List::default();
        return Cmd::done();
    };
    let readable = readable(model, &key.host, false);
    let cred = model.session.identity();
    let discovering = model.review.list.phase == Phase::Loading
        && matches!(resolve::resolve(model), resolve::Resolved::None);
    let list = &mut model.review.list;
    if list.key.as_ref().is_some_and(|old| old.host != key.host) {
        *list = List::default();
    }
    // Opening a plan can precede both pane discovery and the first agent frame.
    // Bind that first evidence to this read. A known pane/session changing still
    // replaces it. Other pending items still reconfirm absence for their session.
    if let Some(old) = &mut list.key
        && (discovering
            || model
                .review
                .target
                .as_ref()
                .is_some_and(|t| !t.recorded && t.key.host == key.host))
    {
        bind_first(&mut old.pane, &key.pane);
        bind_first(&mut old.detail, &key.detail);
    }
    if !list.due(&key, readable, cred) {
        return Cmd::done();
    }
    let path = HostPath {
        host: key.host.clone(),
    };
    let stamp = model
        .review
        .stamp(cred, super::Owner::Host(key.host.clone()));
    model.review.list.start(key, stamp.clone());
    api_request::portal_write::<ListHostReviews, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path,
        &(),
        move |r| complete(stamp, Completion::List(r)),
    )
}
/// While a new revision's list is loading, its retained older row cannot
/// confirm or disprove the new document that was requested alongside it.
fn expected_summary<'a>(model: &'a Model, key: &DocKey) -> Option<&'a ReviewSummary> {
    summary(model, &key.target.key).filter(|r| {
        model.review.list.current() || key.published.is_none_or(|n| r.revisions as u64 >= n)
    })
}
fn document_key(model: &Model, target: &Target) -> DocKey {
    let mut key = DocKey {
        target: target.clone(),
        window: model.inbox.window,
        detail: None,
        published: None,
        listed: None,
        attempt: model.review.attempt,
    };
    if !target.recorded {
        key.detail = detail(model, &target.key.host, target.pane.as_ref());
        key.published = resolve::items(model)
            .iter()
            .find(|i| {
                i.host == target.key.host
                    && i.id == target.key.id
                    && i.kind == InboxKind::Review
                    && target.pane.as_ref().is_none_or(|p| p == &i.pane)
            })
            .map(|i| i.revision);
        key.listed = expected_summary(model, &key).map(|r| (r.session.clone(), r.revisions));
    }
    key
}
pub(super) fn path(key: &Key) -> ReviewPath {
    ReviewPath {
        host: key.host.clone(),
        id: key.id.clone(),
    }
}
fn sync_doc(model: &mut Model, target: &Target) -> Cmd {
    let key = document_key(model, target);
    let cred = model.session.identity();
    let can_read = readable(model, &target.key.host, target.recorded);
    let doc = &model.review.doc;
    // A first summary can confirm a matching copy or an in-flight GET. In the
    // latter case, leave the issued key unlisted until loaded checks the reply.
    // A conflicting reply will then be replaced once under the listed key.
    let confirms = doc.key.as_ref().is_some_and(|old| old.listed.is_none())
        && expected_summary(model, &key).is_some_and(|row| match doc.phase {
            Phase::Loading => key.published.is_none_or(|n| n == row.revisions as u64),
            Phase::Ready => doc.value.as_ref().is_some_and(|d| matches(row, d)),
            _ => false,
        });
    let unlisted = (confirms && doc.phase == Phase::Loading).then(|| DocKey {
        listed: None,
        ..key.clone()
    });
    let doc = &mut model.review.doc;
    if let Some(old) = &mut doc.key {
        bind_first(&mut old.target.pane, &target.pane);
        bind_first(&mut old.detail, &key.detail);
        if confirms && doc.phase == Phase::Ready {
            old.listed.clone_from(&key.listed);
        }
    }
    if !doc.due(unlisted.as_ref().unwrap_or(&key), can_read, cred) {
        return Cmd::done();
    }
    let stamp = model
        .review
        .stamp(cred, super::Owner::Review(target.key.clone()));
    model.review.doc.start(key, stamp.clone());
    api_request::portal_write::<GetHostReview, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path(&target.key),
        &(),
        move |r| complete(stamp, Completion::Document(r)),
    )
}
fn sync_diff(model: &mut Model, target: &Target) -> Cmd {
    if model.review.tab != Tab::Changes {
        model.review.diff = Changes::default();
        return Cmd::done();
    }
    let Some(doc) = &model.review.doc.value else {
        return Cmd::done();
    };
    let Some(n) = doc.revisions.last().map(|r| r.n).filter(|n| *n > 1) else {
        return Cmd::done();
    };
    let query = DiffQuery { from: n - 1, to: n };
    let key = (model.review.doc.serial().unwrap_or_default(), query);
    let cred = model.session.identity();
    let can_read = model.review.doc.current() && readable(model, &target.key.host, target.recorded);
    if !model.review.diff.due(&key, can_read, cred) {
        return Cmd::done();
    }
    let stamp = model
        .review
        .stamp(cred, super::Owner::Review(target.key.clone()));
    model.review.diff.value = None;
    model.review.diff.start(key, stamp.clone());
    api_request::portal_request::<GetHostReviewDiff, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path(&target.key),
        &query,
        Body::Json(&()),
        move |r| complete(stamp, Completion::Diff(r)),
    )
}
pub(in crate::app) fn sync(model: &mut Model) -> Cmd {
    if model.session.entrance != Entrance::Portal {
        return Cmd::done();
    }
    let mut cmd = sync_list(model);
    let target = selected(model);
    if model.review.target != target {
        // Learning the pane of a direct link still addresses the same host and ID.
        // Keep its eager document read, unless its returned pane contradicts the link.
        let binds_pane = model
            .review
            .target
            .as_ref()
            .zip(target.as_ref())
            .is_some_and(|(old, new)| {
                old.key == new.key
                    && old.recorded == new.recorded
                    && old.pane.is_none()
                    && model
                        .review
                        .doc
                        .value
                        .as_ref()
                        .is_none_or(|d| Some(&d.pane) == new.pane.as_ref())
            });
        if !binds_pane {
            model.review.leave();
        }
        model.review.target.clone_from(&target);
        cmd = cmd.and(render());
    }
    let Some(target) = target else {
        model.review.marker = None;
        return cmd;
    };
    cmd = cmd.and(sync_doc(model, &target));
    if super::project::closed(model, &target) {
        model.review.dismiss_editor();
        model.review.images.clear();
        model.review.tab = Tab::Plan;
    }
    cmd = cmd
        .and(sync_diff(model, &target))
        .and(editor::sync_images(model));
    let marker = Marker {
        list: model.review.list.serial(),
        document: model.review.doc.serial(),
        credential: model.session.identity(),
        permitted: permit(model),
    };
    if model.review.marker.as_ref() != Some(&marker) {
        model.review.bump();
        model.review.marker = Some(marker);
        cmd = cmd.and(render());
    }
    cmd
}

pub(super) fn refusal(
    model: &mut Model,
    stamp: &Stamp,
    failure: &RequestFailure<dogsled_contract::NoError>,
) -> Option<Cmd> {
    if stamp.credential != model.session.identity() {
        return None;
    }
    match failure {
        RequestFailure::SignedOut { .. } | RequestFailure::Denied { .. } => {
            Some(crate::app::session::refused(model, failure.clone()))
        }
        _ => None,
    }
}
pub(super) fn listed(model: &mut Model, stamp: &Stamp, result: Reply<ReviewList>) -> Cmd {
    if !model.review.list.accepts(stamp) {
        return Cmd::done();
    }
    let list = &mut model.review.list;
    let Some(key) = &list.key else {
        return Cmd::done();
    };
    match result {
        Ok(reply) if !reply.gaps.iter().any(|g| g.host == key.host) => {
            let mut rows = reply.reviews;
            for row in &mut rows {
                row.host.clone_from(&key.host);
            }
            list.value = Some(rows);
            list.phase = Phase::Ready;
        }
        Err(f) => {
            if let Some(cmd) = refusal(model, stamp, &f) {
                return cmd;
            }
            model.review.list.phase = Phase::failed("Reviews unavailable", f);
        }
        Ok(_) => {
            list.phase = Phase::failed(
                "Reviews unavailable",
                RequestFailure::Unavailable {
                    message: String::new(),
                },
            );
        }
    }
    render()
}
pub(super) fn matches(row: &ReviewSummary, doc: &Review) -> bool {
    !row.session.is_empty()
        && row.session == doc.session
        && row.path == doc.path
        && row.id == doc.id
        && row.pane == doc.pane
        && doc.revisions.len() == row.revisions
        && doc
            .revisions
            .last()
            .is_some_and(|r| r.n as usize == row.revisions)
}
pub(super) fn accept(state: &mut State, doc: Review) {
    let previous = state.doc.value.as_ref();
    let revision = |d: &Review| d.revisions.last().map(|r| r.n);
    let replaced = previous.is_none_or(|d| {
        d.session != doc.session || d.pane != doc.pane || revision(d) != revision(&doc)
    });
    if replaced || previous.is_some_and(|d| state.general == d.general) {
        state.general.clone_from(&doc.general);
    }
    if replaced || doc.decision.is_some() || doc.dismissed_ms.is_some() {
        state.dismiss_editor();
        state.images.clear();
        state.tab = Tab::Plan;
        state.diff = Changes::default();
    }
    state.doc.value = Some(doc);
}
pub(super) fn loaded(model: &mut Model, stamp: &Stamp, result: Reply<Review>) -> Cmd {
    if !model.review.doc.accepts(stamp) {
        return Cmd::done();
    }
    let Some(key) = model.review.doc.key.as_ref() else {
        return Cmd::done();
    };
    match result {
        Ok(doc)
            if doc.id == key.target.key.id
                && key.target.pane.as_ref().is_none_or(|p| p == &doc.pane)
                && (key.target.recorded
                    || (expected_summary(model, key).is_none_or(|row| matches(row, &doc))
                        && key.listed.as_ref().is_none_or(|(s, n)| {
                            s == &doc.session && *n == doc.revisions.len()
                        })
                        && key.published.is_none_or(|n| {
                            doc.revisions.last().is_some_and(|r| u64::from(r.n) >= n)
                        }))) =>
        {
            if (doc.decision.is_some() || doc.dismissed_ms.is_some()) && !key.target.recorded {
                model.review.settled.insert(key.target.key.clone());
            }
            model.review.doc.phase = Phase::Ready;
            accept(&mut model.review, doc);
        }
        Err(f) => {
            if let Some(cmd) = refusal(model, stamp, &f) {
                return cmd;
            }
            model.review.doc.phase = Phase::failed("Plan unavailable", f);
        }
        Ok(_) => model.review.doc.phase = Phase::invalid("Plan unavailable"),
    }
    render()
}
pub(super) fn diffed(model: &mut Model, stamp: &Stamp, result: Reply<DiffView>) -> Cmd {
    let diff = &mut model.review.diff;
    if !diff.accepts(stamp) {
        return Cmd::done();
    }
    match result {
        Ok(value)
            if diff
                .key
                .is_some_and(|(_, q)| q.from == value.from && q.to == value.to) =>
        {
            diff.value = Some(value);
            diff.phase = Phase::Ready;
        }
        Err(f) => {
            if let Some(cmd) = refusal(model, stamp, &f) {
                return cmd;
            }
            model.review.diff.phase = Phase::failed("Changes unavailable", f);
        }
        Ok(_) => diff.phase = Phase::invalid("Changes unavailable"),
    }
    render()
}
