import struct App.AgentKey
import struct App.LeadDemand
import enum App.Panel
import enum App.ThreadRegion
import SwiftUI

/// One observer follows the selected tab, top route, thread panel, and visible New lead sheet.
struct HomeStack: View {
    let core: CoreRuntime
    @State private var tab = Destination.inbox
    @State private var inboxPath: [HomeDestination] = []
    @State private var leadsPath: [HomeDestination] = []
    @State private var detailHost: String?
    @State private var panels: [AgentKey: Panel] = [:]
    @State private var newLead = false
    @State private var inboxShowsLeads = false
    @State private var opening: UInt64?
    @Environment(\.scenePhase) private var phase

    var body: some View {
        TabView(selection: tabSelection) {
            Tab("Inbox", systemImage: "tray", value: .inbox) {
                listStack(path: $inboxPath) { NeedsYouScreen(core: core, opening: $opening, showsLeads: $inboxShowsLeads) { newLead = true } }
            }
            .badge(inboxBadge)
            Tab("Leads", systemImage: "person.2", value: .leads) {
                listStack(path: $leadsPath) {
                    LeadsScreen(core: core, opening: $opening) { newLead = true }
                }
            }
            Tab("Fleet", systemImage: "server.rack", value: .fleet) {
                NavigationStack { HostLoadScreen(core: core, detailHost: $detailHost) }
            }
            // Move to the prominent role when the deployment target reaches iOS 27.
            Tab(value: Destination.newLead, role: .search) {
                Color.clear.accessibilityHidden(true)
            } label: {
                Label("New lead", systemImage: "plus").accessibilityLabel("New lead")
            }
        }
        .sheet(isPresented: $newLead) {
            NewLeadScreen(core: core) { handle in
                opening = handle
                newLead = false
                leadsPath.removeAll()
                tab = .leads
            }
            .presentationDragIndicator(.visible)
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
                case let .message(target):
                    AgentMessageScreen(core: core, target: target, panel: Binding(
                        get: { panels[target, default: .chat] }, set: { panels[target] = $0 }
                    ))
                case let .ask(item): AskScreen(core: core, item: item)
                case let .plan(host, id): AskScreen(core: core, host: host, id: id)
                case let .prompt(item): InboxDetailScreen(core: core, item: item)
                }
            }
        }
    }

    private var tabSelection: Binding<Destination> {
        Binding(get: { tab }, set: { selection in
            if selection == .newLead { newLead = true }
            else { tab = selection }
        })
    }

    private enum Destination: Hashable {
        case inbox, leads, fleet, newLead
    }

    private enum Demand: Equatable {
        case home(opening: UInt64?, composer: Bool), hosts(String?)
        case thread(AgentKey, Panel), detail(HomeDestination), hidden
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
        if newLead { return .home(opening: nil, composer: true) }
        let route: HomeDestination?
        switch tab {
        case .inbox: route = inboxPath.last
        case .leads: route = leadsPath.last
        case .fleet: return .hosts(detailHost)
        case .newLead: return .hidden
        }
        if let route {
            if case let .message(target) = route { return .thread(target, panels[target, default: .chat]) }
            return .detail(route)
        }
        if tab == .inbox, !inboxShowsLeads { return .home(opening: nil, composer: false) }
        let visibleOpening = opening.flatMap { handle in
            core.view?.home?.list?.repos.contains { $0.starts.contains { $0.handle == handle } } == true
                ? handle : nil
        }
        return .home(opening: visibleOpening, composer: false)
    }

    private var showsClock: Bool {
        switch demand {
        case let .hosts(id): id != nil
        case let .thread(_, panel):
            panel == .chat || panel == .team || panel == .pulls || core.view?.home?.list?.needs.isEmpty == false
        case .detail, .home: core.view?.home?.list?.needs.isEmpty == false
        case .hidden: false
        }
    }

    private func observe(_ demand: Demand) {
        var lead = LeadDemand(composer: false, opening: nil, agent: nil, fleet: false, metrics: false)
        var listVisible = false
        var host: String?
        var route: HomeDestination?
        var thread: AgentKey?
        var panel: Panel = .chat
        switch demand {
        case let .home(opening, composer):
            listVisible = true
            lead.opening = opening
            lead.composer = composer
        case let .hosts(id):
            host = id
            lead.fleet = true
        case let .thread(target, visiblePanel):
            thread = target
            panel = visiblePanel
            // The thread renders the repository and pending items from the Home projection.
            listVisible = true
        case let .detail(destination):
            route = destination
            // Ask displays its matching Inbox preview age.
            listVisible = true
        case .hidden: break
        }
        let selection = thread ?? route?.target
        core.dispatch(.home(.observe(listVisible: listVisible, detailHost: host)))
        if core.view?.selection != selection { core.dispatch(.select(selection)) }
        core.dispatch(.inbox(.observe(demand: route?.inbox ?? .none)))
        var regions: [ThreadRegion] = []
        if thread != nil {
            regions.append(.header)
            if panel == .chat { regions += [.history, .now, .composer] }
        }
        core.dispatch(.thread(.observe(target: thread, regions: regions)))
        core.dispatch(.team(.observe(region: thread.map { .detail(target: $0, panel: panel) } ?? .hidden)))
        core.dispatch(.lead(.observe(lead)))
    }
}
