import SwiftUI
import UniformTypeIdentifiers

/// The picker grants access to a local file, not to the paired server. Only core can upload it.
struct ImageImport: View {
    var title: LocalizedStringKey = "Add image"
    var reading: Binding<Bool> = .constant(false)
    let upload: ([UInt8], String) -> Void
    @State private var choosing = false
    @State private var readFailed = false
    @State private var selectedFile: URL?

    var body: some View {
        Button(title, systemImage: "paperclip") {
            readFailed = false
            choosing = true
        }
        .fileImporter(isPresented: $choosing, allowedContentTypes: [.png, .jpeg, .webP]) { result in
            switch result {
            case let .success(url):
                reading.wrappedValue = true
                selectedFile = url
            case .failure: readFailed = true
            }
        }
        .task(id: selectedFile) {
            guard let url = selectedFile else { return }
            defer {
                selectedFile = nil
                reading.wrappedValue = false
            }
            do {
                let (bytes, contentType) = try await Self.imageFile(at: url)
                if !Task.isCancelled { upload(bytes, contentType) }
            } catch { if !Task.isCancelled { readFailed = true } }
        }
        if readFailed {
            InlineErrorView(title: "Could not read the selected image") { EmptyView() }
        }
    }

    private nonisolated static func imageFile(at url: URL) async throws -> ([UInt8], String) {
        guard url.startAccessingSecurityScopedResource() else { throw CocoaError(.fileReadNoPermission) }
        defer { url.stopAccessingSecurityScopedResource() }
        let file = try FileHandle(forReadingFrom: url)
        defer { try? file.close() }
        // Read at most one byte past the core limit so the reducer can refuse an oversized file.
        let bytes = Array(try file.read(upToCount: 10 * 1024 * 1024 + 1) ?? Data())
        let type = try? url.resourceValues(forKeys: [.contentTypeKey]).contentType
        return (bytes, type?.preferredMIMEType ?? "application/octet-stream")
    }
}
