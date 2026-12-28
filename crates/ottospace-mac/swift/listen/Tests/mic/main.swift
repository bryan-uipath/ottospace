// The microphone's restarts, with a made-up engine and tone: no microphone is opened. Built with
// `Sources/Mic.swift` and run by `mic.rs`'s test; exits 1 at the first check that fails.

import AVFoundation

var got: [Float] = []
var notes: [Int] = []
let taken: MicSamples = { _, samples, n, _ in
    if n < 0 { notes.append(n) } else { got += UnsafeBufferPointer(start: samples, count: n) }
}

func check(_ ok: Bool, _ what: String) {
    print(ok ? "ok" : "FAILED", what)
    if !ok { exit(1) }
}

/// Opens `fails` times in vain, then works.
final class Fake: Mic {
    var fails = 0
    var begins = 0
    override func begin() -> Int32 {
        begins += 1
        if rate == 0 { rate = 44100 }
        fails -= 1
        return fails >= 0 ? 3 : 0
    }
}

func opened() -> Fake {
    let mic = Fake(taken, nil)
    (got, notes) = ([], [])
    _ = mic.queue.sync { mic.begin() }
    return mic
}

func change(_ mic: Fake) { mic.queue.sync { mic.reopen(mic.turn) } }

/// `secs` of 440 Hz at `hz`, from engine `turn`.
func tone(_ hz: Double, _ secs: Double, _ mic: Fake, turn: Int? = nil) {
    let format = AVAudioFormat(standardFormatWithSampleRate: hz, channels: 1)!
    for at in stride(from: 0, to: Int(hz * secs), by: 1024) {
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 1024)!
        buffer.frameLength = 1024
        for i in 0..<1024 { buffer.floatChannelData![0][i] = Float(sin(2 * .pi * 440 * Double(at + i) / hz)) }
        mic.hear(buffer, turn ?? mic.turn)
    }
}

func pitch(_ samples: ArraySlice<Float>) -> Double {
    let rises = zip(samples, samples.dropFirst()).filter { $0 < 0 && $1 >= 0 }.count
    return Double(rises) / (Double(samples.count) / 44100)
}

// Two changes at once, four tries in vain, then 16 kHz: one restart, the gap silent, the pitch kept.
var mic = opened()
tone(44100, 1, mic)
let before = got.count
mic.fails = 4
let first = mic.turn
mic.queue.sync { mic.reopen(first); mic.reopen(first) }
// As long as a slow Mac's timers take; a second chain would open one more by then.
for _ in 0..<500 where mic.queue.sync(execute: { mic.begins < 6 }) { Thread.sleep(forTimeInterval: 0.01) }
Thread.sleep(forTimeInterval: 0.2)
mic.queue.sync {}
check(mic.begins == 6, "one chain of tries: \(mic.begins)")
tone(44100, 0.1, mic, turn: first)
check(got.count == before && notes.isEmpty, "the old engine's late buffer is dropped")
tone(16000, 1, mic)
let gap = got[before...].prefix { $0 == 0 }.count
check(notes.count == 1 && notes[0] < -500, "heard again once, after its ms: \(notes)")
check(abs(Double(gap) / 44100 + Double(notes[0] + 2) / 1000) < 0.05, "the gap is silence: \(Double(gap) / 44100) s")
let after = got[(before + gap)...]
check(abs(Double(after.count) / 44100 - 1) < 0.1, "a second stays a second")
check(abs(pitch(after) - 440) < 5, "its pitch: \(pitch(after)) Hz")
let begins = mic.begins
Thread.sleep(forTimeInterval: 1.2)
check(mic.begins == begins, "heard: not opened again")

// Stopped mid-try: nothing after.
mic = opened()
mic.fails = 1000
change(mic)
mic.stop()
let tries = mic.begins
Thread.sleep(forTimeInterval: 0.3)
tone(16000, 0.1, mic)
check(notes.isEmpty && got.isEmpty && mic.begins == tries, "nothing after the stop")

// It starts but says nothing: tried again, then given up, once. An input silent long before its change is tried too.
mic = opened()
mic.heard -= 60
change(mic)
check(notes.isEmpty && mic.begins == 2, "tried at least once")
Thread.sleep(forTimeInterval: Mic.giveUp + 0.5)
for _ in 0..<500 where mic.queue.sync(execute: { mic.active }) { Thread.sleep(forTimeInterval: 0.01) }
check(notes == [-1] && !mic.active, "given up once: \(notes)")
check(mic.begins > 3, "opened again while silent: \(mic.begins)")
