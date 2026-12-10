import enum App.Pip
import SwiftUI

struct WorkerPips: View {
    let pips: [Pip]
    @ScaledMetric(relativeTo: .caption) private var size = 7.0

    var body: some View {
        if !pips.isEmpty {
            HStack(spacing: 4) {
                ForEach(pips.indices, id: \.self) { index in
                    let pip = pips[index]
                    Image(systemName: pip.symbol).font(.system(size: size)).foregroundStyle(pip.ink)
                }
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Workers: \(summary)")
        }
    }

    private var summary: String {
        let groups: [(Pip, String)] = [(.needsYou, "need you"), (.running, "working"), (.idle, "idle"), (.done, "done")]
        return groups.compactMap { pip, label in
            let count = pips.count { $0 == pip }
            return count > 0 ? "\(count) \(label)" : nil
        }.joined(separator: ", ")
    }
}

private extension Pip {
    var symbol: String {
        switch self {
        case .needsYou: "square.fill"
        case .running: "circle.fill"
        case .idle, .done: "circle"
        }
    }

    var ink: Color {
        switch self {
        case .needsYou: .brandWaitingText
        case .running: .brandRunning
        case .idle: .secondary
        case .done: .primary
        }
    }
}
