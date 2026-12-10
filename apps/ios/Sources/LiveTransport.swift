import App
import Foundation
import Network

/// The core owns one Open stream. All socket callbacks and queue changes run on main.
@MainActor final class LiveTransport {
    private struct Stream {
        let id: UInt64
        let effect: UInt32
        let endpoint: URL?
    }

    private let origin: DirectOrigin?
    private let deliver: (UInt32, LiveResult) -> Void
    private var stream: Stream?
    private var number: UInt64 = 0
    private var connection: NWConnection?
    private var opened = false
    private var closing = false
    private var writing = false
    private var frames = ArraySlice<String>()
    private var timer: Task<Void, Never>?
    private var due: ContinuousClock.Instant?
    private var expired: (() -> Void)?

    init(origin: DirectOrigin?, deliver: @escaping (UInt32, LiveResult) -> Void) {
        self.origin = origin
        self.deliver = deliver
    }

    /// Only Open streams receive repeated results. Other effects receive one acknowledgement.
    func perform(_ operation: LiveOperation, effect: UInt32) -> LiveResult? {
        switch operation {
        case let .open(id, url):
            retire()
            stream = Stream(id: id, effect: effect, endpoint: origin?.liveEndpoint(url))
            dial()
            return nil
        case let .write(id, socket, batch):
            if stream?.id == id, number == socket, connection != nil, !closing {
                frames.append(contentsOf: batch)
                writeNext()
            }
            return .sent
        case let .reconnect(id, socket):
            if stream?.id == id, number == socket {
                retireSocket()
                arm(.seconds(2)) { [weak self] in self?.dial() }
            }
            return .sent
        case let .close(id):
            if stream?.id == id { retire() }
            return .closed
        }
    }

    func retire() {
        retireSocket()
        stream = nil
    }

    private func retireSocket() {
        disarm()
        connection?.stateUpdateHandler = nil
        connection?.cancel()
        connection = nil
        opened = false
        closing = false
        writing = false
        frames = []
    }

    private func dial() {
        guard let stream else { return }
        number += 1
        let socket = number
        guard let endpoint = stream.endpoint else {
            finish(.disconnected(socket: socket, code: nil))
            return
        }
        let options = NWProtocolWebSocket.Options()
        options.autoReplyPing = true
        // Network sends Host without the port, and the direct entrance refuses any Host but its authority.
        if let host = endpoint.host, let port = endpoint.port {
            options.setAdditionalHeaders([("Host", "\(host):\(port)")])
        }
        // A single TCP connection upgrades at the exact /api/live URL. No URL loader follows a Location.
        let parameters = NWParameters.tcp
        parameters.preferNoProxies = true
        parameters.defaultProtocolStack.applicationProtocols.insert(options, at: 0)
        let connection = NWConnection(to: .url(endpoint), using: parameters)
        self.connection = connection
        connection.stateUpdateHandler = { [weak self] state in
            MainActor.assumeIsolated { self?.stateChanged(state, socket: socket) }
        }
        armLoss(after: .seconds(10))
        connection.start(queue: .main)
    }

    private func current(_ socket: UInt64) -> Bool { number == socket && connection != nil }

    private func stateChanged(_ state: NWConnection.State, socket: UInt64) {
        guard current(socket), let stream else { return }
        switch state {
        case .ready where !opened:
            opened = true
            armLoss(after: .seconds(10)) // First text, not just the handshake.
            deliver(stream.effect, .opened(socket: socket))
            receive(socket)
        case .waiting, .failed, .cancelled:
            // After Opened, prefer the close metadata from the pending receive to a state error.
            if opened { waitForClose() } else { finish(.disconnected(socket: socket, code: nil)) }
        default: break
        }
    }

    private func receive(_ socket: UInt64) {
        guard current(socket) else { return }
        connection?.receiveMessage { [weak self] data, context, _, error in
            MainActor.assumeIsolated {
                guard let self, self.current(socket), let stream = self.stream else { return }
                let frame = context?.protocolMetadata(definition: NWProtocolWebSocket.definition) as? NWProtocolWebSocket.Metadata
                switch frame?.opcode {
                case .close:
                    self.finish(.disconnected(socket: socket, code: frame.flatMap { Self.peerCode($0.closeCode) }))
                    return
                case .text:
                    guard let text = String(data: data ?? Data(), encoding: .utf8) else {
                        self.finish(.invalidReply(socket: socket))
                        return
                    }
                    if !self.closing { self.disarm() }
                    self.deliver(stream.effect, .text(socket: socket, text: text))
                case .binary:
                    self.finish(.invalidReply(socket: socket))
                    return
                default: break // Ping and pong are protocol frames, not core replies.
                }
                guard self.current(socket) else { return }
                if error != nil || frame == nil { self.finish(.disconnected(socket: socket, code: nil)) }
                else { self.receive(socket) }
            }
        }
    }

    private static func peerCode(_ code: NWProtocolWebSocket.CloseCode) -> UInt16? {
        switch code {
        case let .privateCode(value), let .applicationCode(value): return value // Includes 4401 and 4403 unchanged.
        case let .protocolCode(value):
            return [1005, 1006, 1015].contains(value.rawValue) ? nil : value.rawValue
        @unknown default: return nil
        }
    }

    private func writeNext() {
        guard !closing, !writing, let connection, let frame = frames.popFirst() else { return }
        guard opened else { waitForClose(); return }
        writing = true
        let socket = number
        let context = NWConnection.ContentContext(identifier: "text", metadata: [NWProtocolWebSocket.Metadata(opcode: .text)])
        connection.send(content: Data(frame.utf8), contentContext: context, isComplete: true, completion: .contentProcessed { [weak self] error in
            MainActor.assumeIsolated {
                guard let self, self.current(socket) else { return }
                self.writing = false
                if error != nil { self.waitForClose() } else { self.writeNext() }
            }
        })
    }

    private func waitForClose() {
        guard !closing else { return }
        closing = true
        frames = []
        armLoss(after: .seconds(2))
    }

    private func finish(_ result: LiveResult) {
        guard let stream else { return }
        retireSocket() // Invalidate queued callbacks before resolving the Open effect.
        deliver(stream.effect, result)
    }

    private func armLoss(after interval: Duration) {
        let socket = number
        arm(interval) { [weak self] in self?.finish(.disconnected(socket: socket, code: nil)) }
    }

    private func arm(_ delay: Duration, _ action: @escaping () -> Void) {
        disarm()
        let deadline = ContinuousClock.now.advanced(by: delay)
        due = deadline
        expired = action
        timer = Task { [weak self] in
            do { try await Task.sleep(until: deadline, clock: .continuous) } catch { return }
            self?.checkDeadline()
        }
    }

    func checkDeadline() {
        guard let due, ContinuousClock.now >= due else { return }
        let action = expired
        disarm()
        action?()
    }

    private func disarm() {
        timer?.cancel()
        timer = nil
        due = nil
        expired = nil
    }
}
