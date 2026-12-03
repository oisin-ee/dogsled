import SwiftUI
import UIKit

/// The only generated-color bridge. Ordinary content uses system colors.
/// These brand values remain the same with Increase Contrast; brand:test
/// measures them against the system surfaces in both contrast modes.
extension Color {
    static let brandPrimary = Color(uiColor: UIColor { traits in
        traits.userInterfaceStyle == .dark ? BrandDark.primary : BrandLight.primary
    })
}
