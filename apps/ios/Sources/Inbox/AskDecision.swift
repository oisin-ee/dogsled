import struct App.AskAction
import enum App.AskFailure
import enum App.AskOutcomeKind
import struct App.ViewError
import SwiftUI

extension AskPage {
    var showsDecisionBar: Bool {
        (data.path != nil && ask.writable) || canDismiss || ask.outcomes.contains { $0.kind != .reject }
    }

    var decisionBar: some View {
        VStack(spacing: 8) {
            if data.path != nil, ask.writable { generalNote }
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) { decisionActions }
                    .fixedSize(horizontal: true, vertical: false)
                VStack(alignment: .leading, spacing: 8) { decisionActions }
            }
            if data.path != nil, canDismiss { dismissButton("Dismiss without a reply") }
        }
        .padding(.horizontal)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .trailing)
        .background(.regularMaterial)
        .overlay(alignment: .top) { Divider() }
    }

    var hasPendingAsk: Bool {
        data.outcome == nil && !data.dismissed && !data.withdrawn
    }

    private var canDismiss: Bool {
        ask.dismiss?.allowed == true && ask.dismiss?.key.item.revision == UInt64(data.revision)
    }

    @ViewBuilder private var decisionActions: some View {
        if data.path == nil, canDismiss { dismissButton("Dismiss") }
        ForEach(ask.outcomes.filter { $0.kind != .reject }, id: \.kind, content: outcomeButton)
    }

    private func dismissButton(_ title: LocalizedStringKey) -> some View {
        Button(title) {
            guard let dismiss = ask.dismiss, core.view?.ask?.control == ask.control else { return }
            core.dispatch(.inbox(.dismiss(item: dismiss.key)))
        }
        .buttonStyle(.plain)
        .accessibilityHint("No reply is sent")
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
            Group {
                if action.kind == .sendAnswers {
                    Label(data.total == 1 ? "Send answer" : "Send answers", systemImage: "paperplane")
                } else if action.kind == .approve {
                    Label("Approve plan", systemImage: "checkmark")
                } else {
                    Text("Request changes")
                }
            }
            .fixedSize(horizontal: false, vertical: true)
        }
        .disabled(!action.enabled)
        .accessibilityHint(action.hint ?? "")
        .accessibilityIdentifier(action.kind.accessibilityID)
        if action.kind == .requestChanges { button.buttonStyle(.bordered) }
        // The brand's on-primary keeps the label readable on the light dark-mode primary;
        // a disabled button keeps the system's disabled label.
        else {
            button.buttonStyle(.borderedProminent)
                .foregroundStyle(action.enabled ? Color.brandOnPrimary : Color.secondary)
        }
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
        case let .declared(_, view): view
        }
    }
}

private extension AskOutcomeKind {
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
