import struct App.AgentKey
import struct App.AskControl
import struct App.AskData
import enum App.AskIntent
import struct App.AskView
import struct App.ItemKey
import SwiftUI

/// HomeStack owns demand. A decision plan link names the ask without selecting a pane.
struct AskScreen: View {
    let core: CoreRuntime
    let host: String
    let id: String
    let pane: String?

    init(core: CoreRuntime, item: ItemKey) {
        self.init(core: core, host: item.host, id: item.id, pane: item.pane)
    }

    init(core: CoreRuntime, host: String, id: String, pane: String? = nil) {
        self.core = core
        self.host = host
        self.id = id
        self.pane = pane
    }

    var body: some View {
        Group {
            if let ask = selected {
                switch ask.document {
                case .loading: SledRunView("Loading ask")
                case let .failed(error):
                    VStack {
                        RequestErrorView(error: error, recover: core.recover)
                        Button("Try again") { send(.retry, control: ask.control) }
                    }
                case let .ready(data, refresh):
                    AskPage(core: core, ask: ask, data: data, refresh: refresh, age: age(for: ask, data: data)) { intent in
                        send(intent, control: ask.control)
                    }
                    .id(ask.control.key)
                }
            } else if let live = core.view?.live, let error = live.failure(in: live.inbox, live.agents, live.board) {
                RequestErrorView(error: error, recover: core.recover)
            } else {
                SledRunView("Loading ask")
            }
        }
        .navigationTitle("Ask")
        .navigationBarTitleDisplayMode(.inline)
        .toolbarVisibility(.hidden, for: .tabBar)
        .accessibilityIdentifier("ask-screen")
    }

    private func age(for ask: AskView, data: AskData) -> String? {
        let key = ask.control.key
        return core.view?.home?.list?.needs.lazy.flatMap(\.items).first { item in
            item.host == key.host && item.id == key.id && item.pane == data.pane
                && item.revision == UInt64(data.revision)
        }?.phoneAge
    }

    private var selected: AskView? {
        guard let view = core.view, view.selection == pane.map({ AgentKey(host: host, pane: $0) }),
              let ask = view.ask, ask.control.key.host == host, ask.control.key.id == id,
              pane == nil || ask.pane == pane else { return nil }
        return ask
    }

    private func send(_ intent: AskIntent, control: AskControl) {
        guard selected?.control == control else { return }
        core.dispatch(.ask(.act(control: control, intent: intent)))
    }
}
