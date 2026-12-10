//! The old console's report tables, drawn from the core's query-specific projection.
use crate::components::badge::{Badge, BadgeVariant};
use crate::components::button::{Button, ButtonVariant};
use crate::components::card::{Card, CardContent, CardHeader, CardTitle};
use crate::components::input::Input;
use crate::components::select::{Select, SelectOption};
use crate::components::skeleton::Skeleton;
use crate::{
    frame::BackLink,
    home::{Alert, error_view, use_screen},
    routes::Route,
};
use dioxus::prelude::*;
use dogsled_core::app::{
    Event,
    lead::{
        self, Column, Injection, MetricsIntent, Percentiles, Query, ReportState, RunGroup, Tables,
        ToolGroup, Window,
    },
};

const GROUPS: [(ToolGroup, &str); 6] = [
    (ToolGroup::Tool, "Tool"),
    (ToolGroup::Repository, "Repository"),
    (ToolGroup::Model, "Model"),
    (ToolGroup::Host, "Host"),
    (ToolGroup::Lead, "Lead"),
    (ToolGroup::Harness, "Harness"),
];

#[component]
pub(crate) fn Metrics() -> Element {
    let screen = use_screen();
    let metrics = screen.lead.metrics;
    let selected_group = use_memo(move || metrics.read().as_ref().map(|m| m.query.group));
    let Some(m) = metrics() else {
        return rsx! { Skeleton { role: "status", aria_label: "Loading metrics" } };
    };
    let query = m.query;
    let intent = move |intent| screen.send(Event::Lead(lead::Event::Metrics(intent)));
    rsx! {
        section { class: "metrics-page", aria_label: "Metrics",
            header { class: "lead-header metrics-header",
                BackLink { to: Route::home(), label: "Back to Inbox" }
                h1 { "Metrics" }
                div { class: "metrics-window", role: "group", aria_label: "Metrics window",
                    for (value, label) in [(Window::Day, "Day"), (Window::Week, "Week"), (Window::Month, "Month")] {
                        Button { variant: ButtonVariant::Ghost, aria_pressed: query.window == value,
                            onclick: move |_| intent(MetricsIntent::Query(Query { window: value, ..query })), "{label}" }
                    }
                }
            }
            div { class: "metrics-scroll",
                div { class: "metrics-controls",
                    Select::<ToolGroup> { aria_label: "Tool group", value: Some(ReadSignal::from(selected_group)),
                        on_value_change: move |value: Option<ToolGroup>| { if let Some(value) = value { intent(MetricsIntent::Query(Query { group: value, ..query })); } },
                        for (index, (value, label)) in GROUPS.into_iter().enumerate() {
                            SelectOption::<ToolGroup> { index, value, text_value: label, "{label}" }
                        }
                    }
                    Input { r#type: "search", aria_label: "Filter tools", placeholder: "Filter tools", value: m.filter,
                        oninput: move |event: FormEvent| intent(MetricsIntent::Filter(event.value())) }
                }
                match m.report {
                    ReportState::Loading => rsx! { div { class: "metrics-loading", role: "status", aria_label: "Loading metrics", Skeleton {} Skeleton {} Skeleton {} Skeleton {} } },
                    ReportState::Failed(e) => { let v = error_view(&e); rsx! { div { class: "metrics-failure", Alert { "Metrics unavailable" if v.title != "Metrics unavailable" { ": {v.title}" } if let Some(text) = &v.description { " · {text}" } } Button { variant: ButtonVariant::Secondary, onclick: move |_| intent(MetricsIntent::Retry), "Retry" } } } },
                    ReportState::Ready(report) => rsx! { Report { report, query, column: m.column, descending: m.descending, intent } },
                }
            }
        }
    }
}

fn label(column: Column) -> &'static str {
    match column {
        Column::Tool => "Tool",
        Column::Group => "Group",
        Column::Calls => "Calls",
        Column::Error => "Error %",
        Column::P50 => "p50",
        Column::P95 => "p95",
        Column::Max => "Max",
        Column::ResultP50 => "Result p50 (chars)",
        Column::ResultTotal => "Result total (chars)",
    }
}

