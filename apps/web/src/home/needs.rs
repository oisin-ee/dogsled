//! Needs you: the items that wait on the owner, one card per lead, at the top of the
//! list. A card has one primary action: it opens its first
//! item's typed destination. Each later item is its own link.
use dioxus::html::point_interaction::InteractionLocation;
use dioxus::prelude::*;
use dioxus_icons::lucide::{
    CirclePause, ClipboardCheck, FileText, MessageCircleQuestionMark, Terminal, TriangleAlert,
};

use dogsled_core::{
    app::{
        AgentKey, Event,
        home::{NeedCard, NeedItem, NeedKind, NeedPreviewKind, NeedsBadge, Notice, PromptKey},
        inbox::{Event as InboxEvent, ItemKey},
    },
    region::Submission,
};

use super::{Alert, AutoBadge, Status, UnreadDot, use_screen};
use crate::components::badge::{Badge, BadgeVariant};
use crate::components::button::{Button, ButtonVariant};
use crate::components::sidebar::{
    SidebarGroup, SidebarGroupContent, SidebarGroupLabel, SidebarMenu, SidebarMenuButton,
    SidebarMenuButtonSize, SidebarMenuItem,
};
use crate::home::failure_text;
use crate::inbox::DismissButton;
use crate::routes::Route;

/// The route that an item's one action opens: the ask, or the agent's work.
pub fn target(item: &NeedItem) -> Route {
    let host = item.host.clone();
    let pane = item.pane.clone();
    match item.kind {
        NeedKind::Ask => Route::Ask {
            host,
            id: item.id.clone(),
            pane,
        },
        NeedKind::Blocked | NeedKind::Prompt | NeedKind::Idle => Route::Lead { host, pane },
    }
}

/// The badge of the group: a definite count only for a complete inbox. `None` hides the
/// group.
pub fn badge_label(badge: NeedsBadge) -> Option<String> {
    match badge {
        NeedsBadge::Hidden => None,
        NeedsBadge::Unknown => Some("—".to_owned()),
        NeedsBadge::Exact(count) => Some(count.to_string()),
        NeedsBadge::Partial(Some(count)) => Some(format!("{count} known · partial")),
        NeedsBadge::Partial(None) => Some("Partial".to_owned()),
    }
}

/// The kind as the card says it.
pub fn kind_label(kind: NeedKind) -> &'static str {
    match kind {
        NeedKind::Ask => "Ask",
        NeedKind::Prompt => "Prompt",
        NeedKind::Idle => "Idle",
        NeedKind::Blocked => "Blocked",
    }
}

/// The agent that a route shows, by host and pane.
pub fn route_agent(route: &Route) -> Option<(&str, &str)> {
    match route {
        Route::Lead { host, pane }
        | Route::LeadPanel { host, pane, .. }
        | Route::Ask { host, pane, .. } => Some((host.as_str(), pane.as_str())),
        _ => None,
    }
}

#[component]
pub fn NeedsYou(
    badge: NeedsBadge,
    notices: Vec<Notice>,
    cards: Vec<NeedCard>,
    #[props(default)] link_error: Option<String>,
    #[props(default)] current: Option<Route>,
    #[props(default)] on_open: EventHandler<Route>,
    #[props(default = true)] show_heading: bool,
) -> Element {
    let label = match (badge_label(badge), &link_error) {
        (Some(label), _) => label,
        (None, Some(_)) => "—".to_owned(),
        (None, None) => return rsx! {},
    };
    let waiting = !cards.is_empty();
    rsx! {
        SidebarGroup { class: "needs-you", aria_label: "Needs you",
            if show_heading {
                SidebarGroupLabel {
                    span { "Needs you" }
                    Badge { "data-part": "inbox-count", variant: BadgeVariant::Secondary, "data-waiting": waiting, "{label}" }
                }
            }
            if !show_heading && cards.is_empty() && badge == NeedsBadge::Exact(0) {
                Status { "Nothing needs you" }
            }
            if let Some(message) = link_error { Alert { "{message}" } }
            for notice in notices {
                Alert { key: "{notice.text}", "{notice.text}" }
            }
            SidebarGroupContent {
                SidebarMenu {
                    for card in cards {
                        NeedsCard { key: "{card.owner.host}:{card.owner.pane}", card, current: current.clone(), on_open }
                    }
                }
            }
        }
    }
}

