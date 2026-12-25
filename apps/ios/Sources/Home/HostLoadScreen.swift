import struct App.HostCheck
import struct App.HostDetails
import struct App.HostFacts
import struct App.HostMeter
import enum App.HostStatus
import struct App.Leftover
import struct App.Leftovers
import struct App.Switch
import SwiftUI

struct HostLoadScreen: View {
    let core: CoreRuntime
    @Binding var detailHost: String?
    @State private var branchCandidate: UInt64?
    @State private var nonceFailure: UInt64?
    @State private var confirmingForget = false

    var body: some View {
        List {
            if let view = core.view, let home = view.home {
                if let capacity = home.bar.capacity {
                    Text(capacity.label).font(.brandDisplay(.headline)).monospacedDigit()
                }
                if let lead = view.lead, let control = lead.fleetSwitch {
                    Section { autonomy(control, identity: lead.identity) }
                }
                if let error = view.live.failure(in: view.live.board) {
                    RequestErrorView(error: error, presentation: home.hosts.isEmpty ? .region : .inline, recover: core.recover)
                } else if home.hosts.isEmpty, view.live.board == .waiting {
                    SledRunView("Loading hosts")
                }
                ForEach(home.hosts, id: \.id) { host in
                    Section {
                        VStack(alignment: .leading, spacing: 8) {
                            Button { detailHost = host.id } label: { hostCard(host) }
                                .buttonStyle(.plain)
                                .accessibilityHint("Opens host details")
                            hostCheckRow(host)
                        }
                    }
                }
                .onChange(of: home.hosts.map(\.id)) { _, ids in
                    if let id = detailHost, !ids.contains(id) { detailHost = nil }
                }
                if let leftovers = home.bar.leftovers { leftoverBranches(leftovers) }
            }
            Section {
                Button { confirmingForget = true } label: {
                    Label {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("This device").font(.headline)
                            if let label = core.view?.home?.device?.label {
                                Text(label).font(.caption).foregroundStyle(.secondary)
                            }
                            Text("Forget this device").font(.caption).foregroundStyle(.secondary)
                        }
                    } icon: { Image(systemName: "iphone") }
                }
                .confirmationDialog("Forget this device?", isPresented: $confirmingForget, titleVisibility: .visible) {
                    Button("Forget this device", role: .destructive, action: core.forget)
                }
            }
        }
        .accessibilityIdentifier("host-load")
        .navigationTitle("Fleet")
        // The approved header keeps the large title on the row of its actions.
        .toolbarTitleDisplayMode(.inlineLarge)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                let owner = core.view?.home?.owner
                OwnerAvatar(name: owner?.name, initials: owner?.initials)
            }
        }
        .sheet(isPresented: showingHost) { hostSheet }
    }

    private var showingHost: Binding<Bool> {
        Binding(get: { detailHost != nil }, set: { if !$0 { detailHost = nil } })
    }

    private func hostCard(_ host: HostMeter) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            ViewThatFits(in: .horizontal) {
                HStack { Text(host.label).font(.headline); Spacer(minLength: 8); coreCount(host) }
                VStack(alignment: .leading) { Text(host.label).font(.headline); coreCount(host) }
            }
            if let reading = host.reading {
                ProgressView(value: reading.percent, total: 100).accessibilityLabel("CPU use")
            }
            if host.status != .live {
                Text(host.status.label).font(.caption).foregroundStyle(.secondary)
            }
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private func hostCheckRow(_ host: HostMeter) -> some View {
        if let sampled = host.facts?.sampled {
            ViewThatFits(in: .horizontal) {
                HStack { Text("Sampled \(sampled)"); Spacer(minLength: 8); checkButton(host.check, id: host.id) }
                VStack(alignment: .leading, spacing: 6) { Text("Sampled \(sampled)"); checkButton(host.check, id: host.id) }
            }
            .font(.caption)
            .foregroundStyle(.secondary)
        } else {
            checkButton(host.check, id: host.id)
        }
        checkStatus(host.check)
    }

    private func coreCount(_ host: HostMeter) -> some View {
        Group {
            if let reading = host.reading {
                let busy = reading.busy.formatted(.number.precision(.fractionLength(0)))
                Text("\(busy) of \(reading.cores) cores").font(.brandDisplay(.headline)).monospacedDigit()
            } else {
                Text("CPU unknown").foregroundStyle(.secondary)
            }
        }
    }

    private var hostSheet: some View {
        NavigationStack {
            Form {
                if let host = core.view?.home?.hosts.first(where: { $0.id == detailHost }) { hostCard(host) }
                if let detail = core.view?.home?.hostDetails, detail.id == detailHost {
                    let facts = core.view?.home?.hosts.first(where: { $0.id == detail.id })?.facts
                    Section { details(detail, facts: facts) }
                } else { SledLabel("Loading host details") }
            }
            .navigationTitle("Host details")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { detailHost = nil } } }
        }
        .presentationDragIndicator(.visible)
    }

    @ViewBuilder private func autonomy(_ control: Switch, identity: UInt64) -> some View {
        if let on = control.on {
            Toggle("Autonomous for the fleet", isOn: Binding(get: { on }, set: { value in
                core.dispatch(.lead(.setAutonomy(identity: identity, target: nil, generation: control.generation, on: value)))
            }))
            .disabled(!control.enabled)
            // The lock reason describes the switch; no sentence sits beside it.
            .accessibilityHint(control.lockReason ?? "")
        } else {
            LabeledContent("Autonomous for the fleet", value: "Unavailable")
        }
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
        Button { branchCandidate = instance } label: {
            VStack(alignment: .leading, spacing: 4) {
                Label(row.branch, systemImage: "point.topleft.down.to.point.bottomright.curvepath")
                    .font(.subheadline.monospaced().weight(.semibold))
                Text("\(row.repository) · \(row.detail)").font(.caption).foregroundStyle(.secondary)
            }
        }
        .confirmationDialog("Leftover branch", isPresented: Binding(
            get: { branchCandidate == instance }, set: { if !$0 && branchCandidate == instance { branchCandidate = nil } }
        ), titleVisibility: .visible) {
            Button(row.land.label) { landBranch(instance) }
                .disabled(!row.land.enabled)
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
        if let start = row.land.start { LeadStartFeedback(start: start, recover: core.recover) }
        if nonceFailure == instance {
            InlineErrorView(title: "Could not generate a unique lead request key.") { EmptyView() }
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

    private func landBranch(_ instance: UInt64) {
        guard core.view?.home?.bar.leftovers?.rows.contains(where: { $0.instance == instance && $0.land.enabled }) == true
        else { return }
        guard let nonce = LeadRequestKey.make() else { nonceFailure = instance; return }
        nonceFailure = nil
        core.dispatch(.team(.landLeftover(instance: instance, requestNonce: nonce)))
    }

    @ViewBuilder private func details(_ detail: HostDetails, facts: HostFacts?) -> some View {
        Text(detail.state).font(.subheadline)
        if let counts = facts?.countsLabel { Text(counts).foregroundStyle(.secondary) }
        else if let sampled = detail.sampled { Text("Sampled \(sampled)").foregroundStyle(.secondary) }
        if let resources = facts?.resourcesLabel { Text(resources).foregroundStyle(.secondary) }
        if let next = detail.nextCheck { LabeledContent("Next check", value: next) }
        if let warning = detail.staleWarning { Label(warning, systemImage: "clock") }
        ForEach(detail.details.indices, id: \.self) { Text(detail.details[$0]) }
        checkButton(detail.check, id: detail.id)
        checkStatus(detail.check)
    }

    @ViewBuilder private func checkButton(_ check: HostCheck?, id: String) -> some View {
        if check?.enabled == true {
            Button("Check now") {
                guard core.view?.home?.hosts.first(where: { $0.id == id })?.check?.enabled == true else { return }
                core.dispatch(.home(.checkHost(id: id)))
            }
            .buttonStyle(.borderless)
            .accessibilityHint("Requests a new host check")
        }
    }

    @ViewBuilder private func checkStatus(_ check: HostCheck?) -> some View {
        if let check {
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
