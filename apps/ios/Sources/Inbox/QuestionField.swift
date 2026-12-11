import struct App.ContentView
import struct App.FieldView
import enum App.FieldInput
import struct App.OptionView
import SwiftUI
import Textual

enum QuestionFieldEdit {
    case text(String), choose(String), note(label: String, value: String)
}

/// One open question of an ask; the caller routes edits and image reads to its ask.
struct QuestionField<HostImage: View, Answer: View>: View {
    let field: FieldView
    var editable = true
    let total: UInt32
    var context: String? = nil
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
            if let content = field.content { QuestionContent(content: content).textSelection(.enabled).textual.textSelection(.enabled) }
            if field.mediaPlacement == .above, let media = field.media { QuestionMedia(media: media, hostImage: hostImage) }
            input.disabled(!editable)
            answer()
            if field.mediaPlacement != .above, let media = field.media { QuestionMedia(media: media, hostImage: hostImage) }
        } header: {
            VStack(alignment: .leading, spacing: 4) {
                // A section header bases its hierarchical styles on the secondary label
                // color, so `.primary` would draw the question gray. Name the colors.
                if total > 1 {
                    Text("Question \(field.number) of \(total)").font(.caption).foregroundStyle(Color.secondary)
                }
                Text(field.question)
                    .font(.brandDisplay(.title2)).foregroundStyle(Color.primary)
                    .accessibilityAddTraits(.isHeader)
                // The approved answer page shows the context as plain text under the question.
                if let context, context != field.context { Text(context).font(.body).foregroundStyle(Color.secondary) }
                if let fieldContext = field.context { Text(fieldContext).font(.body).foregroundStyle(Color.secondary) }
            }
            .textCase(nil)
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

    private func choice(_ option: OptionView, selected: String, empty: String) -> some View {
        Label {
            Text(option.label)
        } icon: {
            Image(systemName: option.selected ? selected : empty)
        }
    }

    @ViewBuilder private func recommended(_ option: OptionView) -> some View {
        if option.recommended {
            Label("Recommended", systemImage: "sparkles").font(.caption.weight(.semibold))
                .foregroundStyle(Color.brandPrimary)
        }
    }

    private func choices(_ options: [OptionView], empty: String, selected: String) -> some View {
        ForEach(options.indices, id: \.self) { index in
            let option = options[index]
            Button {
                edit(.choose(option.label))
            } label: {
                // The approved choice card puts Recommended at its trailing edge; narrow rows stack it.
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 8) { choice(option, selected: selected, empty: empty); Spacer(minLength: 0); recommended(option) }
                    VStack(alignment: .leading, spacing: 4) { choice(option, selected: selected, empty: empty); recommended(option) }
                }
            }
            .accessibilityAddTraits(option.selected ? .isSelected : [])
            .listRowBackground(option.selected ? Color.brandPrimarySoft : Color(uiColor: .secondarySystemGroupedBackground))
            if let content = option.content { QuestionContent(content: content) }
            if let note = option.note {
                TextField(note.label, text: Binding(get: { note.text }, set: {
                    edit(.note(label: option.label, value: $0))
                }), axis: .vertical)
                if note.missing { Label("Answer required", systemImage: "exclamationmark.circle") }
            }
        }
    }
}

/// Content that the agent marks as Markdown renders; other content shows its source.
private struct QuestionContent: View {
    let content: ContentView

    var body: some View {
        if content.markdown {
            MarkdownText(source: content.source)
        } else {
            Text(verbatim: content.source).font(.callout.monospaced())
        }
    }
}
