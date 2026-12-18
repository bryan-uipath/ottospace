// Parakeet TDT v3 (FluidAudio, CoreML on the Neural Engine): speech to text on this Mac, from a
// model folder ottospace downloaded and checked. Loaded from that folder alone: FluidAudio's
// downloader is never called. Built without FluidAudio (a toolchain before Swift 6.2): a stub.

import Foundation
#if canImport(FluidAudio)
import FluidAudio
#endif

/// Whether this build has Parakeet: FluidAudio is linked.
@_cdecl("ottospace_parakeet_available")
public func ottospace_parakeet_available() -> Bool {
    #if canImport(FluidAudio)
    return true
    #else
    return false
    #endif
}

#if canImport(FluidAudio)
/// `result`'s sentences, one a line: `start_ms\tend_ms\ttext`, cut after `.`, `?` or `!`. With no
/// timings, the text whole, over the sound's `ms`.
private func sentences(_ result: ASRResult, _ ms: Int) -> String {
    let words = buildWordTimings(from: result.tokenTimings ?? [])
    guard !words.isEmpty else { return "0\t\(ms)\t\(result.text)\n" }
    var out = ""
    var sentence: [WordTiming] = []
    func flush() {
        guard let first = sentence.first, let last = sentence.last else { return }
        let text = sentence.map(\.word).joined(separator: " ")
        out += "\(Int(first.startTime * 1000))\t\(Int(last.endTime * 1000))\t\(text)\n"
        sentence = []
    }
    for word in words {
        sentence.append(word)
        if let end = word.word.last, ".?!".contains(end) { flush() }
    }
    flush()
    return out
}
#endif

/// Loads the models in `dir` (its `.mlmodelc` bundles and `parakeet_vocab.json`): a handle, or
/// null and `done(context, false, why)`. Waits on the load: off the main thread.
@_cdecl("ottospace_parakeet_load")
public func ottospace_parakeet_load(
    _ dir: UnsafePointer<CChar>?, _ done: ListenDone, _ context: UnsafeMutableRawPointer?
) -> UnsafeMutableRawPointer? {
    #if canImport(FluidAudio)
    guard let path = named(dir) else {
        say("no model folder") { done(context, false, $0) }
        return nil
    }
    // Its debug lines carry what was said: warnings alone, to the unified log, never the terminal.
    AppLogger.minimumLevel = .warning
    AppLogger.mirrorsToConsole = false
    let loaded: Result<AsrManager, Error> = blocking {
        do {
            // This folder exactly, its vocabulary checked; nothing fetched.
            let models = try AsrModels.loadLocal(
                from: URL(fileURLWithPath: path, isDirectory: true), version: .v3, encoderPrecision: .int8V2)
            let manager = AsrManager()
            try await manager.loadModels(models)
            return .success(manager)
        } catch {
            return .failure(error)
        }
    }
    switch loaded {
    case .success(let manager):
        return Unmanaged.passRetained(Box(manager)).toOpaque()
    case .failure(let error):
        say(error.localizedDescription) { done(context, false, $0) }
        return nil
    }
    #else
    say("this build has no Parakeet (Swift 6.2 or later builds it)") { done(context, false, $0) }
    return nil
    #endif
}

/// `n` samples of 16 kHz mono Float32 (at least 300 ms), decoded whole: `done(context, true, lines)`
/// (`sentences`), or `done(context, false, why)`. Waits: off the main thread.
@_cdecl("ottospace_parakeet_decode")
public func ottospace_parakeet_decode(
    _ handle: UnsafeMutableRawPointer?, _ samples: UnsafePointer<Float>?, _ n: Int, _ done: ListenDone,
    _ context: UnsafeMutableRawPointer?
) {
    #if canImport(FluidAudio)
    guard let handle, let samples, n >= 0,
        let manager = Unmanaged<Box>.fromOpaque(handle).takeUnretainedValue().value as? AsrManager
    else { return say("no parakeet model") { done(context, false, $0) } }
    let sound = Array(UnsafeBufferPointer(start: samples, count: n))
    let heard: Result<String, Error> = blocking {
        // Each decode its own: the line is decoded again whole, as Whisper's is.
        var state = TdtDecoderState.make()
        do {
            return .success(sentences(try await manager.transcribe(sound, decoderState: &state), n / 16))
        } catch {
            return .failure(error)
        }
    }
    switch heard {
    case .success(let text): say(text) { done(context, true, $0) }
    case .failure(let error): say(error.localizedDescription) { done(context, false, $0) }
    }
    #else
    say("this build has no Parakeet") { done(context, false, $0) }
    #endif
}

/// Lets the models go.
@_cdecl("ottospace_parakeet_free")
public func ottospace_parakeet_free(_ handle: UnsafeMutableRawPointer?) {
    guard let handle else { return }
    Unmanaged<Box>.fromOpaque(handle).release()
}
