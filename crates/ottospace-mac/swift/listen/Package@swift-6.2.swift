// swift-tools-version:6.2
import PackageDescription

// `Package.swift`, plus Parakeet (`parakeet.rs`) through FluidAudio, ASR only: `traits: []` links
// none of its TTS, diarizer or text-normalisation binary (SwiftPM still downloads that binary,
// checksum-checked, when it resolves). Older toolchains read `Package.swift`: Parakeet is a stub there.
let package = Package(
    name: "OttospaceListen",
    platforms: [.macOS("15.0")],
    products: [.library(name: "OttospaceListen", type: .static, targets: ["OttospaceListen"])],
    dependencies: [.package(url: "https://github.com/FluidInference/FluidAudio.git", exact: "0.18.6", traits: [])],
    targets: [
        .target(
            name: "OttospaceListen",
            dependencies: [.product(name: "FluidAudio", package: "FluidAudio")],
            path: "Sources",
            swiftSettings: [.swiftLanguageMode(.v5)]
        )
    ]
)
