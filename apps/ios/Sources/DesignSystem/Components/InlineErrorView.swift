import SwiftUI

/// A failure beside retained content. Callers own its copy and recovery.
struct InlineErrorView<Actions: View>: View {
    let title: String
    var description: String?
    @ViewBuilder let actions: () -> Actions

    var body: some View {
        VStack(alignment: .leading) {
            Label(title, systemImage: "exclamationmark.triangle")
                .font(.subheadline.weight(.semibold))
                .fixedSize(horizontal: false, vertical: true)
            if let description {
                Text(description)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            actions()
        }
    }
}
