use super::*;
pub use MetricsTool as Tool;
use dogsled_contract::{
    endpoints::{GetMetrics, MetricsQuery},
    metrics::{self as wire, Histogram, ToolRow, WaitKind},
};

use std::cmp::Ordering;
macro_rules! options { ($name:ident,$default:ident,$($v:ident),+) => {
#[derive(Facet,Default,Debug,Clone,Copy,PartialEq,Eq,Serialize,Deserialize)] #[repr(C)] pub enum $name {#[default] $default,$($v),+}
impl From<$name> for wire::$name{fn from(v:$name)->Self{match v{$name::$default=>Self::$default,$($name::$v=>Self::$v),+}}}
}}
options!(Window, Week, Day, Month);
options!(ToolGroup, Tool, Repository, Model, Host, Lead, Harness);
options!(RunGroup, Profile, Model, Harness);
#[derive(Facet, Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Query {
    pub window: Window,
    pub group: ToolGroup,
    pub run_group: RunGroup,
}
impl From<Query> for MetricsQuery {
    fn from(q: Query) -> Self {
        Self {
            window: q.window.into(),
            group: q.group.into(),
            run_group: q.run_group.into(),
        }
    }
}
#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum MetricsIntent {
    Query(Query),
    Filter(String),
    Sort(Column),
    Retry,
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetricsView {
    pub query: Query,
    pub filter: String,
    pub column: Column,
    pub descending: bool,
    pub report: ReportState,
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum ReportState {
    Loading,
    Failed(RequestError),
    Ready(Tables),
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tables {
    pub until_ms: u64,
    pub hosts: Vec<Coverage>,
    pub tools: Vec<Tool>,
    pub injections: Vec<Injection>,
    pub waits: Vec<Wait>,
    pub runs: Vec<Run>,
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Coverage {
    pub host: String,
    pub failed: bool,
    pub indexed_ms: Option<u64>,
    pub minutes_ago: Option<u64>,
    pub transcripts: Option<u64>,
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ErrorRate {
    pub errors: u64,
    pub known_calls: u64,
    pub percent: String,
    pub highlight: bool,
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetricsTool {
    pub tool: String,
    pub group: Option<String>,
    pub calls: u64,
    pub error_rate: Option<ErrorRate>,
    pub durations: Percentiles,
    pub max: Option<String>,
    pub result_p50: Option<u64>,
    pub result_total: u64,
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Injection {
    pub kind: String,
    pub count: u64,
    pub p50: Option<u64>,
    pub total: u64,
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Percentiles {
    pub p50: Option<String>,
    pub p95: Option<String>,
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wait {
    pub kind: String,
    pub answered: u64,
    pub open: u64,
    pub durations: Percentiles,
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub group: String,
    pub done: u64,
    pub ask: u64,
    pub blocked: u64,
    pub closed: u64,
    pub dropped: u64,
    pub running: u64,
    pub queue: Percentiles,
    pub spawn: Percentiles,
    pub to_done: Percentiles,
}
fn duration(ms: u64) -> String {
    if ms < 1_000 {
        return format!("{ms} ms");
    }
    let (unit, scale) = if ms < 60_000 {
        ("s", 1_000)
    } else if ms < 3_600_000 {
        ("min", 60_000)
    } else {
        ("h", 3_600_000)
    };
    let tenths = (u128::from(ms) * 10 + scale / 2) / scale;
    if tenths % 10 == 0 {
        format!("{} {unit}", tenths / 10)
    } else {
        format!("{}.{:01} {unit}", tenths / 10, tenths % 10)
    }
}

fn known_calls(row: &ToolRow) -> u64 {
    row.calls
        .saturating_sub(row.unknown_status)
        .saturating_sub(row.running)
}

fn error_rate(row: &ToolRow) -> Option<(u64, u64)> {
    let known = known_calls(row);
    (known > 0).then_some((row.errors, known))
}

#[derive(Facet, Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Column {
    Tool,
    Group,
    #[default]
    Calls,
    Error,
    P50,
    P95,
    Max,
    ResultP50,
    ResultTotal,
}

impl Column {
    fn compare(self, left: &ToolRow, right: &ToolRow) -> Ordering {
        match self {
            Self::Tool => left.tool.cmp(&right.tool),
            Self::Group => left.group.cmp(&right.group),
            Self::Calls => left.calls.cmp(&right.calls),
            Self::Error => match (error_rate(left), error_rate(right)) {
                (Some((a, b)), Some((c, d))) => {
                    (u128::from(a) * u128::from(d)).cmp(&(u128::from(c) * u128::from(b)))
                }
                (a, b) => a.cmp(&b),
            },
            Self::P50 => left
                .duration
                .quantile(0.5)
                .cmp(&right.duration.quantile(0.5)),
            Self::P95 => left
                .duration
                .quantile(0.95)
                .cmp(&right.duration.quantile(0.95)),
            Self::Max => left
                .duration
                .quantile(1.0)
                .cmp(&right.duration.quantile(1.0)),
            Self::ResultP50 => left.result_p50.cmp(&right.result_p50),
            Self::ResultTotal => left.result_total.cmp(&right.result_total),
        }
    }
}

fn percentiles(h: Option<&Histogram>) -> Percentiles {
    let q = |x| h.and_then(|h| h.quantile(x)).map(duration);
    Percentiles {
        p50: q(0.5),
        p95: q(0.95),
    }
}
#[derive(Default)]
pub(super) struct State {
    q: Query,
    filter: String,
    sort: Option<(Column, bool)>,
    credential: Option<u64>,
    read: Option<Stamp>,
    result: Option<Result<MetricsReport, RequestError>>,
}
pub(super) fn act(m: &mut Model, i: MetricsIntent) -> Cmd {
    let s = &mut m.lead.metrics;
    match i {
        MetricsIntent::Query(q) if s.q != q => {
            s.q = q;
            s.credential = None;
            s.result = None
        }
        MetricsIntent::Filter(f) => s.filter = f,
        MetricsIntent::Sort(c) => {
            let (col, desc) = s.sort.unwrap_or((Column::Calls, true));
            s.sort = Some((
                c,
                if col == c {
                    !desc
                } else {
                    !matches!(c, Column::Group | Column::Tool)
                },
            ))
        }
        MetricsIntent::Retry if matches!(s.result, Some(Err(_))) => s.credential = None,
        _ => return Cmd::done(),
    }
    render()
}
pub(super) fn sync(m: &mut Model) -> Cmd {
    let cred = m.session.identity();
    let s = &mut m.lead.metrics;
    if !m.lead.demand.metrics || s.credential == Some(cred) {
        return Cmd::done();
    }
    s.credential = Some(cred);
    s.result = None;
    let q = s.q;
    let stamp = stamp(m);
    m.lead.metrics.read = Some(stamp);
    api_request::portal_request::<GetMetrics, _, _>(
        m.session.api_url(),
        m.session.token(),
        &(),
        &q.into(),
        Body::Json(&()),
        move |r| completed(stamp, Completion::Report(q, r)),
    )
    .and(render())
}
pub(super) fn received(m: &mut Model, s: Stamp, q: Query, r: Reply<MetricsReport>) -> Cmd {
    if m.lead.metrics.read != Some(s) || s.identity != m.session.identity() || m.lead.metrics.q != q
    {
        return Cmd::done();
    }
    if let Some(c) = refusal(m, s, &r) {
        return c;
    }
    let state = &mut m.lead.metrics;
    state.read = None;
    let query = MetricsQuery::from(q);
    state.result = Some(match r {
        Ok(r)
            if r.version == wire::METRICS_VERSION
                && (r.window, r.tool_group, r.run_group)
                    == (query.window, query.group, query.run_group) =>
        {
            Ok(r)
        }
        Ok(_) => Err(RequestError::InvalidReply {
            view: crate::messages::error(
                "Metrics unavailable",
                "The report does not match the request.",
                None,
            ),
        }),
        Err(f) => Err(common(f, "Metrics unavailable")),
    });
    render()
}
pub(super) fn view(m: &Model) -> MetricsView {
    let s = &m.lead.metrics;
    let (column, descending) = s.sort.unwrap_or((Column::Calls, true));
    let report = match &s.result {
        None => ReportState::Loading,
        Some(Err(e)) => ReportState::Failed(e.clone()),
        Some(Ok(r)) => {
            let filter = s.filter.trim().to_lowercase();
            let mut rows = r
                .tools
                .iter()
                .filter(|t| t.tool.to_lowercase().contains(&filter))
                .collect::<Vec<_>>();
            rows.sort_by(|l, r| {
                let order = column.compare(l, r);
                (if descending { order.reverse() } else { order })
                    .then_with(|| l.tool.cmp(&r.tool))
                    .then_with(|| l.group.cmp(&r.group))
            });
            ReportState::Ready(Tables {
                until_ms: r.until_ms,
                hosts: r
                    .hosts
                    .iter()
                    .map(|h| Coverage {
                        host: h.host.clone(),
                        failed: h.error.is_some(),
                        indexed_ms: h.indexed_ms,
                        minutes_ago: h
                            .indexed_ms
                            .zip(m.home.now_ms)
                            .map(|(i, n)| n.saturating_sub(i) / 60_000),
                        transcripts: h.error.is_none().then_some(h.transcripts),
                    })
                    .collect(),
                tools: rows
                    .into_iter()
                    .map(|t| {
                        let rate = error_rate(t).map(|(a, b)| (u128::from(a), u128::from(b)));
                        Tool {
                            tool: t.tool.clone(),
                            group: (r.tool_group != wire::ToolGroup::Tool)
                                .then(|| t.group.as_deref().unwrap_or(wire::UNATTRIBUTED).into()),
                            calls: t.calls,
                            error_rate: rate.map(|(a, b)| {
                                let pct = (a * 1000 + b / 2) / b;
                                ErrorRate {
                                    errors: t.errors,
                                    known_calls: known_calls(t),
                                    percent: format!("{}.{:01}%", pct / 10, pct % 10),
                                    highlight: a * 100 >= b * 15,
                                }
                            }),
                            durations: percentiles(Some(&t.duration)),
                            max: t.duration.quantile(1.0).map(duration),
                            result_p50: t.result_p50,
                            result_total: t.result_total,
                        }
                    })
                    .collect(),
                injections: r
                    .injections
                    .iter()
                    .map(|i| Injection {
                        kind: i.kind.clone(),
                        count: i.count,
                        p50: i.p50,
                        total: i.total,
                    })
                    .collect(),
                waits: [
                    (WaitKind::Question, "Questions"),
                    (WaitKind::PlanReview, "Plan reviews"),
                    (WaitKind::Ask, "Ask"),
                    (WaitKind::Blocked, "Blocked"),
                ]
                .into_iter()
                .map(|(kind, label)| {
                    let row = r.owner_waits.iter().find(|r| r.kind == kind);
                    Wait {
                        kind: label.into(),
                        answered: row.map_or(0, |r| r.answered),
                        open: row.map_or(0, |r| r.open),
                        durations: percentiles(row.map(|r| &r.wait)),
                    }
                })
                .collect(),
                runs: r
                    .runs
                    .iter()
                    .map(|r| Run {
                        group: r.group.clone(),
                        done: r.outcomes.done,
                        ask: r.outcomes.ask,
                        blocked: r.outcomes.blocked,
                        closed: r.outcomes.closed,
                        dropped: r.outcomes.dropped,
                        running: r.outcomes.running,
                        queue: percentiles(Some(&r.queue_wait)),
                        spawn: percentiles(Some(&r.spawn)),
                        to_done: percentiles(Some(&r.to_done)),
                    })
                    .collect(),
            })
        }
    };
    MetricsView {
        query: s.q,
        filter: s.filter.clone(),
        column,
        descending,
        report,
    }
}
