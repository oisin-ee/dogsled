import enum App.BoardRegion
import struct App.ViewModel
import Inject
import SwiftUI

struct DogsledView: View {
    let core: CoreRuntime
    @ObserveInjection var injection

    var body: some View {
        Group {
            if !core.failed, core.pair == .stored, let view = core.view, view.entrance == .portal {
                HomeStack(core: core)
                    .id(view.identity)
            } else {
                NavigationStack { admission.navigationTitle("Dogsled") }
            }
        }
        .tint(Color.brandPrimary)
        .enableInjection()
    }

    private var admission: some View {
        Form {
            if core.failed {
                Text("The Dogsled core is unavailable.")
            } else {
                switch core.pair {
                case .loading: ProgressView("Loading device pair")
                case .configurationFailure: Text("This app has no valid Dogsled server address.")
                case .storageFailure:
                    Section {
                        Text("Dogsled cannot read or save the pair in the Keychain.")
                        Button("Retry", action: core.restore)
                    }
                case .missing: pairScreen
                case .stored:
                    if let view = core.view { entrance(view) }
                }
                if core.pair == .stored || core.pair == .storageFailure {
                    Section { Button("Forget this device", role: .destructive, action: core.forget) }
                }
            }
        }
    }

    private var pairScreen: some View {
        let instruction: String?
        if case let .failed(error) = core.view?.board, case let .signedOut(view, _) = error {
            instruction = view.description
        } else { instruction = nil }
        return PairScreen(instruction: instruction, accept: core.accept)
    }

    @ViewBuilder private func entrance(_ view: ViewModel) -> some View {
        switch view.entrance {
        case .restoring, .checking: ProgressView("Checking device pair")
        case .pairDevice: pairScreen
        case .denied, .unavailable: board(view.board)
        case .portal: EmptyView() // The paired navigation owns this entrance.
        }
    }

    @ViewBuilder private func board(_ region: BoardRegion) -> some View {
        Section("Board summary") {
            switch region {
            case .loading: ProgressView("Loading board")
            case let .failed(error): RequestErrorView(error: error, recover: core.recover)
            case let .ready(data, refresh):
                LabeledContent("Hosts", value: data.hosts.formatted())
                LabeledContent("Repositories", value: data.repositories.formatted())
                LabeledContent("Rows", value: data.rows.formatted())
                RefreshNotice(refresh: refresh, recover: core.recover)
            }
        }
    }
}
