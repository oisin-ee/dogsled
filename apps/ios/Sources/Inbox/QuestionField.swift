import struct App.FieldView
import enum App.FieldInput
import struct App.OptionView
import SwiftUI

enum QuestionFieldEdit {
    case text(String), choose(String), note(label: String, value: String)
}

/// Shared controls; the caller routes edits and attachment reads to its own form session.
struct QuestionField<HostImage: View, Answer: View>: View {
    let field: FieldView
    var editable = true
    var askTotal: UInt32?
    let edit: (QuestionFieldEdit) -> Void
    @ViewBuilder let hostImage: (String, String, String) -> HostImage
    @ViewBuilder let answer: () -> Answer

    var body: some View {
        Section {
            switch field.weight {
            case .critical: Text("Critical").font(.subheadline.bold())
            case .minor: Text("Minor").font(.subheadline)
            case .normal: EmptyView()
            }
            if let context = field.context { Text(context) }
            if let content = field.content { Text(verbatim: content.source).textSelection(.enabled) }
            if field.mediaPlacement == .above, let media = field.media { QuestionMedia(media: media, hostImage: hostImage) }
            input.disabled(!editable)
            answer()
            if field.mediaPlacement != .above, let media = field.media { QuestionMedia(media: media, hostImage: hostImage) }
        } header: {
            if let askTotal {
                VStack(alignment: .leading, spacing: 4) {
                    // A section header bases its hierarchical styles on the secondary label
                    // color, so `.primary` would draw the question gray. Name the colors.
                    Text("Open question \(field.number) of \(askTotal)")
                        .font(.caption).foregroundStyle(Color.secondary)
                    Text(field.question)
                        .font(.headline).foregroundStyle(Color.primary)
                        .accessibilityAddTraits(.isHeader)
                }
                .textCase(nil)
            } else {
                Text("\(field.number). \(field.question)")
                    .accessibilityAddTraits(.isHeader)
            }
        }
        .accessibilityIdentifier("question-\(field.id)")
    }

    @ViewBuilder private var input: some View {
        switch field.input {
        case let .text(value):
            TextField("Your response", text: Binding(get: { value }, set: { edit(.text($0)) }), axis: .vertical)
                .accessibilityLabel(field.question)
        case let .single(options): choices(options, empty: "circle", selected: "checkmark.circle.fill")
        case let .multi(options): choices(options, empty: "square", selected: "checkmark.square.fill")
        case let .unsupported(text): Text(text)
        case .info: EmptyView()
        }
    }

    private func choices(_ options: [OptionView], empty: String, selected: String) -> some View {
        ForEach(options.indices, id: \.self) { index in
            let option = options[index]
            Button {
                edit(.choose(option.label))
            } label: {
                Label {
                    VStack(alignment: .leading) {
                        Text(option.label)
                        if option.recommended { Text("Recommended").font(.caption).foregroundStyle(.secondary) }
                    }
                } icon: {
                    Image(systemName: option.selected ? selected : empty)
                }
            }
            .accessibilityAddTraits(option.selected ? .isSelected : [])
            if let content = option.content { Text(verbatim: content.source) }
            if let note = option.note {
                TextField(note.label, text: Binding(get: { note.text }, set: {
                    edit(.note(label: option.label, value: $0))
                }), axis: .vertical)
                if note.missing { Label("Answer required", systemImage: "exclamationmark.circle") }
            }
        }
    }
}
