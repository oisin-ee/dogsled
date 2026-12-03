import App
import Foundation
import DogsledCore
import XCTest

final class CoreBindingTests: XCTestCase {
    private let ffi = CoreFfi()

    private func dispatch(_ event: Event) throws -> [Request] {
        try Requests.bincodeDeserialize(input: Array(ffi.update(data: Data(event.bincodeSerialize())))).value
    }

    private func view() throws -> ViewModel {
        try ViewModel.bincodeDeserialize(input: Array(ffi.view()))
    }

    private func http(_ requests: [Request], file: StaticString = #filePath, line: UInt = #line) throws -> Request {
        try XCTUnwrap(requests.first {
            if case .http = $0.effect { return true }
            return false
        }, "Expected an HTTP effect", file: file, line: line)
    }

    @discardableResult
    private func reply(_ request: Request, status: UInt16, body: String) throws -> [Request] {
        let response = HttpResult.ok(HttpResponse(status: status, headers: [], body: Array(body.utf8)))
        return try Requests.bincodeDeserialize(input: Array(ffi.resolve(
            id: request.id, data: Data(response.bincodeSerialize())
        ))).value
    }

    private func session(after requests: [Request]) throws -> [Request] {
        XCTAssertFalse(requests.contains {
            if case .http = $0.effect { return true }
            return false
        }, "Start before session must not send a request")
        return try dispatch(.session(token: "binding-token", apiUrl: "https://api.example.com"))
    }

    func testAuthUsesGeneratedBindings() throws {
        _ = try dispatch(.start(apiUrl: "https://api.example.com"))
        let requests = try dispatch(.signIn("binding@example.com"))
        let request = try XCTUnwrap(requests.first {
            if case .auth = $0.effect { return true }
            return false
        })
        guard case let .auth(.sendMagicLink(email)) = request.effect else {
            return XCTFail("Sign-in must use the Auth operation")
        }
        XCTAssertEqual(email, "binding@example.com")
        XCTAssertEqual(try view().signIn, .pending)
        _ = try Requests.bincodeDeserialize(input: Array(ffi.resolve(
            id: request.id, data: Data(AuthResult.ok.bincodeSerialize())
        )))
        XCTAssertEqual(try view().signIn, .idle)
        guard case let .sent(message) = try view().signInOutcome else {
            return XCTFail("Auth completion must retain its outcome")
        }
        XCTAssertFalse(message.isEmpty)
    }

    func testStartAndDecodedGreetingRetainFailuresRefreshAndRecovery() throws {
        let started = try dispatch(.start(apiUrl: "https://api.example.com"))
        let initial = try http(session(after: started))
        guard case let .http(operation) = initial.effect else {
            return XCTFail("Start must reach the greeting through generated bindings")
        }
        XCTAssertEqual(operation.method, "GET")
        XCTAssertEqual(operation.url, "https://api.example.com/api/greeting")
        XCTAssertEqual(operation.headers.filter { $0.name.lowercased() == "authorization" }.map(\.value), ["Bearer binding-token"])
        XCTAssertEqual(try view().greeting.regionRendering, .loading)
        try reply(initial, status: 503, body: #"{"ServiceUnavailable":{"message":"initial outage"}}"#)
        guard case let .failed(request) = try view().greeting else {
            return XCTFail("The decoded greeting must retain its RequestError")
        }
        let copy = ViewError(
            title: "Temporarily unavailable", description: "Try again later.",
            actions: [ErrorAction(label: "Retry", recovery: .retry(.greeting))]
        )
        XCTAssertEqual(request, .unavailable(view: copy, message: "initial outage"))
        XCTAssertEqual(try view().greeting.regionRendering, .commonFailure(request))

        let retry = try http(dispatch(.recover(copy.actions[0].recovery)))
        XCTAssertEqual(try view().greeting.regionRendering, .loading)
        try reply(retry, status: 200, body: #"{"message":"Recovered greeting"}"#)
        guard case let .ready(data, .idle) = try view().greeting else {
            return XCTFail("Recovery must decode concrete GreetingData and idle refresh")
        }
        XCTAssertEqual(data.message, "Recovered greeting")
        XCTAssertEqual(try view().greeting.regionRendering, .ready(refresh: .idle))

        let refresh = try http(dispatch(.refreshGreeting))
        XCTAssertEqual(try view().greeting, .ready(data: data, refresh: .refreshing))
        XCTAssertEqual(try view().greeting.regionRendering, .ready(refresh: .refreshing))
        try reply(refresh, status: 503, body: #"{"ServiceUnavailable":{"message":"refresh outage"}}"#)
        guard case let .ready(retained, .failed(refreshError)) = try view().greeting else {
            return XCTFail("A refresh outage must retain the decoded greeting")
        }
        XCTAssertEqual(retained, data)
        XCTAssertEqual(refreshError, .unavailable(view: copy, message: "refresh outage"))
        XCTAssertEqual(try view().greeting.regionRendering, .ready(refresh: .failed(refreshError)))

        let denied = try http(dispatch(.refreshGreeting))
        try reply(denied, status: 403, body: #"{"Forbidden":{"message":"denied greeting"}}"#)
        guard case let .failed(denial) = try view().greeting else {
            return XCTFail("Denial must clear the retained greeting")
        }
        guard case let .denied(_, message) = denial else {
            return XCTFail("The decoded denial must retain its request case")
        }
        XCTAssertEqual(message, "denied greeting")
        XCTAssertEqual(try view().greeting.regionRendering, .commonFailure(denial))
        let signOut = try dispatch(.recover(.signOut))
        XCTAssertTrue(signOut.contains {
            if case .auth(.signOut) = $0.effect { return true }
            return false
        }, "SignOut recovery must use the existing Auth sign-out operation")
    }
}
