import struct App.AskAction
import enum App.AskFailure
import enum App.AskOutcomeKind
import struct App.ViewError
import SwiftUI

extension AskPage {
    func decisionBar<Note: View>(@ViewBuilder note: () -> Note) -> some View {
        let actions = ask.outcomes.filter { $0.kind != .reject }
        return VStack(alignment: .leading, spacing: 8) {
            note()
            if !largeText { answerProgress }
            ViewThatFits(in: .horizontal) {
                HStack {
                    ForEach(actions, id: \.kind) { action in
                        outcomeButton(action).fixedSize()
                    }
                }
                VStack(alignment: .leading) {
                    ForEach(actions, id: \.kind, content: outcomeButton)
                }
            }
        }
        .padding(.horizontal)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.regularMaterial)
        .overlay(alignment: .top) { Divider() }
    }

    @ViewBuilder var answerProgress: some View {
        if data.total > 0, !ask.outcomes.isEmpty {
            VStack(alignment: .leading, spacing: 2) {
                Text("Answered \(data.answered) of \(data.total)")
                if let hint = ask.outcomes.first(where: { !$0.enabled })?.hint { Text(hint) }
            }
            .font(.footnote)
            .foregroundStyle(.secondary)
            .accessibilityIdentifier("ask-answer-progress")
        }
    }

    @ViewBuilder private func outcomeButton(_ action: AskAction) -> some View {
        let button = Button {
            send(.sendOutcome(action.kind))
        } label: {
            Text(action.kind.label).fixedSize(horizontal: false, vertical: true)
        }
        .disabled(!action.enabled)
        .accessibilityHint(action.hint ?? "")
        .accessibilityIdentifier(action.kind.accessibilityID)
        if action.kind == .requestChanges { button.buttonStyle(.bordered) }
        else { button.buttonStyle(.borderedProminent) }
    }

    @ViewBuilder var closure: some View {
        if let outcome = data.outcome {
            Label(outcome.kind.result, systemImage: outcome.kind == .reject ? "xmark.circle" : "checkmark.circle")
                .font(.headline)
                .accessibilityIdentifier("ask-outcome")
            if outcome.autonomous { Text("Decided in autonomous mode") }
            if !outcome.reason.isEmpty { Text(outcome.reason).textSelection(.enabled) }
        } else if data.dismissed {
            Label("Dismissed without replying", systemImage: "tray")
        } else if data.withdrawn {
            Label("Withdrawn", systemImage: "arrow.uturn.backward")
        }
    }

    @ViewBuilder var readStatus: some View {
        RefreshNotice(refresh: refresh, recover: core.recover)
        if case .failed = refresh { Button("Try again") { send(.retry) } }
    }

    @ViewBuilder var writeStatus: some View {
        switch ask.submission {
        case .idle: EmptyView()
        case .pending: SledLabel("Saving ask")
        case let .failed(failure): InlineFailureView(error: failure.viewError, recover: core.recover)
        }
        switch ask.dismiss?.state {
        case .idle, nil: EmptyView()
        case .pending: SledLabel("Dismissing…")
        case let .failed(error): RequestErrorView(error: error, presentation: .inline, recover: core.recover)
        }
    }
}

private extension AskFailure {
    var viewError: ViewError {
        switch self {
        case let .common(error): error.viewError
        case let .stale(view), let .unanswered(view), let .gone(view), let .closed(view): view
        }
    }
}

private extension AskOutcomeKind {
    var label: LocalizedStringKey {
        switch self {
        case .approve: "Approve"
        case .requestChanges: "Request changes"
        case .sendAnswers: "Send answers"
        case .reject: "Reject"
        }
    }

    var result: LocalizedStringKey {
        switch self {
        case .approve: "Approved"
        case .requestChanges: "Changes requested"
        case .sendAnswers: "Answers sent"
        case .reject: "Rejected"
        }
    }

    var accessibilityID: String {
        switch self {
        case .approve: "ask-approve"
        case .requestChanges: "ask-request-changes"
        case .sendAnswers: "ask-send-answers"
        case .reject: "ask-reject"
        }
    }
}
