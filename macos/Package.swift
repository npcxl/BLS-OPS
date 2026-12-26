// swift-tools-version: 6.0
import PackageDescription
import Foundation
let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().path
let package = Package(
    name: "BLSWork", platforms: [.macOS(.v14)],
    dependencies: [
        .package(url: "https://github.com/migueldeicaza/SwiftTerm.git", exact: "1.11.0"),
        .package(url: "https://github.com/sparkle-project/Sparkle.git", exact: "2.9.6"),
    ],
    targets: [
        .executableTarget(name: "BLSWork", dependencies: ["SwiftTerm","Sparkle"],
            path: "Sources/Work",
            swiftSettings: [.unsafeFlags(["-I",root+"/../crates/ops-ffi/include"])],
            linkerSettings: [.unsafeFlags(["-L",root+"/Frameworks"]), .linkedFramework("Security"),
               .linkedFramework("SystemConfiguration"),.linkedLibrary("c++"),.linkedLibrary("resolv")]),
        .testTarget(name: "WorkTests", dependencies: ["BLSWork"], path: "Tests",
            swiftSettings: [.unsafeFlags(["-I",root+"/../crates/ops-ffi/include"])],
            linkerSettings: [.unsafeFlags(["-L",root+"/Frameworks"])])
    ])
