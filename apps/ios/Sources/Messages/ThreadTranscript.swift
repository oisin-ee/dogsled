import struct App.Anchor
import struct App.Fold
import struct App.HistoryDetail
import struct App.HistoryPage
import enum App.HistoryRow
import struct App.LiveEdge
import struct App.ReceiptKey
import struct App.Record
import enum App.ThreadIntent
import SwiftUI

/// Renders the core's windows. The shell owns the scroll position and expanded display copies only.
struct ThreadTranscript<Status: View, Dock: View>: View {
    let history: HistoryPage?
    let liveEdge: LiveEdge?
    let historyDetail: HistoryDetail?
    let request: (ThreadIntent) -> Void
    let visibleReply: (ReceiptKey) -> Void
    @ViewBuilder let status: () -> Status
    @ViewBuilder let dock: () -> Dock

    @State private var position = ScrollPosition(idType: String.self, edge: .bottom)
    @State private var expandedWork: WorkWindow?
    @State private var pendingWork: WorkRequest?
    @State private var continuation: ContinuationRequest?
    @State private var assembled: [String: AssembledRecord] = [:]

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
                // Each row carries the side margins and the full width. A margin on the stack
                // made the scroll targets narrower than the window, and positioning the scroll
                // view by those targets shifted the transcript 16pt past the leading edge.
                Group { rows() }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 16)
            }
            .scrollTargetLayout()
            .padding(.vertical, 8)
        }
        .defaultScrollAnchor(.bottom, for: .initialOffset)
        .defaultScrollAnchor(.bottom, for: .alignment)
        .scrollPosition($position)
        // A lazy stack measures its rows after the first offset, so the content height changes
        // after the scroll view pins it. Keep the newest row in view while the transcript is pinned.
        .onScrollGeometryChange(for: CGFloat.self) { $0.contentSize.height } action: { _, _ in
            if position.edge == .bottom { position.scrollTo(edge: .bottom) }
        }
        .onScrollPhaseChange { _, phase, context in
            guard phase == .idle, position.isPositionedByUser else { return }
            let geometry = context.geometry
            if geometry.visibleRect.maxY >= geometry.contentSize.height - 24 {
                position.scrollTo(edge: .bottom)
            }
        }
        .onChange(of: history?.generation) { _, _ in clearDetails() }
        .onChange(of: matchingDetail) { _, detail in
            if let detail { apply(detail) }
        }
    }

    @ViewBuilder private func rows() -> some View {
        if let history { timeline(history) }
        if history?.newer == nil, let liveEdge {
            if let reasoning = liveEdge.reasoning {
                Text(reasoning).italic().foregroundStyle(.secondary).textSelection(.enabled)
            }
            ForEach(liveEdge.calls, id: \.id) { call in
                Label("Running · \(call.name)", systemImage: "wrench")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
        }
        status()
        dock()
    }

    @ViewBuilder private func timeline(_ page: HistoryPage) -> some View {
        if let earlier = page.earlier {
            Button("Show earlier messages (\(page.earlierRecords))") {
                move(.page(earlier), keeping: page.rows.first?.transcriptID)
            }
        } else if page.startTruncated {
            Text("Older history is not kept.").font(.subheadline).foregroundStyle(.secondary)
        }
        if page.empty { Text("No messages yet").foregroundStyle(.secondary) }
        ForEach(page.rows, id: \.transcriptID) { row in
            switch row {
            case let .message(record): message(record, scrollID: record.id)
            case let .work(fold): work(fold)
            }
        }
        if let newer = page.newer {
            Button("Show newer messages") { move(.page(newer), keeping: page.rows.last?.transcriptID) }
            Button("Jump to latest") { move(.latest, keeping: nil) }
        }
    }

    private func message(_ record: Record, scrollID: String, inWork: Bool = false) -> some View {
        let loaded = assembled[record.id]
        let showRest: (() -> Void)? = if loaded == nil, let anchor = record.continuation {
            { self.showRest(of: record, from: anchor, scrollID: scrollID, inWork: inWork) }
        } else {
            nil
        }
        return TranscriptRecordView(
            message: loaded?.message ?? TranscriptMessage(record),
            pauseFollowing: { pauseFollowing(at: scrollID) },
            showRest: showRest,
            loadingRest: continuation?.id == record.id
        )
        .overlay(alignment: .bottom) {
            if let edge = loaded?.readEdge ?? record.readEdge {
                ReplyVisibility { visibleReply(edge) }.id(edge)
            }
        }
    }

    private func work(_ fold: Fold) -> some View {
        let page = expandedWork.flatMap { $0.root == fold.expand ? $0.page : nil }
        let loading = pendingWork?.root == fold.expand
        return DisclosureGroup(isExpanded: Binding(get: { page != nil || loading }, set: { open in
            if open {
                pauseFollowing(at: fold.first)
                showWork(fold.expand, root: fold.expand)
            } else {
                if continuation?.inWork == true { continuation = nil }
                pendingWork = nil
                expandedWork = nil
            }
        })) {
            if loading { SledLabel("Loading work") }
            if let page {
                if let earlier = page.earlier {
                    Button("Earlier work") { showWork(earlier, root: fold.expand) }
                }
                ForEach(page.rows, id: \.transcriptID) { row in
                    if case let .message(record) = row {
                        message(record, scrollID: fold.first, inWork: true)
                    }
                }
                if let newer = page.newer {
                    Button("More work") { showWork(newer, root: fold.expand) }
                }
            }
        } label: {
            // The approved work row is the summary alone, with no time under it.
            workSummary(fold).foregroundStyle(.primary)
                .font(.subheadline)
        }
        .padding(12)
        .background(.regularMaterial, in: .rect(cornerRadius: 12))
        .overlay {
            RoundedRectangle(cornerRadius: 12).strokeBorder(Color(uiColor: .separator))
                .allowsHitTesting(false)
        }
    }

    private func move(_ intent: ThreadIntent, keeping id: String?) {
        clearDetails()
        request(intent)
        if let id {
            // The core includes the old boundary in both neighboring windows.
            position.scrollTo(id: id, anchor: .top)
        } else {
            position.scrollTo(edge: .bottom)
        }
    }

    private func pauseFollowing(at id: String) {
        if position.edge == .bottom { position.scrollTo(id: id, anchor: .top) }
    }

    private func clearDetails() {
        expandedWork = nil
        pendingWork = nil
        continuation = nil
        assembled.removeAll()
    }

    private var matchingDetail: HistoryDetail? {
        guard let historyDetail,
              historyDetail.anchor == pendingWork?.anchor || historyDetail.anchor == continuation?.anchor else { return nil }
        return historyDetail
    }

    private func showWork(_ anchor: Anchor, root: Anchor) {
        continuation = nil
        pendingWork = WorkRequest(root: root, anchor: anchor)
        request(.page(anchor))
    }

    private func showRest(of record: Record, from first: Anchor, scrollID: String, inWork: Bool) {
        pauseFollowing(at: scrollID)
        pendingWork = nil
        // Keep the open work page while its record is assembled from detail slices.
        if !inWork { expandedWork = nil }
        continuation = ContinuationRequest(id: record.id, anchor: first, message: TranscriptMessage(record), inWork: inWork)
        request(.page(first))
    }

    private func apply(_ detail: HistoryDetail) {
        if let work = pendingWork, work.anchor == detail.anchor {
            expandedWork = WorkWindow(root: work.root, page: detail.page)
            pendingWork = nil
        } else if var read = continuation, read.anchor == detail.anchor {
            guard let part = detail.page.rows.lazy.compactMap(\.messageRecord).first(where: { $0.id == read.id }),
                  part.continuation != read.anchor, read.message.append(part) else {
                continuation = nil
                return
            }
            if let next = part.continuation {
                read.anchor = next
                continuation = read
                request(.page(next))
            } else {
                assembled[read.id] = AssembledRecord(message: read.message, readEdge: part.readEdge)
                continuation = nil
            }
        }
    }
}

