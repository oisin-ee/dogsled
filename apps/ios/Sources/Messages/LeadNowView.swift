import struct App.Header
import struct App.Now
import SwiftUI

struct LeadNowView: View {
    let now: Now
    let header: Header?
    let age: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Label(now.ending ?? now.phase ?? "Now", systemImage: "circle.dotted").font(.headline)
            if now.detail != now.phase && now.detail != now.ending { Text(now.detail) }
            if let step = now.step { Text(step) }
            if let age { Text(age == "now" ? "Asked just now" : "Asked \(age) ago") }
            WorkerPips(pips: now.pips)
            let counts = countsLabel
            if !counts.isEmpty { Text(counts).monospacedDigit() }
            if let done = header?.completed, let total = header?.todos, total > 0 {
                ProgressView(value: Double(min(done, total)), total: Double(total)) {
                    Text("\(done) of \(total) todos")
                }
            }
            // C2: Add last-turn duration and the exact still-running worker summary.
        }
        .font(.caption)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(Color(uiColor: .secondarySystemGroupedBackground), in: .rect(cornerRadius: 14))
    }

    private var countsLabel: String {
        [now.thoughts.map { "\($0) thoughts" }, now.calls.map { "\($0) tool calls" },
         now.seconds.map { "\($0)s elapsed" }].compactMap { $0 }.joined(separator: " · ")
    }
}
