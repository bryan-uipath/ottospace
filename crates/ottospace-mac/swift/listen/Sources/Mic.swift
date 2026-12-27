// The microphone, for dictation: AVAudioEngine's input, its first channel handed over as Float32
// samples at the device's rate. Only the user's act opens it (`ottospace_core::dictation`); the
// samples go to the recogniser on this Mac, nowhere else.

import AVFoundation
import Foundation

/// Samples: `n` Float32 at `rate` Hz, on the audio thread. `n` -2: the input changed (a headset
/// going to call mode, another device) and it hears again, now from `rate` Hz; its samples keep
/// their first rate. `n` -1: it could not: no more come.
public typealias MicSamples = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<Float>?, Int, Double) -> Void

class Mic {
    /// Without a sample this long after a change, it gives up.
    static let giveUp = 3.0
    static let retryEvery = 0.1

    let samples: MicSamples
    let context: UnsafeMutableRawPointer?
    /// Opens, opens again and closes the engine, one at a time.
    let queue = DispatchQueue(label: "ottospace.mic")
    var engine: AVAudioEngine?
    var changed: NSObjectProtocol?
    /// Held around each callback, and by `stop`: none runs after it, none after `active` is false.
    let lock = NSLock()
    var active = true
    /// The rate its samples keep, the first input's: the recogniser is made for it.
    var rate = 0.0
    var converter: AVAudioConverter?
    /// When it last heard, or first opened (uptime, seconds).
    var heard = ProcessInfo.processInfo.systemUptime
    /// Opened again, its first buffer still to come.
    var again = false

    init(_ samples: @escaping MicSamples, _ context: UnsafeMutableRawPointer?) {
        self.samples = samples
        self.context = context
    }

    /// `body` while open, under the lock.
    func whileActive(_ body: () -> Void) {
        lock.lock()
        defer { lock.unlock() }
        if active { body() }
    }

    /// A new engine on the input as it is now; 0, or why not (`ottospace_mic_start`). On `queue`.
    func begin() -> Int32 {
        let engine = AVAudioEngine()
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0, format.commonFormat == .pcmFormatFloat32 else { return 2 }
        lock.lock()
        if rate == 0 { rate = format.sampleRate }
        lock.unlock()
        // No format: the input's own. A stale one, mid-switch, throws what Swift cannot catch.
        input.installTap(onBus: 0, bufferSize: 1024, format: nil) { [weak self] buffer, _ in self?.hear(buffer) }
        changed = NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil
        ) { [weak self, weak engine] _ in
            // Off its thread: an engine let go of inside its own notification deadlocks.
            self?.queue.async { if let self, self.engine === engine { self.reopen() } }
        }
        self.engine = engine
        engine.prepare()
        do {
            try engine.start()
        } catch {
            end()
            return 3
        }
        return 0
    }

    /// The engine let go of. On `queue`.
    func end() {
        changed.map(NotificationCenter.default.removeObserver)
        changed = nil
        engine?.inputNode.removeTap(onBus: 0)
        engine?.stop()
        engine = nil
    }

    /// The input changed and its engine stopped: another, tried until `giveUp` with nothing heard. On `queue`.
    func reopen() {
        end()
        var late = false
        var open = false
        whileActive {
            open = true
            again = true
            late = ProcessInfo.processInfo.systemUptime - heard >= Mic.giveUp
            if late {
                samples(context, nil, -1, 0)
                active = false
            }
        }
        if !open || late || begin() == 0 { return }
        queue.asyncAfter(deadline: .now() + Mic.retryEvery) { [weak self] in self?.reopen() }
    }

    /// A buffer, its first channel handed over at `rate`.
    func hear(_ buffer: AVAudioPCMBuffer) {
        guard let channel = buffer.floatChannelData else { return }
        whileActive {
            let from = buffer.format.sampleRate
            let now = ProcessInfo.processInfo.systemUptime
            if again {
                again = false
                samples(context, nil, -2, from)
                // The gap as silence: a transcript's times count samples.
                let gap = now - heard - Double(buffer.frameLength) / from
                let quiet = [Float](repeating: 0, count: Int(max(0, min(gap, Mic.giveUp)) * rate))
                if !quiet.isEmpty { samples(context, quiet, quiet.count, rate) }
            }
            heard = now
            if from == rate {
                samples(context, channel[0], Int(buffer.frameLength), rate)
            } else if let out = converted(channel[0], buffer.frameLength, from), let to = out.floatChannelData {
                samples(context, to[0], Int(out.frameLength), rate)
            }
        }
    }

    /// `n` samples at `from` Hz, at `rate`. One converter for each input: it keeps what lies between buffers.
    private func converted(_ from: UnsafePointer<Float>, _ n: AVAudioFrameCount, _ hz: Double) -> AVAudioPCMBuffer? {
        if converter?.inputFormat.sampleRate != hz {
            guard let a = AVAudioFormat(standardFormatWithSampleRate: hz, channels: 1),
                let b = AVAudioFormat(standardFormatWithSampleRate: rate, channels: 1)
            else { return nil }
            converter = AVAudioConverter(from: a, to: b)
        }
        guard let converter, let into = AVAudioPCMBuffer(pcmFormat: converter.inputFormat, frameCapacity: n),
            let out = AVAudioPCMBuffer(
                pcmFormat: converter.outputFormat, frameCapacity: AVAudioFrameCount(Double(n) * rate / hz) + 64)
        else { return nil }
        into.frameLength = n
        into.floatChannelData?[0].update(from: from, count: Int(n))
        var given = false
        converter.convert(to: out, error: nil) { _, status in
            status.pointee = given ? .noDataNow : .haveData
            defer { given = true }
            return given ? nil : into
        }
        return out.frameLength > 0 ? out : nil
    }

    func stop() {
        lock.lock()
        active = false
        lock.unlock()
        queue.sync { end() }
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
    _ samples: @escaping MicSamples, _ context: UnsafeMutableRawPointer?, _ rate: UnsafeMutablePointer<Double>?,
    _ why: UnsafeMutablePointer<Int32>?
) -> UnsafeMutableRawPointer? {
    why?.pointee = 0
    guard allowed() else {
        why?.pointee = 1
        return nil
    }
    let mic = Mic(samples, context)
    let failed = mic.queue.sync { mic.begin() }
    if failed != 0 {
        why?.pointee = failed
        return nil
    }
    mic.lock.lock()
    rate?.pointee = mic.rate
    mic.lock.unlock()
    return Unmanaged.passRetained(mic).toOpaque()
}

/// Closes it: no samples after this returns.
@_cdecl("ottospace_mic_stop")
public func ottospace_mic_stop(_ handle: UnsafeMutableRawPointer?) {
    guard let handle else { return }
    Unmanaged<Mic>.fromOpaque(handle).takeRetainedValue().stop()
}
