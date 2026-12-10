import struct App.FieldView
import SwiftUI

extension AskPage {
    @ViewBuilder var document: some View {
        ForEach(data.blocks.indices, id: \.self) { index in
            if case let .prose(start, _, prose) = data.blocks[index] { proseBlock(prose, start: start) }
        }
        if canAnnotate {
            Text("Hold a passage to add a note.").font(.footnote).foregroundStyle(.secondary)
        }
    }

    var questions: some View {
        ForEach(data.blocks.indices, id: \.self) { index in
            switch data.blocks[index] {
            case let .prose(start, _, prose):
                if data.path == nil { proseBlock(prose, start: start) }
            case let .question(field, _, images):
                askQuestion(field, images: images).id(AskScrollTarget.question(field.id))
            }
        }
    }

    private func proseBlock(_ prose: String, start: UInt64) -> some View {
        Section {
            AskProse(source: prose, start: start,
                     marks: data.notes.map { $0.startLine...max($0.startLine, $0.endLine) },
                     annotate: canAnnotate ? { line in send(.beginNote(startLine: line, endLine: line)) } : nil)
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

/// The core supplies the source range. Splitting within it keeps button targets on source lines.
private struct AskProse: View {
    let source: String
    let start: UInt64
    let marks: [ClosedRange<UInt64>]
    let annotate: ((UInt32) -> Void)?

    var body: some View {
        let lines = source.components(separatedBy: "\n")
        VStack(alignment: .leading, spacing: 6) {
            ForEach(lines.indices, id: \.self) { index in
                let line = lines[index]
                if !line.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    let number = start + UInt64(index)
                    let marked = marks.contains { $0.contains(number) }
                    if let annotate, let target = UInt32(exactly: number) {
                        passage(line, marked: marked)
                            .contentShape(.rect)
                            .contextMenu { Button("Add a passage note", systemImage: "pencil") { annotate(target) } }
                            .accessibilityAction(named: Text("Add a passage note")) { annotate(target) }
                    } else { passage(line, marked: marked).textSelection(.enabled) }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func passage(_ source: String, marked: Bool) -> some View {
        let heading = source.prefix(while: { $0 == "#" }).count
        let body = source.dropFirst(heading)
        let isHeading = (1...6).contains(heading) && body.first == " "
        let text = isHeading ? String(body.dropFirst()) : source
        var markdown = (try? AttributedString(markdown: text, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)))
            ?? AttributedString(text)
        // A passage is text or an annotation target, not a navigation surface.
        for run in Array(markdown.runs) where run.link != nil { markdown[run.range].link = nil }
        return Text(markdown)
            .font(isHeading ? .headline : .body)
            .background(marked ? Color.brandWaitingSoft : .clear, in: .rect(cornerRadius: 4))
            .accessibilityAddTraits(isHeading ? .isHeader : [])
    }
}
