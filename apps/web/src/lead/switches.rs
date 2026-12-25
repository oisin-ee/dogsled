use super::{Problem, use_screen};
use crate::components::switch::Switch;
use dioxus::prelude::*;
use dogsled_core::app::{
    AgentKey, Event,
    lead::{self, SwitchState},
};

#[component]
pub(crate) fn Autonomy(id: &'static str, target: Option<AgentKey>) -> Element {
    let screen = use_screen();
    let signal = if target.is_some() {
        screen.lead.agent_switch
    } else {
        screen.lead.fleet_switch
    };
    let control = signal().filter(|s| s.target == target);
    let Some(s) = control else {
        return rsx! { div { class: "autonomy-switch", "Autonomous · —" } };
    };
    let identity = (screen.lead.identity)();
    let enabled = s.enabled && identity.is_some();
    // The label names a locked switch's cause; the full reason is its description, so no
    // sentence takes the header's width from the lead's name.
    rsx! { div { class: "autonomy-switch", title: s.lock_reason.clone(),
        if let Some(on) = s.on {
            Switch { id, checked: Some(on), disabled: !enabled, "aria-description": s.lock_reason.clone(),
                on_checked_change: move |on| if enabled && let Some(identity) = identity {
                    screen.send(Event::Lead(lead::Event::Switch { identity, target: target.clone(), generation: s.generation, on }));
                }
            }
            label { r#for: id, "{s.label}" }
        } else { span { "{s.label} · —" } }
        if !s.unsupported.is_empty() {
            span { class: "autonomy-note", "data-part": "autonomy-unsupported", title: "These hosts run a release without autonomy. Their agents still ask you.", "not on {s.unsupported.join(\", \")}" }
        }
        match s.state { SwitchState::Idle => rsx! {}, SwitchState::Applying => rsx! { span { role: "status", "Applying" } }, SwitchState::AwaitingPublication => rsx! { span { role: "status", "Awaiting publication" } } }
        if let Some(error) = s.failure { Problem { error } }
    } }
}
