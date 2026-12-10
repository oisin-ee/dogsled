import App
import DogsledCore
import Foundation
import Observation

enum LocalPair { case loading, missing, stored, storageFailure, configurationFailure }

/// The core owns admission and recovery. No address, credential, payload or bridge error enters diagnostics.
@MainActor @Observable final class CoreRuntime {
    private(set) var view: ViewModel?
    private(set) var pair = LocalPair.loading
    private(set) var failed = false
    private let ffi = CoreFfi()
    private let origin = DirectOrigin(Bundle.main.object(forInfoDictionaryKey: "AppAPIURL") as? String)
    private let store = PairStore()
    private let http = HttpTransport()
    @ObservationIgnored private var pending: [UInt32: Task<Void, Never>] = [:]
    @ObservationIgnored private var storage: Task<Void, Never>?
    @ObservationIgnored private lazy var live = LiveTransport(origin: origin) { [weak self] id, result in
        self?.clock()
        self?.resolveLive(id, result)
    }

    init() { restore() }

    func restore() { begin { try await $0.restore($1) } }

    func accept(_ link: String) -> Bool {
        guard origin?.credential(in: link) != nil, storage == nil, !failed else { return false }
        begin { try await $0.save(link, origin: $1) }
        return true
    }

    func forget() {
        begin { store, _ in
            try await store.forget()
            return nil
        }
    }

    private func begin(_ read: @escaping (PairStore, DirectOrigin) async throws -> String?) {
        guard let origin else { pair = .configurationFailure; return }
        guard storage == nil, !failed else { return }
        pair = .loading
        dispatch(.start(apiUrl: origin.apiURL))
        guard let start = view?.restore else { return }
        storage = Task {
            defer { storage = nil }
            let credential: String?
            let state: LocalPair
            do {
                credential = try await read(store, origin)
                state = credential == nil ? .missing : .stored
            } catch {
                credential = nil
                state = .storageFailure
            }
            guard view?.restore == start, !failed else { return }
            pair = state
            dispatch(.session(start: start, credential: credential))
        }
    }

    func resume() {
        clock()
        live.checkDeadline()
    }

    func clock() { dispatch(.home(.clock(nowMs: UInt64(Date.now.timeIntervalSince1970 * 1000)))) }

    func recover(_ action: Recovery) { dispatch(.recover(action)) }

    func dispatch(_ event: Event) { process { try ffi.update(data: Data(event.bincodeSerialize())) } }

    private func resolveLive(_ id: UInt32, _ result: LiveResult) {
        process { try ffi.resolve(id: id, data: Data(result.bincodeSerialize())) }
    }

    private func resolveHttp(_ id: UInt32, _ result: HttpResult) {
        process { try ffi.resolve(id: id, data: Data(result.bincodeSerialize())) }
    }

    private func process(_ call: () throws -> Data) {
        guard !failed else { return }
        do {
            let requests = try Requests.bincodeDeserialize(input: Array(call())).value
            if requests.contains(where: { if case .render = $0.effect { return true }; return false }) {
                let next = try ViewModel.bincodeDeserialize(input: Array(ffi.view()))
                if view?.identity != next.identity { retire() }
                view = next
            }
            for request in requests {
                switch request.effect {
                case .render: break
                case let .http(operation): send(operation.value, id: request.id)
                case let .live(operation):
                    if let ack = live.perform(operation, effect: request.id) { resolveLive(request.id, ack) }
                }
            }
        } catch {
            failed = true
            retire()
        }
    }

    private func send(_ request: HttpRequest, id: UInt32) {
        guard let origin else { return }
        let identity = view?.identity
        pending[id] = Task {
            guard !Task.isCancelled else { return }
            let result = await http.send(request, origin: origin)
            guard !Task.isCancelled, view?.identity == identity else { return }
            pending[id] = nil
            resolveHttp(id, result)
        }
    }

    private func retire() {
        live.retire()
        let old = pending
        pending.removeAll()
        for (id, task) in old {
            task.cancel()
            // Release the one-shot handle after this render, without delivering a late response.
            Task { resolveHttp(id, .err(.io("Aborted."))) }
        }
    }
}
