import struct App.AgentKey
import struct App.ItemKey
import enum App.InboxEvent
import struct App.PromptView
import enum App.RequestError
import enum App.Submission
import struct App.ViewModel
import SwiftUI

/// HomeStack owns the demand. Render only the prompt of this agent.
struct InboxDetailScreen: View {
    let core: CoreRuntime
    let item: ItemKey

    private var target: AgentKey { AgentKey(host: item.host, pane: item.pane) }

    var body: some View {
        Form {
            if let view = core.view, view.selection == target, let inbox = view.inbox {
                // Lead demand resolves to the agent’s current request.
                if let prompt = inbox.prompt, prompt.target == target {
                    terminalPrompt(prompt, generation: inbox.generation)
                } else {
                    unavailable(view)
                }
            } else { SledRunView("Loading") }
        }
        .navigationTitle("Agent request")
    }

    @ViewBuilder private func unavailable(_ view: ViewModel) -> some View {
        if let failure = view.live.failure(in: view.live.inbox, view.live.agents, view.live.board) {
            RequestErrorView(error: failure, recover: core.recover)
        } else if view.live.inbox == .waiting || view.live.agents == .waiting {
            SledRunView("Loading")
        } else {
            ContentUnavailableView("No pending item to show", systemImage: "tray")
        }
    }

    func sendInbox(_ intent: InboxEvent, generation: UInt64) {
        guard core.view?.inbox?.generation == generation, core.view?.selection == target else { return }
        core.dispatch(.inbox(intent))
    }

    func retryInboxRead(_ error: RequestError, retained: Bool, generation: UInt64) -> some View {
        Group {
            RequestErrorView(error: error, presentation: retained ? .inline : .region, recover: core.recover)
            Button("Try again") { sendInbox(.retry(generation: generation), generation: generation) }
        }
    }

    @ViewBuilder func submission(_ write: Submission, pending: LocalizedStringKey) -> some View {
        switch write {
        case .idle: EmptyView()
        case .pending: SledLabel(pending)
        case let .failed(error): InlineFailureView(error: error.viewError, recover: core.recover)
        }
    }
}
