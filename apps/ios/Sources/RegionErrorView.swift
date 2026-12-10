import enum App.Failure
import enum App.Freshness
import enum App.Recovery
import enum App.Refresh
import enum App.RequestError
import enum App.ThreadError
import struct App.LiveView
import struct App.ViewError
import SwiftUI

/// A failed read without usable content. The core supplies copy and actions.
struct RegionErrorView: View {
    let error: ViewError
    let recover: (Recovery) -> Void

    var body: some View {
        ContentUnavailableView {
            Label(error.title, systemImage: "exclamationmark.triangle")
        } description: {
            if let description = error.description {
                Text(description)
            }
        } actions: {
            RecoveryActions(error: error, recover: recover)
        }
    }
}

/// Adapt the core presentation without moving error policy into components.
struct InlineFailureView: View {
    let error: ViewError
    let recover: (Recovery) -> Void

    var body: some View {
        InlineErrorView(title: error.title, description: error.description) {
            RecoveryActions(error: error, recover: recover)
        }
    }
}

private struct RecoveryActions: View {
    let error: ViewError
    let recover: (Recovery) -> Void

    var body: some View {
        ForEach(error.actions.indices, id: \.self) { index in
            let action = error.actions[index]
            Button(action.label) { recover(action.recovery) }
        }
    }
}

struct RequestErrorView: View {
    enum Presentation {
        case region
        case inline
    }

    let error: RequestError
    var presentation: Presentation = .region
    let recover: (Recovery) -> Void

    var body: some View {
        switch presentation {
        case .region:
            RegionErrorView(error: error.viewError, recover: recover)
        case .inline:
            InlineFailureView(error: error.viewError, recover: recover)
        }
    }
}

extension RequestError {
    var viewError: ViewError {
        switch self {
        case let .signedOut(view, _):
            return view
        case let .denied(view, _), let .badInput(view, _),
             let .rateLimited(view, _), let .unavailable(view, _):
            return view
        case let .notFound(view), let .offline(view), let .invalidReply(view):
            return view
        }
    }
}

extension ThreadError {
    var viewError: ViewError {
        switch self {
        case let .common(error): error.viewError
        case let .blockedNonReply(view), let .notSent(view): view
        }
    }
}

extension Failure {
    var viewError: ViewError {
        switch self {
        case let .common(error): error.viewError
        case let .unpublished(view), let .refused(view), let .busy(view), let .timeout(view): view
        }
    }
}

extension LiveView {
    /// A stopped stream owns recovery for all its lanes. Otherwise show the relevant lane failure.
    func failure(in lanes: Freshness...) -> RequestError? {
        if case let .ended(error) = connection { return error }
        return portal.failure ?? lanes.lazy.compactMap(\.failure).first
    }
}

private extension Freshness {
    var failure: RequestError? {
        switch self {
        case let .stale(error), let .unavailable(error): error
        case .waiting, .current: nil
        }
    }
}

struct RefreshNotice: View {
    let refresh: Refresh
    let recover: (Recovery) -> Void

    var body: some View {
        switch refresh {
        case .idle:
            EmptyView()
        case .refreshing:
            SledLabel("Refreshing")
        case let .failed(error):
            RequestErrorView(error: error, presentation: .inline, recover: recover)
        }
    }
}
