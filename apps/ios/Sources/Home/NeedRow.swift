import struct App.ItemKey
import struct App.NeedItem
import enum App.NeedKind
import SwiftUI

struct NeedRow: View {
    let lead: String
    let item: NeedItem
    let core: CoreRuntime

    var body: some View {
        let dismiss = item.dismiss
        NavigationLink(value: HomeDestination(item)) {
            VStack(alignment: .leading) {
                Text(lead).font(.headline)
                if item.kind == .ask {
                    Label(item.title, systemImage: "questionmark.circle")
                    Text(item.age).font(.subheadline).foregroundStyle(.secondary)
                } else {
                    Text("\(item.kind.label) · \(item.age)").font(.subheadline)
                    Text(item.title)
                }
                Text(item.host).font(.footnote).foregroundStyle(.secondary)
                if case .pending? = dismiss?.state {
                    SledLabel("Dismissing…")
                }
            }
            .accessibilityElement(children: .combine)
        }
        .swipeActions(allowsFullSwipe: false) {
            if let dismiss, dismiss.allowed {
                Button("Dismiss") { core.dispatch(.inbox(.dismiss(item: dismiss.key))) }
                    .accessibilityHint("No reply is sent")
            }
        }
        if case let .failed(error)? = dismiss?.state {
            RequestErrorView(error: error, presentation: .inline, recover: core.recover)
        }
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
        case .ask: "Ask"
        case .blocked: "Blocked"
        case .prompt: "Prompt"
        case .idle: "Idle"
        }
    }
}
