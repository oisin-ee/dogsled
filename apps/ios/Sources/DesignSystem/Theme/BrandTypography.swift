import SwiftUI
import UIKit

extension Font {
    /// Selected content headings and numbers only. Body and controls use
    /// semantic system styles. A custom token names the bundled face by PostScript name.
    static func brandDisplay(_ style: Font.TextStyle) -> Font {
        if BrandFonts.fontDisplay == "system-ui" {
            return .system(style)
        }
        let size = UIFont.preferredFont(
            forTextStyle: style.uiKit,
            compatibleWith: UITraitCollection(preferredContentSizeCategory: .large)
        ).pointSize
        return .custom(BrandFonts.fontDisplay, size: size, relativeTo: style)
    }
}

private extension Font.TextStyle {
    var uiKit: UIFont.TextStyle {
        switch self {
        case .largeTitle: .largeTitle
        case .title: .title1
        case .title2: .title2
        case .title3: .title3
        case .headline: .headline
        case .subheadline: .subheadline
        case .body: .body
        case .callout: .callout
        case .footnote: .footnote
        case .caption: .caption1
        case .caption2: .caption2
        @unknown default: .body
        }
    }
}
