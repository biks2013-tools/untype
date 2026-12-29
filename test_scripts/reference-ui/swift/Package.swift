// swift-tools-version: 6.0
import PackageDescription
let package = Package(
    name: "reference-ui", platforms: [.macOS(.v14)],
    targets: [
        .target(name: "UntypeCore"),
        .target(name: "UntypeMac", dependencies: ["UntypeCore", "UntypeAEC"], swiftSettings: [.swiftLanguageMode(.v5)], linkerSettings: [.linkedLibrary("c++")]),
        .binaryTarget(name: "UntypeAEC", path: "Vendor/UntypeAEC/UntypeAEC.xcframework"),
        .executableTarget(name: "ReferenceUI", dependencies: ["UntypeCore", "UntypeMac"], swiftSettings: [.swiftLanguageMode(.v5)])
    ]
)
