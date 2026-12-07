# Remote devices, slice 0: the checks before any listener (2026-12-07)

Status: none run. Seven questions [plan.md](plan.md) rests on, each with how to find out, what
passing means and what changes if it fails. No listener, no pairing and no change to ottospace
is made here: each check is a throwaway program or test, on a personal Mac and a personal
headset (plan.md's scope). Write each result under its check, with the date, the macOS or
headset version and the command or code that gave it. A check whose setup did not work (no
second machine, no baseline connection) is not run, never passed or failed.

## On the Mac

### 1. The Wi-Fi's name

- **Question.** Can ottospace read the name (SSID) of the Wi-Fi it is on, what does macOS ask
  of the user for it, and does the grant outlive an update?
- **How.** A small program in an app bundle signed as ottospace's builds are (ad hoc), with a
  location usage description. It asks Core Location for authorization, then prints the
  authorization status, whether the interface is associated, and CoreWLAN's SSID. Run it in
  three states: joined and denied, joined and granted, granted and off Wi-Fi. Then build it
  again (a new ad hoc signature) and run it once more. Run it also as a bare binary, as
  `osi --lite` installs.
- **Passes if** the name is read once granted, the three states give three different answers
  (the SSID is nil in two of them: the status and the association tell them apart), and the
  grant holds for the rebuilt bundle.
- **If it fails.** No name, no trusted network: plan.md §1 approves a network by its name, its
  security and its gateway together, and two networks of one router can share a gateway. The
  listener then cannot open; a weaker rule is a decision for the user, not a fallback. A grant
  lost on each update: the Devices tool must say why it closed and how to grant again. No
  grant for the bare binary: remote devices need the app bundle.

### 2. The security type and the Wi-Fi gateway's hardware address

- **Question.** Are both readable with no permission at all: which security the network has,
  and the hardware address of the gateway on the Wi-Fi interface?
- **How.** With Location Services denied (`tccutil reset Location <bundle id>`), not after
  check 1's grant.
  - Security: CoreWLAN's `CWSecurity` value. Record it for each network at hand, and for an
    open one and an Enhanced Open (OWE) one if possible. Trusted: WPA2 Personal, WPA3 Personal
    and their transition mode. Never: none, WEP, OWE, unknown. Enterprise: record it; plan.md
    does not decide it.
  - Gateway: the IPv4 route and its neighbour entry, both asked of the Wi-Fi interface, not the
    system's default route (what `route -n get -ifscope <if> default` and `arp -n -i <if>
    <gateway>` print), read by a call, not by running them. Run it with a cable plugged in and
    preferred, and just after joining with no traffic yet.
  - On a mesh network if one is at hand: move between nodes; the gateway's address should stay
    while the access point's (BSSID) changes.
- **Passes if** both are read with Location denied; with a cable preferred the address is still
  the Wi-Fi router's; an entry not yet there is told apart from an address (and one packet to
  the gateway fills it); the gateway's address is the same on every node.
- **If it fails.** No gateway address: the test falls back to the access point's, which changes
  on a mesh, so the listener would close on every move or the user would approve each node.
  Security readable only with Location: it joins check 1's grant. Not readable: no network can
  be proved protected and none is trusted.

### 3. Bound to the interface

- **Question.** Does a socket bound to the Wi-Fi interface (`IP_BOUND_IF`) refuse a peer that
  comes in by another interface, where one bound only to the Wi-Fi's address does not, and
  still serve the Wi-Fi's own peers?
- **How.** Needs a second machine on a second network of the Mac's (a cable, or a VM bridged
  to another interface), with a host route to the Mac's Wi-Fi address, and a third device on
  the Wi-Fi. A listener on the Wi-Fi's address, bound to the address alone, then to the
  interface too. In each mode connect from the Wi-Fi device and from the second machine, and
  note which interface the attempt arrived on. Then:
  - from the Mac itself (it arrives on `lo0`);
  - the allow or drop decision for a peer outside the Wi-Fi's subnet and for the Mac's own
    address, made from `accept`'s peer address and the interface's address and netmask;
  - Wi-Fi off, and a change of network, with a connection open: when does the program learn,
    and can it close the connection then;
  - the macOS firewall on: the prompt, and whether it asks again for a rebuilt bundle.
- **Passes if** the Wi-Fi device connects in both modes; the second machine connects to the
  address-only listener (the hole) and not to the interface-bound one; the Mac's own
  connection is refused; the program hears of the network change and closes the connection
  itself. A second machine that cannot reach the address-only listener: not run.
- **If it fails.** "Nothing reachable from another network" does not hold as written: plan.md
  §1 then needs another way (a packet filter rule, or refusing to listen while a second
  interface is up). A firewall prompt on every update: the Devices tool says so when it opens
  the listener.

### 4. Speech from pushed 16 kHz sound

The shim already takes pushed sound: `Recogniser::new(locale, rate, …)` and `feed(&[f32])`
(`ottospace-mac/src/speech.rs`), converted to the analyser's format in
`swift/listen/Sources/Listen.swift`; dictation feeds it so. What is not known is whether the
device's format is good enough.

- **Question.** Does 16 kHz mono signed 16-bit PCM, in pieces of 20 to 100 ms, give words as
  good and as quick as the microphone's?
- **How.** A recording with a known transcript, at the microphone's rate and resampled to
  16 kHz 16-bit. Feed each through `feed` (the 16-bit one as bytes, converted to `f32` first),
  in such pieces, at the speed it was spoken; then drop the recogniser. Compare both with the
  transcript. Note the delay from a piece going in to its words coming out.
- **Passes if** the 16 kHz words are about as right as the full-rate ones, arrive as they are
  spoken (volatile, then settled), and the last words arrive before `Heard::Finished`.
- **If it fails.** plan.md §7's format changes (24 or 48 kHz); the shim does not.

## On the headset

These need an app installed on the Quest, and they decide what it is built with (vr-app.md's
open point 1). Record results by toolkit: checks 5 to 7 must pass in one toolkit, in one app.
A check that fails in the likeliest toolkit is tried in the next before it is called failed.

### 5. A Noise library, over the real carrier, with a kept key

- **Question.** Is there a maintained Noise library for the toolkit, with 25519, ChaChaPoly and
  BLAKE2s and the patterns `IKpsk2` and `IK`, that works from the headset over `ws://` with a
  key that survives a restart?
- **How.** A small Rust program using `snow` behind a WebSocket on the Mac; the app on the
  headset connects to `ws://<the Mac's address>` (note the cleartext setting the manifest
  needs). The pre-shared key is 32 bytes, the ones check 6 decoded.
  - `IKpsk2`, then messages both ways. Both sides' handshake hashes are equal (plan.md §2's
    four digits come from it).
  - A wrong pre-shared key: the Mac's side finishes the handshake and fails on the first
    transport message (plan.md §2, step 3).
  - Sizes: 65,519 bytes of plaintext pass as 65,535 on the wire; 65,520 are refused by the
    sender; a hand-made message of 65,536 bytes is refused by each receiver before decrypting.
  - The device's key: made once, kept by the platform's key store. Quit the app, start it,
    and complete `IK` with the same key. Note whether the library needs the raw private key
    (Android's key store gives none out: the key is then kept in a file wrapped by a key
    store key).
