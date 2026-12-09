import App
import Foundation

private final class NoRedirect: NSObject, URLSessionTaskDelegate {
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping @Sendable (URLRequest?) -> Void) {
        completionHandler(nil)
    }
}

@MainActor final class HttpTransport {
    private let session: URLSession
    private let headers = ["content-type", "x-observation-version", "x-observation-epoch", "x-observation-revision"]

    init() {
        let config = URLSessionConfiguration.ephemeral
        config.httpShouldSetCookies = false
        config.httpCookieStorage = nil
        config.urlCredentialStorage = nil
        config.urlCache = nil
        config.requestCachePolicy = .reloadIgnoringLocalCacheData
        config.connectionProxyDictionary = [:]
        config.waitsForConnectivity = false
        config.timeoutIntervalForResource = 30 // Whole exchange, including the response body.
        session = URLSession(configuration: config, delegate: NoRedirect(), delegateQueue: nil)
    }

    func send(_ request: HttpRequest, origin: DirectOrigin) async -> HttpResult {
        guard let url = origin.httpEndpoint(request.url) else { return .err(.url("Unapproved endpoint.")) }
        var outgoing = URLRequest(url: url)
        outgoing.httpMethod = request.method
        for header in request.headers { outgoing.addValue(header.value, forHTTPHeaderField: header.name) }
        if !request.body.isEmpty { outgoing.httpBody = Data(request.body) }
        do {
            let (bytes, reply) = try await session.data(for: outgoing)
            guard let reply = reply as? HTTPURLResponse else { return .err(.io("Not an HTTP response.")) }
            let kept = headers.compactMap { name in
                reply.value(forHTTPHeaderField: name).map { HttpHeader(name: name, value: $0) }
            }
            return .ok(HttpResponse(status: UInt16(reply.statusCode), headers: kept, body: Array(bytes)))
        } catch let error as URLError where error.code == .timedOut { return .err(.timeout) }
        catch { return .err(.io("Transport failed.")) }
    }
}