pub(super) fn inline_key(item: &ItemKey, option: &PromptKey, busy: bool) -> Option<Event> {
    (option.allowed && !busy).then(|| {
        Event::Inbox(InboxEvent::InlineKey {
            item: item.clone(),
            key: option.key.clone(),
        })
    })
}

#[component]
fn NeedsCard(card: NeedCard, current: Option<Route>, on_open: EventHandler<Route>) -> Element {
    let phone = try_use_context::<crate::frame::ConsoleWidth>()
        .is_some_and(|width| width.0() < crate::frame::PHONE);
    let mut touch = use_signal(|| None);
    let mut suppress_open = use_signal(|| false);
    let Some(item) = card.items.first().cloned() else {
        return rsx! {};
    };
    let kind = item.kind;
    let swipe = item
        .dismiss
        .as_ref()
        .filter(|control| control.allowed)
        .map(|control| control.key.clone());
    let more = card.items.len() - 1;
    let shown = current.as_ref().and_then(route_agent);
    let is_selected = shown.is_some_and(|shown| {
        shown == (item.host.as_str(), item.pane.as_str())
            || shown == (card.owner.host.as_str(), card.owner.pane.as_str())
    });
    let open = current
        .as_ref()
        .is_some_and(|current| card.items.iter().any(|item| &target(item) == current));
    let preview = item.preview.as_ref();
    let lead = preview.map_or(card.title.as_str(), |preview| preview.lead.as_str());
    let plan = preview.is_some_and(|p| p.kind == NeedPreviewKind::PlanReview);
    let questions = preview.map_or(0, |p| p.questions);
    let label = if plan {
        "Plan review"
    } else {
        kind_label(kind)
    };
    let show_kind = !plan && (kind != NeedKind::Ask || questions == 0);
    let age: String = item.age.split_whitespace().collect();
    let summary = format!("{lead} · {label}: {}", item.title);
    let phone_action = preview
        .filter(|p| phone && p.inline_on_phone)
        .map(|p| p.primary_action.as_str());
    let primary = target(&item);
    let primary_for_action = primary.clone();
    let screen = use_screen();
    // The core's feedback on this item's inline key: in flight, or failed with its words.
    let agent = AgentKey {
        host: item.host.clone(),
        pane: item.pane.clone(),
    };
    let key_state = screen
        .inbox
        .keys
        .read()
        .iter()
        .find(|feedback| feedback.target == agent)
        .map(|feedback| feedback.state.clone());
    let busy = key_state == Some(Submission::Pending);
    let key_error = key_state.as_ref().and_then(failure_text);
    let item_key = ItemKey {
        host: item.host.clone(),
        pane: item.pane.clone(),
        id: item.id.clone(),
        revision: item.revision,
    };
    let start_swipe = use_callback(move |event: PointerEvent| {
        suppress_open.set(false);
        if phone && event.pointer_type() == "touch" {
            let p = event.client_coordinates();
            touch.set(Some((p.x, p.y)));
        }
    });
    let finish_swipe = use_callback(move |event: PointerEvent| {
        let start = touch.take();
        let end = event.client_coordinates();
        if let (Some((x, y)), Some(item)) = (start, &swipe) {
            let dx = x - end.x;
            if dx >= 64.0 && dx > 1.5 * (end.y - y).abs() {
                suppress_open.set(true);
                screen.send(Event::Inbox(InboxEvent::Dismiss { item: item.clone() }));
            }
        }
    });
    let body = rsx! {
        span { class: "inbox-tile", "data-idle": kind == NeedKind::Idle,
            // The approved tiles: a clipboard for a plan, a question bubble for questions.
            match kind {
                _ if plan => rsx! { ClipboardCheck { size: 16, "aria-hidden": "true" } },
                NeedKind::Ask => rsx! { MessageCircleQuestionMark { size: 16, "aria-hidden": "true" } },
                NeedKind::Blocked => rsx! { TriangleAlert { size: 16, "aria-hidden": "true" } },
                NeedKind::Prompt => rsx! { Terminal { size: 16, "aria-hidden": "true" } },
                NeedKind::Idle => rsx! { CirclePause { size: 16, "aria-hidden": "true" } },
            }
        }
        span { class: "inbox-card-copy",
            span { class: "inbox-title", "{item.title}" }
            span { class: "inbox-kind",
                span { class: "inbox-place", "{lead}"
                    if show_kind { " · {label}" }
                    if plan || item.revision > 1 { " · Revision {item.revision}" }
                    if questions == 1 { " · 1 question" }
                    else if questions > 1 { " · {questions} questions" }
                }
                if card.auto { AutoBadge {} }
                if more > 0 { span { class: "inbox-more", "+{more}" } }
            }
        }
        span { class: "inbox-age", "{age}" UnreadDot { reply: card.reply.clone() } }
    };
    rsx! {
        SidebarMenuItem { class: "waiting-agent", "data-open": open,
            SidebarMenuButton { is_active: is_selected, size: SidebarMenuButtonSize::Lg, title: "{summary}",
                r#as: move |attributes: Vec<Attribute>| {
                    let body = body.clone();
                    let primary = primary.clone();
                    rsx! {
                        button { r#type: "button", aria_current: is_selected.then_some("true"),
                            onpointerdown: move |event| start_swipe.call(event),
                            onpointercancel: move |_| touch.set(None),
                            onpointerup: move |event| finish_swipe.call(event),
                            onkeydown: move |_| suppress_open.set(false),
                            onclick: move |_| { if !suppress_open() { on_open.call(primary.clone()); } suppress_open.set(false); },
                            ..attributes,
                            {body}
                        }
                    }
                },
            }
            if kind == NeedKind::Prompt && !card.keys.is_empty() {
                // A key goes to the card's first item, through the core; it does not open it.
                div { class: "inbox-keys",
                    for option in card.keys {
                        {
                            let action = inline_key(&item_key, &option, busy);
                            rsx! { Button { key: "{option.key}", variant: ButtonVariant::Secondary, r#type: "button",
                                disabled: action.is_none(), title: "{option.label}", aria_label: "{option.label}",
                                onclick: move |_| if let Some(event) = &action { screen.send(event.clone()); },
                                "{option.key}"
                            } }
                        }
                    }
                }
                if let Some(message) = key_error { Alert { "{message}" } }
            }
            if item.dismiss.is_some() || phone_action.is_some() {
                div { class: "inbox-primary-action",
                    if let Some(control) = item.dismiss.as_ref().filter(|_| !phone || phone_action.is_some()) {
                        DismissButton { control: control.clone(), compact: true }
                    }
                    if let Some(action) = phone_action {
                        Link { class: "frame-new", to: primary_for_action, FileText { size: 14, "aria-hidden": "true" } "{action}" }
                    }
                }
                if let Some(message) = item.dismiss.as_ref().and_then(|control| failure_text(&control.state)) { Alert { "{message}" } }
            }
            for extra in card.items.iter().skip(1) {
                div { key: "{extra.host}:{extra.pane}:{extra.kind:?}:{extra.id}", class: "inbox-extra",
                    div { class: "inbox-extra-row",
                        Link { class: "inbox-later", to: target(extra), title: "{extra.title}", "{extra.title}" }
                        if let Some(control) = extra.dismiss.clone() { DismissButton { control, compact: true } }
                    }
                    if let Some(message) = extra.dismiss.as_ref().and_then(|control| failure_text(&control.state)) {
                        Alert { "{message}" }
                    }
                }
            }
        }
    }
}
