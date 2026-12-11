import SwiftUI
import Textual

/// Block Markdown from an agent or a plan, drawn by Textual as the web portal draws its
/// Markdown body. Agent text is untrusted, so a link opens only on the web or in Mail.
struct MarkdownText: View {
    let source: String
    /// False draws links as text, for a surface whose touch adds a note instead.
    var links = true

    var body: some View {
        StructuredText(source, parser: AgentMarkdownParser(links: links))
            .textual.headingStyle(PortalHeadingStyle())
            .environment(\.openURL, OpenURLAction { url in
                ["http", "https", "mailto"].contains(url.scheme?.lowercased() ?? "") ? .systemAction : .discarded
            })
    }
}

private struct AgentMarkdownParser: MarkupParser {
    let links: Bool

    func attributedString(for input: String) throws -> AttributedString {
        var parsed = try AttributedStringMarkdownParser(baseURL: nil).attributedString(for: input)
        if !links {
            for run in Array(parsed.runs) where run.link != nil { parsed[run.range].link = nil }
        }
        return parsed
    }
}

/// The portal's heading sizes. Textual's own sizes make a plan title too large for a phone.
private struct PortalHeadingStyle: StructuredText.HeadingStyle {
    private static let fontScales: [CGFloat] = [1.5, 1.25, 1.125, 1, 1, 1]

    @MainActor func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .textual.fontScale(Self.fontScales[min(max(configuration.headingLevel, 1), 6) - 1])
            .textual.blockSpacing(.fontScaled(top: 1.2, bottom: 0.5))
            .fontWeight(.semibold)
            .accessibilityAddTraits(.isHeader)
    }
}
