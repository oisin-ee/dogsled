import struct App.AttachmentView
import enum App.InboxEvent
import struct App.QuestionDetail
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
                QuestionField(field: field, editable: form.writable && form.write != .pending) { edit in
                    switch edit {
                    case let .text(value): send(.editText(question: key, field: field.id, text: value))
                    case let .choose(label): send(.choose(question: key, field: field.id, label: label))
                    case let .note(label, value): send(.editNote(question: key, field: field.id, label: label, note: value))
                    }
                } hostImage: { host, name, label in
                    questionAttachment(host: host, name: name, label: label, key: key, attachments: attachments)
                } answer: { EmptyView() }
            }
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
}
