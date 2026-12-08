import Foundation

/// Configuration, never a scan, selects the authority used by both transports.
struct DirectOrigin: Sendable {
    let apiURL: String
    private let host: String
    private let port: Int

    init?(_ text: String?) {
        guard let text, let parts = URLComponents(string: text),
              let host = parts.host, let port = parts.port, (1...65535).contains(port),
              text == "http://\(host):\(port)" else { return nil }
        let octets = host.split(separator: ".", omittingEmptySubsequences: false)
        guard octets.count == 4, octets.allSatisfy({ part in
            UInt8(part).map { String($0) == part } == true
        }) else { return nil }
        self.host = host
        self.port = port
        apiURL = text
    }

    func credential(in link: String) -> String? {
        let prefix = apiURL + "/#pair="
        guard link.hasPrefix(prefix) else { return nil }
        let token = link.dropFirst(prefix.count)
        guard !token.isEmpty, token.utf8.allSatisfy({ byte in
            (65...90).contains(byte) || (97...122).contains(byte) || (48...57).contains(byte) || byte == 45 || byte == 95
        }) else { return nil }
        return String(token)
    }

    func httpEndpoint(_ text: String) -> URL? {
        // The core's URL serializer can omit the default HTTP port. Never pass a fragment to URLSession.
        guard (text.hasPrefix(apiURL + "/") || (port == 80 && text.hasPrefix("http://\(host)/"))),
              let url = URL(string: text, encodingInvalidCharacters: false), url.host == host,
              url.user == nil, url.password == nil, url.fragment == nil, (url.port ?? 80) == port else { return nil }
        return url
    }

    func liveEndpoint(_ text: String) -> URL? {
        guard text == "ws://\(host):\(port)/api/live" else { return nil }
        return URL(string: text)
    }
}
