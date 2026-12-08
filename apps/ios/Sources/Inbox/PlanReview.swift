import enum App.Actions
import enum App.Diff
import enum App.Feedback
import enum App.Outcome
import enum App.ReviewIntent
import struct App.ReviewView
import enum App.Tab
import SwiftUI

extension InboxDetailScreen {
    @ViewBuilder func planReview(_ review: ReviewView) -> some View {
        Section {
            if let title = review.title { Text(title).font(.headline) }
            if let revision = review.revision { Text("Revision \(revision)") }
            if let lead = review.lead { Text(lead) }
            if let role = review.role { Text(role).foregroundStyle(.secondary) }
            if let repository = review.repository { Text(repository).foregroundStyle(.secondary) }
            if let notice = review.notice {
                if review.status == .loading { ProgressView(notice) } else { Text(notice) }
            }
            if let error = review.readError {
                RequestErrorView(error: error, presentation: review.status == .readFailed ? .region : .inline, recover: core.recover)
            }
            if let outcome = review.outcome { recordedOutcome(outcome) }
        }
        if review.status == .editable || review.status == .stale {
            if let editor = review.editor {
                reviewEditor(editor, review: review)
            } else {
                Picker("Review view", selection: Binding(get: { review.tab }, set: { act(.tab($0), in: review) })) {
                    Text("Plan").tag(Tab.plan)
                    if review.hasPrevious { Text("Changes").tag(Tab.changes) }
                    Text("Notes \(review.notes.count)").tag(Tab.notes)
                }
                switch review.tab {
                case .plan:
                    if let source = review.source {
                        PlanPassages(source: source, annotate: review.actions.contains(.annotate) ? { line, quote in
                            act(.begin(quote: quote, startLine: line, endLine: line), in: review, requiring: .annotate)
                        } : nil)
                    }
                case .changes: if let diff = review.diff { revisionChanges(diff) }
                case .notes: reviewNotes(review)
                }
                decision(review)
            }
        } else if let source = review.source {
            Text(verbatim: source).textSelection(.enabled)
        }
        submission(review.write, pending: "Saving…")
        if let feedback = review.feedback {
            // Native bindings carry the feedback case, not the Rust message() method.
            InlineErrorView(title: feedback.label) { EmptyView() }
        }
        if review.actions.contains(.retry) {
            Button("Try again") { act(.retry, in: review, requiring: .retry) }
        }
    }

    /// The control belongs to the displayed revision. Never refresh it on a delayed editor callback.
    func act(_ intent: ReviewIntent, in shown: ReviewView, requiring action: Actions? = nil) {
        guard let current = core.view?.review, current.control == shown.control,
              current.revision == shown.revision, current.editor?.instance == shown.editor?.instance,
              action.map({ shown.actions.contains($0) && current.actions.contains($0) }) ?? true else { return }
        core.dispatch(.review(.act(control: shown.control, intent: intent)))
    }

    @ViewBuilder private func decision(_ review: ReviewView) -> some View {
        Section {
            if let general = review.general {
                TextField("Note for the whole plan", text: Binding(get: { general }, set: {
                    act(.editGeneral(text: $0), in: review, requiring: .editGeneral)
                }), axis: .vertical)
                .disabled(!review.actions.contains(.editGeneral))
                if review.actions.contains(.editGeneral) {
                    Button("Save whole-plan note") { act(.blurGeneral, in: review, requiring: .editGeneral) }
                }
            }
            Button("Request changes") { act(.requestChanges, in: review, requiring: .requestChanges) }
                .disabled(!review.actions.contains(.requestChanges))
            Button("Approve plan") { act(.approve(notes: nil), in: review, requiring: .approve) }
                .disabled(!review.actions.contains(.approve))
        }
    }

    @ViewBuilder private func recordedOutcome(_ outcome: Outcome) -> some View {
        switch outcome {
        case let .approved(note):
            Label("Approved", systemImage: "checkmark.circle")
            if let note { Text(note) }
        case let .changesRequested(message):
            Label("Changes requested", systemImage: "pencil")
            Text(message)
        case .notRecorded: Text("No decision recorded")
        }
    }

    @ViewBuilder private func revisionChanges(_ diff: Diff) -> some View {
        switch diff {
        case .waiting: Text("Waiting for revision changes")
        case .loading: ProgressView()
        case let .failed(error): RequestErrorView(error: error, presentation: .inline, recover: core.recover)
        case let .ready(from, to, lines):
            Section("Revision \(from) → \(to)") {
                ForEach(lines.indices, id: \.self) { index in
                    let line = lines[index]
                    let mark = switch line.change { case .added: "+"; case .removed: "−"; case .same: " " }
                    Text(verbatim: "\(mark) \(line.old.map { String($0) } ?? "") \(line.new.map { String($0) } ?? "")  \(line.text)")
                        .font(.system(.body, design: .monospaced)).textSelection(.enabled)
                }
            }
        }
    }
}

private extension Feedback {
    var label: String {
        switch self {
        case .refused: "Refused"
        case .unconfirmed: "Not confirmed"
        case .invalidImage: "Invalid image"
        }
    }
}

/// Line numbers refer to the displayed source, including blank lines.
private struct PlanPassages: View {
    let source: String
    let annotate: ((UInt32, String) -> Void)?

    var body: some View {
        Section {
            if let annotate {
                let lines = source.components(separatedBy: "\n")
                ForEach(lines.indices, id: \.self) { index in
                    let text = lines[index]
                    if !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                       let line = UInt32(exactly: index + 1) {
                        Button { annotate(line, text) } label: { Text(verbatim: text) }
                            .buttonStyle(.plain)
                            .accessibilityHint("Add a note to this line")
                    } else { Text(verbatim: text) }
                }
            } else { Text(verbatim: source).textSelection(.enabled) }
        } header: {
            if annotate != nil { Text("Tap a plan line to add a note") }
        }
    }
}
