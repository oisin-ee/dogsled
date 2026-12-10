import struct App.HomeList
import enum App.LiveStatus
import struct App.LiveView
import SwiftUI

struct NeedsYouScreen: View {
    let core: CoreRuntime
    @State private var search = ""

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
                    needs(list, live: view.live, count: home.bar.needCount)
                } else {
                    SledRunView("Loading Needs you")
                }
            }
        }
        .searchable(text: $search, prompt: "Search asks")
        .searchToolbarBehavior(.minimize)
        .toolbar {
            let owner = core.view?.home?.owner
            SearchAndOwnerToolbar(ownerName: owner?.name, ownerInitials: owner?.initials)
        }
        .accessibilityIdentifier("needs-you")
        .navigationTitle("Inbox")
        // The approved header keeps the large title on the row of its actions.
        .toolbarTitleDisplayMode(.inlineLarge)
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
                ForEach(card.items, id: \.itemKey) { item in
                    if search.isEmpty || [item.title, item.preview?.lead ?? card.title, item.preview?.repository]
                        .compactMap({ $0 }).contains(where: { $0.localizedStandardContains(search) }) {
                        NeedRow(item: item, core: core)
                    }
                }
            }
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
