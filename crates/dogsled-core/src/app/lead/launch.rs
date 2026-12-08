use super::*;
pub use LeadComposer as Composer;

use crate::app::{lead_start::StartFailure, media, thread::Image};
use dogsled_contract::{
    agents::CreateLeadBody,
    endpoints::{GetModels, StageLeadAttachment},
    models::{ModelRef, ThinkingLevel},
};
#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum DraftIntent {
    Text(String),
    BrowseRepositories(Option<String>),
    Repository(String),
    Location(Option<String>),
    BrowseModels(Option<PickerWindow>),
    Select(Selection),
    DefaultModel,
    Attach {
        content_type: String,
        bytes: Vec<u8>,
    },
    Remove(u64),
    /// Read an image staged by this draft.
    Preview(Option<u64>),
    Start {
        request_nonce: Vec<u8>,
    },
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum RepositoryStatus {
    Loading,
    Current,
    Empty,
    RefreshWarning,
    Unavailable,
    Retained,
    Removed,
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryOption {
    pub slug: String,
    pub description: Option<String>,
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub label: String,
    pub reachable: bool,
    pub load: Option<String>,
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningLead {
    pub title: String,
    pub state: String,
    pub host: String,
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LeadComposer {
    pub revision: u64,
    pub text: String,
    pub repository: Option<String>,
    pub repository_status: RepositoryStatus,
    pub repository_query: Option<String>,
    pub repositories: Vec<RepositoryOption>,
    pub picker: Picker,
    pub models_loading: bool,
    pub model_warning: bool,
    pub model_error: Option<Failure>,
    pub location: Option<String>,
    pub locations: Vec<Location>,
    pub likely_host: Option<String>,
    pub images: Vec<Image>,
    pub preview: Option<media::AttachmentState>,
    pub preview_id: Option<u64>,
    pub uploading: bool,
    pub can_attach: bool,
    pub can_send: bool,
    pub notice: Option<String>,
    pub failure: Option<Failure>,
    pub started: Option<u64>,
    pub running: Vec<RunningLead>,
}
#[derive(Default)]
pub(super) struct Draft {
    pub(super) revision: u64,
    text: String,
    repo: Option<String>,
    hint: Option<String>,
    removed: bool,
    query: Option<String>,
    host: Option<String>,
    model: Option<ModelRef>,
    effort: Option<ThinkingLevel>,
    window: Option<PickerWindow>,
    catalogue: ModelCatalogue,
    models_credential: Option<u64>,
    models_read: Option<Stamp>,
    model_error: Option<Failure>,
    images: Vec<Image>,
    upload: Option<Stamp>,
    submitted: Option<Submission>,
    preview: Option<(u64, Stamp, media::AttachmentState)>,
    notice: Option<String>,
    failure: Option<Failure>,
    started: Option<u64>,
}
#[derive(Clone, Copy)]
struct Submission {
    handle: u64,
    content_edited: bool,
}
impl Draft {
    fn mark_content_edited(&mut self) {
        if let Some(submission) = &mut self.submitted {
            submission.content_edited = true;
        }
    }
}
fn normalized(origin: &str) -> String {
    let s = origin.trim_end_matches('/').trim_end_matches(".git");
    let s = s.split_once("://").map_or(s, |(_, s)| s);
    s.rsplit_once('@')
        .map_or(s, |(_, s)| s)
        .replacen(':', "/", 1)
        .to_lowercase()
}
fn valid_repo(m: &Model) -> bool {
    let p = &m.live.publications;
    let d = &m.lead.draft;
    !d.removed
        && p.lanes.catalogue == Freshness::Current
        && p.lanes.portal == Freshness::Current
        && p.catalogue
            .as_ref()
            .is_some_and(|l| l.repos.iter().any(|r| Some(&r.slug) == d.repo.as_ref()))
}
fn reachable(m: &Model, host: &str) -> bool {
    let p = &m.live.publications;
    p.lanes.board == Freshness::Current
        && p.board()
            .is_some_and(|b| b.hosts.iter().any(|h| h.label == host && h.reachable))
}
fn can_send(m: &Model) -> bool {
    let d = &m.lead.draft;
    valid_repo(m)
        && (!d.text.trim().is_empty() || !d.images.is_empty())
        && d.upload.is_none()
        && d.host.as_ref().is_none_or(|host| reachable(m, host))
        && d.submitted.is_none_or(|s| {
            matches!(
                m.starts.phase(s.handle),
                Some(StartPhase::NotConfirmed | StartPhase::Uncertain(_))
            )
        })
        && !m
            .starts
            .unresolved_opening(d.repo.as_deref().unwrap_or_default(), &d.text, &d.images)
        && d.model.as_ref().is_none_or(|v| {
            d.catalogue
                .models
                .iter()
                .any(|c| &c.model == v && d.effort.is_none_or(|l| c.thinking.contains(&l)))
        })
}
fn settle(m: &mut Model) -> Cmd {
    let d = &mut m.lead.draft;
    let Some(Submission {
        handle,
        content_edited,
    }) = d.submitted
    else {
        return Cmd::done();
    };
    match m.starts.phase(handle) {
        Some(StartPhase::Ready) => {
            // Clear only the input this opening sent, not edits made while it was starting.
            if !content_edited {
                d.text.clear();
                d.images.clear();
                d.preview = None;
            }
        }
        Some(StartPhase::Failed(error)) => d.failure = Some(Failure::Common(error.clone())),
        Some(StartPhase::Refused) => match m.starts.failure(handle) {
            Some(StartFailure::Common(error)) => d.failure = Some(Failure::Common(error.clone())),
            Some(StartFailure::NotAccepted(view)) => {
                d.failure = Some(Failure::Refused(view.clone()))
            }
            _ => d.notice = Some(StartPhase::Refused.status().into()),
        },
        _ => return Cmd::done(),
    }
    d.submitted = None;
    d.revision += 1;
    render()
}
pub(super) fn sync(m: &mut Model) -> Cmd {
    let mut c = settle(m);
    let cred = m.session.identity();
    let d = &mut m.lead.draft;
    if d.upload.is_some_and(|s| s.identity != cred) {
        d.upload = None;
        d.notice = Some("Sign-in changed. The new image was not attached.".into());
        d.revision += 1;
        c = render()
    }
    if d.preview.as_ref().is_some_and(|(id, s, _)| {
        !m.lead.demand.composer || s.identity != cred || !d.images.iter().any(|i| i.id == *id)
    }) {
        d.preview = None;
        c = render()
    }
    if let Some(repo) = &d.repo
        && !d.removed
        && m.live.publications.lanes.catalogue == Freshness::Current
        && m.live
            .publications
            .catalogue
            .as_ref()
            .is_some_and(|list| list.error.is_none() && !list.repos.iter().any(|r| &r.slug == repo))
    {
        d.removed = true;
        d.revision += 1;
        c = render()
    }
    if !m.lead.demand.composer {
        if d.model_error.is_some() {
            d.models_credential = None;
        }
        d.started = None;
        d.query = None;
        d.window = None;
        if let Some(addr) = m.live.selection()
            && let Some(a) = crate::app::inventory(m, &AgentKey::from(addr))
        {
            m.lead.draft.hint = a.repository.as_deref().map(normalized)
        }
        return c;
    }
    if let Some(list) = &m.live.publications.catalogue
        && d.repo.is_none()
        && let Some(r) = list
            .repos
            .iter()
            .find(|r| {
                d.hint
                    .as_ref()
                    .is_some_and(|h| h == &format!("github.com/{}", r.slug.to_lowercase()))
            })
            .or_else(|| list.repos.first())
    {
        d.repo = Some(r.slug.clone());
        d.revision += 1;
        c = render()
    }
    if d.models_credential == Some(cred) {
        return c;
    }
    d.models_credential = Some(cred);
    d.model_error = None;
    let s = stamp(m);
    m.lead.draft.models_read = Some(s);
    api_request::portal_write::<GetModels, _, _>(
        m.session.api_url(),
        m.session.token(),
        &(),
        &(),
        move |r| completed(s, Completion::Models(r)),
    )
    .and(render())
    .and(c)
}
pub(super) fn models(m: &mut Model, s: Stamp, r: Reply<ModelCatalogue>) -> Cmd {
    if m.lead.draft.models_read != Some(s) || s.identity != m.session.identity() {
        return Cmd::done();
    }
    if let Some(c) = refusal(m, s, &r) {
        return c;
    }
    let d = &mut m.lead.draft;
    d.models_read = None;
    match r {
        Ok(mut cat) => {
            if cat.error.is_some() && cat.models.is_empty() {
                cat.models = std::mem::take(&mut d.catalogue.models)
            }
            d.catalogue = cat;
            d.model_error = None
        }
        Err(f) => d.model_error = Some(common(f, "Model list unavailable")),
    }
    render()
}
pub(super) fn act(m: &mut Model, i: DraftIntent) -> Cmd {
    let d = &mut m.lead.draft;
    match i {
        DraftIntent::Text(text) => {
            d.text = text;
            d.mark_content_edited();
        }
        DraftIntent::BrowseRepositories(q) => d.query = q,
        DraftIntent::BrowseModels(w) => d.window = w,
        DraftIntent::Repository(slug)
            if m.live
                .publications
                .catalogue
                .as_ref()
                .is_some_and(|l| l.repos.iter().any(|r| r.slug == slug)) =>
        {
            d.repo = Some(slug);
            d.removed = false;
            d.query = None
        }
        DraftIntent::Location(host)
            if host.as_ref().is_none_or(|h| {
                m.live
                    .publications
                    .board()
                    .is_some_and(|b| b.hosts.iter().any(|v| v.label == *h && v.reachable))
            }) =>
        {
            d.host = host
        }
        DraftIntent::DefaultModel => {
            d.model = None;
            d.effort = None;
            d.window = None
        }
        DraftIntent::Select(selection) => {
            let Some(change) = picker::validate(&d.catalogue.models, d.model.as_ref(), selection)
            else {
                return Cmd::done();
            };
            if let Some(model) = change.model {
                d.effort = d.effort.filter(|l| {
                    d.catalogue
                        .models
                        .iter()
                        .any(|c| c.model == model && c.thinking.contains(l))
                });
                d.model = Some(model)
            }
            if let Some(l) = change.thinking {
                d.effort = Some(l)
            }
            d.window = None
        }
        DraftIntent::Attach {
            content_type,
            bytes,
        } if d.upload.is_none() => {
            if !draft::Attachment::valid(&content_type, &bytes) {
                d.notice = Some("Use a PNG, JPEG or WebP image of at most 10 MiB.".into());
                return render();
            }
            d.mark_content_edited();
            d.notice = None;
            d.failure = None;
            d.revision += 1;
            let s = stamp(m);
            m.lead.draft.upload = Some(s);
            return api_request::portal_request::<StageLeadAttachment, _, _>(
                m.session.api_url(),
                m.session.token(),
                &(),
                &(),
                Body::Raw(&bytes),
                move |r| completed(s, Completion::Upload(r.map(|a| a.name))),
            )
            .and(render());
        }
        DraftIntent::Preview(id) => {
            d.preview = None;
            let Some(image) = id.and_then(|id| d.images.iter().find(|i| i.id == id)) else {
                return render();
            };
            let image = image.clone();
            let s = stamp(m);
            m.lead.draft.preview = Some((image.id, s, media::AttachmentState::Loading));
            return media::get_draft(m, &image.name, move |r| {
                completed(s, Completion::Preview(r))
            })
            .and(render());
        }
        DraftIntent::Remove(id) if d.upload.is_none() => {
            d.images.retain(|i| i.id != id);
            d.mark_content_edited();
        }
        DraftIntent::Start { request_nonce } => {
            if !can_send(m) {
                return Cmd::done();
            }
            let d = &m.lead.draft;
            let Some(repo) = &d.repo else {
                return Cmd::done();
            };
            let body = CreateLeadBody {
                repo: repo.clone(),
                prompt: d.text.clone(),
                attachments: d.images.iter().map(|i| i.name.clone()).collect(),
                host: d.host.clone(),
                model: d.model.clone(),
                thinking: d.effort,
            };
            let Some((handle, c)) = submit(m, &request_nonce, body) else {
                m.lead.draft.notice = Some("Could not generate a unique lead request key.".into());
                return render();
            };
            let d = &mut m.lead.draft;
            d.started = Some(handle);
            d.submitted = Some(Submission {
                handle,
                content_edited: false,
            });
            d.failure = None;
            d.notice = None;
            d.revision += 1;
            return c;
        }
        _ => return Cmd::done(),
    }
    d.revision += 1;
    d.notice = None;
    d.failure = None;
    render()
}
pub(super) fn uploaded(m: &mut Model, s: Stamp, r: Reply<String>) -> Cmd {
    if m.lead.draft.upload != Some(s) || s.identity != m.session.identity() {
        return Cmd::done();
    }
    if let Some(c) = refusal(m, s, &r) {
        return c;
    }
    let d = &mut m.lead.draft;
    d.upload = None;
    d.revision += 1;
    match r {
        Ok(name)
            if !name.trim().is_empty()
                && !matches!(name.as_str(), "." | "..")
                && !name.contains(['/', '\\'])
                && !name.chars().any(char::is_control) =>
        {
            d.images.push(Image { id: s.id, name });
        }
        Ok(_) => d.notice = Some("The service returned no usable image name.".into()),
        Err(f) => d.failure = Some(common(f, "Image not attached")),
    }
    render()
}
pub(super) fn previewed(m: &mut Model, s: Stamp, r: media::Fetched) -> Cmd {
    let Some((_, stamp, state)) = &mut m.lead.draft.preview else {
        return Cmd::done();
    };
    if *stamp != s || s.identity != m.session.identity() {
        return Cmd::done();
    }
    *state = match r {
        media::Fetched::Image {
            content_type,
            bytes,
        } => media::AttachmentState::Ready {
            content_type,
            bytes,
        },
        media::Fetched::SignedOut => {
            return session::refused(
                m,
                RequestFailure::SignedOut {
                    message: String::new(),
                },
            );
        }
        media::Fetched::Denied => return super::super::deny(m),
        media::Fetched::Failed => media::AttachmentState::Failed(RequestError::Unavailable {
            view: crate::messages::error(
                "Preview unavailable",
                "The staged image could not be read.",
                None,
            ),
            message: String::new(),
        }),
    };
    render()
}
pub(super) fn view(m: &Model) -> Composer {
    let d = &m.lead.draft;
    let p = &m.live.publications;
    let list = p.catalogue.as_ref();
    let status = if d.removed {
        RepositoryStatus::Removed
    } else {
        match (&p.lanes.catalogue, list) {
            (Freshness::Waiting, None) => RepositoryStatus::Loading,
            (Freshness::Current, Some(l)) if l.error.is_some() => RepositoryStatus::RefreshWarning,
            (Freshness::Current, Some(l)) if l.repos.is_empty() => RepositoryStatus::Empty,
            (Freshness::Current, Some(_)) => RepositoryStatus::Current,
            (_, Some(l)) if !l.repos.is_empty() => RepositoryStatus::Retained,
            _ => RepositoryStatus::Unavailable,
        }
    };
    let mut repositories = Vec::new();
    if let Some(query) = &d.query {
        let q = query.trim().to_lowercase();
        for r in list.into_iter().flat_map(|l| &l.repos).filter(|r| {
            r.slug.to_lowercase().contains(&q)
                || r.description
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(&q))
        }) {
            repositories.push(RepositoryOption {
                slug: r.slug.clone(),
                description: r.description.clone(),
            })
        }
    }
    let hosts = p.board().into_iter().flat_map(|b| &b.hosts);
    let current = p.lanes.board == Freshness::Current;
    let likely_host = d
        .host
        .is_none()
        .then(|| {
            hosts
                .clone()
                .filter(|h| h.reachable && current)
                .filter_map(|h| {
                    Some((
                        &h.label,
                        f64::from(h.cores) - h.busy.filter(|v| v.is_finite())?,
                    ))
                })
                .min_by(|(a, x), (b, y)| y.total_cmp(x).then(a.cmp(b)))
                .map(|(h, _)| h.clone())
        })
        .flatten();
    let locations = hosts
        .map(|h| Location {
            label: h.label.clone(),
            reachable: current && h.reachable,
            load: h
                .busy
                .filter(|n| n.is_finite())
                .map(|n| format!("{n:.0}/{}", h.cores)),
        })
        .collect();
    let mut running = Vec::new();
    if let Some(repo) = &d.repo {
        let canonical = format!("github.com/{repo}");
        for row in m.home.lead_rows(&canonical) {
            if let Some(a) = crate::app::inventory(m, &row.key) {
                running.push(RunningLead {
                    title: row.title.clone(),
                    state: a.state.clone(),
                    host: row.key.host.clone(),
                })
            }
        }
    }
    Composer {
        revision: d.revision,
        text: d.text.clone(),
        repository: d.repo.clone(),
        repository_status: status,
        repository_query: d.query.clone(),
        repositories,
        picker: picker::project(
            &d.catalogue.models,
            d.model.as_ref(),
            d.effort,
            d.window.as_ref(),
        ),
        models_loading: d.models_read.is_some(),
        model_error: d.model_error.clone(),
        model_warning: d.catalogue.error.is_some(),
        location: d.host.clone(),
        locations,
        likely_host,
        images: d.images.clone(),
        preview_id: d.preview.as_ref().map(|p| p.0),
        preview: d.preview.as_ref().map(|p| p.2.clone()),
        uploading: d.upload.is_some(),
        can_attach: d.upload.is_none(),
        can_send: can_send(m),
        notice: d.notice.clone().or_else(|| {
            let phase = m.starts.phase(d.submitted?.handle)?;
            Some(phase.status().into())
        }),
        failure: d.failure.clone(),
        started: d.started,
        running,
    }
}