#[component]
fn Report(
    report: Tables,
    query: Query,
    column: Column,
    descending: bool,
    intent: EventHandler<MetricsIntent>,
) -> Element {
    let run_group_value = query.run_group;
    let selected_run_group = use_memo(use_reactive!(|run_group_value| Some(run_group_value)));
    let grouped = query.group != ToolGroup::Tool;
    let group_label = GROUPS
        .iter()
        .find(|(value, _)| *value == query.group)
        .map_or("Group", |(_, label)| *label);
    let run_group = match query.run_group {
        RunGroup::Profile => "Profile",
        RunGroup::Model => "Model",
        RunGroup::Harness => "Harness",
    };
    rsx! {
        div { class: "metrics-report",
            div { class: "metrics-coverage", aria_label: "Host coverage",
                for host in &report.hosts {
                    if host.failed {
                        Badge { key: "{host.host}", variant: BadgeVariant::Secondary, class: "metrics-filled", "{host.host} · unavailable" }
                    } else {
                        Badge { key: "{host.host}", variant: BadgeVariant::Outline,
                            match (host.minutes_ago,host.indexed_ms) {
                                (Some(age), _) => rsx! { "{host.host} · indexed {age} min ago" },
                                (None,Some(_)) => rsx! { "{host.host} · indexed" },
                                (None,None) => rsx! { "{host.host} · not indexed" },
                            }
                        }
                    }
                }
            }
            Card { class: "metrics-section",
                CardHeader { CardTitle { h2 { "Tool calls" } } }
                CardContent {
                    if report.tools.is_empty() {
                        p { class: "metrics-empty", role: "status", "No tool calls in this window match the filter." }
                    } else {
                        div { class: "metrics-table-scroll", role: "region", aria_label: "Tool calls", tabindex: "0",
                            table {
                                thead { tr {
                                    for field in [Column::Tool, Column::Group, Column::Calls, Column::Error, Column::P50, Column::P95, Column::Max, Column::ResultP50, Column::ResultTotal].into_iter().filter(|field| grouped || *field != Column::Group) {
                                        th { scope: "col", aria_sort: if column != field { "none" } else if descending { "descending" } else { "ascending" },
                                            Button { variant: ButtonVariant::Ghost, onclick: move |_| intent.call(MetricsIntent::Sort(field)),
                                                {if field == Column::Group { group_label } else { label(field) }}
                                                if column == field { if descending { " ▾" } else { " ▴" } }
                                            }
                                        }
                                    }
                                } }
                                tbody {
                                    for row in &report.tools {
                                        tr { key: "{row.tool}:{row.group:?}",
                                            th { scope: "row", class: "metrics-tool", "{row.tool}" }
                                            if grouped { td { "{row.group.as_deref().unwrap_or(\"—\")}" } }
                                            td { "{row.calls}" }
                                            td {
                                                if row.error_rate.as_ref().is_some_and(|r| r.highlight) {
                                                    Badge { variant: BadgeVariant::Secondary, class: "metrics-filled", "{row.error_rate.as_ref().map_or(\"—\", |r| r.percent.as_str())}" }
                                                } else { "{row.error_rate.as_ref().map_or(\"—\", |r| r.percent.as_str())}" }
                                            }
                                            td { "{row.durations.p50.as_deref().unwrap_or(\"—\")}" }
                                            td { "{row.durations.p95.as_deref().unwrap_or(\"—\")}" }
                                            td { "{row.max.as_deref().unwrap_or(\"—\")}" }
                                            td { "{optional_chars(row.result_p50)}" }
                                            td { "{row.result_total}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            {injection_table(&report.injections)}
            Card { class: "metrics-section",
                CardHeader { CardTitle { h2 { "Waiting on you" } } }
                CardContent {
                    div { class: "metrics-table-scroll", role: "region", aria_label: "Owner wait", tabindex: "0",
                        table {
                            thead { tr { th { scope: "col", "Kind" } th { scope: "col", "Answered" } th { scope: "col", "Open" } th { scope: "col", "p50" } th { scope: "col", "p95" } } }
                            tbody {
                                for row in &report.waits { tr { key: "{row.kind}", th { scope: "row", "{row.kind}" } td { "{row.answered}" } td { "{row.open}" } {percentiles(&row.durations)} } }
                            }
                        }
                    }
                }
            }
            Card { class: "metrics-section",
                CardHeader { class: "metrics-runs-header",
                    CardTitle { h2 { "Agent runs" } }
                    Select::<RunGroup> { aria_label: "Run group", value: Some(ReadSignal::from(selected_run_group)),
                        on_value_change: move |value: Option<RunGroup>| { if let Some(value) = value { intent.call(MetricsIntent::Query(Query { run_group: value, ..query })); } },
                        for (index, (value, label)) in [(RunGroup::Profile, "Profile"), (RunGroup::Model, "Model"), (RunGroup::Harness, "Harness")].into_iter().enumerate() {
                            SelectOption::<RunGroup> { index, value, text_value: label, "{label}" }
                        }
                    }
                }
                CardContent {
                    if report.runs.is_empty() {
                        p { class: "metrics-empty", "No agent runs in this window." }
                    } else {
                        div { class: "metrics-table-scroll", role: "region", aria_label: "Agent runs", tabindex: "0",
                            table {
                                thead {
                                    tr {
                                        th { scope: "col", rowspan: "2", "{run_group}" }
                                        th { scope: "col", rowspan: "2", "Done" } th { scope: "col", rowspan: "2", "Ask" }
                                        th { scope: "col", rowspan: "2", "Blocked" } th { scope: "col", rowspan: "2", "Closed" }
                                        th { scope: "col", rowspan: "2", "Dropped" } th { scope: "col", rowspan: "2", "Running" }
                                        th { scope: "colgroup", colspan: "2", "Queue" } th { scope: "colgroup", colspan: "2", "Spawn" } th { scope: "colgroup", colspan: "2", "To done" }
                                    }
                                    tr { for _ in 0..3 { th { scope: "col", "p50" } th { scope: "col", "p95" } } }
                                }
                                tbody {
                                    for row in &report.runs {
                                        tr { key: "{row.group}",
                                            th { scope: "row", "{row.group}" }
                                            td { "{row.done}" } td { "{row.ask}" } td { "{row.blocked}" }
                                            td { "{row.closed}" } td { "{row.dropped}" } td { "{row.running}" }
                                            for histogram in [&row.queue, &row.spawn, &row.to_done] {
                                                {percentiles(histogram)}
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn optional_chars(chars: Option<u64>) -> String {
    chars.map_or_else(|| "—".to_owned(), |chars| chars.to_string())
}

fn injection_table(rows: &[Injection]) -> Element {
    rsx! {
        Card { class: "metrics-section",
            CardHeader { CardTitle { h2 { "Injected messages" } } }
            CardContent {
                if rows.is_empty() {
                    p { class: "metrics-empty", "No injected messages recorded in this window." }
                } else {
                    div { class: "metrics-table-scroll", role: "region", aria_label: "Injected messages", tabindex: "0",
                        table {
                            thead { tr {
                                th { scope: "col", "Kind" }
                                th { scope: "col", "Count" }
                                th { scope: "col", "p50 (chars)" }
                                th { scope: "col", "Total (chars)" }
                            } }
                            tbody {
                                for row in rows {
                                    tr { key: "{row.kind}",
                                        th { scope: "row", "{row.kind}" }
                                        td { "{row.count}" }
                                        td { "{optional_chars(row.p50)}" }
                                        td { "{row.total}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn percentiles(p: &Percentiles) -> Element {
    rsx! { td { "{p.p50.as_deref().unwrap_or(\"—\")}" } td { "{p.p95.as_deref().unwrap_or(\"—\")}" } }
}
