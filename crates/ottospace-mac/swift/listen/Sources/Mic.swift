// The microphone, for dictation: AVAudioEngine's input, its first channel handed over as Float32
// samples at the device's rate. Only the user's act opens it (`ottospace_core::dictation`); the
// samples go to the recogniser on this Mac, nowhere else.

import AVFoundation
import Foundation

/// Samples: `n` Float32 at `rate` Hz, on the audio thread. `n` -2 or less: the input changed (a
/// headset going to call mode, another device) and after `-n - 2` ms it hears again, now from `rate`
/// Hz; its samples keep their first rate. `n` -1: it could not: no more come.
public typealias MicSamples = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<Float>?, Int, Double) -> Void

/// Not final: its test (`Tests/mic`) has a made-up engine for `begin`.
class Mic {
    /// Without a sample this long after a change, it gives up.
    static let giveUp = 3.0
    static let retryEvery = 0.1
    /// An engine that started but says nothing this long is opened again.
    static let silentFor = 1.0

    let samples: MicSamples
    let context: UnsafeMutableRawPointer?
    /// Opens, opens again and closes the engine, one at a time.
    let queue = DispatchQueue(label: "ottospace.mic")
    var engine: AVAudioEngine?
    var changed: NSObjectProtocol?
    /// Held around each callback, and by `stop`: none runs after it, none after `active` is false.
    let lock = NSLock()
    var active = true
    /// Which engine this is: a buffer, a notification or a retry of one before it is dropped.
    var turn = 0
    /// The rate its samples keep, the first input's: the recogniser is made for it.
    var rate = 0.0
    var converter: AVAudioConverter?
    /// When it last heard, or was made (uptime, seconds).
    var heard = now()
    /// When it gives up: set by a change, until it hears again.
    var until: Double?

    init(_ samples: @escaping MicSamples, _ context: UnsafeMutableRawPointer?) {
        self.samples = samples
        self.context = context
    }

    static func now() -> Double { ProcessInfo.processInfo.systemUptime }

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
        if rate == 0 { rate = format.sampleRate }
        let turn = turn
        // No format: the input's own. A stale one, mid-switch, throws what Swift cannot catch.
        input.installTap(onBus: 0, bufferSize: 1024, format: nil) { [weak self] buffer, _ in self?.hear(buffer, turn) }
        changed = NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil
        ) { [weak self] _ in
            // Off its thread: an engine let go of inside its own notification deadlocks.
            self?.queue.async { self?.reopen(turn) }
        }
        self.engine = engine
        engine.prepare()
        do {
            try engine.start()
        } catch {
            return 3
        }
        return 0
    }

    /// The engine let go of. On `queue`.
    func end() {
        lock.lock()
        turn += 1
        converter = nil
        lock.unlock()
        changed.map(NotificationCenter.default.removeObserver)
        changed = nil
        engine?.inputNode.removeTap(onBus: 0)
        engine?.stop()
        engine = nil
    }

    /// The input of engine `of` changed, or it says nothing: another, until one is heard or `until`. On `queue`.
    func reopen(_ of: Int) {
        guard of == turn else { return }
        end()
        var left = 0.0
        whileActive {
            let end = until ?? Mic.now() + Mic.giveUp
            until = end
            left = end - Mic.now()
            if left <= 0 {
                samples(context, nil, -1, 0)
                active = false
            }
        }
        guard left > 0 else { return }
        let wait = min(begin() == 0 ? Mic.silentFor : Mic.retryEvery, left)
        let turn = turn
        queue.asyncAfter(deadline: .now() + wait) { [weak self] in
            guard let self else { return }
            var waits = false
            self.whileActive { waits = self.until != nil }
            if waits { self.reopen(turn) }
        }
    }

    /// A buffer of engine `of`, its first channel handed over at `rate`.
    func hear(_ buffer: AVAudioPCMBuffer, _ of: Int) {
        guard let channel = buffer.floatChannelData else { return }
        whileActive {
            let from = buffer.format.sampleRate
            guard of == turn else { return }
            let made = from == rate ? nil : converted(channel[0], buffer.frameLength, from)
            // Not converted: not heard.
            guard from == rate || made != nil else { return }
            let now = Mic.now()
            if until != nil {
                until = nil
                let gap = max(0, now - heard - Double(buffer.frameLength) / from)
                samples(context, nil, -2 - Int(gap * 1000), from)
                // The gap as silence: a transcript's times count samples. A minute at most, of a stalled input.
                let quiet = [Float](repeating: 0, count: Int(min(gap, 60) * rate))
                samples(context, quiet, quiet.count, rate)
            }
            heard = now
            if let made, let to = made.floatChannelData {
                samples(context, to[0], Int(made.frameLength), rate)
            } else {
                samples(context, channel[0], Int(buffer.frameLength), rate)
            }
        }
    }

    /// `n` samples at `from` Hz, at `rate`. One converter for each engine: it keeps what lies between buffers.
    private func converted(_ from: UnsafePointer<Float>, _ n: AVAudioFrameCount, _ hz: Double) -> AVAudioPCMBuffer? {
        if converter == nil {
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
        var failed: NSError?
        converter.convert(to: out, error: &failed) { _, status in
            status.pointee = given ? .noDataNow : .haveData
            defer { given = true }
            return given ? nil : into
        }
        return failed == nil && out.frameLength > 0 ? out : nil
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
        mic.stop()
        why?.pointee = failed
        return nil
    }
    rate?.pointee = mic.queue.sync { mic.rate }
    return Unmanaged.passRetained(mic).toOpaque()
}

/// Closes it: no samples after this returns.
@_cdecl("ottospace_mic_stop")
public func ottospace_mic_stop(_ handle: UnsafeMutableRawPointer?) {
    guard let handle else { return }
    Unmanaged<Mic>.fromOpaque(handle).takeRetainedValue().stop()
}
