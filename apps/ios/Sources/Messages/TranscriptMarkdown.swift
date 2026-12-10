import SwiftUI
#if canImport(Textual)
import Textual
#endif

struct TranscriptMarkdown: View {
    let source: String
    let complete: Bool
    let structured: Bool

    var body: some View {
        #if canImport(Textual)
        if structured && complete {
            // Do not install an image loader for untrusted transcript Markdown.
            StructuredText(markdown: source).textual.textSelection(.enabled)
        } else {
            inline
        }
        #else
        inline
        #endif
    }

    private var inline: some View {
        let parsed = complete ? try? AttributedString(markdown: source,
            options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)) : nil
        return Text(parsed ?? AttributedString(source)).textSelection(.enabled)
    }
}
