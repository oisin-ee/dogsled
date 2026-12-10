import struct App.HomeList
import enum App.LiveStatus
import struct App.LiveView
import SwiftUI

struct NeedsYouScreen: View {
    let core: CoreRuntime
    @Binding var opening: UInt64?
    @Binding var showsLeads: Bool
    let newLead: () -> Void
    @State private var search = ""
    @State private var filter = Filter.needs

    private enum Filter: Hashable { case needs, unread, all }

    var body: some View {
        List {
            if let view = core.view, let home = view.home {
                InboxCounts(needCount: home.bar.needCount, working: home.bar.working, idle: home.bar.idle)
                    .listRowBackground(Color.clear)
                    .listRowInsets(.init())
                if home.bar.live != .live { liveStatus(home.bar.live) }
                switch view.board {
                case let .ready(_, refresh): RefreshNotice(refresh: refresh, recover: core.recover)
                case let .failed(error): RequestErrorView(error: error, recover: core.recover)
                case .loading: SledLabel("Loading board")
                }
                if let list = home.list {
                    filters(list, count: home.bar.needCount)
                    switch filter {
                    case .needs: needs(list, live: view.live, count: home.bar.needCount)
                    case .unread: unread(list)
                    case .all: LeadsResults(core: core, opening: $opening, newLead: newLead, search: search)
                    }
                } else {
                    SledRunView("Loading Needs you")
                }
            }
        }
        .onChange(of: filter) { _, filter in showsLeads = filter == .all }
        .searchable(text: $search, prompt: "Search leads and asks")
        .searchToolbarBehavior(.minimize)
        .toolbar { SearchAndOwnerToolbar() }
        .accessibilityIdentifier("needs-you")
        .navigationTitle("Inbox")
        .navigationBarTitleDisplayMode(.large)
    }

    private func needs(_ list: HomeList, live: LiveView, count: UInt32?) -> some View {
        Section {
            let failure = live.failure(in: live.inbox, live.board, live.agents)
            if let failure {
                RequestErrorView(error: failure, presentation: list.needs.isEmpty ? .region : .inline, recover: core.recover)
            }
            ForEach(list.notices, id: \.kind) { notice in
                if notice.alert {
                    if notice.text != failure?.viewError.title {
                        InlineErrorView(title: notice.text) { EmptyView() }
                    }
                } else { Text(notice.text) }
            }
            if failure == nil {
                switch list.state {
                case .loading: SledLabel("Loading agents")
                case .unavailable: EmptyView() // The core's notices explain this state.
                case .empty, .populated:
                    if live.inbox == .waiting || list.needsBadge == .unknown {
                        SledLabel("Loading inbox")
                    } else if list.needsBadge == .hidden, live.inbox == .current, count == nil {
                        Text("Nothing needs you")
                    }
                }
            }
            ForEach(list.needs, id: \.owner) { card in
                let repo = list.repos.first { $0.repository != nil && $0.rows.contains { $0.key == card.owner } }
                ForEach(card.items, id: \.itemKey) { item in
                    if search.isEmpty || [item.title, card.title, repo?.label].compactMap({ $0 })
                        .contains(where: { $0.localizedStandardContains(search) }) {
                        NeedRow(lead: card.title, repository: repo?.label, item: item, core: core)
                    }
                }
            }
        }
    }

    private func filters(_ list: HomeList, count: UInt32?) -> some View {
        let label: String = switch list.needsBadge {
        case let .exact(value): "Needs you \(value)"
        case let .partial(.some(value)): "Needs you \(value)+"
        case .partial(nil): "Needs you · Partial"
        case .unknown: "Needs you —"
        case .hidden: count.map { "Needs you \($0)" } ?? "Needs you"
        }
        return Picker("Inbox filter", selection: $filter) {
            Text(label).tag(Filter.needs)
            // C2: Native receipts and an unread projection outside the New lead composer.
            Text(list.sinceYouLeft.map { "Unread \($0.count)" } ?? "Unread —").tag(Filter.unread)
            Text(list.leadCount.map { "All leads \($0)" } ?? "All leads").tag(Filter.all)
        }
        .modifier(TrailheadSegments())
        .listRowBackground(Color.clear)
    }

    @ViewBuilder private func unread(_ list: HomeList) -> some View {
        if let unread = list.sinceYouLeft {
            if unread.isEmpty { Text("No unread replies") }
            ForEach(unread, id: \.target) { lead in
                if search.isEmpty || lead.title.localizedStandardContains(search) || lead.said.localizedStandardContains(search) {
                    NavigationLink(value: HomeDestination.message(lead.target)) {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(lead.title).font(.headline)
                            Text(lead.said).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        } else {
            Text("Unread replies are unavailable").foregroundStyle(.secondary)
        }
    }

    @ViewBuilder private func liveStatus(_ status: LiveStatus) -> some View {
        switch status {
        case .live: Label("Live", systemImage: "antenna.radiowaves.left.and.right")
        case .connecting: SledLabel("Connecting")
        case .paused: Label("Live updates paused", systemImage: "pause.circle")
        case let .delayed(hosts): Label("Updates delayed: \(hosts.joined(separator: ", "))", systemImage: "clock")
        }
    }
}
