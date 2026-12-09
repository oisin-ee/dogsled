import enum App.Diff
import enum App.Recovery
import SwiftUI

struct RevisionChanges: View {
    let diff: Diff
    let recover: (Recovery) -> Void

    var body: some View {
        switch diff {
        case .waiting: Text("Waiting for revision changes")
        case .loading: SledLabel("Loading changes")
        case let .failed(error): RequestErrorView(error: error, presentation: .inline, recover: recover)
        case let .ready(from, to, lines):
            Section("Revision \(from) → \(to)") {
                ForEach(lines.indices, id: \.self) { index in
                    let line = lines[index]
                    let mark = switch line.change { case .added: "+"; case .removed: "−"; case .same: " " }
                    Text(verbatim: "\(mark) \(line.old.map { String($0) } ?? "") \(line.new.map { String($0) } ?? "")  \(line.text)")
                        .font(.system(.body, design: .monospaced)).textSelection(.enabled)
                        .accessibilityHint(line.change == .added ? "Added" : line.change == .removed ? "Removed" : "Unchanged")
                        .listRowBackground(line.change == .same ? Color.clear : Color(uiColor: .secondarySystemFill))
                }
            }
        }
    }
}
