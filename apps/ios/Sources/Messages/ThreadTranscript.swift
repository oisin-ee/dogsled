import struct App.Anchor
import struct App.Fold
import struct App.HistoryDetail
import struct App.HistoryPage
import enum App.HistoryRow
import struct App.LiveEdge
import struct App.Record
import enum App.ThreadIntent
import SwiftUI

/// Renders the core's windows. The shell owns the scroll position and expanded display copies only.
struct ThreadTranscript<Status: View, Dock: View>: View {
    let history: HistoryPage?
    let liveEdge: LiveEdge?
    let request: (ThreadIntent) -> HistoryDetail?
    @ViewBuilder let status: () -> Status
    @ViewBuilder let dock: () -> Dock

    @State private var position = ScrollPosition(idType: String.self, edge: .bottom)
    @State private var expandedWork: WorkWindow? = nil
    @State private var assembled: [String: TranscriptMessage] = [:]

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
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
            .scrollTargetLayout()
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
        }
        .defaultScrollAnchor(.bottom, for: .initialOffset)
        .defaultScrollAnchor(.bottom, for: .alignment)
        .scrollPosition($position)
        .onScrollPhaseChange { _, phase, context in
            guard phase == .idle, position.isPositionedByUser else { return }
            let geometry = context.geometry
            if geometry.visibleRect.maxY >= geometry.contentSize.height - 24 {
                position.scrollTo(edge: .bottom)
            }
        }
        .onChange(of: history?.generation) { _, _ in clearDetails() }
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
            message: loaded ?? TranscriptMessage(record),
            pauseFollowing: { pauseFollowing(at: scrollID) },
            showRest: showRest
        )
    }

    private func work(_ fold: Fold) -> some View {
        let page = expandedWork.flatMap { $0.root == fold.expand ? $0.page : nil }
        return DisclosureGroup(isExpanded: Binding(get: { page != nil }, set: { open in
            if open {
                pauseFollowing(at: fold.first)
                showWork(fold.expand, root: fold.expand)
            } else {
                expandedWork = nil
            }
        })) {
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
            VStack(alignment: .leading, spacing: 4) {
                workSummary(fold).foregroundStyle(.primary)
                if let time = fold.firstMs { TranscriptTime(milliseconds: time, meaning: nil) }
            }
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
        _ = request(intent)
        clearDetails()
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
        assembled.removeAll()
    }

    private func detail(at anchor: Anchor) -> HistoryPage? {
        guard let detail = request(.page(anchor)), detail.anchor == anchor else { return nil }
        return detail.page
    }

    private func showWork(_ anchor: Anchor, root: Anchor) {
        guard let page = detail(at: anchor) else { return }
        expandedWork = WorkWindow(root: root, page: page)
    }

    private func showRest(of record: Record, from first: Anchor, scrollID: String, inWork: Bool) {
        pauseFollowing(at: scrollID)
        // A main-row continuation replaces the core's fold slot. A continuation inside
        // that fold instead updates its record in place; keep the rest of the open window.
        if !inWork { expandedWork = nil }
        var full = TranscriptMessage(record)
        var next: Anchor? = first
        while let anchor = next {
            guard let page = detail(at: anchor),
                  let part = page.rows.lazy.compactMap(\.messageRecord).first(where: { $0.id == record.id }),
                  part.continuation != anchor, full.append(part) else { return }
            next = part.continuation
        }
        assembled[record.id] = full
    }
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
