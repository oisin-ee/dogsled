import struct App.PickerWindow
import enum App.Selection
import struct App.SessionSettings
import SwiftUI

struct ThreadSessionControls: View {
    let core: CoreRuntime
    let settings: SessionSettings
    @State private var choosingModel = false
    @State private var search = ""

    private static let pageSize: UInt32 = 32

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 6) { chips }.fixedSize(horizontal: true, vertical: false)
            VStack(alignment: .leading, spacing: 6) { chips }
        }
        .font(.caption)
        .sheet(isPresented: $choosingModel, onDismiss: closeModels) { modelSheet }
    }

    @ViewBuilder private var chips: some View {
        if let picker = settings.picker, !settings.readOnly {
            Button {
                choosingModel = true
                browse()
            } label: {
                Label(picker.label, systemImage: "chevron.down")
                    .accessibilityLabel("Model: \(picker.label)")
            }
            .buttonStyle(.bordered)
            // The approved phone composer has one model chip; its sheet also sets the effort.
            .disabled((!picker.hasOptions && picker.levels.isEmpty) || settings.state != .idle)
        } else {
            if let model = settings.recordedModel { Text(model).accessibilityLabel("Model: \(model)") }
            if let effort = settings.recordedEffort { Text(effort).accessibilityLabel("Effort: \(effort)") }
        }
    }

    @ViewBuilder private func effortSection(_ shown: SessionSettings) -> some View {
        if let picker = shown.picker, let effort = picker.effort, !picker.levels.isEmpty {
            Section("Effort") {
                ForEach(picker.levels, id: \.self) { level in
                    Button { change(.effort(level), from: shown) } label: {
                        HStack {
                            Text(level)
                            Spacer(minLength: 8)
                            if level == effort { Image(systemName: "checkmark").accessibilityHidden(true) }
                        }
                    }
                    .accessibilityAddTraits(level == effort ? .isSelected : [])
                }
            }
        }
    }

    private var modelSheet: some View {
        NavigationStack {
            List {
                if let current, !current.readOnly { effortSection(current) }
                if let current, let picker = current.picker, !current.readOnly {
                    Section("Model") {
                        ForEach(picker.choices, id: \.model) { choice in
                            Button {
                                change(.model(choice.model), from: current)
                                choosingModel = false
                            } label: {
                                HStack {
                                    VStack(alignment: .leading, spacing: 4) {
                                        Text(choice.name)
                                        Text(choice.model.provider).font(.caption).foregroundStyle(.secondary)
                                    }
                                    Spacer(minLength: 8)
                                    if choice.selected { Image(systemName: "checkmark").accessibilityHidden(true) }
                                }
                            }
                            .accessibilityAddTraits(choice.selected ? .isSelected : [])
                        }
                        let end = picker.offset + UInt32(picker.choices.count)
                        if picker.offset > 0 {
                            Button("Previous models") { browse(offset: picker.offset - min(picker.offset, Self.pageSize)) }
                        }
                        if end < picker.total { Button("More models") { browse(offset: end) } }
                        if picker.total == 0 { Text("No matching models") }
                    }
                }
            }
            .disabled(current?.state != .idle)
            .searchable(text: $search, prompt: "Search models")
            .onChange(of: search) { _, _ in browse() }
            .onChange(of: current?.generation) { _, _ in
                if choosingModel { browse() }
            }
            .navigationTitle("Model and effort")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { choosingModel = false } } }
        }
    }

    private var current: SessionSettings? {
        guard let current = core.view?.thread?.composer?.settings, current.target == settings.target else { return nil }
        return current
    }

    private func browse(offset: UInt32 = 0) {
        guard let current, current.state == .idle, !current.readOnly else { return }
        let window = PickerWindow(query: search, offset: offset, limit: Self.pageSize)
        core.dispatch(.lead(.browseSettings(target: current.target, generation: current.generation, window: window)))
    }

    private func closeModels() {
        search = ""
        guard let current, current.state == .idle else { return }
        core.dispatch(.lead(.browseSettings(target: current.target, generation: current.generation, window: nil)))
    }

    private func change(_ change: Selection, from shown: SessionSettings) {
        guard let current, current.generation == shown.generation, current.state == .idle,
              !current.readOnly, let identity = core.view?.lead?.identity else { return }
        core.dispatch(.lead(.settings(identity: identity, target: shown.target, generation: shown.generation, change: change)))
    }
}
