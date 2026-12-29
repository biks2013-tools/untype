// swift-tools-version: 6.0
import PackageDescription
let package = Package(
    name: "gen", platforms: [.macOS(.v14)],
    targets: [
        .target(name: "UntypeCore"),
        .target(name: "UntypeMac", dependencies: ["UntypeCore", "UntypeAEC"], linkerSettings: [.linkedLibrary("c++")]),
        .binaryTarget(name: "UntypeAEC", path: "Vendor/UntypeAEC/UntypeAEC.xcframework"),
        .executableTarget(name: "untype-input-helper", dependencies: ["UntypeCore", "UntypeMac"]),
        .executableTarget(name: "Gen", dependencies: ["UntypeCore", "UntypeMac"], swiftSettings: [.swiftLanguageMode(.v5)])
    ]
)
