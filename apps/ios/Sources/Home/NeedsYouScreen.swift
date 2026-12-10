import struct App.HomeList
import enum App.LiveStatus
import struct App.LiveView
import SwiftUI

struct NeedsYouScreen: View {
    let core: CoreRuntime

    var body: some View {
        List {
            if let view = core.view, let home = view.home {
                InboxCounts(needCount: home.bar.needCount, working: home.bar.working, idle: home.bar.idle)
                liveStatus(home.bar.live)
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
                    NeedRow(lead: card.title, repository: repo?.label, item: item, core: core)
                }
            }
        } header: {
            switch list.needsBadge {
            case .hidden:
                if let count { Text("Inbox · \(count)") } else { Text("Inbox") }
            case .unknown: Text("Inbox · —")
            case let .exact(count): Text("Inbox · \(count)")
            case .partial(nil): Text("Inbox · Partial")
            case let .partial(.some(count)): Text("Inbox · \(count) known · partial")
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
