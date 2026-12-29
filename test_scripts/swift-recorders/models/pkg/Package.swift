// swift-tools-version: 6.0
import PackageDescription
let package = Package(
    name: "gen", platforms: [.macOS(.v14)],
    targets: [
        .target(name: "UntypeCore"),
        .target(name: "UntypeMac", dependencies: ["UntypeCore"]),
        .executableTarget(name: "Gen", dependencies: ["UntypeCore", "UntypeMac"], swiftSettings: [.swiftLanguageMode(.v5)])
    ]
)
