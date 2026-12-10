import SwiftUI

struct InboxCounts: View {
    let needCount: UInt32?
    let working: UInt32?
    let idle: UInt32?

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { counts }
                .fixedSize(horizontal: true, vertical: false)
                .frame(maxWidth: .infinity, alignment: .leading)
            VStack(alignment: .leading, spacing: 8) { counts }
        }
    }

    @ViewBuilder private var counts: some View {
        count("Need you", value: needCount, ink: needCount == nil ? .primary : .brandOnWaiting)
            .background(needCount == nil ? Color.clear : .brandWaiting, in: .rect(cornerRadius: 10))
        count("Working", value: working, ink: (working ?? 0) > 0 ? .brandRunning : .primary)
        count("Idle", value: idle, ink: .primary)
    }

    private func count(_ title: LocalizedStringKey, value: UInt32?, ink: Color) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(value?.formatted() ?? "—")
                .font(.brandDisplay(.title2))
            Text(title).font(.caption)
        }
        .foregroundStyle(ink)
        .padding(8)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(title))
        .accessibilityValue(value.map { Text($0.formatted()) } ?? Text("Unknown"))
    }
}
