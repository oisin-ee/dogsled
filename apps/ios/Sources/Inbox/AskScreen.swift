import struct App.AgentKey
import struct App.AskControl
import struct App.AskData
import enum App.AskIntent
import struct App.AskView
import struct App.ItemKey
import SwiftUI

/// HomeStack owns demand. The row address stays stable as the displayed ask advances or closes.
struct AskScreen: View {
    let core: CoreRuntime
    let item: ItemKey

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
                    AskPage(core: core, ask: ask, data: data, refresh: refresh) { intent in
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
        .accessibilityIdentifier("ask-screen")
    }

    private var selected: AskView? {
        guard let view = core.view, view.selection == AgentKey(host: item.host, pane: item.pane),
              let ask = view.ask, ask.control.key.host == item.host, ask.control.key.id == item.id,
              ask.pane == item.pane else { return nil }
        return ask
    }

    private func send(_ intent: AskIntent, control: AskControl) {
        guard selected?.control == control else { return }
        core.dispatch(.ask(.act(control: control, intent: intent)))
    }
}
