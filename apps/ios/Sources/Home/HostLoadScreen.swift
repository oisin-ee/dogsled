import struct App.HostDetails
import enum App.HostStatus
import SwiftUI

struct HostLoadScreen: View {
    let core: CoreRuntime
    @Binding var detailHost: String?

    var body: some View {
        List {
            if let view = core.view, let home = view.home {
                if let error = view.live.failure(in: view.live.board) {
                    RequestErrorView(error: error, presentation: home.hosts.isEmpty ? .region : .inline, recover: core.recover)
                } else if home.hosts.isEmpty, view.live.board == .waiting {
                    SledRunView("Loading hosts")
                }
                ForEach(home.hosts, id: \.id) { host in
                    let detail = home.hostDetails.flatMap { $0.id == host.id ? $0 : nil }
                    DisclosureGroup(isExpanded: expanded(host.id)) {
                        if let detail {
                            details(detail)
                        }
                    } label: {
                        VStack(alignment: .leading) {
                            Text(host.label).font(.headline)
                            Text(detail?.state ?? host.status.label).font(.subheadline)
                            if let reading = host.reading {
                                ProgressView(value: reading.percent, total: 100) {
                                    Text("CPU · \(reading.value)")
                                }
                            } else {
                                Text("CPU unknown").foregroundStyle(.secondary)
                            }
                        }
                    }
                }
                .onChange(of: home.hosts.map(\.id)) { _, ids in
                    if let id = detailHost, !ids.contains(id) { detailHost = nil }
                }
            }
            Section("This device") {
                Button("Forget this device", role: .destructive, action: core.forget)
            }
        }
        .accessibilityIdentifier("host-load")
        .navigationTitle("Fleet")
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
