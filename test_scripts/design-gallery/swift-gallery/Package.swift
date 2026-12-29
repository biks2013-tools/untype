// swift-tools-version: 5.9
import PackageDescription
let package = Package(
    name: "Gallery",
    platforms: [.macOS(.v14)],
    targets: [
        .target(name: "UntypeCore"),
        .executableTarget(name: "Gallery", dependencies: ["UntypeCore"]),
    ]
)
