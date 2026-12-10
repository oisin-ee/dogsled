import struct App.AgentKey
import enum App.Availability
import enum App.Delivery
import struct App.Header
import struct App.MessageDraft
import struct App.NeedItem
import enum App.Panel
import struct App.ThreadView
import struct App.ThreadComposer
import struct App.ViewModel
import SwiftUI

struct AgentMessageScreen: View {
    let core: CoreRuntime
    let target: AgentKey
    @Binding var panel: Panel
    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        Group {
            if let view = core.view, let thread = view.thread, thread.target == target {
                let owner = view.home?.list?.needs.first { $0.owner == target }
                let needs = owner?.items ?? view.home?.list?.needs.flatMap(\.items).filter {
                    $0.host == target.host && $0.pane == target.pane
                } ?? []
                if panel == .chat {
                    VStack(spacing: 0) {
                        VStack(spacing: 8) {
                            header(thread.header, view: view, needsYou: !needs.isEmpty)
                            tabs(thread.header)
                        }
                        .padding(.horizontal, 16)
                        .padding(.bottom, 8)
                        chat(thread, view: view, ask: needs.first { $0.kind == .ask })
                            .id(target)
                    }
                } else {
                    List {
                        Section {
                            header(thread.header, view: view, needsYou: !needs.isEmpty)
                            tabs(thread.header)
                        }
                        if let detail = view.team {
                            LeadThreadPanels(core: core, target: target, panel: panel, detail: detail)
                        } else {
                            SledRunView("Loading lead panel")
                        }
                    }
                }
            } else {
                SledRunView("Loading agent")
            }
        }
        .navigationTitle("Lead thread")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func header(_ header: Header?, view: ViewModel, needsYou: Bool) -> some View {
        let repo = view.home?.list?.repos.first { section in
            section.repository != nil && section.rows.contains { $0.key == target }
        }
        return VStack(alignment: .leading, spacing: 4) {
            Text(header?.title ?? target.pane).font(.brandDisplay(.title2)).accessibilityAddTraits(.isHeader)
            if let repo { Text(repo.label).font(.subheadline).foregroundStyle(.secondary) }
            if let completed = header?.completed, let total = header?.todos {
                Text("\(completed) of \(total) todos").font(.subheadline).monospacedDigit().foregroundStyle(.secondary)
            }
            if needsYou {
                Label("Needs you", systemImage: "bell")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(Color.brandWaitingText)
                    .padding(.horizontal, 12).padding(.vertical, 4)
                    .background(Color.brandWaitingSoft, in: .capsule)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, 8)
    }

    private func tabs(_ header: Header?) -> some View {
        Group {
            if textSize.isAccessibilitySize {
                picker(header).pickerStyle(.menu)
            } else {
                ViewThatFits(in: .horizontal) {
                    picker(header).pickerStyle(.segmented).fixedSize(horizontal: true, vertical: false)
                    picker(header).pickerStyle(.menu)
                }
            }
        }
    }

    private func picker(_ header: Header?) -> some View {
        Picker("Lead panel", selection: $panel) {
            Text("Chat").tag(Panel.chat)
            if let done = header?.completed, let all = header?.todos {
                Text("Todos \(done)/\(all)").tag(Panel.todos)
            } else { Text("Todos").tag(Panel.todos) }
            countLabel("Team", count: header?.team).tag(Panel.team)
            countLabel("PRs", count: header?.pulls).tag(Panel.pulls)
            countLabel("Files", count: header?.files).tag(Panel.files)
            countLabel("Decisions", count: header?.decisions.map { UInt64($0) }).tag(Panel.decisions)
        }
    }

    private func countLabel(_ name: String, count: UInt64?) -> Text {
        if let count { Text("\(name) \(count)") } else { Text(name) }
    }

    private func chat(_ thread: ThreadView, view: ViewModel, ask: NeedItem?) -> some View {
        ThreadTranscript(history: thread.history, liveEdge: thread.liveEdge) { intent in
            guard let current = core.view?.thread, current.target == target,
                  current.generation == thread.generation else { return nil }
            core.dispatch(.thread(.act(generation: current.generation, intent: intent)))
            return core.view?.thread?.historyDetail
        } status: {
            if let state = thread.header?.state { Text(state).foregroundStyle(.secondary) }
            availability(thread.availability, view: view, hasHistory: thread.history != nil)
        } dock: {
            if let ask { askCard(ask) }
            if let now = thread.now, now.running == true {
                let elapsed = now.seconds.map { "\($0)s" }
                let phase = now.ending ?? now.phase
                let parts = [phase, phase == now.detail ? nil : now.detail, now.step, elapsed].compactMap { $0 }
                Text(parts.joined(separator: " · "))
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .accessibilityLabel("Now: \(parts.joined(separator: ", "))")
            }
            chatComposer(thread, view: view)
        }
    }

    @ViewBuilder private func chatComposer(_ thread: ThreadView, view: ViewModel) -> some View {
        if let composer = thread.composer {
            if let draft = view.messageDraft, draft.target == target, draft.generation == thread.generation {
                VStack(alignment: .leading, spacing: 8) {
                    editor(draft, composer: composer)
                }
                .padding(12)
                .background(.regularMaterial, in: .rect(cornerRadius: 12))
            }
            if let error = composer.error {
                InlineFailureView(error: error.viewError, recover: core.recover)
            }
            if !composer.outbox.isEmpty {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Outbox").font(.headline).accessibilityAddTraits(.isHeader)
                    ForEach(composer.outbox, id: \.id) { entry in
                        VStack(alignment: .leading) {
                            Text(entry.message)
                            Group {
                                if case .sending = entry.delivery {
                                    SledLabel(entry.delivery.label)
                                } else { Text(entry.delivery.label) }
                            }
                            .font(.subheadline).foregroundStyle(.secondary)
                        }
                        .accessibilityElement(children: .combine)
                    }
                }
            }
        }
    }

    private func askCard(_ ask: NeedItem) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Label("Question · \(ask.age)", systemImage: "questionmark.bubble").font(.subheadline)
            Text(ask.title).font(.headline)
            NavigationLink("Answer", value: HomeDestination.ask(ask.itemKey))
        }
        .foregroundStyle(Color.brandWaitingText)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(Color.brandWaitingSoft, in: .rect(cornerRadius: 12))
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

    @ViewBuilder private func availability(_ state: Availability, view: ViewModel, hasHistory: Bool) -> some View {
        switch state {
        case .loading:
            if !hasHistory { SledRunView("Loading conversation") }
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
