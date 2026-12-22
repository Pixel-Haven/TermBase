// swift-tools-version: 6.0
import Foundation
import PackageDescription

let repoRoot = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
let rustReleaseArchive = repoRoot.appendingPathComponent("target/release/libtb_ffi.a").path
let rustDebugArchive = repoRoot.appendingPathComponent("target/debug/libtb_ffi.a").path
let rustArchivePath = FileManager.default.fileExists(atPath: rustReleaseArchive)
    ? rustReleaseArchive
    : rustDebugArchive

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
                .unsafeFlags([rustArchivePath]),
                .linkedLibrary("z"),
                .linkedFramework("Security"),
                .linkedFramework("SystemConfiguration"),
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
