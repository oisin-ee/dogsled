import enum App.Recovery
import struct App.StartView
import SwiftUI

struct LeadStartFeedback: View {
    let start: StartView
    let recover: (Recovery) -> Void

    var body: some View {
        Text(start.status).foregroundStyle(.secondary)
        switch start.phase {
        case let .failed(error), let .uncertain(.some(error)):
            RequestErrorView(error: error, presentation: .inline, recover: recover)
        case .saving, .notConfirmed, .refused, .accepted, .dispatching, .ready, .uncertain(nil):
            if let failure = start.failure {
                switch failure {
                case let .common(error):
                    RequestErrorView(error: error, presentation: .inline, recover: recover)
                case let .keyConflict(error), let .notAccepted(error):
                    InlineFailureView(error: error, recover: recover)
                }
            }
        }
        if let target = start.bound {
            NavigationLink("Open conversation", value: HomeDestination.message(target))
        }
    }
}
