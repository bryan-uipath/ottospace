# Remote devices, slice 0: the checks before any listener (2026-12-07)

Status: none run. Seven questions [plan.md](plan.md) rests on, each with how to find out, what
passing means and what changes if it fails. No listener, no pairing and no change to ottospace
is made here: each check is a throwaway program or test, on a personal Mac and a personal
headset (plan.md's scope). Write each result under its check, with the date, the macOS or
headset version and the command or code that gave it.

## On the Mac

### 1. The Wi-Fi's name

- **Question.** Can ottospace read the name (SSID) of the Wi-Fi it is on, and what does macOS
  ask of the user for it?
- **How.** A small program that asks CoreWLAN for the interface's SSID, run from an app bundle
  signed as ottospace's dev build is. Run it before and after granting Location Services.
  Note the prompt's words, and what the call gives without the permission.
- **Passes if** the name is read once Location Services is granted, and the app can tell "not
  permitted" from "not on Wi-Fi".
- **If it fails.** The trusted-network test (plan.md §1) loses its name: it would rest on the
  security type and the gateway's address alone, and the Devices tool could not say which
  network it is listening on.

### 2. The security type and the gateway's hardware address

- **Question.** Are both readable with no further permission: that the network is WPA2 or WPA3,
  and the hardware address of the default gateway?
- **How.** The security type from CoreWLAN. The gateway: the default route's address, then its
  entry in the neighbour table (what `arp -n <gateway>` prints), read by a call, not by running
  `arp`. Try it on a mesh network if one is at hand: move between nodes and see that the
  gateway's address stays while the access point's (BSSID) changes.
- **Passes if** both are read without a prompt, and the gateway's address is the same on every
  node of one network.
- **If it fails.** Without the gateway's address the test falls back to the access point's,
  which changes on a mesh: the listener would close on every move between nodes, or the user
  would approve each node. Without the security type an open network cannot be told apart, and
  the test must refuse to trust any network it cannot prove is protected.

### 3. Bound to the interface

- **Question.** Does a socket bound to the Wi-Fi interface (`IP_BOUND_IF`) refuse a peer that
  comes in by another interface, where one bound only to the Wi-Fi's address does not?
- **How.** A listener on the Wi-Fi's address, first bound to the address alone, then to the
  interface too. With a second network up (a cable, a phone's hotspot over USB), connect from a
  machine on that second network to the Wi-Fi address, with a route added on that machine.
  Check also: a peer outside the Wi-Fi's subnet, a peer with the Mac's own address, and what
  an accepted connection does when the Wi-Fi drops.
- **Passes if** the address-only listener is reached from the second network (the hole the
  review named) and the interface-bound one is not; and the subnet and own-address tests can be
  made from what `accept` gives.
- **If it fails.** "Nothing reachable from another network" does not hold as written: plan.md
  §1 then needs another way (a packet filter rule, or refusing to listen while a second
  interface is up).

### 4. The speech shim takes pushed sound

- **Question.** Can `ottospace-mac`'s speech shim (`speech.rs`, `swift/listen`) recognise sound
  handed to it as buffers, 16 kHz mono 16-bit PCM in pieces of 20 to 100 ms, not only the
  microphone's and an app's from ScreenCaptureKit?
- **How.** Read how the shim feeds `SpeechAnalyzer` today. Feed it a recorded file cut into
  such pieces, at the speed it was spoken. Compare the words with the same file played to the
  microphone path. Note the delay from a piece going in to its words coming out, and whether
  the rate must be converted first.
- **Passes if** the words match the microphone path's closely and arrive as they are spoken
  (volatile, then settled).
- **If it fails.** Speech (plan.md §7, slice 4) waits on a new input path in the shim.

## On the headset

These need code running on the Quest, and they decide what the app is built with (vr-app.md's
open point 1). Try the toolkit that looks most likely first; a check that fails there is tried
on the next before it is called failed.

### 5. A Noise library

- **Question.** Is there a maintained Noise library for the toolkit, with 25519, ChaChaPoly and
  BLAKE2s, and the patterns `IKpsk2` and `IK`?
- **How.** A test on the headset (or its toolkit on a desktop first) that completes both
  handshakes against a small Rust program using `snow`, then sends messages both ways,
  including one of 65,535 bytes and one a byte too long.
- **Passes if** both handshakes complete against `snow`, messages pass both ways, and the
  oversized one is refused.
- **If it fails.** Another toolkit, or the handshake written over a general cryptography
  library that the toolkit does have: more code to review, and a reason to look again at TLS
  with pinned keys (plan.md's Options).

### 6. Reading a QR code

- **Question.** Can an app read the headset's cameras and decode a QR code shown on a Mac's
  screen, and what permission does the user give for it?
- **How.** Show a QR code of the size and content plan.md §2 needs (an address, a 32-byte key,
  a 16-byte secret) on the Mac. Decode it in the app at arm's length and at desk distance.
  Note the permission prompt, the time to a decode, and whether it works in a dim room.
- **Passes if** it decodes within a few seconds at desk distance.
- **If it fails.** Pairing needs the path plan.md leaves undesigned (open decision 4): the
  address typed on the headset and an exchange that binds both keys from a short code.

### 7. A microphone stream

- **Question.** Can the app capture raw sound while a control is held, as 16 kHz mono PCM (or
  a rate it can convert), and hand it on in pieces of 20 to 100 ms?
- **How.** Hold a controller button or a pinch, record, release; write the pieces to a file and
  play it back. Note the permission prompt, the rates on offer, the delay from the press to
  the first piece, and that nothing is captured after release.
- **Passes if** the played-back file is clear speech and capture starts and stops with the
  control.
- **If it fails.** No speech from the headset: slices 2, 3 and 5 still stand, with words typed
  on the headset's keyboard.

## After

- All seven pass: slice 1 starts as plan.md has it.
- One fails: its "if it fails" line says what in plan.md changes; that change is made in
  plan.md before slice 1.
- What the checks leave behind: this file's results. The throwaway programs are not kept in the
  repository.
