//! Page *logical* transcript groups. Fold ranges borrow F1's records; only a bounded
//! window crosses the bridge. No markup or optimistic records enter the transcript.
pub use HistoryTool as Tool;
pub use HistoryWindow as Window;

use super::{AgentKey, Cmd, Intent, Key, Model, Region, composer, render};
use crate::app::home::ReceiptKey;
use dogsled_contract::agents::{
    EndTurnKind, Role, Source, TimeMeaning, ToolStatus, ToolSummary, Turn, latest_record_time,
    reply_edge,
};
use facet::Facet;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::ops::Range;

const WINDOW: usize = 150;
// Each transfer has at most WINDOW rows and WINDOW * TEXT_BYTES bytes of text,
// apart from transcript keys and the fixed presentation envelope. Follow Part to
// assemble the record before rendering Markdown; never truncate it with an ellipsis.
const TEXT_BYTES: usize = 2048;
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    pub generation: u64,
    pub id: String,
    pub window: Window,
}
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum HistoryWindow {
    Earlier,
    From,
    Work { offset: u64 },
    Part { offset: u64 },
}
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryPage {
    pub generation: u64,
    pub rows: Vec<HistoryRow>,
    pub earlier: Option<Anchor>,
    pub newer: Option<Anchor>,
    pub earlier_records: u64,
    pub start_truncated: bool,
    pub empty: bool,
}
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum HistoryRow {
    Message(Box<Record>),
    Work(Fold),
}
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fold {
    pub group: String,
    pub first_ms: Option<u64>,
    pub first: String,
    pub count: u64,
    pub thoughts: u64,
    pub calls: u64,
    pub check_ins: u64,
    pub later_messages: u64,
    pub elapsed_ms: Option<u64>,
    pub expand: Anchor,
}
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub group: String,
    pub id: String,
    pub role: String,
    pub author: String,
    pub source: String,
    pub delivery: Option<String>,
    pub time_ms: Option<u64>,
    pub time_meaning: Option<String>,
    pub text: String,
    pub tool: Option<Tool>,
    pub ending: Option<String>,
    pub read_edge: Option<ReceiptKey>,
    pub continuation: Option<Anchor>,
}
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryTool {
    pub operation: Option<String>,
    pub outcome: String,
    pub earlier_lines: u32,
    pub fields: Vec<Field>,
}
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    /// A later slice of this same value, not another argument with the same label.
    pub continued: bool,
    pub label: String,
    pub value: String,
}

