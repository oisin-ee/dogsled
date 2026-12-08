import struct App.ItemKey
import struct App.NeedItem
import enum App.NeedKind
import SwiftUI

struct NeedRow: View {
    let lead: String
    let title: String
    let kind: String
    let host: String
    let age: String
    let revision: UInt64

    var body: some View {
        VStack(alignment: .leading) {
            Text(lead).font(.headline)
            Text("\(kind) · \(age)").font(.subheadline)
            Text(title)
            Text("\(host) · Revision \(revision)").font(.footnote).foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .combine)
    }
}

extension NeedItem {
    var itemKey: ItemKey { ItemKey(host: host, pane: pane, id: id, revision: revision) }
}

extension NeedKind {
    var label: String {
        switch self {
        case .question: "Questions"
        case .review: "Plan review"
        case .blocked: "Blocked"
        case .prompt: "Prompt"
        case .idle: "Idle"
        }
    }
}