- **Passes if** all four hold from the installed app.
- **If it fails.** Another toolkit, or the handshake written over a general cryptography
  library the toolkit does have: more code to review, and a reason to look again at TLS with
  pinned keys (plan.md's Options). A raw key needed: vr-app.md's "never in a file" becomes
  "only wrapped by a key store key".

### 6. Reading a QR code

- **Question.** Can an app read the headset's cameras and decode a QR code shown on a Mac's
  screen, and what permission does the user give for it?
- **How.** Show a QR code of plan.md §2's content (an address, a 32-byte key, a 32-byte
  secret) on the Mac. From a fresh install: note the permission prompt, refuse it, then grant
  it through the app. Decode at arm's length and at desk distance, and in a dim room. Compare
  the decoded bytes with those shown, and hand them to check 5.
- **Passes if** it decodes within a few seconds at desk distance, every byte right, and a
  refusal can be recovered from in the app.
- **If it fails.** Pairing needs the path plan.md leaves undesigned (open decision 4): the
  address typed on the headset and an exchange that binds both keys from a short code.

### 7. A microphone stream

- **Question.** Can the app capture sound while a control is held and hand it on, as it is
  captured, in the format plan.md §7 sends?
- **How.** Hold a controller button or a pinch, speak, release. Log each piece as it is handed
  on, with its time, size and format after any conversion; write them to a file and play it
  back. Note the permission prompt, the rates on offer, the delay from the press to the first
  piece, and that the microphone itself is closed on release.
- **Passes if** pieces are handed on during the hold, each 16 kHz mono signed 16-bit
  little-endian PCM of 320 to 1,600 samples; the file is clear speech; nothing is captured
  after release.
- **If it fails.** No speech from the headset (plan.md §7). The rest stands, slice 4's tasks
  started from words typed on the headset's keyboard.

## After

- All seven pass: slice 1 starts as plan.md has it.
- One fails: plan.md is changed first, then slice 1.
- What the checks leave behind: this file's results. The throwaway programs are not kept in the
  repository.