/// A bounded secondary read. The transcript page stays mounted while its owner reads
/// folded work or assembles a long record from consecutive byte slices.
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryDetail {
    pub anchor: Anchor,
    pub page: HistoryPage,
}
impl HistoryPage {
    fn offers(&self, a: &Anchor) -> bool {
        a.generation == self.generation
            && (self.earlier.as_ref() == Some(a)
                || self.newer.as_ref() == Some(a)
                || self.rows.iter().any(|r| match r {
                    HistoryRow::Work(f) => f.expand == *a,
                    HistoryRow::Message(r) => r.continuation.as_ref() == Some(a),
                }))
    }
}
#[derive(Default)]
pub(super) struct State {
    pub(super) detail: Option<HistoryDetail>,
    pub(super) page: Option<HistoryPage>,
    inputs: Option<Inputs>,
    generation: u64,
    anchor: Option<Anchor>,
    reconciled: Option<(u64, u64)>,
}
#[derive(PartialEq, Eq)]
struct Inputs {
    instance: u64,
    frame: u64,
    active: bool,
    assistant: String,
    edge: Option<ReceiptKey>,
    empty_outbox: bool,
}
impl State {
    pub(super) fn reset(&mut self) {
        self.inputs = None;
        self.anchor = None;
        self.page = None;
        self.detail = None;
        self.reconciled = None;
    }
}
pub(super) fn owner(turn: &Turn) -> bool {
    turn.role == Role::User && matches!(turn.source, Source::Harness { .. })
}
fn message(turn: &Turn) -> bool {
    matches!(turn.role, Role::User | Role::Assistant) || turn.pinned().is_some()
}
struct Span {
    group: usize,
    range: Range<usize>,
    fold: bool,
}
fn spans(turns: &[Turn], active: bool) -> Vec<Span> {
    let mut rows = Vec::new();
    let mut offset = 0;
    for group in turns.chunk_by(|_, b| b.role != Role::User) {
        let end = offset + group.len();
        let open =
            active && end == turns.len() || !(group[0].role == Role::User || group[0].is_nudge());
        let mut start = offset;
        let mut pinned = false;
        let mut replied = false;
        for (i, t) in group.iter().enumerate() {
            if t.role == Role::User || t.is_nudge() {
                pinned = false
            }
            if open || i == 0 || message(t) && (!pinned || t.pinned().is_some()) {
                let index = offset + i;
                if start < index {
                    rows.push(Span {
                        group: offset,
                        range: start..index,
                        fold: true,
                    });
                }
                rows.push(Span {
                    group: offset,
                    range: index..index + 1,
                    fold: false,
                });
                start = index + 1;
            }
            pinned |= t.pinned().is_some();
            replied |= pinned;
        }
        if start < end && replied {
            rows.push(Span {
                group: offset,
                range: start..end,
                fold: true,
            });
        } else {
            rows.extend((start..end).map(|i| Span {
                group: offset,
                range: i..i + 1,
                fold: false,
            }));
        }
        offset = end;
    }
    rows
}
fn anchor(generation: u64, t: &Turn, window: Window) -> Anchor {
    Anchor {
        generation,
        id: t.id.clone(),
        window,
    }
}
fn fold(turns: &[Turn], span: &Span, generation: u64) -> Fold {
    let range = span.range.clone();
    let work = &turns[range.clone()];
    let first = &work[0];
    Fold {
        group: turns[span.group].id.clone(),
        first_ms: first.timestamp.as_ref().map(|ts| ts.ms),
        first: first.id.clone(),
        count: work.len() as u64,
        thoughts: work.iter().filter(|t| t.role == Role::Thinking).count() as u64,
        calls: work.iter().filter(|t| t.role == Role::Tool).count() as u64,
        check_ins: work.iter().filter(|t| t.is_nudge()).count() as u64,
        later_messages: work.iter().filter(|t| message(t)).count() as u64,
        elapsed_ms: range
            .start
            .checked_sub(1)
            .and_then(|i| turns[i].timestamp.as_ref())
            .zip(latest_record_time(work))
            .and_then(|(start, end)| end.checked_sub(start.ms)),
        expand: anchor(generation, first, Window::Work { offset: 0 }),
    }
}
fn source(t: &Turn, role: Role, assistant: &str) -> (String, String, Option<String>) {
    match &t.source {
        Source::Harness {
            harness,
            model,
            provider,
        } => {
            let author = match role {
                Role::User => "You",
                Role::Assistant => assistant,
                Role::Thinking => "Thinking",
                Role::Context => "Context",
                Role::Tool => "Tool",
            };
            let mut labels = vec![harness.as_str()];
            if role == Role::Assistant {
                labels.extend(model.as_deref());
                labels.extend(provider.as_deref());
            }
            (author.to_owned(), labels.join(" · "), None)
        }
        Source::Dogsled {
            sender,
            delivery_kind,
        } => (
            sender.clone(),
            format!("Dogsled · {delivery_kind}"),
            Some(
                match delivery_kind.as_str() {
                    "reply" => "Worker reply",
                    "message" => "Incoming message",
                    "task" => "Task received",
                    "ask" => "Worker question",
                    "blocked" => "Worker blocked",
                    "failed" => "Not delivered",
                    "check-in" => "Fleet check-in",
                    "ticket" => "Ticket update",
                    "transfer" => "Transfer notice",
                    _ => "Dogsled delivery",
                }
                .into(),
            ),
        ),
        Source::Custom { custom_type } => (
            custom_type.clone(),
            "Extension context".into(),
            Some(
                match custom_type.as_str() {
                    "todo-reminder" => "Todo reminder",
                    "todo-plan-approved" => "Plan approved",
                    "dogsled:plan-mode" => "Plan mode",
                    "dogsled" => "Dogsled notice",
                    _ => "Extension notice",
                }
                .into(),
            ),
        ),
    }
}
fn operation(name: &str) -> Option<&str> {
    let (server, method) = name.strip_prefix("mcp__")?.rsplit_once("__")?;
    ((server == "dogsled" || server.starts_with("plugin_") && server.ends_with("_dogsled"))
        && !method.is_empty())
    .then_some(method)
}
/// Slice field values at UTF-8 boundaries. Offset counts bytes across the record's
/// display fields; each field also costs one byte, so empty arguments cannot flood a page.
struct Chunk {
    skip: usize,
    left: usize,
    consumed: usize,
    more: bool,
}
impl Chunk {
    fn take(&mut self, s: &str) -> Option<String> {
        let len = s.len() + 1;
        if self.skip >= len {
            self.skip -= len;
            return None;
        }
        if self.left == 0 {
            self.more = true;
            return None;
        }
        let start = std::mem::take(&mut self.skip);
        if !s.is_char_boundary(start) {
            return None;
        }
        let end = s.floor_char_boundary((start + self.left.saturating_sub(1)).min(s.len()));
        if end == start && start < s.len() {
            self.left = 0;
            self.more = true;
            return None;
        }
        let cost = end - start + usize::from(end == s.len());
        self.left -= cost;
        self.consumed += cost;
        if end < s.len() {
            self.more = true;
            self.left = 0
        }
        Some(s[start..end].to_owned())
    }
}
fn tool(t: Option<&ToolSummary>, chunk: &mut Chunk) -> Tool {
    let name = t.and_then(|t| t.name.as_deref());
    let op = name.and_then(operation);
    let call = t.and_then(|t| t.call.as_deref());
    let output = t.and_then(|t| t.output.as_deref());
    let shown = output.map_or(0, |s| s.lines().count() as u32);
    let earlier = t
        .and_then(|t| t.output_lines)
        .unwrap_or(shown)
        .saturating_sub(shown);
    let status = t.map_or(ToolStatus::Unknown, |t| t.status);
    let operation = op.and_then(|s| chunk.take(s));
    let mut fields = Vec::new();
    let mut add = |label: &str, value: &str| {
        let continued = chunk.skip != 0;
        if let Some(value) = chunk.take(value) {
            fields.push(Field {
                continued,
                label: label.into(),
                value,
            })
        }
    };
    let mut outcome = match status {
        ToolStatus::Completed => "Result recorded",
        ToolStatus::Error => "Call failed",
        ToolStatus::Unknown => "No recorded outcome",
    };
    if let Some(method) = op {
        let args = name
            .zip(call)
            .and_then(|(n, c)| c.strip_prefix(n)?.strip_prefix(' '))
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .filter(Value::is_object);
        if let Some(a) = args {
            if let Some(target) = ["name", "target", "pane", "id"]
                .into_iter()
                .find_map(|k| a[k].as_str())
                .or_else(|| a["unit"]["id"].as_str())
            {
                add("Target", target)
            }
            for (key, label) in [
                ("host", "Host"),
                ("cwd", "Directory"),
                ("timeout", "Timeout"),
                ("idle_timeout", "Idle timeout"),
                ("branch", "Branch"),
                ("profile", "Profile"),
            ] {
                if let Some(s) = a[key].as_str() {
                    add(label, s)
                }
            }
            if method == "run"
                && let Some(argv) = a["cmd"]
                    .as_array()
                    .filter(|a| a.iter().all(Value::is_string))
            {
                for arg in argv.iter().filter_map(Value::as_str) {
                    add("Argument", arg)
                }
            }
            if method == "decide"
                && let Some(title) = a["title"].as_str()
            {
                add("Decision", title)
            }
        }
        if status == ToolStatus::Completed {
            if method == "decide" {
                outcome = "Decision recorded"
            }
            if let Some(r) = output
                .filter(|_| earlier == 0)
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
            {
                match method {
                    "run" | "spawn" if r["queued"] == true && r["ticket"].is_string() => {
                        outcome = "Ticket returned";
                        add("Ticket", r["ticket"].as_str().unwrap_or_default());
                    }
                    "run" if r["launch_confirmed_ms"].is_u64() && r["id"].is_string() => {
                        outcome = "Launch confirmed";
                        add("ID", r["id"].as_str().unwrap_or_default());
                    }
                    "read" if r["kind"] == "job" => {
                        if let Some(s) = r["tail"].as_str() {
                            add("Job output", s)
                        }
                    }
                    "read" if r["kind"] == "agent" => {
                        if let Some(s) = r["reply"].as_str() {
                            add("Worker reply", s)
                        }
                    }
                    "inbox" => {
                        if let Some((rx, tx)) = r["received"].as_array().zip(r["sent"].as_array()) {
                            add(
                                "Inbox",
                                &format!("{} received · {} sent", rx.len(), tx.len()),
                            )
                        }
                    }
                    "status" => {
                        if let Some(rows) = r["rows"].as_array() {
                            add("Fleet items", &rows.len().to_string())
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    add("Recorded call", call.or(name).unwrap_or("Unnamed tool"));
    if let Some(s) = output {
        add("Output", s)
    }
    Tool {
        operation,
        outcome: outcome.into(),
        earlier_lines: earlier,
        fields,
    }
}
fn record(t: &Turn, group: &str, inputs: &Inputs, generation: u64, offset: usize) -> HistoryRow {
    let pinned = t.pinned();
    let role = if pinned.is_some() {
        Role::Assistant
    } else {
        t.role
    };
    let (author, source, delivery) = source(t, role, &inputs.assistant);
    let time = t.timestamp.as_ref();
    let mut chunk = Chunk {
        skip: offset,
        left: TEXT_BYTES,
        consumed: 0,
        more: false,
    };
    // Attribution is recorded data too: paginate unusually long names or model labels
    // rather than letting them bypass the record payload budget.
    let author = chunk.take(&author).unwrap_or_default();
    let source = chunk.take(&source).unwrap_or_default();
    let text = if role == Role::Tool {
        String::new()
    } else {
        chunk.take(&t.text).unwrap_or_default()
    };
    let tool = (role == Role::Tool).then(|| tool(t.tool.as_ref(), &mut chunk));
    let time_meaning = time.map(|ts| match ts.meaning {
        TimeMeaning::Created => "Dogsled delivery created",
        TimeMeaning::Recorded => "Transcript entry recorded",
        TimeMeaning::Message if role == Role::Assistant && matches!(&t.source, Source::Harness {harness,..} if harness.eq_ignore_ascii_case("pi")) => "Request started (not response completion)",
        TimeMeaning::Message => "Harness message time",
    }.into());
    let continuation = chunk.more.then(|| {
        anchor(
            generation,
            t,
            Window::Part {
                offset: (offset + chunk.consumed) as u64,
            },
        )
    });
    HistoryRow::Message(Box::new(Record {
        group: group.to_owned(),
        id: t.id.clone(),
        role: match role {
            Role::User => "user",
            Role::Tool => "tool",
            Role::Context => "context",
            Role::Thinking => "thinking",
            Role::Assistant => "assistant",
        }
        .into(),
        author,
        source,
        delivery,
        time_ms: time.map(|t| t.ms),
        time_meaning,
        text,
        tool,
        ending: pinned.map(EndTurnKind::as_str).map(str::to_owned),
        read_edge: inputs
            .edge
            .as_ref()
            .filter(|edge| edge.id == t.id && !chunk.more)
            .cloned(),
        continuation,
    }))
}
fn project(
    h: &crate::live::History,
    inputs: &Inputs,
    generation: u64,
    at: Option<&Anchor>,
) -> HistoryPage {
    let turns = &h.turns;
    let spans = spans(turns, inputs.active);
    let mut page = HistoryPage {
        generation,
        rows: Vec::new(),
        earlier: None,
        newer: None,
        earlier_records: 0,
        start_truncated: false,
        empty: turns.is_empty() && !h.truncated && inputs.empty_outbox,
    };
    let index = at.and_then(|a| turns.iter().position(|t| t.id == a.id));
    let pos = index.and_then(|i| spans.iter().position(|s| s.range.contains(&i)));
    let (start, end) = match at.map(|a| &a.window).zip(pos) {
        Some((Window::Part { offset }, pos)) => {
            if let Some(t) = index.and_then(|i| turns.get(i)) {
                page.rows.push(record(
                    t,
                    &turns[spans[pos].group].id,
                    inputs,
                    generation,
                    *offset as usize,
                ));
            }
            return page;
        }
        Some((Window::Work { offset }, pos)) if spans[pos].fold => {
            let span = &spans[pos].range;
            let first = &turns[span.start];
            let start = span.start.saturating_add(*offset as usize).min(span.end);
            let end = (start + WINDOW).min(span.end);
            page.rows = turns[start..end]
                .iter()
                .map(|t| record(t, &turns[spans[pos].group].id, inputs, generation, 0))
                .collect();
            page.earlier = (*offset > 0).then(|| {
                anchor(
                    generation,
                    first,
                    Window::Work {
                        offset: offset.saturating_sub(WINDOW as u64),
                    },
                )
            });
            page.newer = (end < span.end).then(|| {
                anchor(
                    generation,
                    first,
                    Window::Work {
                        offset: (end - span.start) as u64,
                    },
                )
            });
            return page;
        }
        Some((Window::Earlier, at)) => {
            // Keep the visible boundary in both windows so the shell can anchor it.
            let start = at.saturating_sub(WINDOW / 2);
            (start, (start + WINDOW).min(spans.len()))
        }
        Some((Window::From, start)) => (start, (start + WINDOW).min(spans.len())),
        _ => {
            let i = turns.len().saturating_sub(WINDOW);
            let first = turns[..i.saturating_add(1).min(turns.len())]
                .iter()
                .rposition(|t| t.role == Role::User)
                .unwrap_or(0);
            let start = spans.partition_point(|s| s.range.end <= first);
            (start.max(spans.len().saturating_sub(WINDOW)), spans.len())
        }
    };
    page.earlier_records = spans.get(start).map_or(0, |s| s.range.start as u64);
    page.start_truncated = start == 0 && h.truncated;
    if start > 0 {
        page.earlier = Some(anchor(
            generation,
            &turns[spans[start].range.start],
            Window::Earlier,
        ))
    }
    if end < spans.len() {
        page.newer = Some(anchor(
            generation,
            &turns[spans[end.saturating_sub(WINDOW / 2).max(start + 1)]
                .range
                .start],
            Window::From,
        ))
    }
    page.rows = spans[start..end]
        .iter()
        .map(|s| {
            if s.fold {
                HistoryRow::Work(fold(turns, s, generation))
            } else {
                record(
                    &turns[s.range.start],
                    &turns[s.group].id,
                    inputs,
                    generation,
                    0,
                )
            }
        })
        .collect();
    page
}
pub(super) fn navigate(model: &mut Model, intent: Intent) -> Cmd {
    let s = &mut model.thread.history;
    match intent {
        Intent::Latest => s.anchor = None,
        Intent::Page(a)
            if s.page.as_ref().is_some_and(|p| p.offers(&a))
                || s.detail.as_ref().is_some_and(|d| d.page.offers(&a)) =>
        {
            match a.window {
                Window::Earlier | Window::From => s.anchor = Some(a),
                Window::Part { .. } | Window::Work { .. } => {
                    let (Some(h), Some(inputs)) =
                        (model.live.selected_history(), s.inputs.as_ref())
                    else {
                        return Cmd::done();
                    };
                    let mut page = checked_page(h, inputs, s.generation, Some(&a));
                    // A long record inside an expanded fold must not retire the other
                    // children or either paging control of this work window.
                    if matches!(a.window, Window::Part { .. })
                        && let Some(d) = &mut s.detail
                        && d.page.offers(&a)
                        && let Some(row) = d
                            .page
                            .rows
                            .iter_mut()
                            .find(|r| matches!(r, HistoryRow::Message(r) if r.id == a.id))
                        && let Some(part) = page.rows.pop()
                    {
                        *row = part;
                        d.anchor = a;
                    } else {
                        s.detail = Some(HistoryDetail { anchor: a, page });
                    }
                    return render();
                }
            }
        }
        _ => return Cmd::done(),
    }
    s.detail = None;
    s.page = None;
    render()
}
fn edge(model: &Model, key: &Key, active: bool) -> Option<ReceiptKey> {
    if active || !super::healthy(model, key) || !model.live.selection.transcript_current {
        return None;
    }
    let reply = crate::app::inventory(model, &key.target)?.reply.as_ref()?;
    if reply.session != key.session {
        return None;
    }
    Some(ReceiptKey {
        host: key.target.host.clone(),
        pane: key.target.pane.clone(),
        session: key.session.clone(),
        id: reply.id.clone(),
    })
}
impl Model {
    /// A Ready publication can arrive after history for this native session. Reconcile
    /// immediately rather than waiting for another turn or a route observation.
    pub(in crate::app) fn consume_lead_opening(&mut self) {
        if let Some(key) = self.thread.key().cloned()
            && composer::seed(self, &key)
        {
            self.thread.history.reconciled = None;
            sync(self)
        }
    }
}
pub(super) fn sync(model: &mut Model) {
    let Some(key) = model.thread.key().cloned() else {
        model.thread.history.reset();
        return;
    };
    let Some(h) = model.live.selected_history() else {
        model.thread.history.reset();
        return;
    };
    let token = (model.thread.generation, model.thread.history_frame);
    if model.thread.history.reconciled != Some(token) {
        composer::reconcile(&mut model.thread.composer, &key, &h.turns);
        model.thread.history.reconciled = Some(token);
    }
    if !model.thread.wants(Region::History) {
        model.thread.history.page = None;
        model.thread.history.detail = None;
        model.thread.history.anchor = None;
        return;
    }
    let active = super::activity::working(model, &key.target);
    let assistant = assistant(model, &key.target);
    let inputs = Inputs {
        instance: token.0,
        frame: token.1,
        active,
        assistant,
        edge: edge(model, &key, active),
        empty_outbox: model.thread.composer.empty(&key)
            && model.live.selection.transcript_current
            && super::connected(model, &key.target),
    };
    let s = &mut model.thread.history;
    if s.inputs.as_ref() != Some(&inputs) {
        s.detail = None;
        s.generation = s.generation.wrapping_add(1);
        s.page = None;
        s.inputs = Some(inputs);
    }
    if s.page.is_none()
        && let Some(inputs) = s.inputs.as_ref()
    {
        s.page = Some(checked_page(h, inputs, s.generation, s.anchor.as_ref()));
    }
}
fn checked_page(
    h: &crate::live::History,
    inputs: &Inputs,
    generation: u64,
    anchor: Option<&Anchor>,
) -> HistoryPage {
    let mut page = project(h, inputs, generation, anchor);
    if let Some(expected) = &inputs.edge
        && !reply_edge(&h.turns).is_some_and(|t| t.id == expected.id)
    {
        for row in &mut page.rows {
            if let HistoryRow::Message(r) = row {
                r.read_edge = None;
            }
        }
    }
    page
}
/// The byline of the agent's replies: its own name, else, for a generated name such as
/// `lead-r-…`, the title that its Leads row shows, as in the approved thread mocks.
fn assistant(model: &Model, target: &AgentKey) -> String {
    crate::app::inventory(model, target)
        .and_then(|a| crate::app::home::navigation::readable(a.name.as_deref()))
        .map(str::to_owned)
        .or_else(|| target.title(model, None))
        .unwrap_or_else(|| "Assistant".into())
}
