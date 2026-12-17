// swift-tools-version:6.2
import PackageDescription

// The recogniser's shim (`listen.rs`): Apple's on-device SpeechAnalyzer behind a C ABI. Built by
// `build.rs`. Targets macOS 14: every Speech call is behind `#available(macOS 26, *)`, and with an
// SDK older than 26 (no `OTTOSPACE_SPEECH_SDK`) it builds a stub that says "unavailable".
// Parakeet (`parakeet.rs`) through FluidAudio, ASR only: `traits: []` leaves out its TTS,
// diarizer and prebuilt text-normalisation binary.
let package = Package(
    name: "OttospaceListen",
    platforms: [.macOS("14.0")],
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
