import struct App.AgentKey
import SwiftUI

/// The stack and the covering Hosts sheet share one observation, including on an interactive dismissal.
struct HomeStack: View {
    let core: CoreRuntime
    @State private var path: [AgentKey] = []
    @State private var hostsOpen = false
    @State private var detailHost: String?
    @Environment(\.scenePhase) private var phase

    var body: some View {
        NavigationStack(path: $path) {
            NeedsYouScreen(core: core)
                .navigationDestination(for: AgentKey.self) { target in
                    AgentMessageScreen(core: core, target: target)
                }
                .toolbar {
                    Button("Hosts", systemImage: "cpu") { hostsOpen = true }
                    Menu("Device", systemImage: "ellipsis.circle") {
                        Button("Forget this device", role: .destructive, action: core.forget)
                    }
                }
        }
        .sheet(isPresented: $hostsOpen, onDismiss: { detailHost = nil }) {
            NavigationStack {
                HostLoadScreen(core: core, detailHost: $detailHost)
                    .toolbar { Button("Done") { hostsOpen = false } }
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

    private enum Demand: Equatable {
        case needs, hosts(String?), message(AgentKey), hidden
    }

    private var demand: Demand {
        if phase == .background { return .hidden }
        if hostsOpen { return .hosts(detailHost) }
        if let target = path.last { return .message(target) }
        return .needs
    }

    private var showsClock: Bool {
        switch demand {
        case .needs: core.view?.home?.list?.needs.isEmpty == false
        case let .hosts(id): id != nil
        case .hidden, .message: false
        }
    }

    private func observe(_ demand: Demand) {
        let host: String? = if case let .hosts(id) = demand { id } else { nil }
        let target: AgentKey? = if case let .message(key) = demand { key } else { nil }
        core.dispatch(.home(.observe(listVisible: demand == .needs, detailHost: host)))
        if core.view?.selection != target { core.dispatch(.select(target)) }
        core.dispatch(.thread(.observe(target: target, regions: target == nil ? [] : [.header, .composer])))
    }
}
