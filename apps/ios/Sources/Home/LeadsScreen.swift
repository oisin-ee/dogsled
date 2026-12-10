import struct App.LeadRow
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
            if let view = core.view, let list = view.home?.list {
                if let failure = view.live.failure(in: view.live.board, view.live.agents) {
                    RequestErrorView(error: failure, presentation: list.repos.isEmpty ? .region : .inline, recover: core.recover)
                } else if list.leadCount == nil, list.repos.isEmpty {
                    SledRunView("Loading agents")
                } else if list.leadCount == 0 {
                    Text("No leads")
                }
                ForEach(list.repos, id: \.repository) { repo in
                    let rows = repo.rows.filter { matches($0.title) }
                    let starts = repo.starts.filter { matches($0.title) }
                    if !rows.isEmpty || !starts.isEmpty {
                        Section("\(repo.label) · \(repo.rows.count + repo.starts.count)") {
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
                        }
                    }
                }
            } else {
                SledRunView("Loading leads")
            }
        }
        .searchable(text: $search, prompt: "Search lead titles")
        .navigationTitle("Leads")
        .navigationBarTitleDisplayMode(.large)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("New lead", systemImage: "plus") {
                    search = ""
                    newLead()
                }
            }
        }
    }

    private func matches(_ title: String) -> Bool {
        search.isEmpty || title.localizedStandardContains(search)
    }

    private func leadRow(_ lead: LeadRow, needsYou: Bool) -> some View {
        let state = RowState(lead, needsYou: needsYou)
        return HStack(alignment: .top, spacing: 12) {
            Image(systemName: state.symbol)
                .foregroundStyle(state.color)
                .accessibilityLabel(state.label)
            VStack(alignment: .leading, spacing: 4) {
                Text(lead.title).font(.headline)
                Text(lead.secondary).font(.subheadline).foregroundStyle(.secondary)
                if let progress = lead.progress {
                    Text("\(progress.done) of \(progress.total) todos").font(.caption).monospacedDigit()
                }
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
        Text(start.status).foregroundStyle(.secondary)
        switch start.phase {
        case let .failed(error), let .uncertain(.some(error)):
            RequestErrorView(error: error, presentation: .inline, recover: core.recover)
        case .saving, .notConfirmed, .refused, .accepted, .dispatching, .ready, .uncertain(nil):
            if let failure = start.failure {
                switch failure {
                case let .common(error):
                    RequestErrorView(error: error, presentation: .inline, recover: core.recover)
                case let .keyConflict(error), let .notAccepted(error):
                    InlineFailureView(error: error, recover: core.recover)
                }
            }
        }
        if let target = start.bound {
            NavigationLink("Open conversation", value: HomeDestination.message(target))
        }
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
        case .waiting: "person.2"
        case .blocked: "exclamationmark.triangle"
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

    var color: Color {
        switch self {
        case .needsYou: .brandWaitingText
        case .working: .brandRunning
        case .idle, .waiting, .blocked, .done, .stale: .secondary
        }
    }
}

private extension StartPhase {
    @ViewBuilder var label: some View {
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
