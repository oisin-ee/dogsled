import SwiftUI
import UIKit

struct InlineImage: View {
    let data: Data
    let label: String

    var body: some View {
        if let decoded = UIImage(data: data) {
            Image(uiImage: decoded)
                .resizable().scaledToFit()
                .accessibilityLabel(label)
        } else {
            Label("Cannot display image", systemImage: "photo")
        }
    }
}
