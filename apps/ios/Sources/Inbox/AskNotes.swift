import struct App.Editor
import SwiftUI

extension AskPage {
    func notes(jump: @escaping (String) -> Void) -> some View {
        Group {
            if data.total > 0 {
                Section("Open questions") {
                    ForEach(data.blocks.indices, id: \.self) { index in
                        if case let .question(field, answered, images) = data.blocks[index],
                           field.input != .info || images != nil {
                            Button { jump(field.id) } label: {
                                Label(field.question, systemImage: answered ? "checkmark.circle" : "circle")
                            }
                            .accessibilityValue(answered ? "Answered" : "Not answered")
                        }
                    }
                }
            }
            Section("Your notes") {
                if data.notes.isEmpty { Text("No passage notes") }
                ForEach(data.notes, id: \.id) { note in
                    PassageQuote(start: note.startLine, end: note.endLine, quote: note.quote)
                    Text(note.comment)
                    AskImages(paths: note.images, label: "Annotation image", ask: ask, recover: core.recover, send: send)
                    if ask.writable {
                        Button("Edit note", systemImage: "pencil") { send(.editNote(id: note.id)) }
                        Button("Delete note", role: .destructive) { send(.deleteNote(id: note.id)) }
                    }
                }
            }
        }
    }

    func noteEditor(_ editor: Editor) -> some View {
        let instance = editor.instance
        let note = editor.note
        return Section {
            PassageQuote(start: note.startLine, end: note.endLine, quote: note.quote)
            TextField("Note for the lead", text: Binding(get: { note.comment }, set: {
                send(.noteComment(editor: instance, text: $0))
            }), axis: .vertical)
            .disabled(!ask.writable)
            AskImages(paths: note.images, label: "Annotation image", ask: ask, recover: core.recover, send: send,
                      remove: ask.writable ? { send(.removeNoteImage(editor: instance, index: $0)) } : nil)
            if ask.writable {
                ImageImport { bytes, _ in send(.uploadNoteImages(editor: instance, files: [bytes])) }
                    .id(ask.control)
            }
            writeStatus
            Button("Save note") { send(.saveNote(editor: instance)) }
                .disabled(!ask.writable || (note.comment.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && note.images.isEmpty))
            Button("Cancel", role: .cancel) { send(.cancelNote(editor: instance)) }
                .disabled(!ask.writable)
        }
        .id(instance)
    }
}
