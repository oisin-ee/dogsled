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
                    // C2: Typed plan preview, question count, and inline Review plan/Dismiss actions.
                    Text(secondary).font(.caption).foregroundStyle(.secondary)
                    if case .pending? = dismiss?.state {
                        SledLabel("Dismissing…")
                    }
                }
                Spacer(minLength: 4)
                Text(item.phoneAge).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color(uiColor: .secondarySystemGroupedBackground), in: .rect(cornerRadius: 14))
            .accessibilityElement(children: .combine)
        }
        .listRowInsets(.init(top: 4, leading: 0, bottom: 4, trailing: 0))
        .listRowBackground(Color.clear)
        .listRowSeparator(.hidden)
        .swipeActions(allowsFullSwipe: false) {
            if let dismiss, dismiss.allowed {
                Button("Dismiss", systemImage: "tray") { core.dispatch(.inbox(.dismiss(item: dismiss.key))) }
                    .accessibilityHint("No reply is sent")
            }
        }
        if case let .failed(error)? = dismiss?.state {
            RequestErrorView(error: error, presentation: .inline, recover: core.recover)
        }
    }
    private var secondary: String {
        var parts = [lead]
        if let repository, repository != lead { parts.append(repository) }
        return parts.joined(separator: " · ")
    }
}

extension NeedItem {
    var phoneAge: String { age.replacingOccurrences(of: " ", with: "") }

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
