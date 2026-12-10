import SwiftUI

struct OwnerAvatar: View {
    var body: some View {
        // C2: owner initials
        Image(systemName: "person.crop.circle")
            .font(.title2)
            .foregroundStyle(.primary)
            .accessibilityLabel("Owner")
    }
}

struct SearchAndOwnerToolbar: ToolbarContent {
    var body: some ToolbarContent {
        DefaultToolbarItem(kind: .search, placement: .topBarTrailing)
        ToolbarItem(placement: .topBarTrailing) { OwnerAvatar() }
    }
}

struct MomoAvatar: View {
    let size: CGFloat

    var body: some View {
        Image("Sled/MomoHead")
            .resizable().scaledToFit()
            .frame(width: size)
            .padding(3)
            .background(Color(uiColor: .tertiarySystemFill), in: .circle)
            .accessibilityHidden(true)
    }
}

struct NeedsYouBadge: View {
    var body: some View {
        Label("Needs you", systemImage: "bell")
            .font(.caption.weight(.semibold))
            .foregroundStyle(Color.brandWaitingText)
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(Color.brandWaitingSoft, in: .capsule)
    }
}

struct TrailheadSegments: ViewModifier {
    @Environment(\.dynamicTypeSize) private var textSize

    func body(content: Content) -> some View {
        if textSize.isAccessibilitySize { content.pickerStyle(.menu) }
        else { content.pickerStyle(.segmented) }
    }
}
