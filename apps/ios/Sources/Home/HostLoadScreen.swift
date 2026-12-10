import struct App.HostDetails
import enum App.HostStatus
import struct App.Leftover
import struct App.Leftovers
import struct App.Switch
import SwiftUI

struct HostLoadScreen: View {
    let core: CoreRuntime
    @Binding var detailHost: String?
    @State private var dropCandidate: UInt64?

    var body: some View {
        List {
            if let view = core.view, let home = view.home {
                if let lead = view.lead, let control = lead.fleetSwitch {
                    Section { autonomy(control, identity: lead.identity) }
                }
                if let error = view.live.failure(in: view.live.board) {
                    RequestErrorView(error: error, presentation: home.hosts.isEmpty ? .region : .inline, recover: core.recover)
                } else if home.hosts.isEmpty, view.live.board == .waiting {
                    SledRunView("Loading hosts")
                }
                ForEach(home.hosts, id: \.id) { host in
                    let detail = home.hostDetails.flatMap { $0.id == host.id ? $0 : nil }
                    Section {
                        DisclosureGroup(isExpanded: expanded(host.id)) {
                            if let detail { details(detail) }
                        } label: {
                            VStack(alignment: .leading) {
                                Text(host.label).font(.headline).monospaced()
                                Text(detail?.state ?? host.status.label).font(.subheadline)
                                if let reading = host.reading {
                                    let busy = reading.busy.formatted(.number.precision(.fractionLength(0)))
                                    ProgressView(value: reading.percent, total: 100) {
                                        Text("\(busy) of \(reading.cores) cores").monospacedDigit()
                                    }
                                } else {
                                    Text("CPU unknown").foregroundStyle(.secondary)
                                }
                            }
                        }
                    }
                }
                .onChange(of: home.hosts.map(\.id)) { _, ids in
                    if let id = detailHost, !ids.contains(id) { detailHost = nil }
                }
                if let leftovers = home.bar.leftovers { leftoverBranches(leftovers) }
            }
            Section("This device") {
                Button("Forget this device", role: .destructive, action: core.forget)
            }
        }
        .accessibilityIdentifier("host-load")
        .navigationTitle("Fleet")
        .navigationBarTitleDisplayMode(.large)
    }

    @ViewBuilder private func autonomy(_ control: Switch, identity: UInt64) -> some View {
        if let on = control.on {
            Toggle("Autonomous for the fleet", isOn: Binding(get: { on }, set: { value in
                core.dispatch(.lead(.setAutonomy(identity: identity, target: nil, generation: control.generation, on: value)))
            }))
            .disabled(!control.enabled)
        } else {
            LabeledContent("Autonomous for the fleet", value: "Unavailable")
        }
        if let reason = control.lockReason { Text(reason).foregroundStyle(.secondary) }
        if !control.unsupported.isEmpty {
            Text("Not supported on \(control.unsupported.joined(separator: ", "))").foregroundStyle(.secondary)
        }
        switch control.state {
        case .idle: EmptyView()
        case .applying: SledLabel("Applying")
        case .awaitingPublication: SledLabel("Awaiting publication")
        }
        if let error = control.failure { InlineFailureView(error: error.viewError, recover: core.recover) }
    }

    private func leftoverBranches(_ leftovers: Leftovers) -> some View {
        Section("Leftover branches · \(leftovers.rows.count)") {
            if let unavailable = leftovers.unavailable { InlineErrorView(title: unavailable) { EmptyView() } }
            ForEach(leftovers.rows, id: \.instance) { row in
                leftoverRow(row)
            }
        }
    }

    @ViewBuilder private func leftoverRow(_ row: Leftover) -> some View {
        let instance = row.instance
        Button { dropCandidate = instance } label: {
            VStack(alignment: .leading, spacing: 4) {
                Label(row.branch, systemImage: "point.topleft.down.to.point.bottomright.curvepath")
                    .font(.subheadline.monospaced().weight(.semibold))
                Text(row.repository).font(.subheadline)
                Text(row.detail).font(.caption).foregroundStyle(.secondary)
            }
        }
        .confirmationDialog("Drop this branch?", isPresented: Binding(
            get: { dropCandidate == instance }, set: { if !$0 && dropCandidate == instance { dropCandidate = nil } }
        ), titleVisibility: .visible) {
            Button("Drop", role: .destructive) {
                guard core.view?.home?.bar.leftovers?.rows.contains(where: { $0.instance == instance && $0.canDrop }) == true
                else { return }
                core.dispatch(.team(.dropLeftover(instance: instance)))
            }
            .disabled(!row.canDrop)
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("\(row.branch) · \(row.repository)").monospaced()
        }
        if row.dropping { SledLabel(row.status ?? "Dropping") }
        else if let status = row.status { Text(status).foregroundStyle(.secondary) }
        if let error = row.failure {
            switch error {
            case let .common(request): RequestErrorView(error: request, presentation: .inline, recover: core.recover)
            case let .conflict(view): InlineFailureView(error: view, recover: core.recover)
            }
        }
    }

    private func expanded(_ id: String) -> Binding<Bool> {
        Binding(get: { detailHost == id }, set: { open in
            if open { detailHost = id } else if detailHost == id { detailHost = nil }
        })
    }

    @ViewBuilder private func details(_ detail: HostDetails) -> some View {
        if let sampled = detail.sampled { LabeledContent("Last update", value: sampled) }
        if let next = detail.nextCheck { LabeledContent("Next check", value: next) }
        if let warning = detail.staleWarning { Label(warning, systemImage: "clock") }
        ForEach(detail.details.indices, id: \.self) { Text(detail.details[$0]) }
        if let check = detail.check {
            if check.enabled {
                Button("Check now") {
                    guard let current = core.view?.home?.hostDetails,
                          current.id == detail.id, current.check?.enabled == true else { return }
                    core.dispatch(.home(.checkHost(id: current.id)))
                }
            }
            switch check.state {
            case .idle: EmptyView()
            case .requesting: SledLabel("Requesting")
            case .requested: Text("Check requested.")
            case let .failed(error): RequestErrorView(error: error, presentation: .inline, recover: core.recover)
            }
        }
    }
}

private extension HostStatus {
    var label: String {
        switch self {
        case .live: "Live"
        case .delayed: "Updates delayed"
        case .paused: "Live updates paused"
        }
    }
}
