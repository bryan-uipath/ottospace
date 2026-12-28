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

/// Up to 10 s for `done`, looked at on the mic's queue.
func wait(_ mic: Mic, _ done: () -> Bool) {
    let end = Mic.now() + 60
    while !mic.queue.sync(execute: done) && Mic.now() < end { Thread.sleep(forTimeInterval: 0.01) }
}

/// Opens `fails` times in vain, then works.
final class Fake: Mic {
    var fails = 0
    /// When it was opened, each time.
    var opens: [Double] = []
    var begins: Int { opens.count }
    override func begin() -> Int32 {
        opens.append(Mic.now())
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
// A slow machine has its time here: giving up is tested below.
mic.until = Mic.now() + 60
let first = mic.turn
mic.queue.sync { mic.reopen(first); mic.reopen(first) }
wait(mic) { mic.begins >= 6 }
// Time for a seventh try, were it early: the sixth has `silentFor` to be heard. A second chain's come at once.
Thread.sleep(forTimeInterval: 0.5)
let opens = mic.queue.sync { mic.opens }
// Each a whole wait after the last, however slow the machine.
let waits = zip(opens.dropFirst(), opens.dropFirst(2)).map { $1 - $0 }
let least = waits.indices.map { $0 < 4 ? Mic.retryEvery : Mic.silentFor }
check(opens.count >= 6 && zip(waits, least).allSatisfy { $0 >= $1 - 0.005 }, "one chain of tries: \(waits)")
tone(44100, 0.1, mic, turn: first)
check(got.count == before && notes.isEmpty, "the old engine's late buffer is dropped")
let heard = mic.heard
let silent = Mic.now() - heard
tone(16000, 1, mic)
let latest = Mic.now() - heard
let gap = got[before...].prefix { $0 == 0 }.count
check(notes.count == 1 && notes[0] < -500, "heard again once, after its ms: \(notes)")
check((silent - 0.3...latest + 0.3).contains(Double(gap) / 44100), "the gap is silence: \(Double(gap) / 44100) s")
let after = got[(before + gap)...]
check(abs(Double(after.count) / 44100 - 1) < 0.1, "a second stays a second")
check(abs(pitch(after) - 440) < 5, "its pitch: \(pitch(after)) Hz")
let begins = mic.queue.sync { mic.begins }
Thread.sleep(forTimeInterval: 1.2)
check(mic.queue.sync { mic.begins } == begins, "heard: not opened again")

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
check(mic.queue.sync { mic.until ?? .infinity } <= Mic.now() + Mic.giveUp, "gives up in time")
wait(mic) { !mic.active }
Thread.sleep(forTimeInterval: 0.3)
check(notes == [-1] && !mic.active, "given up once: \(notes)")
check(mic.begins > 2, "opened again while silent: \(mic.begins)")
