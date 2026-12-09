import struct App.AttachmentView
import struct App.FieldView
import enum App.InboxEvent
import struct App.QuestionDetail
import struct App.QuestionKey
import SwiftUI

extension InboxDetailScreen {
    @ViewBuilder func questionDetail(_ question: QuestionDetail, generation: UInt64, attachments: [AttachmentView]) -> some View {
        switch question.status {
        case .loading: SledRunView("Loading question")
        case let .delayed(text), let .absent(text): Text(text)
        case let .failed(error): retryInboxRead(error, retained: question.form != nil, generation: generation)
        case .ready: EmptyView()
        }
        if let form = question.form {
            let send: (InboxEvent) -> Void = { sendInbox($0, generation: generation) }
            let key = form.question
            Section {
                Text(form.title).font(.headline)
                if let age = form.age { Text(age).foregroundStyle(.secondary) }
                if let description = form.description { Text(description) }
            }
            ForEach(form.fields, id: \.id) { field in
                questionField(field, key: key, attachments: attachments, send: send)
            }
            .disabled(!form.writable || form.write == .pending)
            Section {
                Group {
                    TextField("Reason for rejecting (optional)", text: Binding(get: { form.reason }, set: {
                        send(.editReason(question: key, reason: $0))
                    }), axis: .vertical)
                    Button("Reject questions", role: .destructive) { send(.reject(question: key, generation: generation)) }
                }
                .disabled(!form.writable || form.write == .pending)
                dismissButton(form.dismiss, send: send)
            }
            Section {
                if let stale = form.stale { Text(stale) }
                submission(form.write, pending: form.rejecting ? "Rejecting" : "Sending answers")
                Text("\(form.answered) of \(form.total) answered")
                Button("Send answers") { send(.submit(question: key, generation: generation)) }
                    .disabled(!form.writable || form.write == .pending)
            }
        }
    }

    private func questionField(_ field: FieldView, key: QuestionKey, attachments: [AttachmentView],
                               send: @escaping (InboxEvent) -> Void) -> some View {
        Section {
            switch field.weight {
            case .critical: Text("Critical").font(.subheadline.bold())
            case .minor: Text("Minor").font(.subheadline)
            case .normal: EmptyView()
            }
            if let context = field.context { Text(context) }
            if let content = field.content { Text(verbatim: content.source).textSelection(.enabled) }
            if field.mediaPlacement == .above, let media = field.media { questionMedia(media, key: key, attachments: attachments) }
            switch field.input {
            case let .text(value):
                TextField("Your response", text: Binding(get: { value }, set: {
                    send(.editText(question: key, field: field.id, text: $0))
                }), axis: .vertical)
                .accessibilityLabel(field.question)
            case let .single(options), let .multi(options):
                ForEach(options.indices, id: \.self) { index in
                    let option = options[index]
                    Button {
                        send(.choose(question: key, field: field.id, label: option.label))
                    } label: {
                        Label(option.label, systemImage: option.selected ? "checkmark.circle.fill" : "circle")
                    }
                    .accessibilityAddTraits(option.selected ? .isSelected : [])
                    if option.recommended { Text("Recommended").font(.caption) }
                    if let content = option.content { Text(verbatim: content.source) }
                    if let note = option.note {
                        TextField(note.label, text: Binding(get: { note.text }, set: {
                            send(.editNote(question: key, field: field.id, label: option.label, note: $0))
                        }), axis: .vertical)
                        if note.missing { Label("Answer required", systemImage: "exclamationmark.circle") }
                    }
                }
            case let .unsupported(text): Text(text)
            case .info: EmptyView()
            }
            if field.mediaPlacement != .above, let media = field.media { questionMedia(media, key: key, attachments: attachments) }
        } header: {
            Text("\(field.number). \(field.question)")
        }
    }
}
