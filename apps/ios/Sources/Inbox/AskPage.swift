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
    @State private var questionJump: String?
    @Environment(\.dynamicTypeSize) private var textSize

    @ScaledMetric(relativeTo: .headline) private var avatarSize = 24.0

    var body: some View {
        VStack(spacing: 0) {
            if data.path != nil { tabs }
            ScrollViewReader { reader in
                Form {
                    header.id(AskScrollTarget.heading)
                    switch ask.tab {
                    case .plan: document
                    case .changes: changes
                    case .notes:
                        notes { field in
                            questionJump = field
                            send(.tab(.plan))
                        }
                    }
                    if ask.writable {
                        Section { generalNote }
                    }
                    if data.total > 0, !ask.outcomes.isEmpty { Section { answerProgress } }
                    if !ask.writable, !data.general.isEmpty {
                        Section(data.path == nil ? "Note for the agent" : "Note for the whole plan") { Text(data.general) }
                    }
                }
                .scrollDismissesKeyboard(.interactively)
                .onChange(of: data.outcome) { _, outcome in
                    if outcome != nil { reader.scrollTo(AskScrollTarget.heading, anchor: .top) }
                }
                .task(id: ask.tab) {
                    guard ask.tab == .plan, let questionJump else { return }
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
        }
    }

    private var tabs: some View {
        Group {
            if textSize.isAccessibilitySize { tabPicker.pickerStyle(.menu) }
            else { tabPicker.pickerStyle(.segmented) }
        }
        .accessibilityIdentifier("ask-tabs")
        .padding(.horizontal)
        .padding(.vertical, 8)
    }

    private var tabPicker: some View {
        Picker("Ask view", selection: Binding(get: { ask.tab }, set: { send(.tab($0)) })) {
            Text("Document").tag(Tab.plan)
            if data.hasPrevious { Text("Changes").tag(Tab.changes) }
            Text("Notes \(data.notes.count)").tag(Tab.notes)
        }
    }

    @ViewBuilder private var header: some View {
        Section {
            VStack(alignment: .leading, spacing: 6) {
                if let lead = ask.lead {
                    HStack(alignment: .top, spacing: 8) {
                        Image("momo-head")
                            .resizable()
                            .scaledToFit()
                            .frame(maxWidth: avatarSize)
                            .accessibilityHidden(true)
                        Text(lead).font(.headline).foregroundStyle(.primary)
                    }
                }
                if hasPendingAsk {
                    Label("Needs you", systemImage: "bell")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Color.brandWaitingText)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(Color.brandWaitingSoft, in: .capsule)
                }
                Text(data.title).font(.brandDisplay(.title2))
                    .foregroundStyle(.primary).accessibilityAddTraits(.isHeader)
                if let path = data.path {
                    let open = data.total - min(data.total, data.answered)
                    Text("Revision \(data.revision)")
                    if open == 1 { Text("1 open question") }
                    if open > 1 { Text("\(open) open questions") }
                    Text(path).textSelection(.enabled)
                } else {
                    if data.total == 1 { Text("1 question") }
                    else { Text("\(data.total) questions") }
                }
                if let repository = ask.repository { Text(repository) }
            }
            .foregroundStyle(.secondary)
            if let description = data.description { Text(description) }
            closure
            readStatus
            writeStatus
        }
    }

    private var generalNote: some View {
        TextField(data.path == nil ? "Note for the agent" : "Note for the whole plan",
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
        if ask.writable || ask.outcomes.contains(where: { $0.kind == .reject }) {
            ToolbarItem(placement: .primaryAction) {
                Menu("Ask actions", systemImage: "ellipsis.circle") {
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
