import struct App.AskPassage
import struct App.FieldView
import enum App.MediaView
import SwiftUI
import Textual

extension AskPage {
    /// The whole ask in the agent's order: prose with its pictures, and each question where the agent put it.
    @ViewBuilder var document: some View {
        ForEach(data.blocks.indices, id: \.self) { index in
            switch data.blocks[index] {
            case let .prose(_, _, _, passages, images):
                proseBlock(passages, images: images)
            case let .question(field, _, images):
                askQuestion(field, images: images).id(AskScrollTarget.question(field.id))
            }
        }
        if canAnnotate {
            Text("Hold a passage to add a note.").font(.footnote).foregroundStyle(.secondary)
        }
    }

    private func proseBlock(_ passages: [AskPassage], images: [MediaView]) -> some View {
        Section {
            if passages.contains(where: { !$0.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }) {
                AskProse(passages: passages,
                         marks: data.notes.map { $0.startLine...max($0.startLine, $0.endLine) },
                         annotate: canAnnotate ? { start, end in send(.beginNote(startLine: start, endLine: end)) } : nil)
            }
            ForEach(images.indices, id: \.self) { index in
                QuestionMedia(media: images[index]) { _, name, label in
                    AskImage(name: name, label: label, ask: ask, recover: core.recover, send: send)
                }
            }
        }
    }

    private var canAnnotate: Bool { ask.writable && data.path != nil && ask.editor == nil }

    private func askQuestion(_ field: FieldView, images: [String]?) -> some View {
        QuestionField(field: field, editable: ask.writable, total: data.total,
                      context: data.path == nil && field.number == 1 ? data.description : nil) { edit in
            switch edit {
            case let .text(value): send(.editText(field: field.id, text: value))
            case let .choose(label): send(.choose(field: field.id, label: label))
            case let .note(label, value): send(.editOptionNote(field: field.id, label: label, note: value))
            }
        } hostImage: { _, name, label in
            AskImage(name: name, label: label, ask: ask, recover: core.recover, send: send)
        } answer: {
            if let images {
                AskImages(paths: images, label: "Answer image", ask: ask, recover: core.recover, send: send,
                          remove: ask.writable ? { send(.removeAnswerImage(field: field.id, index: $0)) } : nil)
                if ask.writable {
                    ImageImport { bytes, _ in send(.uploadAnswerImages(field: field.id, files: [bytes])) }
                        .id(ask.control)
                }
            }
        }
    }

    @ViewBuilder var changes: some View {
        if !data.settled.isEmpty {
            Section("Settled in revision \(data.revision - 1)") {
                ForEach(data.settled, id: \.id) { settled in
                    VStack(alignment: .leading) {
                        Text(settled.question).font(.headline)
                        if let answer = settled.answer { Text(answer) }
                        else { Text("No answer recorded").foregroundStyle(.secondary) }
                    }
                }
            }
        }
        if let diff = ask.diff {
            RevisionChanges(diff: diff, recover: core.recover)
            if case .failed = diff { Button("Try again") { send(.retry) } }
        }
    }
}

/// The core splits the prose into Markdown passages, so a note keeps its passage's source lines.
private struct AskProse: View {
    let passages: [AskPassage]
    let marks: [ClosedRange<UInt64>]
    let annotate: ((UInt32, UInt32) -> Void)?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(passages.indices, id: \.self) { index in
                let passage = passages[index]
                let marked = marks.contains { $0.overlaps(passage.startLine...max(passage.startLine, passage.endLine)) }
                // A passage is text or an annotation target, not a navigation surface.
                let text = MarkdownText(source: passage.text, links: false)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(marked ? Color.brandWaitingSoft : .clear, in: .rect(cornerRadius: 4))
                if let annotate, let start = UInt32(exactly: passage.startLine), let end = UInt32(exactly: passage.endLine) {
                    text
                        .contentShape(.rect)
                        .contextMenu { Button("Add a passage note", systemImage: "pencil") { annotate(start, end) } }
                        .accessibilityAction(named: Text("Add a passage note")) { annotate(start, end) }
                } else { text.textual.textSelection(.enabled) }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
