import struct App.AgentKey
import enum App.InboxDemand
import struct App.ItemKey
import struct App.NeedItem

enum HomeDestination: Hashable {
    case message(AgentKey), prompt(ItemKey), ask(ItemKey), plan(host: String, id: String)

    init(_ item: NeedItem) {
        switch item.kind {
        case .prompt: self = .prompt(item.itemKey)
        case .ask: self = .ask(item.itemKey)
        case .idle, .blocked: self = .message(AgentKey(host: item.host, pane: item.pane))
        }
    }

    var target: AgentKey? {
        switch self {
        case let .message(agent): agent
        case let .prompt(item), let .ask(item):
            AgentKey(host: item.host, pane: item.pane)
        case .plan: nil
        }
    }

    var inbox: InboxDemand {
        switch self {
        case .message: .none
        case let .prompt(item): .lead(AgentKey(host: item.host, pane: item.pane))
        case let .ask(item): .ask(host: item.host, id: item.id, pane: item.pane)
        case let .plan(host, id): .ask(host: host, id: id, pane: nil)
        }
    }
}
