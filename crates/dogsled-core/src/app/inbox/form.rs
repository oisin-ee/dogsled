//! One question form: its values, their defaults, the Submit check and the wire answers.
//! The shell renders the form in `apps/web/src/inbox/form.rs`.

use std::collections::BTreeMap;

use dogsled_contract::questions::{
    ChartMedia, Media, MediaPosition, Pending, Question, QuestionKind, ResponseItem,
};
use serde_json::Value;

use super::{
    ContentView, FieldInput, FieldView, ImageSource, MediaPlacement, MediaView, NoteView,
    OptionView, Weight,
};

/// The label that every choice field offers, as a writable alternative.
const OTHER: &str = "Other";

/// One selected choice and the owner's note on it, as typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) struct Choice {
    label: String,
    note: String,
}

impl Choice {
    fn plain(label: &str) -> Self {
        Self {
            label: label.to_owned(),
            note: String::new(),
        }
    }

    /// A blank note sends the plain label; any other note sends `{option, note}`.
    fn wire(&self) -> Value {
        if self.note.trim().is_empty() {
            Value::String(self.label.clone())
        } else {
            serde_json::json!({ "option": self.label, "note": self.note })
        }
    }
}

/// The value of one answer field. Info, image and unknown fields hold none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) enum FieldValue {
    Single(Option<Choice>),
    Multi(Vec<Choice>),
    Text(String),
}

/// The values of one form, by field ID.
pub(in crate::app) type Values = BTreeMap<String, FieldValue>;

/// The saved answer, including an explicit empty value, replaces any recommendation.
pub(in crate::app) fn restore(values: &mut Values, question: &Question, value: &Value) {
    fn choice(value: &Value) -> Option<Choice> {
        let label = value.as_str().or_else(|| value.get("option")?.as_str())?;
        let note = value
            .get("note")
            .and_then(Value::as_str)
            .unwrap_or_default();
        Some(Choice {
            label: label.to_owned(),
            note: note.to_owned(),
        })
    }
    let field = match question.kind {
        QuestionKind::Single => FieldValue::Single(choice(value)),
        QuestionKind::Multi => FieldValue::Multi(
            value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(choice)
                .collect(),
        ),
        QuestionKind::Text => FieldValue::Text(value.as_str().unwrap_or_default().to_owned()),
        QuestionKind::Image | QuestionKind::Info | QuestionKind::Other(_) => return,
    };
    values.insert(question.id.clone(), field);
}

/// A draft's form: its question and its producer's session. A form of another producer
/// session starts again.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct FormKey {
    pub(super) host: String,
    pub(super) id: String,
    pub(super) session: String,
}

impl FormKey {
    pub(super) fn of(pending: &Pending) -> Self {
        Self {
            host: pending.host.clone(),
            id: pending.id.clone(),
            session: pending.session.clone(),
        }
    }
}

/// The owner's draft of one form: its values, its rejection reason, and whether a Submit
/// was tried.
#[derive(Debug, Clone)]
pub(super) struct Draft {
    pub(super) values: Values,
    pub(super) reason: String,
    pub(super) attempted: bool,
}

impl Draft {
    pub(super) fn new(pending: &Pending) -> Self {
        Self {
            values: initial(&pending.questions.questions),
            reason: String::new(),
            attempted: false,
        }
    }
}

/// A field that takes an answer: single, multi or text.
const fn takes_an_answer(kind: &QuestionKind) -> bool {
    matches!(
        kind,
        QuestionKind::Single | QuestionKind::Multi | QuestionKind::Text
    )
}

