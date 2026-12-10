import SwiftUI

struct InboxCounts: View {
    let needCount: UInt32?
    let working: UInt32?
    let idle: UInt32?

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { counts }
                .fixedSize(horizontal: false, vertical: true)
            VStack(alignment: .leading, spacing: 8) { counts }
        }
    }

    @ViewBuilder private var counts: some View {
        count("need you", value: needCount, waiting: (needCount ?? 0) > 0)
        count("working", value: working)
        count("idle", value: idle)
    }

    private func count(_ title: LocalizedStringKey, value: UInt32?, waiting: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(value?.formatted() ?? "—")
                .font(.brandDisplay(.title2))
            Text(title).font(.caption)
        }
        .foregroundStyle(waiting ? Color.brandOnWaiting : .primary)
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(waiting ? Color.brandWaiting : Color(uiColor: .secondarySystemGroupedBackground), in: .rect(cornerRadius: 14))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(title))
        .accessibilityValue(value.map { Text($0.formatted()) } ?? Text("Unknown"))
    }
}