/// Observe the trailing edge so a long reply stays unread until its end is visible.
private struct ReplyVisibility: View {
    let read: () -> Void
    @Environment(\.scenePhase) private var phase
    @State private var visible = false

    var body: some View {
        Color.clear
            .aspectRatio(1, contentMode: .fit)
            .frame(width: 1)
            .accessibilityHidden(true)
            .allowsHitTesting(false)
            .onScrollVisibilityChange(threshold: 0.5) { visible = $0 }
            .onChange(of: visible && phase == .active) { _, canRead in
                if canRead { read() }
            }
    }
}

private struct AssembledRecord {
    let message: TranscriptMessage
    let readEdge: ReceiptKey?
}

private struct WorkRequest {
    let root: Anchor
    let anchor: Anchor
}

private struct ContinuationRequest {
    let id: String
    var anchor: Anchor
    var message: TranscriptMessage
    let inWork: Bool
}

private struct WorkWindow {
    let root: Anchor
    let page: HistoryPage
}

private extension HistoryRow {
    var transcriptID: String {
        switch self {
        case let .message(record): record.id
        case let .work(fold): fold.first
        }
    }

    var messageRecord: Record? {
        if case let .message(record) = self { return record }
        return nil
    }
}

private func workSummary(_ fold: Fold) -> Text {
    func count(_ n: UInt64, _ one: String, _ many: String) -> String { "\(n) \(n == 1 ? one : many)" }
    var parts: [Text] = []
    if fold.thoughts > 0 || fold.calls > 0 {
        let span = fold.elapsedMs.map { ms in
            let seconds = ms / 1_000
            return seconds >= 60 ? " for \(seconds / 60)m \(seconds % 60)s" : " for \(seconds)s"
        } ?? ""
        let thoughts = count(fold.thoughts, "thought", "thoughts")
        let calls = count(fold.calls, "tool call", "tool calls")
        parts = [Text("Worked\(span)"), Text("\(Image(systemName: "brain")) \(thoughts)"),
                 Text("\(Image(systemName: "wrench")) \(calls)")]
    }
    if fold.checkIns > 0 { parts.append(Text(count(fold.checkIns, "check-in", "check-ins"))) }
    if fold.laterMessages > 0 {
        parts.append(Text(count(fold.laterMessages, "message after the reply", "messages after the reply")))
    }
    guard let first = parts.first else { return Text("Context") }
    return parts.dropFirst().reduce(first) { Text("\($0) · \($1)") }
}
