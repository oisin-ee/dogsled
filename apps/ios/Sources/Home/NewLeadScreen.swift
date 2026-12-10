import enum App.DraftIntent
import struct App.LeadComposer
import struct App.ModelId
import struct App.PickerWindow
import Security
import SwiftUI

struct NewLeadScreen: View {
    let core: CoreRuntime
    let started: (UInt64) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var path: [Choice] = []
    @State private var repositorySearch = ""
    @State private var modelSearch = ""
    @State private var readingImage = false
    @State private var nonceFailed = false
    @ScaledMetric(relativeTo: .body) private var promptDepth = 100.0

    var body: some View {
        NavigationStack(path: $path) {
            Form {
                if let lead = core.view?.lead, let draft = lead.composer {
                    composer(draft, identity: lead.identity)
                } else {
                    SledRunView("Loading New lead")
                }
            }
            .navigationTitle("New lead")
            .navigationBarTitleDisplayMode(.inline)
            .navigationDestination(for: Choice.self, destination: choicePage)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", role: .cancel) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    if let lead = core.view?.lead, let draft = lead.composer {
                        Button("Start") { start(identity: lead.identity, revision: draft.revision) }
                            .disabled(!draft.canSend || readingImage)
                    } else { Button("Start") {}.disabled(true) }
                }
            }
        }
        .onChange(of: activeChoice, initial: true) { previous, current in
            if previous == .repository, current != .repository { send(.browseRepositories(nil)) }
            if previous == .model, current != .model { send(.browseModels(nil)) }
            if current == .repository { send(.browseRepositories(repositorySearch)) }
            if current == .model { browseModels() }
        }
    }

    private var activeChoice: Choice? {
        core.view?.lead?.composer == nil ? nil : path.last
    }

    private enum Choice: String, Hashable {
        case repository = "Repository", model = "Model", effort = "Effort", location = "Location"

        var symbol: String {
            switch self {
            case .repository: "folder"
            case .model: "sparkles"
            case .effort: "gauge.with.dots.needle.67percent"
            case .location: "server.rack"
            }
        }
    }

    @ViewBuilder private func composer(_ draft: LeadComposer, identity: UInt64) -> some View {
        Section {
            TextField("What should the team pull next?", text: Binding(get: { draft.text }, set: { text in
                send(.text(text), identity: identity)
            }), axis: .vertical)
            .frame(minHeight: promptDepth, alignment: .topLeading)
        }
        Section {
            choiceLink(.repository, value: draft.repository ?? "Select a repository")
            choiceLink(.model, value: draft.picker.label)
                .disabled(!draft.picker.hasOptions && draft.picker.model == nil)
            choiceLink(.effort, value: draft.picker.effort ?? "Pi default").disabled(draft.picker.levels.isEmpty)
            choiceLink(.location, value: draft.location ?? autoLocation(draft))
        }
        Section {
            ImageImport(title: "Attach images", reading: $readingImage) { bytes, contentType in
                send(.attach(contentType: contentType, bytes: bytes), identity: identity)
            }
            .disabled(!draft.canAttach || readingImage)
            if draft.uploading || readingImage { SledLabel(draft.uploading ? "Uploading image" : "Reading image") }
            ForEach(draft.images, id: \.id) { image in
                VStack(alignment: .leading, spacing: 8) {
                    Button(image.name, systemImage: "photo") {
                        send(.preview(draft.previewId == image.id ? nil : image.id), identity: identity)
                    }
                    if draft.previewId == image.id {
                        AttachmentImage(state: draft.preview, label: image.name, recover: core.recover)
                    }
                    Button("Remove image", role: .destructive) { send(.remove(image.id), identity: identity) }
                        .disabled(!draft.canAttach || readingImage)
                }
                .buttonStyle(.borderless)
            }
        }
        if let repository = draft.repository, !draft.running.isEmpty {
            Section("Already running in \(repository) · \(draft.running.count)") {
                ForEach(draft.running.indices, id: \.self) { index in
                    let lead = draft.running[index]
                    LabeledContent(lead.title, value: lead.state)
                }
            }
        }
        repositoryNotice(draft)
        if draft.modelsLoading { SledLabel("Loading models") }
        if draft.modelWarning { InlineErrorView(title: "Could not refresh the model list.") { EmptyView() } }
        if let error = draft.modelError { InlineFailureView(error: error.viewError, recover: core.recover) }
        if let error = draft.failure { InlineFailureView(error: error.viewError, recover: core.recover) }
        if let notice = draft.notice { Text(notice).foregroundStyle(.secondary) }
        if nonceFailed { InlineErrorView(title: "Could not generate a unique lead request key.") { EmptyView() } }
    }

    private func autoLocation(_ draft: LeadComposer) -> String {
        draft.likelyHost.map { "Auto · \($0) has the most room" } ?? "Auto"
    }

    private func choiceLink(_ choice: Choice, value: String) -> some View {
        NavigationLink(value: choice) {
            Label {
                VStack(alignment: .leading, spacing: 4) {
                    Text(choice.rawValue).font(.headline)
                    Text(value).font(.caption).foregroundStyle(.secondary)
                }
            } icon: {
                Image(systemName: choice.symbol)
                    .padding(8)
                    .background(Color(uiColor: .tertiarySystemFill), in: .rect(cornerRadius: 7))
            }
            .accessibilityElement(children: .combine)
        }
    }

    @ViewBuilder private func choicePage(_ choice: Choice) -> some View {
        Form {
            if let lead = core.view?.lead, let draft = lead.composer {
                let select: (DraftIntent) -> Void = { intent in
                    guard core.view?.lead?.identity == lead.identity,
                          core.view?.lead?.composer?.revision == draft.revision else { return }
                    core.dispatch(.lead(.draft(identity: lead.identity, revision: draft.revision, intent: intent)))
                    path.removeAll()
                }
                switch choice {
                case .repository:
                    repositoryNotice(draft)
                    repositoryPicker(draft, select: select)
                case .model:
                    if draft.modelsLoading { SledLabel("Loading models") }
                    if let error = draft.modelError { InlineFailureView(error: error.viewError, recover: core.recover) }
                    modelPicker(draft, select: select)
                case .effort: effortPicker(draft, select: select)
                case .location: locationPicker(draft, select: select)
                }
            } else { SledRunView("Loading choices") }
        }
        .navigationTitle(choice.rawValue)
        .modifier(ChoiceSearch(choice: choice, repository: $repositorySearch, model: $modelSearch))
        .onChange(of: repositorySearch) { _, value in
            if path.last == .repository { send(.browseRepositories(value)) }
        }
        .onChange(of: modelSearch) { _, _ in
            if path.last == .model { browseModels() }
        }
    }

    private func repositoryPicker(_ draft: LeadComposer, select: @escaping (DraftIntent) -> Void) -> some View {
        Picker("Repository", selection: Binding(get: { draft.repository }, set: { slug in
            if let slug { select(.repository(slug)) }
        })) {
            ForEach(draft.repositories, id: \.slug) { repository in
                VStack(alignment: .leading) {
                    Text(repository.slug)
                    if let description = repository.description { Text(description).foregroundStyle(.secondary) }
                }
                .tag(Optional(repository.slug))
            }
        }
        .pickerStyle(.inline)
    }

    @ViewBuilder private func modelPicker(_ draft: LeadComposer, select: @escaping (DraftIntent) -> Void) -> some View {
        let picker = draft.picker
        Picker("Model", selection: Binding(get: { picker.model }, set: { model in
            select(model.map { .select(.model($0)) } ?? .defaultModel)
        })) {
            Text("Pi default").tag(nil as ModelId?)
            ForEach(picker.choices, id: \.model) { choice in
                VStack(alignment: .leading) {
                    Text(choice.name)
                    Text(choice.model.provider).foregroundStyle(.secondary)
                }
                .tag(Optional(choice.model))
            }
        }
        .pickerStyle(.inline)
        let end = picker.offset + UInt32(picker.choices.count)
        if picker.offset > 0 {
            Button("Previous models") { browseModels(offset: picker.offset - min(picker.offset, Self.modelPageSize)) }
        }
        if end < picker.total { Button("More models") { browseModels(offset: end) } }
    }

    private func effortPicker(_ draft: LeadComposer, select: @escaping (DraftIntent) -> Void) -> some View {
        Picker("Effort", selection: Binding(get: { draft.picker.effort }, set: { effort in
            if let effort { select(.select(.effort(effort))) }
        })) {
            ForEach(draft.picker.levels, id: \.self) { effort in Text(effort).tag(Optional(effort)) }
        }
        .pickerStyle(.inline)
    }

    private func locationPicker(_ draft: LeadComposer, select: @escaping (DraftIntent) -> Void) -> some View {
        Picker("Location", selection: Binding(get: { draft.location }, set: { select(.location($0)) })) {
            Text(autoLocation(draft)).tag(nil as String?)
            ForEach(draft.locations, id: \.label) { location in
                LabeledContent(location.label, value: location.load ?? "")
                    .tag(Optional(location.label))
                    .disabled(!location.reachable)
            }
        }
        .pickerStyle(.inline)
    }

    @ViewBuilder private func repositoryNotice(_ draft: LeadComposer) -> some View {
        switch draft.repositoryStatus {
        case .current: EmptyView()
        case .loading: SledLabel("Loading projects")
        case .empty: Text("No GitHub repositories found")
        case .refreshWarning: InlineErrorView(title: "Could not refresh the GitHub repository catalogue.") { EmptyView() }
        case .retained: InlineErrorView(title: "Last-known repository choices") { EmptyView() }
        case .unavailable: InlineErrorView(title: "Projects unavailable") { EmptyView() }
        case .removed:
            Text("\(draft.repository ?? "Repository") was removed from the catalogue. Select a repository before sending.")
        }
    }

    private static let modelPageSize: UInt32 = 32

    private func browseModels(offset: UInt32 = 0) {
        send(.browseModels(PickerWindow(query: modelSearch, offset: offset, limit: Self.modelPageSize)))
    }

    private func send(_ intent: DraftIntent, identity: UInt64? = nil) {
        guard let lead = core.view?.lead, let draft = lead.composer,
              identity == nil || lead.identity == identity else { return }
        core.dispatch(.lead(.draft(identity: lead.identity, revision: draft.revision, intent: intent)))
    }

    private func start(identity: UInt64, revision: UInt64) {
        guard let lead = core.view?.lead, lead.identity == identity, let draft = lead.composer,
              draft.revision == revision, draft.canSend, !readingImage else { return }
        var nonce = [UInt8](repeating: 0, count: 16)
        let status = nonce.withUnsafeMutableBytes { bytes in
            guard let base = bytes.baseAddress else { return errSecParam }
            return SecRandomCopyBytes(kSecRandomDefault, bytes.count, base)
        }
        nonceFailed = status != errSecSuccess
        guard !nonceFailed else { return }
        core.dispatch(.lead(.draft(identity: lead.identity, revision: draft.revision, intent: .start(requestNonce: nonce))))
        if let result = core.view?.lead, result.identity == lead.identity,
           let handle = result.composer?.started, handle != draft.started { started(handle) }
    }

    private struct ChoiceSearch: ViewModifier {
        let choice: Choice
        @Binding var repository: String
        @Binding var model: String

        func body(content: Content) -> some View {
            switch choice {
            case .repository: content.searchable(text: $repository, prompt: "Search repositories")
            case .model: content.searchable(text: $model, prompt: "Search models")
            case .location, .effort: content
            }
        }
    }
}
