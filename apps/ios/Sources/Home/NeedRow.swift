import struct App.ItemKey
import struct App.NeedItem
import enum App.NeedKind
import SwiftUI

struct NeedRow: View {
    let lead: String
    let repository: String?
    let item: NeedItem
    let core: CoreRuntime

    var body: some View {
        let dismiss = item.dismiss
        let waiting = item.kind != .idle
        NavigationLink(value: HomeDestination(item)) {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: item.kind.symbol)
                    .foregroundStyle(waiting ? Color.brandWaitingText : .secondary)
                    .padding(8)
                    .background(waiting ? Color.brandWaitingSoft : .clear, in: .rect(cornerRadius: 7))
                    .accessibilityLabel(item.kind.label)
                VStack(alignment: .leading, spacing: 4) {
                    Text(item.title).font(.headline).foregroundStyle(.primary)
                    Group {
                        Text(lead).font(.subheadline)
                        if let repository { Text(repository).font(.subheadline) }
                        Text(item.age).font(.caption.monospacedDigit())
                    }
                    .foregroundStyle(.secondary)
                    if case .pending? = dismiss?.state {
                        SledLabel("Dismissing…")
                    }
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

private extension NeedKind {
    var label: LocalizedStringKey {
        switch self {
        case .ask: "Ask"
        case .blocked: "Blocked"
        case .prompt: "Prompt"
        case .idle: "Idle"
        }
    }

    var symbol: String {
        switch self {
        case .ask: "questionmark.bubble"
        case .blocked: "exclamationmark.square"
        case .prompt: "terminal"
        case .idle: "pause.circle"
        }
    }
}
