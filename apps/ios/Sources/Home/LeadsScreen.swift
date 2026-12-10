import enum App.LeadGrouping
import struct App.LeadRow
import struct App.RepoSection
import enum App.StartPhase
import struct App.StartView
import SwiftUI

struct LeadsScreen: View {
    let core: CoreRuntime
    @Binding var opening: UInt64?
    let newLead: () -> Void
    @State private var search = ""

    var body: some View {
        List {
            if let home = core.view?.home {
                leadsGrouping
                RefreshNotice(refresh: home.refresh, recover: core.recover)
            }
            LeadsResults(core: core, opening: $opening, newLead: newLead, search: search)
        }
        .refreshable { core.dispatch(.home(.refresh)) }
        .searchable(text: $search, prompt: "Search leads")
        .searchToolbarBehavior(.minimize)
        .navigationTitle("Leads")
        // The approved header keeps the large title on the row of its actions.
        .toolbarTitleDisplayMode(.inlineLarge)
        .toolbar {
            let owner = core.view?.home?.owner
            SearchAndOwnerToolbar(ownerName: owner?.name, ownerInitials: owner?.initials)
        }
    }

    @ViewBuilder private var leadsGrouping: some View {
        if let grouping = core.view?.home?.list?.leads {
            Picker("Group leads", selection: Binding(get: { grouping.selected }, set: { selection in
                core.dispatch(.home(.setGrouping(selection)))
            })) {
                Text(grouping.repositoryLabel).tag(LeadGrouping.repository)
                Text(grouping.stateLabel).tag(LeadGrouping.state)
                Text(grouping.unreadLabel).tag(LeadGrouping.unread)
            }
            .modifier(TrailheadSegments())
        }
    }
}

struct LeadsResults: View {
    let core: CoreRuntime
    @Binding var opening: UInt64?
    let newLead: () -> Void
    let search: String
    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        if let view = core.view, let list = view.home?.list {
            if let failure = view.live.failure(in: view.live.board, view.live.agents) {
                RequestErrorView(error: failure, presentation: list.repos.isEmpty ? .region : .inline, recover: core.recover)
            } else if list.leadCount == nil, list.repos.isEmpty {
                SledRunView("Loading agents")
            } else if list.leadCount == 0 {
                Text("No leads")
            } else if list.leads.selected == .unread, list.leads.unreadCount == 0 {
                Text("No unread leads")
            }
            ForEach(list.leads.sections ?? list.repos, id: \.sectionID) { repo in
                let rows = repo.rows.filter { matches($0.title) || matches($0.secondary) || matches(repo.label) }
                let starts = repo.starts.filter { matches($0.title) || matches(repo.label) }
                if !rows.isEmpty || !starts.isEmpty {
                    Section {
                        ForEach(starts, id: \.handle) { start in
                            DisclosureGroup(isExpanded: openingDetails(start.handle)) {
                                if let lead = view.lead, let detail = lead.opening, detail.handle == start.handle {
                                    openingStatus(detail, identity: lead.identity)
                                }
                            } label: {
                                VStack(alignment: .leading) {
                                    Text(start.title).font(.headline)
                                    start.phase.label
                                }
                            }
                        }
                        ForEach(rows, id: \.key) { lead in
                            let needsYou = list.needs.contains { $0.owner == lead.key }
                            NavigationLink(value: HomeDestination.message(lead.key)) {
                                leadRow(lead, needsYou: needsYou)
                            }
                        }
                    } header: {
                        let title = "\(repo.label.uppercased()) · \(repo.rows.count + repo.starts.count)"
                        if list.leads.selected == .repository {
                            Label(title, systemImage: "folder")
                        } else { Text(title) }
                    }
                }
            }
        } else {
            SledRunView("Loading leads")
        }
    }

    private func matches(_ title: String) -> Bool {
        search.isEmpty || title.localizedStandardContains(search)
    }

    private func leadRow(_ lead: LeadRow, needsYou: Bool) -> some View {
        let state = RowState(lead, needsYou: needsYou)
        // At accessibility sizes the state tile sits above the title, so the title keeps the width.
        let layout = textSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
            : AnyLayout(HStackLayout(alignment: .top, spacing: 12))
        return layout {
            Image(systemName: state.symbol)
                .foregroundStyle(state.color)
                .padding(8)
                .background(state.fill, in: .rect(cornerRadius: 7))
                .accessibilityLabel(state.label)
            VStack(alignment: .leading, spacing: 4) {
                Text(lead.title).font(.headline)
                Text(lead.secondary).font(.subheadline).foregroundStyle(.secondary)
                WorkerPips(pips: lead.pips)
            }
            if !textSize.isAccessibilitySize { Spacer(minLength: 4) }
            if lead.reply?.unread == .unread {
                Image(systemName: "circle.fill").font(.caption2).foregroundStyle(Color.brandPrimary)
                    .accessibilityLabel("Unread reply")
            } else if let progress = lead.progress {
                Text("\(progress.done)/\(progress.total)").font(.caption).monospacedDigit()
                    .accessibilityLabel("\(progress.done) of \(progress.total) todos complete")
            }
        }
        .accessibilityElement(children: .combine)
    }

    private func openingDetails(_ handle: UInt64) -> Binding<Bool> {
        Binding(get: { opening == handle }, set: { open in
            if open { opening = handle } else if opening == handle { opening = nil }
        })
    }

    @ViewBuilder private func openingStatus(_ start: StartView, identity: UInt64) -> some View {
        LeadStartFeedback(start: start, recover: core.recover)
        if start.canRestore {
            Button("Edit in new draft") {
                core.dispatch(.lead(.restoreDraft(identity: identity, handle: start.handle)))
                if let lead = core.view?.lead, lead.identity == identity,
                   let current = lead.opening, current.handle == start.handle, !current.canRestore {
                    newLead()
                }
            }
        }
    }
}

