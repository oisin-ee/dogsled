use dogsled_contract::{
    asks::Block,
    questions::{Question, QuestionKind, ResponseItem},
    reviews::Annotation,
};

use super::{AgentKey, Cmd, Document, Intent, Model, reads, render, writable, writes};
use crate::app::{
    draft,
    inbox::form,
    review::{Tab, editor::Draft as NoteDraft},
};

#[derive(Default)]
pub(super) struct Draft {
    pub(super) answers: Vec<ResponseItem>,
    pub(super) general: String,
    pub(super) reason: String,
    pub(super) attempted: bool,
    pub(super) editor: Option<NoteDraft>,
    answers_dirty: bool,
    general_dirty: bool,
}

impl Draft {
    pub(super) fn from_document(doc: &Document) -> Self {
        Self {
            answers: doc.answers.clone(),
            general: doc.general.clone(),
            ..Self::default()
        }
    }

    pub(super) fn update_saved(&mut self, doc: &Document) {
        if !self.answers_dirty {
            self.answers.clone_from(&doc.answers);
        }
        if !self.general_dirty {
            self.general.clone_from(&doc.general);
        }
    }

    pub(super) fn saved_answers(&mut self, doc: &Document) {
        self.answers_dirty = false;
        self.answers.clone_from(&doc.answers);
    }

    pub(super) fn saved_general(&mut self, doc: &Document) {
        self.general_dirty = false;
        self.general.clone_from(&doc.general);
    }

    pub(super) fn answers_to_save(&self) -> Option<Vec<ResponseItem>> {
        self.answers_dirty.then(|| self.answers.clone())
    }

    pub(super) fn general_to_save(&self) -> Option<String> {
        self.general_dirty.then(|| self.general.clone())
    }

    pub(super) fn answer(&self, id: &str) -> Option<&ResponseItem> {
        self.answers.iter().rev().find(|answer| answer.id == id)
    }

    pub(super) fn values(&self, question: &Question) -> form::Values {
        let mut values = form::Values::new();
        if let Some(value) = self
            .answer(&question.id)
            .map(|answer| &answer.value)
            .or(question.recommended.as_ref())
        {
            form::restore(&mut values, question, value);
        }
        values
    }

    fn set_answer(&mut self, answer: ResponseItem) {
        self.answers.retain(|old| old.id != answer.id);
        self.answers.push(answer);
        self.answers_dirty = true;
    }

    pub(super) fn add_image(&mut self, field: String, path: String) {
        let mut attachments = self
            .answer(&field)
            .and_then(|answer| answer.attachments.clone())
            .unwrap_or_default();
        attachments.push(path);
        self.set_answer(ResponseItem {
            id: field,
            value: serde_json::Value::Null,
            attachments: Some(attachments),
        });
    }
}

pub(super) fn question<'a>(model: &'a Model, id: &str) -> Option<&'a Question> {
    model
        .ask
        .read
        .value
        .as_ref()?
        .latest()?
        .questions()
        .find(|question| question.id == id)
}

pub(super) fn image_question(model: &Model, id: &str) -> bool {
    question(model, id).is_some_and(|question| question.kind == QuestionKind::Image)
}

fn edit_field(
    model: &mut Model,
    id: &str,
    edit: impl FnOnce(&mut form::Values, &Question) -> bool,
) -> Cmd {
    let Some(question) = question(model, id) else {
        return Cmd::done();
    };
    let mut values = model.ask.draft.values(question);
    if !edit(&mut values, question) {
        return Cmd::done();
    }
    if let Some(answer) = form::responses(std::slice::from_ref(question), &values).pop() {
        model.ask.draft.set_answer(answer);
    }
    render()
}

pub(super) fn begin(doc: &Document, start_line: u32, end_line: u32) -> Option<Annotation> {
    let revision = doc.latest()?;
    let start_line = start_line as usize;
    let end_line = end_line as usize;
    if start_line == 0
        || end_line < start_line
        || !revision.blocks.iter().any(|block| {
            matches!(block, Block::Prose { start_line: start, end_line: end, .. }
            if *start <= start_line && end_line <= *end)
        })
    {
        return None;
    }
    let quote = revision
        .content
        .lines()
        .skip(start_line - 1)
        .take(end_line - start_line + 1)
        .collect::<Vec<_>>()
        .join("\n");
    if quote.trim().is_empty() {
        return None;
    }
    Some(Annotation {
        id: String::new(),
        revision: revision.n,
        start_line,
        end_line,
        quote,
        comment: String::new(),
        images: Vec::new(),
    })
}

fn open(model: &mut Model, note: Option<Annotation>) -> Cmd {
    if let Some(note) = note.filter(|_| model.ask.draft.editor.is_none()) {
        model.ask.draft.editor = Some(NoteDraft {
            instance: model.ask.next(),
            note,
        });
        render()
    } else {
        Cmd::done()
    }
}

fn editor(model: &mut Model, instance: u64) -> Option<&mut Annotation> {
    model
        .ask
        .draft
        .editor
        .as_mut()
        .filter(|draft| draft.instance == instance)
        .map(|draft| &mut draft.note)
}

