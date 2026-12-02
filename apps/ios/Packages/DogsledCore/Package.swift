// swift-tools-version: 6.0
import PackageDescription
import Foundation

// GUI preparation uses the device + simulator pack. Moon selects a disjoint
// producer for simulator, device-only, or release builds. Never probe for an
// existing directory: a stale pack must not select a different variant.
let variant = ProcessInfo.processInfo.environment["MOMOKAYA_APPLE_VARIANT"] ?? "default"
let roots = [
    "default": "Generated/bridge",
    "simulator": "Generated/bridge-simulator",
    "device": "Generated/bridge-device",
    "release": "Generated/bridge-release",
]
guard let generatedRoot = roots[variant] else {
    fatalError("Unknown MOMOKAYA_APPLE_VARIANT: \(variant)")
}

let package = Package(
    name: "DogsledCore",
    platforms: [.iOS(.v17)],
    products: [.library(name: "DogsledCore", targets: ["DogsledCore"])],
    targets: [
        .binaryTarget(name: "DogsledCoreLibrary", path: "\(generatedRoot)/DogsledCore.xcframework"),
        .target(
            name: "DogsledCore",
            dependencies: ["DogsledCoreLibrary"],
            path: "\(generatedRoot)/Sources/BoltFFI",
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
    ]
)
