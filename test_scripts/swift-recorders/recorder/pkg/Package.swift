// swift-tools-version: 6.0
import PackageDescription
let package = Package(
    name: "gen", platforms: [.macOS(.v14)],
    targets: [
        .target(name: "UntypeCore"),
        .binaryTarget(name: "UntypeAEC", path: "Vendor/UntypeAEC/UntypeAEC.xcframework"),
        .executableTarget(name: "Gen", dependencies: ["UntypeCore", "UntypeAEC"], swiftSettings: [.swiftLanguageMode(.v5)], linkerSettings: [.linkedLibrary("c++")])
    ]
)
