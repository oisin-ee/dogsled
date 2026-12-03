import Foundation
import Observation
import Supabase
import DogsledCore
import App

/// The core owns policy. This main-actor adapter executes platform effects.
@MainActor
@Observable
final class CoreRuntime {
    private(set) var view: ViewModel
    private(set) var failure: String?
    @ObservationIgnored private let ffi: CoreFfi
    @ObservationIgnored private let auth: AuthClient
    @ObservationIgnored private let apiURL: String
    @ObservationIgnored private let http = URLSession(configuration: .ephemeral)
    @ObservationIgnored private var pending: [UInt32: Task<Void, Never>] = [:]

    init(auth: AuthClient, apiURL: String) throws {
        self.auth = auth
        self.apiURL = apiURL
        ffi = CoreFfi()
        view = try ViewModel.bincodeDeserialize(input: Array(ffi.view()))
        dispatch(.start(apiUrl: apiURL))
    }

    static func live() -> CoreRuntime {
        func setting(_ key: String) -> String {
            guard let value = Bundle.main.object(forInfoDictionaryKey: key) as? String, !value.isEmpty else {
                preconditionFailure("Missing build setting: \(key)")
            }
            return value
        }
        guard let url = URL(string: setting("AppAuthURL")) else { preconditionFailure("Invalid Auth URL") }
        let supabase = SupabaseClient(supabaseURL: url, supabaseKey: setting("AppPublishableKey"))
        do { return try CoreRuntime(auth: supabase.auth, apiURL: setting("AppAPIURL")) }
        catch { preconditionFailure("Core initialization failed: \(error)") }
    }

    func observeSession() async {
        for await (_, session) in auth.authStateChanges {
            guard !Task.isCancelled else { return }
            dispatch(.session(token: session?.accessToken, apiUrl: apiURL))
        }
    }

    func receiveCallback(_ url: URL) async {
        do { _ = try await auth.session(from: url) }
        catch { failure = "Sign-in callback failed: \(error.localizedDescription)" }
    }

    func dispatch(_ event: Event) {
        process { try ffi.update(data: Data(event.bincodeSerialize())) }
    }

    private func process(_ call: () throws -> Data) {
        do {
            for request in try Requests.bincodeDeserialize(input: Array(call())).value {
                switch request.effect {
                case .render:
                    view = try ViewModel.bincodeDeserialize(input: Array(ffi.view()))
                case let .auth(operation):
                    answer(request.id) { try await self.performAuth(operation).bincodeSerialize() }
                case let .http(operation):
                    answer(request.id) { try await self.send(operation).bincodeSerialize() }
                }
            }
        } catch { failure = "Core bridge failed: \(error.localizedDescription)" }
    }

    private func answer(_ id: UInt32, _ work: @escaping @MainActor () async throws -> [UInt8]) {
        pending[id] = Task {
            defer { pending[id] = nil }
            do {
                let bytes = try await work()
                guard !Task.isCancelled else { return }
                process { try ffi.resolve(id: id, data: Data(bytes)) }
            } catch { failure = "Core response failed: \(error.localizedDescription)" }
        }
    }

    private func performAuth(_ operation: AuthOperation) async -> AuthResult {
        do {
            switch operation {
            case let .sendMagicLink(email):
                try await auth.signInWithOTP(email: email, redirectTo: URL(string: "dogsled://auth/callback"))
            case .signOut:
                try await auth.signOut(scope: .local)
            }
            return .ok
        } catch { return .err(error.localizedDescription) }
    }

    private func send(_ request: HttpRequest) async -> HttpResult {
        guard let url = URL(string: request.url) else { return .err(.url("Invalid HTTP URL")) }
        var outgoing = URLRequest(url: url)
        outgoing.httpMethod = request.method
        for header in request.headers { outgoing.addValue(header.value, forHTTPHeaderField: header.name) }
        if !request.body.isEmpty { outgoing.httpBody = Data(request.body) }
        do {
            let (data, response) = try await http.data(for: outgoing)
            guard let response = response as? HTTPURLResponse else { return .err(.io("Not an HTTP response")) }
            let headers = response.allHeaderFields.map { HttpHeader(name: String(describing: $0.key), value: String(describing: $0.value)) }
            return .ok(HttpResponse(status: UInt16(clamping: response.statusCode), headers: headers, body: Array(data)))
        } catch let error as URLError where error.code == .timedOut { return .err(.timeout) }
        catch { return .err(.io(error.localizedDescription)) }
    }
}
