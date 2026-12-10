use super::{
    act,
    activity::{Edge, count, elapsed},
    ask_card::AskCard,
    composer::Dock,
    events::{Message, assembled},
};
use crate::sled::{SledRun, SledWords};
use crate::{
    components::{
        button::{Button, ButtonVariant},
        collapsible::{Collapsible, CollapsibleContent, CollapsibleTrigger},
        scroll_area::ScrollArea,
    },
    home::{Alert, Screen, Status, use_screen},
};
use dioxus::prelude::*;
use dioxus_icons::lucide::ChevronsUpDown;
use dioxus_primitives::scroll_area::ScrollDirection;
use dogsled_core::app::{
    AgentKey,
    thread::{Anchor, Availability, Fold, HistoryPage, HistoryRow, Intent},
};

// Own only the mounted DOM position. The core owns the history and its page anchors.
const TRACK: &str = r#"
const v = document.querySelector('[data-thread-scroll]');
if (!v) return;
let following = true, anchor, offset;
const records = () => v.querySelectorAll('.conversation-column > [data-record-id]');
const remember = () => {
    const top = v.getBoundingClientRect().top;
    for (const r of records()) {
        const box = r.getBoundingClientRect();
        if (box.bottom > top) { anchor = r.dataset.recordId; offset = box.top - top; return; }
    }
    anchor = null;
};
const scroll = () => { following = v.scrollHeight - v.scrollTop - v.clientHeight < 48; if (!following) remember(); };
const click = e => { const page = e.target.closest('[data-page-kind]'); if (page) { following = page.dataset.pageKind === 'latest'; if (!following) remember(); } };
const position = () => {
    if (following) v.scrollTop = v.scrollHeight;
    else if (anchor) for (const r of records()) if (r.dataset.recordId === anchor) {
        v.scrollTop += r.getBoundingClientRect().top - v.getBoundingClientRect().top - offset; break;
    }
};
const resize = new ResizeObserver(position); resize.observe(v); resize.observe(v.firstElementChild);
const changes = new MutationObserver(position); changes.observe(v, {childList:true, characterData:true, subtree:true});
v.addEventListener('scroll',scroll); v.addEventListener('click',click,true); position();
await dioxus.recv(); resize.disconnect(); changes.disconnect(); v.removeEventListener('scroll',scroll); v.removeEventListener('click',click,true);
"#;
#[component]
pub(crate) fn Chat(target: AgentKey, now: bool) -> Element {
    let mut tracking = use_signal(|| None);
    use_drop(move || {
        if let Some(eval) = tracking.take() {
            let eval: document::Eval = eval;
            let _ = eval.send(true);
        }
    });
    rsx! {
        div { class: "lead-chat",
            ScrollArea {
                class: "conversation-scroll",
                "data-thread-scroll": "true",
                direction: ScrollDirection::Vertical,
                aria_label: "Conversation",
                tabindex: "0",
                onmounted: move |_| tracking.set(Some(document::eval(TRACK))),
                div { class: "conversation-turns",
                    div { class: "conversation-column",
                        Timeline { target: target.clone() }
                        AskCard { target: target.clone() }
                    }
                }
            }
            Dock { target, now }
        }
    }
}
fn complete(screen: Screen, generation: u64, mut page: HistoryPage) -> Option<HistoryPage> {
    for row in &mut page.rows {
        if let HistoryRow::Message(r) = row
            && r.continuation.is_some()
        {
            **r = assembled(screen, generation, *r.clone())?;
        }
    }
    Some(page)
}
#[component]
fn Timeline(target: AgentKey) -> Element {
    let screen = use_screen();
    let t = screen.thread;
    let generation = t.generation(&target);
    // Only oversized records need a local, assembled body. Ordinary records stay
    // mounted and keyed through a splice, even before the continuation effect runs.
    let mut bodies = use_signal(|| None);
    let mut work = use_signal(|| None::<(String, HistoryPage)>);
    use_effect(use_reactive!(|generation| {
        let history = (t.history)();
        let parts = generation.zip(history).map(|(g, p)| {
            let records = p
                .rows
                .into_iter()
                .filter_map(|row| match row {
                    HistoryRow::Message(r) if r.continuation.is_some() => {
                        assembled(screen, g, *r).map(|r| (r.id.clone(), r))
                    }
                    _ => None,
                })
                .collect::<std::collections::BTreeMap<_, _>>();
            (p.generation, records)
        });
        crate::home::set(&mut bodies, parts);
        crate::home::set(&mut work, None);
    }));
    let show_work = use_callback(move |anchor: Anchor| {
        let Some(g) = generation else { return };
        act(screen, g, Intent::Page(anchor.clone()));
        let detail = t
            .detail
            .peek()
            .as_ref()
            .filter(|d| d.anchor == anchor)
            .map(|d| d.page.clone());
        if let Some(page) = detail.and_then(|p| complete(screen, g, p)) {
            work.set(Some((anchor.id, page)));
        }
    });
    let available = generation
        .and_then(|_| (t.availability)())
        .unwrap_or(Availability::Loading);
    let source = t.history.read();
    let page = generation.and(source.as_ref());
    let parts = bodies.read();
    let records = parts
        .as_ref()
        .filter(|(g, _)| page.is_some_and(|p| p.generation == *g))
        .map(|(_, r)| r);
    let rows = page
        .into_iter()
        .flat_map(|p| &p.rows)
        .map(|row| match row {
            HistoryRow::Message(r) => {
                let body = if r.continuation.is_none() {
                    Some(r.as_ref())
                } else {
                    records.and_then(|m| m.get(&r.id))
                };
                if let Some(record) = body {
                    rsx! {
                        Message { key: "{r.id}", record: record.clone() }
                    }
                } else {
                    rsx! {
                        p { key: "{r.id}", "data-record-id": "{r.id}", SledWords { "Loading record" } }
                    }
                }
            }
            HistoryRow::Work(f) => rsx! {
                Work {
                    key: "work:{f.first}",
                    fold: f.clone(),
                    page: work.read()
                        .as_ref()
                        .filter(|(id, p)| id == &f.first && p.generation == f.expand.generation)
                        .map(|(_, p)| p.clone()),
                    show: show_work,
                    close: move |_| work.set(None),
                }
            },
        })
        .collect::<Vec<_>>();
    let navigate = move |intent| {
        if let Some(g) = generation {
            act(screen, g, intent)
        }
    };
    rsx! {
        match available {
            Availability::Loading => rsx! {
                SledRun { "Loading conversation" }
            },
            Availability::Missing => rsx! {
                Status { "This agent is no longer available." }
            },
            Availability::Disconnected => rsx! {
                Status { "Waiting for the host to load this conversation." }
            },
            Availability::HistoryUnavailable => rsx! {
                Alert { "{dogsled_core::app::thread::HISTORY_READ_FAILURE}" }
                if page.is_some() { Status { "Last known conversation" } }
            },
            Availability::LastKnown => rsx! {
                Status { "Last known conversation" }
            },
            Availability::Current => rsx! {},
        }
        if let Some(p) = page {
            if let Some(a) = p.earlier.clone() {
                Button {
                    class: "conversation-earlier-history",
                    variant: ButtonVariant::Ghost,
                    "data-page-kind": "earlier",
                    onclick: move |_| navigate(Intent::Page(a.clone())),
                    "Show earlier history ({p.earlier_records})"
                }
            } else if p.start_truncated {
                p { class: "conversation-history-notice", "Earlier history was not returned." }
            }
            if p.empty {
                Status { "No conversation yet. Send a message to start." }
            }
            {rows.into_iter()}
            if let Some(a) = p.newer.clone() {
                Button {
                    variant: ButtonVariant::Ghost,
                    "data-page-kind": "newer",
                    onclick: move |_| navigate(Intent::Page(a.clone())),
                    "Show newer history"
                }
                Button {
                    variant: ButtonVariant::Ghost,
                    "data-page-kind": "latest",
                    onclick: move |_| navigate(Intent::Latest),
                    "Latest"
                }
            }
        }
        if generation.is_some() && page.is_none_or(|p| p.newer.is_none()) {
            Edge {}
        }
    }
}
#[component]
fn Work(
    fold: Fold,
    page: Option<HistoryPage>,
    show: Callback<Anchor>,
    close: Callback<()>,
) -> Element {
    let mut parts = Vec::new();
    if fold.thoughts + fold.calls > 0 {
        let span = fold
            .elapsed_ms
            .map(|n| format!(" for {}", elapsed(n / 1000)))
            .unwrap_or_default();
        parts.push(format!(
            "Worked{span} · {} · {}",
            count(fold.thoughts, "thought", "thoughts"),
            count(fold.calls, "tool call", "tool calls")
        ));
    }
    if fold.check_ins > 0 {
        parts.push(count(fold.check_ins, "check-in", "check-ins"));
    }
    if fold.later_messages > 0 {
        parts.push(count(
            fold.later_messages,
            "message after the reply",
            "messages after the reply",
        ));
    }
    let label = if parts.is_empty() {
        "Context".into()
    } else {
        parts.join(" · ")
    };
    rsx! {
        div {
            class: "conversation-event conversation-work",
            "data-record-id": "{fold.first}",
            // The approved work row is the summary alone, with no time beside it.
            Collapsible {
                class: "conversation-body",
                open: Some(page.is_some()),
                on_open_change: move |open| if open { show.call(fold.expand.clone()) } else { close.call(()) },
                CollapsibleTrigger { ChevronsUpDown { size: 14, "aria-hidden": "true" } "{label}" }
                CollapsibleContent { "data-part": "turn-work",
                    if let Some(page) = page {
                        if let Some(a) = page.earlier {
                            Button {
                                variant: ButtonVariant::Ghost,
                                onclick: move |_| show.call(a.clone()),
                                "Earlier work"
                            }
                        }
                        for row in page.rows {
                            if let HistoryRow::Message(r) = row {
                                Message { key: "{r.id}", record: *r }
                            }
                        }
                        if let Some(a) = page.newer {
                            Button {
                                variant: ButtonVariant::Ghost,
                                onclick: move |_| show.call(a.clone()),
                                "More work"
                            }
                        }
                    }
                }
            }
        }
    }
}
