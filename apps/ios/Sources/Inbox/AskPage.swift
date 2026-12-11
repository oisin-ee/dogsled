import struct App.AskControl
import struct App.AskData
import enum App.AskIntent
import enum App.AskOutcomeKind
import struct App.AskView
import enum App.Refresh
import enum App.Tab
import SwiftUI

enum AskScrollTarget: Hashable {
    case heading, question(String)
}

struct AskPage: View {
    let core: CoreRuntime
    let ask: AskView
    let data: AskData
    let refresh: Refresh
    let send: (AskIntent) -> Void

    @State private var rejection: AskControl?
    @State private var showingQuestions = false
    @State private var questionJump: String?

    @ScaledMetric(relativeTo: .headline) private var avatarSize = 24.0
    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        VStack(spacing: 0) {
            if data.path != nil { tabs }
            ScrollViewReader { reader in
                Form {
                    header.id(AskScrollTarget.heading)
                    switch ask.tab {
                    case .plan:
                        if showingQuestions || data.path == nil { questions }
                        else { document }
                    case .changes: changes
                    case .notes:
                        notes { field in
                            questionJump = field
                            showingQuestions = true
                            send(.tab(.plan))
                        }
                    }
                    if ask.writable, data.path == nil { Section { generalNote } }
                    if data.total > 0, !ask.outcomes.isEmpty { Section { answerProgress } }
                    if !ask.writable, !data.general.isEmpty {
                        Section(data.path == nil ? "Note for the agent" : "Note for the whole plan") { Text(data.general) }
                    }
                }
                // The approved answer page gives each choice and the note its own card.
                .listRowSpacing(data.path == nil ? 8 : nil)
                .scrollDismissesKeyboard(.interactively)
                .onChange(of: data.outcome) { _, outcome in
                    if outcome != nil { reader.scrollTo(AskScrollTarget.heading, anchor: .top) }
                }
                .task(id: page) {
                    guard page == .questions, let questionJump else { return }
                    reader.scrollTo(AskScrollTarget.question(questionJump), anchor: .top)
                    self.questionJump = nil
                }
            }
        }
        .background(.regularMaterial)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if showsDecisionBar {
                decisionBar
            }
        }
        .toolbar { actionsMenu }
        .sheet(isPresented: editingNote) {
            NavigationStack {
                Form {
                    if let editor = ask.editor { noteEditor(editor) }
                }
                .navigationTitle("Passage note")
                .navigationBarTitleDisplayMode(.inline)
            }
        }
        .sheet(isPresented: rejecting) { rejectionForm }
        .onChange(of: ask.control) { _, _ in
            rejection = nil
            questionJump = nil
            showingQuestions = false
        }
    }

    private var tabs: some View {
        tabPicker.modifier(TrailheadSegments())
            .accessibilityIdentifier("ask-tabs")
            .padding(.horizontal)
            .padding(.vertical, 8)
    }

    private enum Page: Hashable { case plan, questions, notes, changes }

    private var tabPicker: some View {
        Picker("Ask view", selection: Binding(get: { page }, set: { select($0) })) {
            Text("Plan").tag(Page.plan)
            Text("Questions \(data.total)").tag(Page.questions)
            Text("Notes \(data.notes.count)").tag(Page.notes)
            if ask.tab == .changes { Text("Changes").tag(Page.changes) }
        }
    }

    private var page: Page {
        switch ask.tab {
        case .plan: showingQuestions ? .questions : .plan
        case .changes: .changes
        case .notes: .notes
        }
    }

    private func select(_ page: Page) {
        showingQuestions = page == .questions
        let tab: Tab = switch page {
        case .plan, .questions: .plan
        case .changes: .changes
        case .notes: .notes
        }
        if ask.tab != tab { send(.tab(tab)) }
    }

    @ViewBuilder private var header: some View {
        Section {
            VStack(alignment: .leading, spacing: 6) {
                if data.path == nil {
                    ViewThatFits(in: .horizontal) {
                        HStack(alignment: .top) { questionByline; Spacer(); waitingBadge }
                        VStack(alignment: .leading, spacing: 8) { questionByline; waitingBadge }
                    }
                } else {
                    Text(data.title).font(.brandDisplay(.title2))
                        .foregroundStyle(.primary).accessibilityAddTraits(.isHeader)
                }
            }
            .foregroundStyle(.secondary)
            // A form of several questions keeps its title above them, as on the web.
            if data.path == nil, data.total > 1 {
                Text(data.title).font(.brandDisplay(.title2)).accessibilityAddTraits(.isHeader)
            }
            if let description = data.description, data.path != nil || data.total == 0 { Text(description) }
            closure
            readStatus
            writeStatus
        }
        // The approved header is plain text above the question, not a card.
        .listRowBackground(Color.clear)
    }

    private var questionByline: some View {
        // At accessibility sizes the avatar sits above the name, so the name keeps the width.
        let layout = textSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
            : AnyLayout(HStackLayout(alignment: .center, spacing: 8))
        return layout {
            SledAvatar(size: avatarSize)
            VStack(alignment: .leading, spacing: 2) {
                if let lead = ask.lead { Text(lead).font(.headline).foregroundStyle(.primary) }
                let metadata = [ask.repository, ask.age].compactMap { $0 }
                if !metadata.isEmpty { Text(metadata.joined(separator: " · ")).font(.caption).foregroundStyle(.secondary) }
            }
        }
    }

    @ViewBuilder private var waitingBadge: some View {
        if hasPendingAsk { NeedsYouBadge() }
    }

    var generalNote: some View {
        TextField(data.path == nil ? "Add a note (optional)" : "Add a note for the lead",
                  text: Binding(get: { data.general }, set: { send(.editGeneral(text: $0)) }), axis: .vertical)
            .textFieldStyle(.roundedBorder)
            .accessibilityIdentifier("ask-general-note")
    }

    private var editingNote: Binding<Bool> {
        Binding(get: { ask.editor != nil }, set: { if !$0 { cancelNote() } })
    }

    private func cancelNote() {
        if let editor = ask.editor { send(.cancelNote(editor: editor.instance)) }
    }

    private var rejecting: Binding<Bool> {
        Binding(get: { rejection != nil }, set: { if !$0 { rejection = nil } })
    }

    private var rejectionForm: some View {
        NavigationStack {
            Form {
                Text("Rejecting does not approve the ask or send your answers.")
                TextField("Reason (optional)", text: Binding(get: { data.reason }, set: { send(.editReason(reason: $0)) }),
                          axis: .vertical)
                    .disabled(rejection != ask.control || !ask.writable)
                Button("Reject ask", role: .destructive) {
                    guard rejection == ask.control else { return }
                    rejection = nil
                    send(.sendOutcome(.reject))
                }
                .disabled(rejection != ask.control || !ask.outcomes.contains { $0.kind == .reject && $0.enabled })
            }
            .navigationTitle("Reject ask")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { Button("Cancel", role: .cancel) { rejection = nil } }
        }
    }

    @ToolbarContentBuilder private var actionsMenu: some ToolbarContent {
        if data.path == nil {
            ToolbarItem(placement: .principal) { Text("Question").font(.headline) }
        }
        if data.path != nil {
            ToolbarItem(placement: .principal) {
                VStack(spacing: 2) {
                    Text(ask.lead ?? data.title).font(.headline)
                    let subtitle = ["Plan review", "revision \(data.revision)", ask.age]
                    Text(subtitle.compactMap { $0 }.joined(separator: " · ")).font(.caption).foregroundStyle(.secondary)
                }
                .accessibilityElement(children: .combine)
            }
        }
        if data.hasPrevious || ask.writable || ask.outcomes.contains(where: { $0.kind == .reject }) {
            ToolbarItem(placement: .primaryAction) {
                Menu("Ask actions", systemImage: "ellipsis") {
                    if data.hasPrevious { Button("Revision changes") { select(.changes) } }
                    if ask.writable {
                        if data.total > 0 { Button("Save draft answers") { send(.saveAnswers) } }
                        Button("Save draft note") { send(.saveGeneral) }
                    }
                    if let reject = ask.outcomes.first(where: { $0.kind == .reject }) {
                        Button("Reject ask", role: .destructive) { rejection = ask.control }
                            .disabled(!reject.enabled)
                    }
                }
                .accessibilityIdentifier("ask-actions")
            }
        }
    }
}
