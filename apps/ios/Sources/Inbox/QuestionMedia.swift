import struct App.AttachmentKey
import enum App.AttachmentState
import struct App.AttachmentView
import enum App.ImageSource
import enum App.MediaView
import struct App.QuestionKey
import SwiftUI

extension InboxDetailScreen {
    @ViewBuilder func questionMedia(_ media: MediaView, key: QuestionKey, attachments: [AttachmentView]) -> some View {
        switch media {
        case let .image(source, alt, caption):
            questionImage(source, label: alt ?? caption ?? "Question image", key: key, attachments: attachments)
            if let caption { Text(caption).font(.caption) }
        case let .table(headers, rows, highlights, caption):
            ForEach(rows.indices, id: \.self) { row in
                VStack(alignment: .leading) {
                    ForEach(rows[row].indices, id: \.self) { col in
                        if headers.indices.contains(col) {
                            LabeledContent(headers[col], value: rows[row][col])
                        } else { Text(rows[row][col]) }
                    }
                }
                .fontWeight(highlights.contains(UInt32(row)) ? .semibold : .regular)
            }
            if let caption { Text(caption).font(.caption) }
        case let .chart(source, caption), let .mermaid(source, caption), let .html(source, caption):
            Text(verbatim: source).textSelection(.enabled)
            if let caption { Text(caption).font(.caption) }
        case let .unsupported(message): Text(message)
        }
    }

    @ViewBuilder private func questionImage(_ source: ImageSource, label: String, key: QuestionKey,
                                            attachments: [AttachmentView]) -> some View {
        switch source {
        case let .hostAttachment(host, name):
            let attachment = AttachmentKey(question: QuestionKey(host: host, id: key.id), name: name)
            let state = attachments.first { $0.key == attachment }?.state
            attachmentImage(state, label: label)
                .task(id: attachment) {
                    if state == nil { core.dispatch(.inbox(.showAttachment(attachment: attachment))) }
                }
        case let .remote(address):
            if let url = URL(string: address), ["https", "http"].contains(url.scheme?.lowercased() ?? "") {
                Link(label, destination: url)
            } else { Text(label) }
        case let .inline(source):
            if source.hasPrefix("data:image/"), let comma = source.firstIndex(of: ","),
               source[..<comma].hasSuffix(";base64"), let data = Data(base64Encoded: String(source[source.index(after: comma)...])) {
                InlineImage(data: data, label: label)
            } else { Text(label) }
        }
    }

    @ViewBuilder func attachmentImage(_ state: AttachmentState?, label: String) -> some View {
        switch state {
        case let .ready(_, bytes): InlineImage(data: Data(bytes.value), label: label)
        case let .failed(error): InlineFailureView(error: error.viewError, recover: core.recover)
        case .loading, nil: ProgressView().accessibilityLabel(label)
        }
    }
}
