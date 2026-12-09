import SwiftUI

struct PassageQuote: View {
    let start: UInt64
    let end: UInt64
    let quote: String

    var body: some View {
        VStack(alignment: .leading) {
            Text("Lines \(start)–\(end)").font(.caption)
            Text(verbatim: quote).textSelection(.enabled)
        }
    }
}