/// The recommended labels: a string or a list of strings.
fn recommended(question: &Question) -> Vec<String> {
    match &question.recommended {
        Some(Value::String(label)) => vec![label.clone()],
        Some(Value::Array(labels)) => labels
            .iter()
            .filter_map(|label| label.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

fn slight(question: &Question) -> bool {
    question.conviction.as_ref().and_then(Value::as_str) == Some("slight")
}

/// The values a form starts with: the first recommendation of a single field and every one of
/// a multi field, unless the conviction is slight. A slight recommendation still shows its
/// badge.
pub(super) fn initial(questions: &[Question]) -> Values {
    questions
        .iter()
        .filter_map(|question| {
            let value = match question.kind {
                QuestionKind::Single | QuestionKind::Multi if slight(question) => return None,
                QuestionKind::Single => FieldValue::Single(
                    recommended(question)
                        .first()
                        .map(|label| Choice::plain(label)),
                ),
                QuestionKind::Multi => FieldValue::Multi(
                    recommended(question)
                        .iter()
                        .map(|label| Choice::plain(label))
                        .collect(),
                ),
                _ => return None,
            };
            Some((question.id.clone(), value))
        })
        .collect()
}

/// An option's label: the string, or the object's `label`, or the object's JSON text.
fn option_label(option: &Value) -> String {
    match option {
        Value::String(label) => label.clone(),
        other => other
            .get("label")
            .and_then(Value::as_str)
            .map_or_else(|| other.to_string(), str::to_owned),
    }
}

/// The supplied options, and exactly one `Other` when none is supplied.
fn choice_options(question: &Question) -> Vec<Value> {
    let mut options = question.options.clone().unwrap_or_default();
    if !options.iter().any(|option| option_label(option) == OTHER) {
        options.push(Value::String(OTHER.to_owned()));
    }
    options
}

fn offers(question: &Question, label: &str) -> bool {
    choice_options(question)
        .iter()
        .any(|option| option_label(option) == label)
}

fn selected<'a>(values: &'a Values, id: &str) -> &'a [Choice] {
    match values.get(id) {
        Some(FieldValue::Single(Some(choice))) => std::slice::from_ref(choice),
        Some(FieldValue::Multi(choices)) => choices,
        _ => &[],
    }
}

/// Choose an option: a single field replaces its choice, unless it is chosen already; a multi
/// field toggles it and keeps the other choices' notes. Returns whether a value changed.
pub(in crate::app) fn choose(values: &mut Values, question: &Question, label: &str) -> bool {
    if !offers(question, label) {
        return false;
    }
    match question.kind {
        QuestionKind::Single => {
            if selected(values, &question.id)
                .iter()
                .any(|choice| choice.label == label)
            {
                return false;
            }
            values.insert(
                question.id.clone(),
                FieldValue::Single(Some(Choice::plain(label))),
            );
            true
        }
        QuestionKind::Multi => {
            let mut choices = selected(values, &question.id).to_vec();
            match choices.iter().position(|choice| choice.label == label) {
                Some(position) => {
                    choices.remove(position);
                }
                None => choices.push(Choice::plain(label)),
            }
            values.insert(question.id.clone(), FieldValue::Multi(choices));
            true
        }
        _ => false,
    }
}

/// Type into a text field.
pub(in crate::app) fn edit_text(values: &mut Values, question: &Question, text: String) -> bool {
    if question.kind != QuestionKind::Text {
        return false;
    }
    values.insert(question.id.clone(), FieldValue::Text(text));
    true
}

/// Type the note of a selected choice. A choice that is not selected takes no note.
pub(in crate::app) fn edit_note(
    values: &mut Values,
    question: &Question,
    label: &str,
    note: String,
) -> bool {
    let choices = match values.get_mut(&question.id) {
        Some(FieldValue::Single(Some(choice))) => std::slice::from_mut(choice),
        Some(FieldValue::Multi(choices)) => choices.as_mut_slice(),
        _ => return false,
    };
    let Some(choice) = choices.iter_mut().find(|choice| choice.label == label) else {
        return false;
    };
    choice.note = note;
    true
}

/// A selected `Other` needs its answer before Submit. Reject never checks this.
pub(in crate::app) fn missing_other(questions: &[Question], values: &Values) -> bool {
    questions.iter().any(|question| {
        selected(values, &question.id)
            .iter()
            .any(|choice| choice.label == OTHER && choice.note.trim().is_empty())
    })
}

/// One `{id, value}` per single, multi and text field, in form order. An empty single or
/// text field sends `""`, an empty multi field `[]`. Info, image and unknown fields send
/// nothing, and no answer carries an attachment.
pub(in crate::app) fn responses(questions: &[Question], values: &Values) -> Vec<ResponseItem> {
    questions
        .iter()
        .filter_map(|question| {
            let value = match (&question.kind, values.get(&question.id)) {
                (QuestionKind::Single, Some(FieldValue::Single(Some(choice)))) => choice.wire(),
                (QuestionKind::Multi, Some(FieldValue::Multi(choices))) => {
                    Value::Array(choices.iter().map(Choice::wire).collect())
                }
                (QuestionKind::Text, Some(FieldValue::Text(text))) => Value::String(text.clone()),
                (QuestionKind::Single | QuestionKind::Text, _) => Value::String(String::new()),
                (QuestionKind::Multi, _) => Value::Array(Vec::new()),
                (QuestionKind::Image | QuestionKind::Info | QuestionKind::Other(_), _) => {
                    return None;
                }
            };
            Some(ResponseItem {
                id: question.id.clone(),
                value,
                attachments: None,
            })
        })
        .collect()
}

/// The answer fields that hold a nonblank choice or text, over all answer fields. It counts
/// fields, not options, and it gates nothing: empty fields may be sent.
pub(super) fn answered(questions: &[Question], values: &Values) -> (u32, u32) {
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let fields = questions
        .iter()
        .filter(|question| takes_an_answer(&question.kind));
    let answered = fields
        .clone()
        .filter(|question| match values.get(&question.id) {
            Some(FieldValue::Text(text)) => !text.trim().is_empty(),
            _ => selected(values, &question.id)
                .iter()
                .any(|choice| !choice.label.trim().is_empty()),
        })
        .count();
    (count(answered), count(fields.count()))
}

/// The title: the supplied title, the first question, then "Question".
pub(super) fn title(pending: &Pending) -> String {
    pending
        .questions
        .title
        .clone()
        .or_else(|| {
            pending
                .questions
                .questions
                .first()
                .map(|question| question.question.clone())
        })
        .unwrap_or_else(|| "Question".to_owned())
}

/// A short age without a space: seconds, minutes, hours or days.
pub(super) fn age(ms: u64) -> String {
    match ms / 1000 {
        seconds @ 0..=59 => format!("{seconds}s"),
        seconds @ 60..=3599 => format!("{}m", seconds / 60),
        seconds @ 3600..=86399 => format!("{}h", seconds / 3600),
        seconds => format!("{}d", seconds / 86400),
    }
}

/// Every field in supplied order, numbered from 1.
pub(super) fn fields(pending: &Pending, values: &Values, attempted: bool) -> Vec<FieldView> {
    (1_u32..)
        .zip(&pending.questions.questions)
        .map(|(number, question)| field(&pending.host, number, question, values, attempted))
        .collect()
}

pub(in crate::app) fn field(
    host: &str,
    number: u32,
    question: &Question,
    values: &Values,
    attempted: bool,
) -> FieldView {
    let answer_field = takes_an_answer(&question.kind);
    let weight = match question.weight.as_ref().and_then(Value::as_str) {
        Some("critical") if answer_field => Weight::Critical,
        Some("minor") if answer_field => Weight::Minor,
        _ => Weight::Normal,
    };
    let input = match &question.kind {
        QuestionKind::Single => FieldInput::Single(options(question, values, attempted)),
        QuestionKind::Multi => FieldInput::Multi(options(question, values, attempted)),
        QuestionKind::Text => FieldInput::Text(match values.get(&question.id) {
            Some(FieldValue::Text(text)) => text.clone(),
            _ => String::new(),
        }),
        QuestionKind::Info => FieldInput::Info,
        QuestionKind::Image => {
            FieldInput::Unsupported("Image answers: not supported in the portal yet".to_owned())
        }
        QuestionKind::Other(kind) => FieldInput::Unsupported(format!(
            "Question type {kind}: not supported in the portal yet"
        )),
    };
    let media = question.media.as_ref();
    FieldView {
        id: question.id.clone(),
        number,
        question: question.question.clone(),
        context: question.context.clone(),
        weight,
        content: question.content.as_ref().map(content),
        media: media.map(|media| media_view(host, media)),
        media_placement: match media.map(Media::position) {
            Some(MediaPosition::Below) => MediaPlacement::Below,
            Some(MediaPosition::Side) => MediaPlacement::Side,
            Some(MediaPosition::Above) | None => MediaPlacement::Above,
        },
        input,
    }
}

fn options(question: &Question, values: &Values, attempted: bool) -> Vec<OptionView> {
    let recommended = recommended(question);
    let chosen = selected(values, &question.id);
    choice_options(question)
        .iter()
        .map(|option| {
            let label = option_label(option);
            let other = label == OTHER;
            let note = chosen
                .iter()
                .find(|choice| choice.label == label)
                .map(|choice| NoteView {
                    label: if other {
                        "Your answer"
                    } else {
                        "More context (optional)"
                    }
                    .to_owned(),
                    text: choice.note.clone(),
                    required: other,
                    missing: other && attempted && choice.note.trim().is_empty(),
                });
            OptionView {
                recommended: recommended.contains(&label),
                selected: note.is_some(),
                content: option.get("content").map(content),
                label,
                note,
            }
        })
        .collect()
}

/// A content block: Markdown only for `md` or `markdown` without `showSource`; otherwise its
/// source.
fn content(content: &Value) -> ContentView {
    let source = match content {
        Value::String(text) => text.clone(),
        other => other
            .get("source")
            .and_then(Value::as_str)
            .map_or_else(|| other.to_string(), str::to_owned),
    };
    let markdown = matches!(
        content.get("lang").and_then(Value::as_str),
        Some("md" | "markdown")
    ) && content.get("showSource").and_then(Value::as_bool) != Some(true);
    ContentView { source, markdown }
}

/// The attachment prefix of a producer's image: the owning host serves it.
const ATTACHMENT_PREFIX: &str = "/api/attachments/";

/// The names of the host attachments that a form's image media show, in field order.
pub(super) fn attachments(pending: &Pending) -> impl Iterator<Item = &str> {
    pending
        .questions
        .questions
        .iter()
        .filter_map(|question| match question.media.as_ref()? {
            Media::Image { src, .. } => src.strip_prefix(ATTACHMENT_PREFIX),
            _ => None,
        })
}

fn media_view(host: &str, media: &Media) -> MediaView {
    match media {
        Media::Image {
            src, alt, caption, ..
        } => {
            let source = if let Some(name) = src.strip_prefix(ATTACHMENT_PREFIX) {
                ImageSource::HostAttachment {
                    host: host.to_owned(),
                    name: name.to_owned(),
                }
            } else if src.starts_with("https://") || src.starts_with("http://") {
                ImageSource::Remote(src.clone())
            } else {
                // Inline data is display-only, never a navigation target.
                ImageSource::Inline(src.clone())
            };
            MediaView::Image {
                source,
                alt: alt.clone(),
                caption: caption.clone(),
            }
        }
        Media::Table { table, caption, .. } => MediaView::Table {
            headers: table.headers.clone(),
            rows: table.rows.clone(),
            highlights: table
                .highlights
                .iter()
                .filter_map(|row| u32::try_from(*row).ok())
                .collect(),
            caption: caption.clone(),
        },
        Media::Chart { chart, caption, .. } => MediaView::Chart {
            source: chart_source(chart),
            caption: caption.clone(),
        },
        Media::Mermaid {
            source, caption, ..
        } => MediaView::Mermaid {
            source: source.clone(),
            caption: caption.clone(),
        },
        Media::Html { html, caption, .. } => MediaView::Html {
            html: html.clone(),
            caption: caption.clone(),
        },
        Media::Unknown(_) => MediaView::Unsupported(format!(
            "Media type {}: not supported in the portal yet",
            media.kind_name()
        )),
    }
}

/// A chart as source: its data, then its options, as pretty JSON.
fn chart_source(chart: &ChartMedia) -> String {
    let pretty =
        |value: &Value| serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string());
    match &chart.options {
        Some(options) => format!("{}\n{}", pretty(&chart.data), pretty(options)),
        None => pretty(&chart.data),
    }
}
