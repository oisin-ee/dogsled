import struct App.PromptView
import SwiftUI

extension InboxDetailScreen {
    @ViewBuilder func terminalPrompt(_ prompt: PromptView, generation: UInt64) -> some View {
        let target = prompt.target
        let disabled = !prompt.writable || prompt.replyWrite == .pending || prompt.keyWrite == .pending
        Section {
            Text(prompt.title).font(.headline)
            switch prompt.screenRefresh {
            case let .failed(error): retryInboxRead(error, retained: prompt.screen != nil, generation: generation)
            case .refreshing: SledLabel("Loading agent screen")
            case .idle: EmptyView()
            }
            if let note = prompt.screenNote { Text(note) }
            if let screen = prompt.screen {
                Text(verbatim: screen).font(.system(.body, design: .monospaced)).textSelection(.enabled)
            }
        }
        Section("Terminal keys") {
            ForEach(prompt.keys.indices, id: \.self) { index in
                let key = prompt.keys[index]
                Button(key.text) {
                    sendInbox(.sendKey(target: target, key: key.key, generation: generation), generation: generation)
                }
                .accessibilityLabel(key.label ?? key.text)
                .disabled(disabled || !key.allowed)
            }
            submission(prompt.keyWrite, pending: "Sending key")
        }
        Section("Reply") {
            TextField("Reply to the prompt", text: Binding(get: { prompt.reply }, set: { text in
                sendInbox(.editReply(target: target, text: text, generation: generation), generation: generation)
            }), axis: .vertical)
            .disabled(disabled)
            Button("Send reply") {
                sendInbox(.sendReply(target: target, generation: generation), generation: generation)
            }
            .disabled(disabled || prompt.reply.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            submission(prompt.replyWrite, pending: "Sending reply")
        }
    }
}
