// Parakeet TDT v3 (FluidAudio, CoreML on the Neural Engine): speech to text on this Mac, from a
// model folder ottospace downloaded and checked. Offline mode: FluidAudio never fetches or deletes.

import FluidAudio
import Foundation

/// Loads the models in `dir`, a folder named `parakeet-tdt-0.6b-v3`: a handle, or null and
/// `done(context, false, why)`. Waits on the load: off the main thread.
@_cdecl("ottospace_parakeet_load")
public func ottospace_parakeet_load(
    _ dir: UnsafePointer<CChar>?, _ done: ListenDone, _ context: UnsafeMutableRawPointer?
) -> UnsafeMutableRawPointer? {
    guard let path = named(dir) else { return nil }
    let loaded: Result<AsrManager, Error> = blocking {
        ModelHub.offlineMode = true
        // Its debug lines carry what was said: warnings alone, to the unified log, never the terminal.
        AppLogger.minimumLevel = .warning
        AppLogger.mirrorsToConsole = false
        do {
            let models = try await AsrModels.load(from: URL(fileURLWithPath: path, isDirectory: true), version: .v3)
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
}

/// `n` samples of 16 kHz mono Float32, decoded whole: `done(context, true, text)`, or
/// `done(context, false, why)`. Waits: off the main thread.
@_cdecl("ottospace_parakeet_decode")
public func ottospace_parakeet_decode(
    _ handle: UnsafeMutableRawPointer?, _ samples: UnsafePointer<Float>?, _ n: Int, _ done: ListenDone,
    _ context: UnsafeMutableRawPointer?
) {
    guard let handle, let samples,
        let manager = Unmanaged<Box>.fromOpaque(handle).takeUnretainedValue().value as? AsrManager
    else { return say("no parakeet model") { done(context, false, $0) } }
    let sound = Array(UnsafeBufferPointer(start: samples, count: n))
    let heard: Result<String, Error> = blocking {
        // Each decode its own: the line is decoded again whole, as Whisper's is.
        var state = TdtDecoderState.make()
        do {
            return .success(try await manager.transcribe(sound, decoderState: &state).text)
        } catch {
            return .failure(error)
        }
    }
    switch heard {
    case .success(let text): say(text) { done(context, true, $0) }
    case .failure(let error): say(error.localizedDescription) { done(context, false, $0) }
    }
}

/// Lets the models go.
@_cdecl("ottospace_parakeet_free")
public func ottospace_parakeet_free(_ handle: UnsafeMutableRawPointer?) {
    guard let handle else { return }
    Unmanaged<Box>.fromOpaque(handle).release()
}
