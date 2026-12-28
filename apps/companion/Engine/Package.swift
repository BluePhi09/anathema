// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "Engine",
    platforms: [.macOS("15.0")],
    products: [.library(name: "AnathemaEngine", targets: ["AnathemaEngine"])],
    // the engine the installer for Mac is made of: update checks, signatures, the helper's files
    dependencies: [.package(path: "../../../installers/macos")],
    targets: [
        .target(name: "AnathemaEngine", dependencies: [.product(name: "AnathemaKit", package: "macos")],
                resources: [.process("Companion/Resources")]),
        .testTarget(name: "AnathemaEngineTests", dependencies: ["AnathemaEngine", .product(name: "AnathemaKit", package: "macos")]),
    ],
    swiftLanguageModes: [.v6]
)
