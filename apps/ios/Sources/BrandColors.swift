import SwiftUI
import UIKit

/// The only generated-color bridge. Ordinary content uses system colors.
/// These brand values remain the same with Increase Contrast; brand:test
/// measures them against the system surfaces in both contrast modes.
extension Color {
    static let brandPrimary = adaptive(light: BrandLight.primary, dark: BrandDark.primary)
    static let brandOnPrimary = adaptive(light: BrandLight.onPrimary, dark: BrandDark.onPrimary)
    static let brandPrimarySoft = adaptive(light: BrandLight.primarySoft, dark: BrandDark.primarySoft)
    static let brandWaiting = adaptive(light: BrandLight.waiting, dark: BrandDark.waiting)
    static let brandOnWaiting = adaptive(light: BrandLight.onWaiting, dark: BrandDark.onWaiting)
    static let brandWaitingSoft = adaptive(light: BrandLight.waitingSoft, dark: BrandDark.waitingSoft)
    static let brandWaitingText = adaptive(light: BrandLight.waitingText, dark: BrandDark.waitingText)
    static let brandRunning = adaptive(light: BrandLight.running, dark: BrandDark.running)

    private static func adaptive(light: UIColor, dark: UIColor) -> Color {
        Color(uiColor: UIColor { traits in traits.userInterfaceStyle == .dark ? dark : light })
    }
}
