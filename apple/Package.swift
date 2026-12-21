// swift-tools-version: 6.0
import Foundation
import PackageDescription

let repoRoot = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
let rustReleaseLib = repoRoot.appendingPathComponent("target/release").path
let rustDebugLib = repoRoot.appendingPathComponent("target/debug").path
let rustLibDir = FileManager.default.fileExists(atPath: rustReleaseLib + "/libtb_ffi.a")
    ? rustReleaseLib
    : rustDebugLib

let package = Package(
    name: "TermBase",
    platforms: [
        .macOS(.v14),
        .iOS(.v18),
    ],
    products: [
        .library(name: "TermBaseKit", targets: ["TermBaseKit"]),
        .library(name: "TermBaseMobile", targets: ["TermBaseMobile"]),
        .executable(name: "TermBaseMac", targets: ["TermBaseMac"]),
    ],
    targets: [
        .systemLibrary(
            name: "CTermBaseFFI",
            path: "Sources/CTermBaseFFI"
        ),
        .target(
            name: "TermBaseKit",
            dependencies: ["CTermBaseFFI"],
            path: "Sources/TermBaseKit",
            linkerSettings: [
                .unsafeFlags(["-L\(rustLibDir)", "-ltb_ffi"]),
                .linkedLibrary("z"),
            ]
        ),
        .target(
            name: "TermBaseMobile",
            dependencies: ["TermBaseKit"],
            path: "Sources/TermBaseMobile"
        ),
        .executableTarget(
            name: "TermBaseMac",
            dependencies: ["TermBaseKit"],
            path: "Sources/TermBaseMac"
        ),
        .testTarget(
            name: "TermBaseKitTests",
            dependencies: ["TermBaseKit"],
            path: "Tests/TermBaseKitTests"
        ),
    ]
)
