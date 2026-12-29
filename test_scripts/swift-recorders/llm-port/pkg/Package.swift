// swift-tools-version: 6.0
import PackageDescription
let package = Package(name: "fix", platforms: [.macOS(.v14)], targets: [
  .target(name: "UntypeCore"),
  .executableTarget(name: "fix", dependencies: ["UntypeCore"], swiftSettings: [.swiftLanguageMode(.v5)]),
  .executableTarget(name: "urls", swiftSettings: [.swiftLanguageMode(.v5)])
])
