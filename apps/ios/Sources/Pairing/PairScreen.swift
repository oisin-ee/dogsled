import AVFoundation
import SwiftUI
import VisionKit

struct PairScreen: View {
    let instruction: String?
    let accept: (String) -> Bool
    @State private var scanning = false
    @State private var requesting = false
    @State private var link = ""
    @State private var message: String?
    @ScaledMetric(relativeTo: .title) private var markSize = 64.0

    var body: some View {
        Section("Pair this device") {
            Image("duo-rounded-square")
                .resizable()
                .scaledToFit()
                .frame(maxWidth: markSize)
                .accessibilityLabel("Dogsled")
            Text(instruction ?? "Run dogsled pair for this device, then enter its link or scan its QR code.")
            if let message { Text(message) }
            TextField("Pairing link", text: $link, axis: .vertical)
                .keyboardType(.URL)
                .textContentType(.URL)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            Button("Pair", action: pair)
                .disabled(link.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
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

    private func pair() {
        message = nil
        if !accept(link.trimmingCharacters(in: .whitespacesAndNewlines)) {
            message = "This link does not pair with this Dogsled server."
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
