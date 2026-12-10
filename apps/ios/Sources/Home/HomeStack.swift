import struct App.AgentKey
import SwiftUI

/// One observer follows the selected tab and its top route, including after an interactive pop.
struct HomeStack: View {
    let core: CoreRuntime
    @State private var tab = Destination.inbox
    @State private var inboxPath: [HomeDestination] = []
    @State private var leadsPath: [HomeDestination] = []
    @State private var detailHost: String?
    @Environment(\.scenePhase) private var phase

    var body: some View {
        TabView(selection: $tab) {
            Tab("Inbox", systemImage: "tray", value: .inbox) {
                listStack(path: $inboxPath) { NeedsYouScreen(core: core) }
            }
            .badge(inboxBadge)
            Tab("Leads", systemImage: "person.2", value: .leads) {
                listStack(path: $leadsPath) { LeadsScreen(core: core) }
            }
            Tab("Fleet", systemImage: "server.rack", value: .fleet) {
                NavigationStack { HostLoadScreen(core: core, detailHost: $detailHost) }
            }
        }
        .onChange(of: demand, initial: true) { _, visible in observe(visible) }
        .onDisappear { observe(.hidden) }
        .task(id: showsClock) {
            guard showsClock else { return }
            while !Task.isCancelled {
                core.clock()
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }

    private func listStack<Content: View>(path: Binding<[HomeDestination]>, @ViewBuilder content: () -> Content) -> some View {
        NavigationStack(path: path) {
            content().navigationDestination(for: HomeDestination.self) { destination in
                switch destination {
                case let .message(target): AgentMessageScreen(core: core, target: target)
                case let .ask(item): AskScreen(core: core, item: item)
                case let .prompt(item): InboxDetailScreen(core: core, item: item)
                }
            }
        }
    }

    private enum Destination: Hashable {
        case inbox, leads, fleet
    }

    private enum Demand: Equatable {
        case inbox, leads, hosts(String?), detail(HomeDestination), hidden
    }

    private var inboxBadge: Text? {
        guard let home = core.view?.home else { return nil }
        let count = home.bar.needCount
        switch home.list?.needsBadge {
        case nil: return count.flatMap { $0 == 0 ? nil : Text($0.formatted()) }
        case .hidden: return nil
        case let .exact(count): return count == 0 ? nil : Text(count.formatted())
        case .unknown: return Text("—")
        case .partial(nil): return Text("Partial")
        case let .partial(.some(count)): return Text("\(count.formatted())+")
        }
    }

    private var demand: Demand {
        if phase == .background { return .hidden }
        switch tab {
        case .inbox: return inboxPath.last.map(Demand.detail) ?? .inbox
        case .leads: return leadsPath.last.map(Demand.detail) ?? .leads
        case .fleet: return .hosts(detailHost)
        }
    }

    private var showsClock: Bool {
        switch demand {
        case .inbox: core.view?.home?.list?.needs.isEmpty == false
        case let .hosts(id): id != nil
        case .hidden, .detail, .leads: false
        }
    }

    private func observe(_ demand: Demand) {
        let host: String? = if case let .hosts(id) = demand { id } else { nil }
        let detail: HomeDestination? = if case let .detail(route) = demand { route } else { nil }
        let message: AgentKey? = if case let .message(key) = detail { key } else { nil }
        core.dispatch(.home(.observe(listVisible: demand == .inbox || demand == .leads, detailHost: host)))
        if core.view?.selection != detail?.target { core.dispatch(.select(detail?.target)) }
        core.dispatch(.inbox(.observe(demand: detail?.inbox ?? .none)))
        core.dispatch(.thread(.observe(target: message, regions: message == nil ? [] : [.header, .composer])))
    }
}
