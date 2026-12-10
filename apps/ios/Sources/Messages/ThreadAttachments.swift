import enum App.Recovery
import struct App.ThreadComposer
import enum App.ThreadIntent
import SwiftUI

struct ThreadAttachments: View {
    let composer: ThreadComposer
    let recover: (Recovery) -> Void
    let send: (ThreadIntent) -> Void

    var body: some View {
        ForEach(composer.images, id: \.id) { image in
            HStack {
                Button(image.name, systemImage: "photo") {
                    send(.preview(id: composer.previewId == image.id ? nil : image.id))
                }
                Spacer()
                Button("Remove image", systemImage: "xmark.circle", role: .destructive) {
                    send(.removeImage(id: image.id))
                }
                .labelStyle(.iconOnly)
                .disabled(!composer.writable || composer.uploading)
            }
            if composer.previewId == image.id {
                AttachmentImage(state: composer.preview, label: image.name, recover: recover)
            }
        }
    }
}
