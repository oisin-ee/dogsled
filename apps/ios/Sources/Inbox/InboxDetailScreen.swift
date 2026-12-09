import struct App.DismissControl
import enum App.InboxEvent
import struct App.PromptView
import enum App.RequestError
import struct App.ReviewView
import enum App.Submission
import struct App.ViewModel
import SwiftUI

/// HomeStack owns the demand. Render only a projection belonging to this address.
struct InboxDetailScreen: View {
    let core: CoreRuntime
    let destination: HomeDestination

    var body: some View {
        Form {
            if let view = core.view, view.selection == destination.target, let inbox = view.inbox {
                let listError = view.reviewListError.flatMap { $0.host == destination.target.host ? $0 : nil }
                let review = view.review.flatMap { matches(review: $0) ? $0 : nil }
                let question = inbox.question.flatMap { detail in
                    matches(host: detail.host, pane: detail.pane, id: detail.id ?? detail.form?.question.id) ? detail : nil
                }
                let prompt: PromptView? = inbox.prompt.flatMap { prompt in
                    if case .prompt = destination, prompt.target == destination.target { return prompt }
                    return nil
                }
                if let listError {
                    readFailure(listError.error, retained: question?.form != nil || prompt != nil || review?.revision != nil) {
                        core.dispatch(.review(.retryList(host: listError.host, request: listError.request)))
                    }
                }
                if let review {
                    planReview(review)
                } else if let question {
                    questionDetail(question, generation: inbox.generation, attachments: inbox.attachments)
                } else if let prompt {
                    terminalPrompt(prompt, generation: inbox.generation)
                } else if listError == nil {
                    unavailable(view)
                }
            } else { SledRunView("Loading") }
        }
        .navigationTitle(title)
    }

    private var title: String {
        switch destination {
        case .question: "Questions"
        case .review: "Plan review"
        case .ask: "Ask"
        case .prompt: "Agent request"
        case .message: "Message"
        }
    }

    private func matches(host: String, pane: String?, id: String?) -> Bool {
        guard host == destination.target.host, pane == destination.target.pane else { return false }
        switch destination {
        case let .question(item): return item.id == id
        case .prompt: return true // Lead demand resolves to the agent’s current request.
        default: return false
        }
    }

    private func matches(review: ReviewView) -> Bool {
        guard !review.recorded, review.control.key.host == destination.target.host,
              review.pane == destination.target.pane else { return false }
        switch destination {
        case let .review(item): return item.id == review.control.key.id
        case .prompt: return true
        default: return false
        }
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
        // Draft-only events carry a question key, not a generation, on the wire.
        guard core.view?.inbox?.generation == generation, core.view?.selection == destination.target else { return }
        core.dispatch(.inbox(intent))
    }

    @ViewBuilder func readFailure(_ error: RequestError, retained: Bool, retry: @escaping () -> Void) -> some View {
        RequestErrorView(error: error, presentation: retained ? .inline : .region, recover: core.recover)
        Button("Try again", action: retry)
    }

    func retryInboxRead(_ error: RequestError, retained: Bool, generation: UInt64) -> some View {
        readFailure(error, retained: retained) { sendInbox(.retry(generation: generation), generation: generation) }
    }

    @ViewBuilder func dismissButton(_ control: DismissControl?, send: @escaping (InboxEvent) -> Void) -> some View {
        if let control {
            Button("Dismiss") { send(.dismiss(item: control.key)) }
                .disabled(!control.allowed)
                .accessibilityHint("No reply is sent")
            submission(control.state, pending: "Dismissing…")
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
