import struct App.Editor
import struct App.Note
import struct App.ReviewView
import SwiftUI

extension InboxDetailScreen {
    func reviewNotes(_ review: ReviewView) -> some View {
        Section("Your notes") {
            if review.notes.isEmpty { Text("No passage notes") }
            ForEach(review.notes, id: \.id) { note in
                PassageQuote(start: note.startLine, end: note.endLine, quote: note.quote)
                Text(note.comment)
                noteImages(note, review: review)
                if review.actions.contains(.annotate) {
                    Button("Edit note") { act(.edit(id: note.id), in: review, requiring: .annotate) }
                    Button("Delete note", role: .destructive) { act(.delete(id: note.id), in: review, requiring: .annotate) }
                }
            }
        }
    }

    func reviewEditor(_ editor: Editor, review: ReviewView) -> some View {
        let instance = editor.instance
        return Section("Passage note") {
            PassageQuote(start: editor.note.startLine, end: editor.note.endLine, quote: editor.note.quote)
            TextField("Note for the lead", text: Binding(get: { editor.note.comment }, set: {
                act(.comment(editor: instance, text: $0), in: review, requiring: .save)
            }), axis: .vertical)
            .disabled(!review.actions.contains(.save))
            noteImages(editor.note, review: review, editor: instance)
            if review.actions.contains(.upload) {
                ReviewImageImport { bytes in
                    act(.upload(editor: instance, files: [bytes]), in: review, requiring: .upload)
                }
                .id(review.control)
            }
            if let count = review.uploadRemaining { SledLabel("Uploading images: \(count) remaining") }
            if review.actions.contains(.quote) {
                Button("Quote in message") { act(.quote(editor: instance), in: review, requiring: .quote) }
            }
            if review.actions.contains(.save) {
                Button("Save note") { act(.save(editor: instance), in: review, requiring: .save) }
            }
            if review.actions.contains(.cancel) {
                Button("Cancel", role: .cancel) { act(.cancel(editor: instance), in: review, requiring: .cancel) }
            }
        }
        .id(instance)
    }

    private func noteImages(_ note: Note, review: ReviewView, editor: UInt64? = nil) -> some View {
        let remove = editor.flatMap { instance -> ((UInt32) -> Void)? in
            guard review.actions.contains(.upload) else { return nil }
            return { act(.removeImage(editor: instance, index: $0), in: review, requiring: .upload) }
        }
        return AttachmentGallery(paths: note.images, label: "Annotation image", remove: remove) { name, title in
            let state = review.images.first { $0.name == name }?.state
            AttachmentImage(state: state, label: title, recover: core.recover)
                .task(id: state == nil) {
                    if state == nil { act(.showImage(name: name), in: review) }
                }
                .id(name)
        }
    }
}
