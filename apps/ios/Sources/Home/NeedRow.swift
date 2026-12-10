import struct App.DismissKey
import struct App.ItemKey
import struct App.NeedItem
import enum App.NeedKind
import enum App.NeedPreviewKind
import SwiftUI

struct NeedRow: View {
    let item: NeedItem
    let core: CoreRuntime
    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        Group {
            if let preview = item.preview, preview.inlineOnPhone {
                VStack(alignment: .leading, spacing: 12) {
                    summary
                    inlineActions(primary: preview.primaryAction)
                }
                .modifier(NeedCardStyle())
            } else {
                // The approved Inbox cards carry no disclosure chevron beside the card.
                NavigationLink(value: HomeDestination(item)) {
                    summary.modifier(NeedCardStyle())
                }
                .navigationLinkIndicatorVisibility(.hidden)
            }
        }
        .listRowInsets(.init(top: 4, leading: 0, bottom: 4, trailing: 0))
        .listRowBackground(Color.clear)
        .listRowSeparator(.hidden)
        .swipeActions(allowsFullSwipe: false) {
            if let dismiss = item.dismiss, dismiss.allowed {
                Button("Dismiss", systemImage: "tray") { dismissItem(dismiss.key) }
                    .accessibilityHint("No reply is sent")
            }
        }
        if case let .failed(error)? = item.dismiss?.state {
            RequestErrorView(error: error, presentation: .inline, recover: core.recover)
        }
    }

    private var summary: some View {
        let waiting = item.kind != .idle
        // At accessibility sizes the tile sits above the title, so the title keeps the width.
        let layout = textSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
            : AnyLayout(HStackLayout(alignment: .top, spacing: 10))
        return layout {
            Image(systemName: item.preview?.kind.phoneSymbol ?? "bell")
                .foregroundStyle(waiting ? Color.brandWaitingText : .secondary)
                .padding(8)
                .background(waiting ? Color.brandWaitingSoft : .clear, in: .rect(cornerRadius: 7))
                .accessibilityLabel(item.preview?.kind.phoneLabel ?? "Needs you")
            VStack(alignment: .leading, spacing: 4) {
                Text(item.title).font(.headline).foregroundStyle(.primary)
                if let preview = item.preview {
                    Text(secondary(lead: preview.lead, repository: preview.repository, kind: preview.kind, questions: preview.questions))
                        .font(.caption).foregroundStyle(.secondary)
                }
                if case .pending? = item.dismiss?.state { SledLabel("Dismissing…") }
            }
            if !textSize.isAccessibilitySize { Spacer(minLength: 4) }
            Text(item.phoneAge).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .combine)
    }

    private func inlineActions(primary: String) -> some View {
        ViewThatFits(in: .horizontal) {
            HStack {
                dismissButton
                Spacer(minLength: 8)
                reviewLink(primary)
            }
            VStack(alignment: .leading, spacing: 8) {
                dismissButton
                reviewLink(primary)
            }
        }
    }

    @ViewBuilder private var dismissButton: some View {
        if let dismiss = item.dismiss {
            Button("Dismiss") { dismissItem(dismiss.key) }
                .buttonStyle(.borderless)
                .disabled(!dismiss.allowed)
                .accessibilityHint("No reply is sent")
        }
    }

    private func reviewLink(_ title: String) -> some View {
        NavigationLink(value: HomeDestination(item)) { Label(title, systemImage: "doc.text") }
            .buttonStyle(.borderedProminent)
            .foregroundStyle(Color.brandOnPrimary)
    }

    private func dismissItem(_ key: DismissKey) { core.dispatch(.inbox(.dismiss(item: key))) }

    private func secondary(lead: String, repository: String?, kind: NeedPreviewKind, questions: UInt64) -> String {
        var parts = [lead]
        if let repository, repository != lead { parts.append(repository) }
        switch kind {
        case .planReview: parts.append("Plan review, revision \(item.revision)")
        case .permission: parts.append("Terminal prompt")
        case .questions, .finishedOrIdle, .blocked: break
        }
        if questions > 0 { parts.append(questions == 1 ? "1 question" : "\(questions) questions") }
        return parts.joined(separator: " · ")
    }
}

private struct NeedCardStyle: ViewModifier {
    func body(content: Content) -> some View {
        content
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color(uiColor: .secondarySystemGroupedBackground), in: .rect(cornerRadius: 14))
    }
}

extension NeedItem {
    var phoneAge: String { age.replacingOccurrences(of: " ", with: "") }

    var itemKey: ItemKey { ItemKey(host: host, pane: pane, id: id, revision: revision) }
}

extension NeedPreviewKind {
    var phoneLabel: String {
        switch self {
        case .planReview: "Plan review"
        case .questions: "Question"
        case .permission: "Terminal prompt"
        case .finishedOrIdle: "Idle"
        case .blocked: "Blocked"
        }
    }

    var phoneSymbol: String {
        switch self {
        case .planReview: "doc.text"
        case .questions: "questionmark.bubble"
        case .permission: "terminal"
        case .finishedOrIdle: "pause.circle"
        case .blocked: "exclamationmark.square"
        }
    }
}
