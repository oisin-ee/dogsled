import struct App.AgentKey
import enum App.Availability
import enum App.Delivery
import struct App.Header
import struct App.MessageDraft
import struct App.NeedItem
import struct App.ReceiptKey
import enum App.Panel
import struct App.ThreadView
import struct App.ThreadComposer
import struct App.ViewModel
import SwiftUI

struct AgentMessageScreen: View {
    let core: CoreRuntime
    let target: AgentKey
    @Binding var panel: Panel
    @State private var readingImage = false
    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        Group {
            if let view = core.view, let thread = view.thread, thread.target == target {
                let owner = view.home?.list?.needs.first { $0.owner == target }
                let needs = owner?.items ?? view.home?.list?.needs.flatMap(\.items).filter {
                    $0.host == target.host && $0.pane == target.pane
                } ?? []
                Group {
                    if panel == .chat {
                        VStack(spacing: 0) {
                            panelBar(thread.header)
                                .padding(.horizontal, 16)
                                .padding(.bottom, 8)
                            chat(thread, view: view, ask: needs.first { $0.kind == .ask })
                                .id(target)
                        }
                    } else {
                        List {
                            Section { panelBar(thread.header) }
                            if let detail = view.team {
                                LeadThreadPanels(core: core, target: target, panel: panel, detail: detail)
                            } else {
                                SledRunView("Loading lead panel")
                            }
                        }
                    }
                }
                // The approved thread header: the lead's title over its repository and todos,
                // with Needs you at the trailing edge.
                .navigationTitle(thread.header?.title ?? target.pane)
                .navigationSubtitle(subtitle(thread.header, view: view))
                .toolbar {
                    if !needs.isEmpty {
                        ToolbarItem(placement: .topBarTrailing) { NeedsYouBadge().fixedSize() }
                            .sharedBackgroundVisibility(.hidden)
                    }
                }
            } else {
                SledRunView("Loading agent")
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .toolbarVisibility(.hidden, for: .tabBar)
    }

    /// The repository and todo progress under the title, after a folder symbol as in the mock.
    private func subtitle(_ header: Header?, view: ViewModel) -> Text {
        let text = metadata(header, view: view)
        return text.isEmpty ? Text(verbatim: "") : Text("\(Image(systemName: "folder")) \(text)")
    }

    private func metadata(_ header: Header?, view: ViewModel) -> String {
        let repo = view.home?.list?.repos.first { section in
            section.repository != nil && section.rows.contains { $0.key == target }
        }
        var metadata = [repo?.label].compactMap { $0 }
        if let done = header?.completed, let all = header?.todos { metadata.append("\(done)/\(all) todos") }
        return metadata.joined(separator: " · ")
    }

    private func panelBar(_ header: Header?) -> some View {
        HStack(spacing: 8) {
            picker(header).modifier(TrailheadSegments())
                .frame(maxWidth: .infinity, alignment: .leading)
                .layoutPriority(1)
            Menu("More panels", systemImage: "ellipsis.circle") {
                Button { panel = .files } label: { countLabel("Files", count: header?.files) }
                Button { panel = .decisions } label: { countLabel("Decisions", count: header?.decisions.map { UInt64($0) }) }
            }
            .labelStyle(.iconOnly)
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
            if panel == .files { countLabel("Files", count: header?.files).tag(Panel.files) }
            if panel == .decisions { countLabel("Decisions", count: header?.decisions.map { UInt64($0) }).tag(Panel.decisions) }
        }
    }

    private func countLabel(_ name: String, count: UInt64?) -> Text {
        if let count { Text("\(name) \(count)") } else { Text(name) }
    }

    private func chat(_ thread: ThreadView, view: ViewModel, ask: NeedItem?) -> some View {
        ThreadTranscript(history: thread.history, liveEdge: thread.liveEdge, historyDetail: thread.historyDetail) { intent in
            guard let current = core.view?.thread, current.target == target,
                  current.generation == thread.generation else { return }
            core.dispatch(.thread(.act(generation: current.generation, intent: intent)))
        } visibleReply: { receipt in
            markRead(receipt, thread: thread)
        } status: {
            availability(thread.availability, view: view, hasHistory: thread.history != nil)
        } dock: {
            if let ask { askCard(ask) }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            chatComposer(thread, view: view)
        }
    }

    private func markRead(_ receipt: ReceiptKey, thread: ThreadView) {
        guard let view = core.view, let home = view.home, let current = view.thread,
              current.target == target, current.generation == thread.generation,
              receipt.host == target.host, receipt.pane == target.pane else { return }
        core.dispatch(.home(.visibleReply(identity: home.identity, target: target, session: receipt.session, id: receipt.id)))
    }

    @ViewBuilder private func chatComposer(_ thread: ThreadView, view: ViewModel) -> some View {
        if let composer = thread.composer {
            VStack(alignment: .leading, spacing: 8) {
                composerContents(thread, view: view, composer: composer)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .background(.regularMaterial)
        }
    }

    @ViewBuilder private func composerContents(_ thread: ThreadView, view: ViewModel, composer: ThreadComposer) -> some View {
        if let draft = view.messageDraft, draft.target == target, draft.generation == thread.generation {
            VStack(alignment: .leading, spacing: 8) {
                editor(draft, composer: composer, title: thread.header?.title)
            }
            .padding(12)
            .background(.regularMaterial, in: .rect(cornerRadius: 12))
        }
        if let error = composer.error {
            InlineFailureView(error: error.viewError, recover: core.recover)
        }
        if !composer.outbox.isEmpty {
            DisclosureGroup("Outbox · \(composer.outbox.count)") {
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

    /// The approved ask card: the ask on the leading side, Answer at the trailing edge.
    /// Accessibility text sizes stack them.
    private func askCard(_ ask: NeedItem) -> some View {
        Group {
            if textSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 8) { askLabel(ask); answerLink(ask) }
            } else {
                HStack(spacing: 8) { askLabel(ask); Spacer(minLength: 0); answerLink(ask) }
            }
        }
        .foregroundStyle(Color.brandWaitingText)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(Color.brandWaitingSoft, in: .rect(cornerRadius: 12))
    }

    private func askLabel(_ ask: NeedItem) -> some View {
        Label {
            VStack(alignment: .leading, spacing: 4) {
                Text("\(ask.preview?.kind.phoneLabel ?? "Ask") · \(ask.phoneAge)").font(.caption)
                Text(ask.title).font(.headline).foregroundStyle(.primary)
            }
        } icon: {
            Image(systemName: ask.preview?.kind.phoneSymbol ?? "bell").padding(8)
                .foregroundStyle(Color.brandOnWaiting)
                .background(Color.brandWaiting, in: .rect(cornerRadius: 7))
        }
    }

    private func answerLink(_ ask: NeedItem) -> some View {
        NavigationLink(ask.preview?.primaryAction ?? "Open ask", value: HomeDestination.ask(ask.itemKey))
            .buttonStyle(.borderedProminent)
            .tint(Color.brandWaiting)
            .foregroundStyle(Color.brandOnWaiting)
    }

    @ViewBuilder private func editor(_ draft: MessageDraft, composer: ThreadComposer, title: String?) -> some View {
        let generation = draft.generation
        ThreadAttachments(composer: composer, recover: core.recover) { intent in
            core.dispatch(.thread(.act(generation: generation, intent: intent)))
        }
        TextField(title.map { "Message \($0)…" } ?? "Message this agent", text: Binding(get: { draft.text }, set: { text in
            core.dispatch(.thread(.act(generation: generation, intent: .editDraft(text))))
        }), axis: .vertical)
        .accessibilityIdentifier("message-text")
        .disabled(!composer.writable)
        if composer.writable, let menu = composer.commands {
            Menu("Slash commands", systemImage: "command") {
                if menu.loading { Text("Loading commands") }
                ForEach(menu.choices, id: \.name) { choice in
                    Button {
                        core.dispatch(.thread(.act(generation: generation, intent: .editDraft("/\(choice.name) "))))
                    } label: {
                        Text("/\(choice.name)")
                        if let description = choice.description { Text(description) }
                    }
                }
            }
        }
        // Accessibility text sizes give the model and effort chips their own row.
        let settings = composer.settings.flatMap { $0.target == target ? $0 : nil }
        if textSize.isAccessibilitySize, let settings {
            ThreadSessionControls(core: core, settings: settings)
        }
        HStack(alignment: .bottom, spacing: 8) {
            if !textSize.isAccessibilitySize, let settings {
                ThreadSessionControls(core: core, settings: settings)
            }
            Spacer(minLength: 0)
            ImageImport(title: "Attach images", reading: $readingImage) { bytes, contentType in
                core.dispatch(.thread(.act(generation: generation, intent: .attachImage(contentType: contentType, bytes: bytes))))
            }
            .labelStyle(.iconOnly)
            .disabled(!composer.writable || composer.uploading || readingImage)
            Button("Send", systemImage: "arrow.up") {
                core.dispatch(.thread(.act(generation: generation, intent: .send(revision: draft.revision))))
            }
            .labelStyle(.iconOnly)
            .buttonStyle(.borderedProminent)
            .foregroundStyle(composer.canSend && !readingImage ? Color.brandOnPrimary : Color.secondary)
            .buttonBorderShape(.circle)
            .accessibilityIdentifier("send-message")
            .disabled(!composer.canSend || readingImage)
        }
        if let settings = composer.settings, settings.target == target {
            switch settings.state {
            case .idle: EmptyView()
            case .reading: SledLabel("Reading settings")
            case .applying: SledLabel("Applying settings")
            }
            if let reason = settings.readOnlyReason { Text(reason).font(.caption).foregroundStyle(.secondary) }
            if let error = settings.error { InlineFailureView(error: error.viewError, recover: core.recover) }
        }
        if readingImage || composer.uploading { SledLabel(readingImage ? "Reading image" : "Uploading image") }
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