private extension RepoSection {
    var sectionID: String { repository ?? label }
}

private enum RowState {
    case needsYou, working, idle, waiting, blocked, done, stale

    init(_ lead: LeadRow, needsYou: Bool) {
        if lead.stale { self = .stale }
        else if lead.ending == .blocked { self = .blocked }
        else if needsYou || lead.ending == .ask { self = .needsYou }
        else if lead.running { self = .working }
        else {
            switch lead.ending {
            case .blocked: self = .blocked
            case .waiting: self = .waiting
            case .done: self = .done
            case .ask, nil: self = .idle
            }
        }
    }

    var symbol: String {
        switch self {
        case .needsYou: "bell"
        case .working: "circle.dotted"
        case .idle: "pause.circle"
        case .waiting: "circle.dotted.circle"
        case .blocked: "exclamationmark.square"
        case .done: "checkmark.circle"
        case .stale: "clock"
        }
    }

    var label: LocalizedStringKey {
        switch self {
        case .needsYou: "Needs you"
        case .working: "Working"
        case .idle: "Idle"
        case .waiting: "Waiting on workers"
        case .blocked: "Blocked"
        case .done: "Done"
        case .stale: "Last known state"
        }
    }

    var fill: Color {
        switch self {
        case .needsYou, .blocked: .brandWaitingSoft
        default: Color(uiColor: .tertiarySystemFill)
        }
    }

    var color: Color {
        switch self {
        case .needsYou, .blocked: .brandWaitingText
        case .working: .brandRunning
        case .idle, .waiting, .done, .stale: .secondary
        }
    }
}

private extension StartPhase {
    @MainActor @ViewBuilder var label: some View {
        switch self {
        case .saving: SledLabel("Saving")
        case .accepted, .dispatching: SledLabel("Starting")
        case .notConfirmed: Text("Start not confirmed")
        case .refused: Text("Start refused")
        case .ready: Text("Ready")
        case .failed: Text("Start failed")
        case .uncertain: Text("Start uncertain")
        }
    }
}
