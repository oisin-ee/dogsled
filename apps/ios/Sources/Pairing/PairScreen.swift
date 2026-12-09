import AVFoundation
import SwiftUI
import VisionKit

struct PairScreen: View {
    let instruction: String?
    let accept: (String) -> Bool
    @State private var scanning = false
    @State private var requesting = false
    @State private var message: String?

    var body: some View {
        Section("Pair this device") {
            Text(instruction ?? "Run dogsled pair for this device, then scan its QR code.")
            if let message { Text(message) }
            Button("Scan") {
                requesting = true
                Task { await scan() }
            }
            .disabled(requesting)
        }
        .sheet(isPresented: $scanning) {
            NavigationStack {
                PairScanner { result in
                    scanning = false
                    switch result {
                    case let .code(link):
                        if !accept(link) { message = "This code does not pair with this Dogsled server." }
                    case .unavailable: message = "The camera is unavailable."
                    }
                }
                .navigationTitle("Scan the pairing code")
                .toolbar { Button("Cancel") { scanning = false } }
            }
        }
    }

    @MainActor private func scan() async {
        defer { requesting = false }
        message = nil
        guard DataScannerViewController.isSupported else {
            message = "This device does not support QR scanning."
            return
        }
        guard await AVCaptureDevice.requestAccess(for: .video) else {
            message = "Allow camera access in Settings to scan the pairing code."
            return
        }
        guard DataScannerViewController.isAvailable else {
            message = "The camera is unavailable."
            return
        }
        scanning = true
    }
}
