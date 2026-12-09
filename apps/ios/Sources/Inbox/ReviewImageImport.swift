import SwiftUI
import UniformTypeIdentifiers

/// The picker grants access to a local file, not to the paired server. Only core can upload it.
struct ReviewImageImport: View {
    let upload: ([UInt8]) -> Void
    @State private var choosing = false
    @State private var readFailed = false

    var body: some View {
        Button("Add image") {
            readFailed = false
            choosing = true
        }
        .fileImporter(isPresented: $choosing, allowedContentTypes: [.png, .jpeg, .webP]) { result in
            Task { @MainActor in
                do {
                    let url = try result.get()
                    let bytes = try await Self.imageBytes(at: url)
                    upload(bytes)
                } catch { readFailed = true }
            }
        }
        if readFailed {
            InlineErrorView(title: "Could not read the selected image") { EmptyView() }
        }
    }

    private nonisolated static func imageBytes(at url: URL) async throws -> [UInt8] {
        guard url.startAccessingSecurityScopedResource() else { throw CocoaError(.fileReadNoPermission) }
        defer { url.stopAccessingSecurityScopedResource() }
        let file = try FileHandle(forReadingFrom: url)
        defer { try? file.close() }
        // Read at most one byte past the core limit so the reducer can refuse an oversized file.
        return Array(try file.read(upToCount: 10 * 1024 * 1024 + 1) ?? Data())
    }
}