fn save_note(model: &mut Model, instance: u64) -> Cmd {
    let Some(note) = editor(model, instance)
        .filter(|note| !note.comment.trim().is_empty() || !note.images.is_empty())
        .cloned()
    else {
        return Cmd::done();
    };
    let Some(doc) = model.ask.read.value.as_ref() else {
        return Cmd::done();
    };
    let mut notes = doc.notes.clone();
    if let Some(old) = notes
        .iter_mut()
        .find(|old| !note.id.is_empty() && old.id == note.id)
    {
        *old = note;
    } else {
        notes.push(note);
    }
    writes::notes(model, notes, Some(instance))
}

fn quote(model: &mut Model, instance: u64) -> Cmd {
    let Some(note) = editor(model, instance) else {
        return Cmd::done();
    };
    let text = crate::app::review::editor::quoted(note);
    let Some(target) = model
        .ask
        .target
        .as_ref()
        .zip(model.ask.read.value.as_ref())
        .map(|(target, doc)| AgentKey {
            host: target.key.host.clone(),
            pane: doc.pane.clone(),
        })
    else {
        return Cmd::done();
    };
    if !draft::append(model, target, &text) {
        return Cmd::done();
    }
    model.ask.draft.editor = None;
    render()
}

pub(super) fn act(model: &mut Model, intent: Intent) -> Cmd {
    match intent {
        Intent::Retry => {
            model.ask.read.invalidate();
            model.ask.diff = super::reads::DiffRead::default();
            return render();
        }
        Intent::Tab(tab) => {
            if model.ask.read.value.as_ref().is_some_and(|doc| {
                doc.is_plan() && (tab != Tab::Changes || doc.revisions.len() > 1)
            }) {
                model.ask.tab = tab;
                return render();
            }
            return Cmd::done();
        }
        Intent::ShowImage { name } => return reads::show(model, name),
        _ => {}
    }
    if !writable(model) {
        return Cmd::done();
    }
    match intent {
        Intent::Choose { field, label } => edit_field(model, &field, |values, question| {
            form::choose(values, question, &label)
        }),
        Intent::EditText { field, text } => edit_field(model, &field, |values, question| {
            form::edit_text(values, question, text)
        }),
        Intent::EditOptionNote { field, label, note } => {
            edit_field(model, &field, |values, question| {
                form::edit_note(values, question, &label, note)
            })
        }
        Intent::EditGeneral { text } => {
            model.ask.draft.general = text;
            model.ask.draft.general_dirty = true;
            render()
        }
        Intent::EditReason { reason } => {
            model.ask.draft.reason = reason;
            render()
        }
        Intent::SaveAnswers => writes::answers(model),
        Intent::SaveGeneral => writes::general(model),
        Intent::BeginNote {
            start_line,
            end_line,
        } => {
            let note = model
                .ask
                .read
                .value
                .as_ref()
                .filter(|doc| doc.is_plan())
                .and_then(|doc| begin(doc, start_line, end_line));
            open(model, note)
        }
        Intent::EditNote { id } => {
            let note = model
                .ask
                .read
                .value
                .as_ref()
                .filter(|doc| doc.is_plan())
                .and_then(|doc| doc.notes.iter().find(|note| note.id == id))
                .cloned();
            open(model, note)
        }
        Intent::NoteComment {
            editor: instance,
            text,
        } => {
            let Some(note) = editor(model, instance) else {
                return Cmd::done();
            };
            note.comment = text;
            render()
        }
        Intent::CancelNote { editor: instance } => {
            if editor(model, instance).is_none() {
                return Cmd::done();
            }
            model.ask.draft.editor = None;
            render()
        }
        Intent::SaveNote { editor } => save_note(model, editor),
        Intent::DeleteNote { id } => {
            let Some(doc) = model.ask.read.value.as_ref().filter(|doc| doc.is_plan()) else {
                return Cmd::done();
            };
            let notes: Vec<_> = doc
                .notes
                .iter()
                .filter(|note| note.id != id)
                .cloned()
                .collect();
            if notes.len() == doc.notes.len() {
                return Cmd::done();
            }
            writes::notes(model, notes, None)
        }
        Intent::UploadNoteImages {
            editor: instance,
            files,
        } if editor(model, instance).is_some() => {
            writes::upload(model, writes::UploadTarget::Note(instance), files.into())
        }
        Intent::RemoveNoteImage {
            editor: instance,
            index,
        } => {
            let Some(note) = editor(model, instance) else {
                return Cmd::done();
            };
            let index = index as usize;
            if index >= note.images.len() {
                return Cmd::done();
            }
            note.images.remove(index);
            render()
        }
        Intent::QuoteNote { editor } => quote(model, editor),
        Intent::UploadAnswerImages { field, files } if image_question(model, &field) => {
            writes::upload(model, writes::UploadTarget::Answer(field), files.into())
        }
        Intent::RemoveAnswerImage { field, index } if image_question(model, &field) => {
            let Some(mut answer) = model.ask.draft.answer(&field).cloned() else {
                return Cmd::done();
            };
            let index = index as usize;
            let Some(paths) = answer
                .attachments
                .as_mut()
                .filter(|paths| index < paths.len())
            else {
                return Cmd::done();
            };
            paths.remove(index);
            model.ask.draft.set_answer(answer);
            render()
        }
        Intent::SendOutcome(kind) => writes::outcome(model, kind),
        _ => Cmd::done(),
    }
}
