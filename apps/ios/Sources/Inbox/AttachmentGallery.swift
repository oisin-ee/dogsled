import SwiftUI

struct AttachmentGallery<Thumbnail: View>: View {
    let paths: [String]
    let label: String
    let remove: ((UInt32) -> Void)?
    @ViewBuilder let thumbnail: (String, String) -> Thumbnail

    var body: some View {
        ForEach(paths.indices, id: \.self) { index in
            if let name = paths[index].components(separatedBy: "/").last, !name.isEmpty {
                thumbnail(name, "\(label) \(index + 1)")
            }
            if let remove, let position = UInt32(exactly: index) {
                Button("Remove image \(index + 1)", role: .destructive) { remove(position) }
            }
        }
    }
}
