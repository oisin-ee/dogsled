import enum App.AskIntent
import struct App.AskView
import enum App.Recovery
import SwiftUI

struct AskImages: View {
    let paths: [String]
    let label: String
    let ask: AskView
    let recover: (Recovery) -> Void
    let send: (AskIntent) -> Void
    var remove: ((UInt32) -> Void)?

    var body: some View {
        AttachmentGallery(paths: paths, label: label, remove: remove) { name, title in
            AskImage(name: name, label: title, ask: ask, recover: recover, send: send)
        }
    }
}

struct AskImage: View {
    let name: String
    let label: String
    let ask: AskView
    let recover: (Recovery) -> Void
    let send: (AskIntent) -> Void

    var body: some View {
        let state = ask.images.first { $0.name == name }?.state
        AttachmentImage(state: state, label: label, recover: recover)
            .task(id: Lookup(name: name, generation: ask.control.generation, missing: state == nil)) {
                if state == nil { send(.showImage(name: name)) }
            }
        if case .failed = state { Button("Retry image") { send(.showImage(name: name)) } }
    }

    private struct Lookup: Equatable {
        let name: String
        let generation: UInt64
        let missing: Bool
    }
}
