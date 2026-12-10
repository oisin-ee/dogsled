import SwiftUI

struct OwnerAvatar: View {
    let name: String?
    let initials: String?

    var body: some View {
        Group {
            if let initials, !initials.isEmpty {
                Text(initials)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(Color.brandPrimary)
                    .padding(8)
                    .background(Color(uiColor: .tertiarySystemFill), in: .circle)
            } else {
                Image(systemName: "person.crop.circle").font(.title2)
            }
        }
        .accessibilityLabel(name ?? "Owner")
    }
}

struct SearchAndOwnerToolbar: ToolbarContent {
    let ownerName: String?
    let ownerInitials: String?

    var body: some ToolbarContent {
        DefaultToolbarItem(kind: .search, placement: .topBarTrailing)
        ToolbarItem(placement: .topBarTrailing) { OwnerAvatar(name: ownerName, initials: ownerInitials) }
    }
}

struct SledAvatar: View {
    enum Artwork: String {
        case momo = "Sled/MomoHead"
        case kaya = "Sled/KayaHead"
    }

    let size: CGFloat
    var artwork: Artwork = .momo

    var body: some View {
        Image(artwork.rawValue)
            .resizable().scaledToFit()
            .frame(width: size)
            .padding(3)
            .background(Color(uiColor: .tertiarySystemFill), in: .circle)
            .accessibilityHidden(true)
    }
}

struct NeedsYouBadge: View {
    var body: some View {
        // Not a Label: a toolbar shows only a label's icon, and the badge always reads "Needs you".
        HStack(spacing: 4) {
            Image(systemName: "bell")
            Text("Needs you")
        }
        .accessibilityElement(children: .combine)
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
