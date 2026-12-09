import enum App.AttachmentState
import enum App.ImageSource
import enum App.MediaView
import enum App.Recovery
import SwiftUI

struct QuestionMedia<HostImage: View>: View {
    let media: MediaView
    @ViewBuilder let hostImage: (String, String, String) -> HostImage

    var body: some View {
        switch media {
        case let .image(source, alt, caption):
            questionImage(source, label: alt ?? caption ?? "Question image")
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

    @ViewBuilder private func questionImage(_ source: ImageSource, label: String) -> some View {
        switch source {
        case let .hostAttachment(host, name):
            hostImage(host, name, label)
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
}

struct AttachmentImage: View {
    let state: AttachmentState?
    let label: String
    let recover: (Recovery) -> Void

    var body: some View {
        switch state {
        case let .ready(_, bytes): InlineImage(data: Data(bytes.value), label: label)
        case let .failed(error): InlineFailureView(error: error.viewError, recover: recover)
        case .loading, nil: SledLabel("Loading image")
        }
    }
}
