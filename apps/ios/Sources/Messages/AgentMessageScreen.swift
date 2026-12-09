import struct App.AgentKey
import enum App.Availability
import enum App.Delivery
import struct App.MessageDraft
import struct App.ThreadComposer
import struct App.ViewModel
import SwiftUI

struct AgentMessageScreen: View {
    let core: CoreRuntime
    let target: AgentKey

    var body: some View {
        Form {
            if let view = core.view, let thread = view.thread, thread.target == target {
                Section {
                    Text(thread.header?.title ?? target.pane).font(.headline)
                    if let state = thread.header?.state { Text(state).foregroundStyle(.secondary) }
                    availability(thread.availability, view: view)
                }
                if let composer = thread.composer {
                    if let draft = view.messageDraft, draft.target == target, draft.generation == thread.generation {
                        Section("Message") { editor(draft, composer: composer) }
                    }
                    if let error = composer.error {
                        InlineFailureView(error: error.viewError, recover: core.recover)
                    }
                    if !composer.outbox.isEmpty {
                        Section("Outbox") {
                            ForEach(composer.outbox, id: \.id) { entry in
                                VStack(alignment: .leading) {
                                    Text(entry.message)
                                    Group {
                                        if case .sending = entry.delivery { SledLabel(entry.delivery.label) } else { Text(entry.delivery.label) }
                                    }
                                    .font(.subheadline).foregroundStyle(.secondary)
                                }
                                .accessibilityElement(children: .combine)
                            }
                        }
                    }
                }
            } else {
                SledRunView("Loading agent")
            }
        }
        .navigationTitle("Message to an agent")
    }

    @ViewBuilder private func editor(_ draft: MessageDraft, composer: ThreadComposer) -> some View {
        let generation = draft.generation
        TextField("Message this agent", text: Binding(get: { draft.text }, set: { text in
            core.dispatch(.thread(.act(generation: generation, intent: .editDraft(text))))
        }), axis: .vertical)
        .accessibilityIdentifier("message-text")
        .disabled(!composer.writable)
        Button("Send") {
            core.dispatch(.thread(.act(generation: generation, intent: .send(revision: draft.revision))))
        }
        .accessibilityIdentifier("send-message")
        .disabled(!composer.canSend)
    }

    @ViewBuilder private func availability(_ state: Availability, view: ViewModel) -> some View {
        switch state {
        case .loading: SledRunView("Loading conversation")
        case .missing: Text("This agent is no longer available.")
        case .current: EmptyView()
        case .lastKnown, .disconnected:
            if let error = view.live.failure(in: view.live.agents, view.live.board) {
                RequestErrorView(error: error, presentation: view.messageDraft == nil ? .region : .inline, recover: core.recover)
            } else if state == .lastKnown {
                Text("Last known conversation")
            } else {
                Text("Waiting for \(target.host)")
            }
        case .historyUnavailable:
            if let error = view.conversation?.unavailable {
                RequestErrorView(error: error, presentation: view.messageDraft == nil ? .region : .inline, recover: core.recover)
            }
        }
    }
}

private extension Delivery {
    var label: String {
        switch self {
        case .sending: "Sending"
        case .queued: "Queued"
        case .sent: "Sent"
        case .notConfirmed: "Not confirmed"
        case .notSent: "Not sent"
        }
    }
}
