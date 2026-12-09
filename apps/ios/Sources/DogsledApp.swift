import SwiftUI

@main
struct DogsledApp: App {
    @State private var core = CoreRuntime()
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            DogsledView(core: core)
                .onChange(of: phase, initial: true) { _, next in
                    if next == .active { core.resume() }
                }
        }
    }
}
