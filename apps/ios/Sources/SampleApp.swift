import SwiftUI

@main
struct SampleApp: App {
    @State private var core = CoreRuntime.live()

    var body: some Scene {
        WindowGroup {
            SampleView(core: core)
                .task { await core.observeSession() }
                .onOpenURL { url in
                    guard url.scheme == "dogsled", url.host == "auth", url.path == "/callback" else { return }
                    Task { await core.receiveCallback(url) }
                }
        }
    }
}
