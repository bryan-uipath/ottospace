// The microphone, for dictation: AVAudioEngine's input, its first channel handed over as Float32
// samples at the device's rate. Only the user's act opens it (`ottospace_core::dictation`); the
// samples go to the recogniser on this Mac, nowhere else.

import AVFoundation
import Foundation

/// Samples: `n` Float32 at `rate` Hz, on the audio thread. `n` -1: the input changed (another
/// device) and the engine stopped: no more come.
public typealias MicSamples = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<Float>?, Int, Double) -> Void

final class Mic {
    let engine = AVAudioEngine()
    /// Held around each callback, and by `stop`: none runs after it, none after `active` is false.
    let lock = NSLock()
    var active = true
    var changed: NSObjectProtocol?

    /// `body` while open, under the lock.
    func whileActive(_ body: () -> Void) {
        lock.lock()
        defer { lock.unlock() }
        if active { body() }
    }
}

/// Whether the user lets this app hear the microphone, asking them the first time (it waits for
/// their answer: off the main thread).
private func allowed() -> Bool {
    switch AVCaptureDevice.authorizationStatus(for: .audio) {
    case .authorized: return true
    case .notDetermined:
        let done = DispatchSemaphore(value: 0)
        var granted = false
        AVCaptureDevice.requestAccess(for: .audio) { yes in
            granted = yes
            done.signal()
        }
        done.wait()
        return granted
    default: return false
    }
}

/// Opens the microphone: its samples to `samples` with `context` until `ottospace_mic_stop`, its
/// rate in `rate`. Null with `why` set when it cannot: 1 not allowed, 2 no input device, 3 the
/// engine did not start.
@_cdecl("ottospace_mic_start")
public func ottospace_mic_start(
    _ samples: MicSamples, _ context: UnsafeMutableRawPointer?, _ rate: UnsafeMutablePointer<Double>?,
    _ why: UnsafeMutablePointer<Int32>?
) -> UnsafeMutableRawPointer? {
    why?.pointee = 0
    guard allowed() else {
        why?.pointee = 1
        return nil
    }
    let mic = Mic()
    let input = mic.engine.inputNode
    let format = input.outputFormat(forBus: 0)
    guard format.sampleRate > 0, format.channelCount > 0, format.commonFormat == .pcmFormatFloat32 else {
        why?.pointee = 2
        return nil
    }
    rate?.pointee = format.sampleRate
    let raw = UInt(bitPattern: context)
    input.installTap(onBus: 0, bufferSize: 1024, format: format) { [weak mic] buffer, _ in
        guard let channel = buffer.floatChannelData else { return }
        mic?.whileActive {
            samples(UnsafeMutableRawPointer(bitPattern: raw), channel[0], Int(buffer.frameLength), format.sampleRate)
        }
    }
    // Another input (a headset plugged in): the engine stops itself. Said once, then nothing.
    mic.changed = NotificationCenter.default.addObserver(
        forName: .AVAudioEngineConfigurationChange, object: mic.engine, queue: nil
    ) { [weak mic] _ in
        guard let mic else { return }
        mic.whileActive {
            samples(UnsafeMutableRawPointer(bitPattern: raw), nil, -1, 0)
            mic.active = false
        }
    }
    mic.engine.prepare()
    do {
        try mic.engine.start()
    } catch {
        input.removeTap(onBus: 0)
        mic.changed.map(NotificationCenter.default.removeObserver)
        why?.pointee = 3
        return nil
    }
    return Unmanaged.passRetained(mic).toOpaque()
}

/// Closes it: no samples after this returns.
@_cdecl("ottospace_mic_stop")
public func ottospace_mic_stop(_ handle: UnsafeMutableRawPointer?) {
    guard let handle else { return }
    let mic = Unmanaged<Mic>.fromOpaque(handle).takeRetainedValue()
    mic.lock.lock()
    mic.active = false
    mic.lock.unlock()
    mic.changed.map(NotificationCenter.default.removeObserver)
    mic.engine.inputNode.removeTap(onBus: 0)
    mic.engine.stop()
}
