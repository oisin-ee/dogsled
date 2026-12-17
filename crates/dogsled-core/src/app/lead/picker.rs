use super::*;
use dogsled_contract::{
    endpoints::{ChangeAgentSettings, GetAgentSettings},
    models::{ModelChoice, ModelRef, SettingsChange, ThinkingLevel},
};
use std::collections::BTreeMap;
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelId {
    pub provider: String,
    pub id: String,
}
impl From<&ModelRef> for ModelId {
    fn from(v: &ModelRef) -> Self {
        Self {
            provider: v.provider.clone(),
            id: v.id.clone(),
        }
    }
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Selection {
    Model(ModelId),
    Effort(String),
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickerWindow {
    pub query: String,
    pub offset: u32,
    pub limit: u32,
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub model: ModelId,
    pub name: String,
    pub scoped: bool,
    pub selected: bool,
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picker {
    pub label: String,
    pub model: Option<ModelId>,
    pub effort: Option<String>,
    pub levels: Vec<String>,
    pub has_options: bool,
    pub offset: u32,
    pub total: u32,
    pub choices: Vec<Choice>,
}
/// Whether each whitespace-separated term of `query` occurs in one of `fields`, ignoring case.
/// "cliproxy fable" finds the model named "Claude Fable 5.2" of the provider `cliproxy`.
pub(super) fn matches(query: &str, fields: &[&str]) -> bool {
    let fields = fields.iter().map(|f| f.to_lowercase()).collect::<Vec<_>>();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|term| fields.iter().any(|f| f.contains(term)))
}
pub(super) fn project(
    models: &[ModelChoice],
    model: Option<&ModelRef>,
    effort: Option<ThinkingLevel>,
    window: Option<&PickerWindow>,
) -> Picker {
    let chosen = models.iter().find(|c| Some(&c.model) == model);
    let mut result = Picker {
        label: chosen
            .and_then(|c| c.name.clone())
            .or_else(|| model.map(|m| m.id.clone()))
            .unwrap_or_else(|| "Pi default".into()),
        model: model.map(Into::into),
        effort: effort.map(|v| v.as_str().into()),
        levels: chosen
            .into_iter()
            .flat_map(|c| &c.thinking)
            .map(|v| v.as_str().into())
            .collect(),
        has_options: !models.is_empty(),
        offset: 0,
        total: 0,
        choices: Vec::new(),
    };
    if let Some(window) = window {
        for item in models.iter().filter(|c| {
            matches(
                &window.query,
                &[
                    c.name.as_deref().unwrap_or_default(),
                    c.model.pattern().as_str(),
                ],
            )
        }) {
            let i = result.total;
            result.total += 1;
            if i >= window.offset && i - window.offset < window.limit.min(128) {
                result.choices.push(Choice {
                    model: (&item.model).into(),
                    name: item.name.clone().unwrap_or_else(|| item.model.id.clone()),
                    scoped: item.scoped,
                    selected: Some(&item.model) == model,
                })
            }
        }
        result.offset = window.offset.min(result.total)
    }
    result
}
pub(super) fn validate(
    models: &[ModelChoice],
    current: Option<&ModelRef>,
    selection: Selection,
) -> Option<SettingsChange> {
    let (model, thinking) = match selection {
        Selection::Model(id) => {
            let choice = models
                .iter()
                .find(|c| c.model.id == id.id && c.model.provider == id.provider)?;
            (Some(choice.model.clone()), None)
        }
        Selection::Effort(level) => {
            let choice = models.iter().find(|c| Some(&c.model) == current)?;
            (
                None,
                Some(*choice.thinking.iter().find(|l| l.as_str() == level)?),
            )
        }
    };
    Some(SettingsChange { model, thinking })
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum SettingsState {
    Idle,
    Reading,
    Applying,
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionSettings {
    pub target: AgentKey,
    pub generation: u64,
    pub picker: Option<Picker>,
    pub recorded_model: Option<String>,
    pub read_only: bool,
    pub recorded_effort: Option<String>,
    pub read_only_reason: Option<String>,
    pub state: SettingsState,
    pub error: Option<Failure>,
}
#[derive(PartialEq, Eq)]
struct Trigger {
    key: draft::Key,
    credential: u64,
    selection: u64,
    state: String,
    revision: Option<u64>,
    /// Pi publishes its settings after it shows in the snapshot, so a read can come first.
    published: Option<u64>,
}
#[derive(Default)]
pub(super) struct State {
    trigger: Option<Trigger>,
    generation: u64,
    read: Option<Stamp>,
    writes: BTreeMap<draft::Key, Stamp>,
    value: Option<AgentSettings>,
    window: Option<PickerWindow>,
    read_error: Option<Failure>,
    change_error: Option<Failure>,
}
fn trigger(m: &Model) -> Option<Trigger> {
    let key = session_key(m)?;
    let a = super::super::inventory(m, &key.target)?;
    if a.agent.as_deref() != Some("pi") {
        return None;
    }
    let e = super::super::selected_event(m, &key.target)?;
    let state = e.state.clone().unwrap_or_else(|| a.state.clone());
    let revision = (!matches!(&*state, "working" | "running"))
        .then(|| e.revisions.as_ref().map(|r| r.conversation))
        .flatten();
    Some(Trigger {
        key,
        credential: m.session.identity(),
        selection: m.live.selection.id,
        state,
        revision,
        published: e.settings,
    })
}
pub(super) fn sync(m: &mut Model) -> Cmd {
    let t = trigger(m);
    let s = &mut m.lead.picker;
    if t == s.trigger {
        return Cmd::done();
    }
    if t.as_ref().zip(s.trigger.as_ref()).is_none_or(|(a, b)| {
        a.key != b.key || a.credential != b.credential || a.selection != b.selection
    }) {
        s.value = None;
        s.window = None;
        s.read_error = None;
        s.change_error = None
    }
    s.trigger = t;
    s.generation += 1;
    s.read = None;
    read(m)
}
fn read(m: &mut Model) -> Cmd {
    if !available(m) {
        m.lead.picker.trigger = None;
        return render();
    }
    let Some(t) = m.lead.picker.trigger.as_ref() else {
        return render();
    };
    if m.lead.picker.writes.contains_key(&t.key) {
        return render();
    }
    let p = path(&t.key.target);
    let stamp = stamp(m);
    m.lead.picker.read = Some(stamp);
    api_request::portal_write::<GetAgentSettings, _, _>(
        m.session.api_url(),
        m.session.token(),
        &p,
        &(),
        move |r| completed(stamp, Completion::Settings(r)),
    )
    .and(render())
}
fn current(m: &Model, target: &AgentKey, g: u64) -> bool {
    m.lead.picker.generation == g
        && m.lead.picker.trigger.as_ref().is_some_and(|t| {
            t.key.target == *target
                && session_key(m).as_ref() == Some(&t.key)
                && !m.lead.picker.writes.contains_key(&t.key)
        })
}
pub(super) fn browse(m: &mut Model, target: &AgentKey, g: u64, w: Option<PickerWindow>) -> Cmd {
    if !current(m, target, g) {
        return Cmd::done();
    }
    m.lead.picker.window = w;
    render()
}
pub(super) fn change(m: &mut Model, target: &AgentKey, g: u64, selection: Selection) -> Cmd {
    if !current(m, target, g) {
        return Cmd::done();
    }
    let Some(value) = &m.lead.picker.value else {
        return Cmd::done();
    };
    let Some(c) = validate(&value.models, value.model.as_ref(), selection) else {
        return Cmd::done();
    };
    if c.model
        .as_ref()
        .is_some_and(|v| Some(v) == value.model.as_ref())
        || c.thinking == Some(value.thinking)
    {
        return Cmd::done();
    }
    let Some(key) = session_key(m) else {
        return Cmd::done();
    };
    let stamp = stamp(m);
    let s = &mut m.lead.picker;
    s.read = None;
    s.window = None;
    s.read_error = None;
    s.change_error = None;
    s.generation += 1;
    s.writes.insert(key, stamp);
    api_request::portal_write::<ChangeAgentSettings, _, _>(
        m.session.api_url(),
        m.session.token(),
        &path(target),
        &c,
        move |r| completed(stamp, Completion::Settings(r)),
    )
    .and(render())
}
fn failure(f: RequestFailure<SettingsRefusal>) -> Failure {
    crate::app::owner_error(
        f,
        "Pi settings",
        "Pi refused the settings request.",
        "The effective settings are not confirmed.",
        |d| {
            let v = |s| crate::messages::error("Pi settings", s, None);
            match d {
                SettingsRefusal::Unpublished => {
                    Failure::Unpublished(v("This session has not published settings."))
                }
                SettingsRefusal::Refused => {
                    Failure::Refused(v("Pi refused this change or the session changed."))
                }
                SettingsRefusal::Busy => Failure::Busy(v("Pi is busy.")),
                SettingsRefusal::Timeout => {
                    Failure::Timeout(v("Pi did not confirm the change in time."))
                }
            }
        },
    )
}
pub(super) fn received(
    m: &mut Model,
    stamp: Stamp,
    r: Reply<AgentSettings, SettingsRefusal>,
) -> Cmd {
    let s = &mut m.lead.picker;
    let write = s
        .writes
        .iter()
        .find_map(|(k, v)| (*v == stamp).then(|| k.clone()));
    if let Some(key) = &write {
        s.writes.remove(key);
        if s.trigger.as_ref().is_none_or(|t| &t.key != key) {
            return Cmd::done();
        }
        if m.session.identity() != stamp.identity || m.live.selection.id != stamp.selection {
            return read(m);
        }
    } else if s.read != Some(stamp) {
        return Cmd::done();
    }
    if let Some(c) = refusal(m, stamp, &r) {
        return c;
    }
    let s = &mut m.lead.picker;
    s.read = None;
    s.generation += 1;
    s.read_error = None;
    match r {
        Ok(value) => {
            s.value = Some(value);
        }
        Err(f) => {
            s.value = None;
            if write.is_some() {
                s.change_error = Some(failure(f));
                return read(m);
            }
            if !matches!(f, RequestFailure::Declared(SettingsRefusal::Unpublished)) {
                s.read_error = Some(failure(f))
            }
        }
    }
    render()
}
pub(in crate::app) fn view(m: &Model) -> Option<SessionSettings> {
    let t = settings_target(m)?;
    if !crate::app::selected(m, t) {
        return None;
    }
    let a = crate::app::inventory(m, t)?;
    let s = &m.lead.picker;
    let value = s
        .trigger
        .as_ref()
        .filter(|trigger| &trigger.key.target == t && session_key(m).as_ref() == Some(&trigger.key))
        .and(s.value.as_ref());
    let readonly = matches!(a.agent.as_deref(), Some("claude" | "codex"));
    if !readonly && a.agent.as_deref() != Some("pi") {
        return None;
    }
    Some(SessionSettings {
        target: t.clone(),
        generation: s.generation,
        picker: value.map(|v| {
            project(
                &v.models,
                v.model.as_ref(),
                Some(v.thinking),
                s.window.as_ref(),
            )
        }),
        recorded_model: a.model.clone().or_else(|| {
            m.live
                .selected_history()?
                .turns
                .iter()
                .rev()
                .find_map(|turn| match &turn.source {
                    dogsled_contract::agents::Source::Harness { model, .. } => model.clone(),
                    _ => None,
                })
        }),
        read_only: readonly,
        recorded_effort: a.effort.clone(),
        read_only_reason: readonly
            .then(|| "Change model and effort in the terminal for this harness.".into()),
        state: if s
            .trigger
            .as_ref()
            .is_some_and(|t| s.writes.contains_key(&t.key))
        {
            SettingsState::Applying
        } else if s.read.is_some() {
            SettingsState::Reading
        } else {
            SettingsState::Idle
        },
        error: s.change_error.clone().or_else(|| s.read_error.clone()),
    })
}
