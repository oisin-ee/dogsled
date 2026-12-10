import struct App.Record
import SwiftUI

/// Text as shown to the reader. A continuation adds slices to one message, not new rows.
struct TranscriptMessage {
    var author: String
    var source: String
    var text: String
    var tool: Tool?
    let role: String
    let delivery: String?
    let milliseconds: UInt64?
    let timeMeaning: String?
    let ending: String?

    init(_ record: Record) {
        author = record.author
        source = record.source
        text = record.text
        tool = record.tool.map { tool in
            Tool(operation: tool.operation, outcome: tool.outcome, earlierLines: tool.earlierLines,
                 fields: tool.fields.map { Field(label: $0.label, value: $0.value) })
        }
        role = record.role
        delivery = record.delivery
        milliseconds = record.timeMs
        timeMeaning = record.timeMeaning
        ending = record.ending
    }

    mutating func append(_ part: Record) -> Bool {
        author += part.author
        source += part.source
        text += part.text
        if var tool, let extra = part.tool {
            if let operation = extra.operation { tool.operation = (tool.operation ?? "") + operation }
            for field in extra.fields {
                if field.continued {
                    guard let last = tool.fields.indices.last else { return false }
                    tool.fields[last].value += field.value
                } else {
                    tool.fields.append(Field(label: field.label, value: field.value))
                }
            }
            self.tool = tool
        }
        return true
    }

    struct Tool {
        var operation: String?
        let outcome: String
        let earlierLines: UInt32
        var fields: [Field]
    }

    struct Field {
        let label: String
        var value: String
    }
}

struct TranscriptRecordView: View {
    let message: TranscriptMessage
    let pauseFollowing: () -> Void
    let showRest: (() -> Void)?
    @State private var showsTool = false
    @ScaledMetric(relativeTo: .caption) private var avatarWidth: CGFloat = 20

    private var isOwner: Bool { message.role == "user" && message.delivery == nil }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 6) { byline }
                VStack(alignment: .leading, spacing: 4) { byline }
            }
            .font(.subheadline)
            if let delivery = message.delivery {
                Text(delivery).font(.caption.weight(.semibold)).foregroundStyle(.secondary)
            }
            if let tool = message.tool {
                toolPanel(tool)
            } else if !message.text.isEmpty {
                messageText
            }
            if let label = endingLabel {
                Label(label.title, systemImage: label.symbol).font(.caption.weight(.semibold)).foregroundStyle(.secondary)
            }
            if let showRest { Button("Show the rest", action: showRest) }
        }
        .padding(.leading, isOwner ? 28 : 0)
        .frame(maxWidth: .infinity, alignment: isOwner ? .trailing : .leading)
    }

    @ViewBuilder private var byline: some View {
        if message.role == "assistant" {
            Image("Sled/MomoHead")
                .resizable().scaledToFit()
                .frame(width: avatarWidth)
                .accessibilityHidden(true)
        }
        Text(message.author).bold()
        if let milliseconds = message.milliseconds {
            TranscriptTime(milliseconds: milliseconds, meaning: message.timeMeaning)
        }
        if !message.source.isEmpty {
            Text(message.source).font(.caption).foregroundStyle(.secondary)
        }
    }

    @ViewBuilder private var messageText: some View {
        // Parse Markdown only after all of the record's slices are present.
        let markdown: AttributedString? = if showRest == nil {
            try? AttributedString(markdown: message.text, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))
        } else {
            nil
        }
        let text = Text(markdown ?? AttributedString(message.text))
            .italic(message.role == "thinking")
            .textSelection(.enabled)
        if isOwner {
            let ink = Color(uiColor: .systemBackground)
            text.padding(10).foregroundStyle(ink).tint(ink)
                .background(Color.brandPrimary, in: .rect(cornerRadius: 12))
        } else if message.role == "thinking" {
            text.foregroundStyle(.secondary)
        } else {
            text
        }
    }

    private func toolPanel(_ tool: TranscriptMessage.Tool) -> some View {
        DisclosureGroup(isExpanded: $showsTool) {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(tool.fields.indices, id: \.self) { index in
                    let field = tool.fields[index]
                    Text(field.label).font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    Text(field.value).font(.callout.monospaced()).textSelection(.enabled)
                }
                if tool.earlierLines > 0 {
                    Text("\(tool.earlierLines) earlier lines").font(.caption).foregroundStyle(.secondary)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        } label: {
            Label("\(tool.operation ?? "Tool call") · \(tool.outcome)", systemImage: "wrench")
                .font(.subheadline)
        }
        .onChange(of: showsTool) { _, open in if open { pauseFollowing() } }
    }

    private var endingLabel: (title: String, symbol: String)? {
        switch message.ending {
        case "ask": ("Question", "questionmark.circle")
        case "blocked": ("Blocked", "exclamationmark.square")
        case "waiting": ("Waiting", "circle.dotted")
        case "done": ("Done", "checkmark.circle")
        default: nil
        }
    }
}

struct TranscriptTime: View {
    let milliseconds: UInt64
    let meaning: String?

    var body: some View {
        let date = Date(timeIntervalSince1970: Double(milliseconds) / 1_000)
        Text(date, style: .relative)
            .font(.caption.monospacedDigit())
            .foregroundStyle(.secondary)
            .accessibilityLabel("\(meaning ?? "Time"): \(date.formatted(date: .abbreviated, time: .shortened))")
    }
}
