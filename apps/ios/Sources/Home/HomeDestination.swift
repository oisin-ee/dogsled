import struct App.AgentKey
import enum App.InboxDemand
import struct App.ItemKey
import struct App.NeedItem

enum HomeDestination: Hashable {
    case message(AgentKey), question(ItemKey), prompt(ItemKey), review(ItemKey), ask(ItemKey)

    init(_ item: NeedItem) {
        switch item.kind {
        case .question: self = .question(item.itemKey)
        case .prompt: self = .prompt(item.itemKey)
        case .review: self = .review(item.itemKey)
        case .ask: self = .ask(item.itemKey)
        case .idle, .blocked: self = .message(AgentKey(host: item.host, pane: item.pane))
        }
    }

    var target: AgentKey {
        switch self {
        case let .message(agent): agent
        case let .question(item), let .review(item), let .prompt(item), let .ask(item):
            AgentKey(host: item.host, pane: item.pane)
        }
    }

    var inbox: InboxDemand {
        switch self {
        case .message: .none
        case .prompt: .lead(target)
        case let .question(item): .question(host: item.host, id: item.id, pane: item.pane)
        case let .review(item): .review(host: item.host, id: item.id, pane: item.pane)
        case let .ask(item): .ask(host: item.host, id: item.id, pane: item.pane)
        }
    }
}
