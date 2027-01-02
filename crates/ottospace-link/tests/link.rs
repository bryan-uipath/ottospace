//! The link end to end, both sides in one test: fixed keys and ephemerals, no socket, no clock.

use ottospace_link::code::PairingCode;
use ottospace_link::frame::{Decoder, MAX_MESSAGE};
use ottospace_link::msg::{Hello, JobId, ToMain, ToWorker, WorkerHello};
use ottospace_link::pairing::{
    MainPairing, Notice, PENDING_MS, PairingWindow, Pin, PinState, Step, WINDOW_MS, WorkerPairing,
};
use ottospace_link::reconnect::{Accept, Dial, Greeted, Greeting, Reconciled, Welcomed};
use ottospace_link::{Error, Keypair, Session};

const MAIN: [u8; 32] = [1; 32];
const WORKER: [u8; 32] = [2; 32];
const OTHER_WORKER: [u8; 32] = [3; 32];

fn code() -> PairingCode {
    PairingCode::from_random([7; 13])
}

fn hello(name: &str) -> WorkerHello {
    WorkerHello {
        name: name.into(),
        os: "windows".into(),
        arch: "x86_64".into(),
        policy: vec!["code: read+write".into()],
    }
}

/// Frame bodies of `wire`, as the shell's decoder gives them.
fn frames(wire: &[u8]) -> Vec<Vec<u8>> {
    Decoder::default().push(wire).unwrap()
}

/// Reads every frame of `wire` into `read`, returning the steps.
fn feed(wire: &[u8], mut read: impl FnMut(&[u8]) -> Result<Step, Error>) -> Result<Vec<Step>, Error> {
    frames(wire).iter().map(|f| read(f)).collect()
}

fn one(wire: &[u8]) -> Vec<u8> {
    let mut f = frames(wire);
    assert_eq!(f.len(), 1);
    f.remove(0)
}

struct Pairing {
    window: PairingWindow,
    main: MainPairing,
    worker: WorkerPairing,
}

/// Runs the handshake and the hellos: both screens show digits. Returns them.
fn handshake(
    window: PairingWindow,
    conn: u64,
    worker_key: [u8; 32],
    code: &PairingCode,
) -> Result<(Pairing, String, String), Error> {
    let mut window = window;
    let mut main = window.accept(conn, &Keypair::from_private(MAIN), [10 + conn as u8; 32], [50; 32], "studio", 0)?;
    let (mut worker, msg1) = WorkerPairing::start(
        &Keypair::from_private(worker_key),
        code,
        [20 + conn as u8; 32],
        [60; 32],
        hello("atlas"),
        0,
    )?;
    let msg2 = main.read(&mut window, &one(&msg1), 0)?.send;
    let wire = worker.read(&one(&msg2), 0)?.send; // message 3, then the request
    let steps = feed(&wire, |f| main.read(&mut window, f, 0))?;
    let nonce = worker.read(&one(&steps[1].send), 0)?.send; // the main's commitment in, the worker's nonce out
    let step = main.read(&mut window, &one(&nonce), 0)?;
    let Some(Notice::Worker { digits: on_main, hello: h }) = step.notice else { panic!("{step:?}") };
    assert_eq!(h.name, "atlas");
    let Some(Notice::Main { digits: on_worker, name }) = worker.read(&one(&step.send), 0)?.notice else { panic!() };
    assert_eq!(name, "studio");
    Ok((Pairing { window, main, worker }, on_main, on_worker))
}

/// Allow, Pair, both commits. Returns each side's pin.
fn confirm(p: &mut Pairing) -> (Pin, Pin) {
    let allow = p.worker.allow(0).unwrap().send;
    assert_eq!(p.main.read(&mut p.window, &one(&allow), 0).unwrap().notice, Some(Notice::Allowed));
    let Step { send, notice: Some(Notice::Commit(main_pin)) } = p.main.pair(&mut p.window, 0).unwrap() else {
        panic!()
    };
    let Some(Notice::Commit(worker_pin)) = p.worker.read(&one(&send), 0).unwrap().notice else { panic!() };
    (main_pin, worker_pin)
}

#[test]
fn happy_path_pairs_and_pins_each_others_keys() {
    let (mut p, on_main, on_worker) = handshake(PairingWindow::open(&code(), 0), 1, WORKER, &code()).unwrap();
    assert_eq!(on_main, on_worker);
    assert_eq!(on_main.len(), 6);
    assert!(!p.window.is_open(0), "the code is held by the candidate");

    let (main_pin, worker_pin) = confirm(&mut p);
    assert_eq!(main_pin.peer, Keypair::from_private(WORKER).public());
    assert_eq!(worker_pin.peer, Keypair::from_private(MAIN).public());
    assert_eq!(main_pin.pairing, worker_pin.pairing);
    assert_eq!(main_pin.state, PinState::Pending);

    let from_main = p.main.committed(&mut p.window).unwrap();
    assert_eq!(from_main.notice, None, "the worker's Paired is not in yet");
    let from_worker = p.worker.committed().unwrap();
    assert_eq!(from_worker.notice, None);
    assert_eq!(p.worker.read(&one(&from_main.send), 0).unwrap().notice, Some(Notice::Paired));
    assert_eq!(p.main.read(&mut p.window, &one(&from_worker.send), 0).unwrap().notice, Some(Notice::Paired));
    assert!(p.window.is_spent(0));
}

#[test]
fn the_main_pairs_only_after_the_worker_allows() {
    let (mut p, ..) = handshake(PairingWindow::open(&code(), 0), 1, WORKER, &code()).unwrap();
    assert_eq!(p.main.pair(&mut p.window, 0), Err(Error::NotYet));
    assert_eq!(p.main.committed(&mut p.window), Err(Error::NotYet));
    confirm(&mut p);
}

#[test]
fn a_wrong_code_fails_at_message_3_and_leaves_the_window_open() {
    let wrong = PairingCode::from_random([8; 13]);
    let mut window = PairingWindow::open(&code(), 0);
    let mut main = window.accept(1, &Keypair::from_private(MAIN), [11; 32], [50; 32], "studio", 0).unwrap();
    let (mut worker, msg1) =
        WorkerPairing::start(&Keypair::from_private(WORKER), &wrong, [21; 32], [60; 32], hello("atlas"), 0).unwrap();
    let msg2 = main.read(&mut window, &one(&msg1), 0).unwrap().send;
    let wire = worker.read(&one(&msg2), 0).unwrap().send;
    assert_eq!(main.read(&mut window, &frames(&wire)[0], 0), Err(Error::Noise));
    assert!(window.is_open(0), "a peer without the code spends nothing");

    // The right worker still pairs in the same window.
    let mut main = window.accept(2, &Keypair::from_private(MAIN), [12; 32], [50; 32], "studio", 0).unwrap();
    let (mut worker, msg1) =
        WorkerPairing::start(&Keypair::from_private(WORKER), &code(), [22; 32], [60; 32], hello("atlas"), 0).unwrap();
    let msg2 = main.read(&mut window, &one(&msg1), 0).unwrap().send;
    let wire = worker.read(&one(&msg2), 0).unwrap().send;
    let steps = feed(&wire, |f| main.read(&mut window, f, 0)).unwrap();
    assert!(!steps[1].send.is_empty(), "the main answers with its commitment");
}

#[test]
fn two_workers_one_code_the_second_is_refused() {
    let mut window = PairingWindow::open(&code(), 0);
    let main_keys = Keypair::from_private(MAIN);
    let mut a = window.accept(1, &main_keys, [11; 32], [50; 32], "studio", 0).unwrap();
    let mut b = window.accept(2, &main_keys, [12; 32], [50; 32], "studio", 0).unwrap();
    let (mut wa, a1) =
        WorkerPairing::start(&Keypair::from_private(WORKER), &code(), [21; 32], [60; 32], hello("atlas"), 0).unwrap();
    let (mut wb, b1) =
        WorkerPairing::start(&Keypair::from_private(OTHER_WORKER), &code(), [22; 32], [60; 32], hello("evil"), 0)
            .unwrap();
    let a2 = a.read(&mut window, &one(&a1), 0).unwrap().send;
    let b2 = b.read(&mut window, &one(&b1), 0).unwrap().send;
    let a3 = wa.read(&one(&a2), 0).unwrap().send;
    let b3 = wb.read(&one(&b2), 0).unwrap().send;
    assert_eq!(a.read(&mut window, &frames(&a3)[0], 0), Ok(Step::default()), "first in holds the code");
    assert_eq!(b.read(&mut window, &frames(&b3)[0], 0), Err(Error::Spent), "the right code, but spent");
    assert_eq!(window.accept(3, &main_keys, [13; 32], [50; 32], "studio", 0).err(), Some(Error::Spent));
    // The held candidate goes on.
    let step = a.read(&mut window, &frames(&a3)[1], 0).unwrap();
    assert!(!step.send.is_empty(), "the main answers with its commitment");
}

#[test]
fn a_rejected_candidate_burns_the_code() {
    // Rejected on the main.
    let (mut p, ..) = handshake(PairingWindow::open(&code(), 0), 1, WORKER, &code()).unwrap();
    let reject = p.main.reject(&mut p.window);
    assert_eq!(p.worker.read(&one(&reject), 0), Err(Error::Rejected));
    assert!(p.window.is_spent(0));
    assert_eq!(
        p.window.accept(2, &Keypair::from_private(MAIN), [12; 32], [50; 32], "studio", 0).err(),
        Some(Error::Spent)
    );

    // Rejected on the worker.
    let (mut p, ..) = handshake(PairingWindow::open(&code(), 0), 1, WORKER, &code()).unwrap();
    let reject = p.worker.reject();
    assert_eq!(p.main.read(&mut p.window, &one(&reject), 0), Err(Error::Rejected));
    assert!(p.window.is_spent(0));
}

#[test]
fn the_window_runs_out() {
    let (mut p, ..) = handshake(PairingWindow::open(&code(), 0), 1, WORKER, &code()).unwrap();
    let allow = p.worker.allow(0).unwrap().send;
    assert_eq!(p.main.read(&mut p.window, &one(&allow), WINDOW_MS), Err(Error::Expired));
    assert!(p.window.is_spent(WINDOW_MS));
}

#[test]
fn a_frame_from_another_pairing_burns_the_code() {
    let (mut p, ..) = handshake(PairingWindow::open(&code(), 0), 1, WORKER, &code()).unwrap();
    let (mut q, ..) = handshake(PairingWindow::open(&code(), 0), 2, WORKER, &code()).unwrap();
    let other = q.worker.allow(0).unwrap().send;
    // `other` is sealed for q's session: p's main cannot open it at all.
    assert_eq!(p.main.read(&mut p.window, &one(&other), 0), Err(Error::Noise));
    assert!(p.window.is_spent(0));
}

#[test]
fn replayed_messages_end_the_connection() {
    // A transport frame read twice.
    let (mut p, ..) = handshake(PairingWindow::open(&code(), 0), 1, WORKER, &code()).unwrap();
    let allow = p.worker.allow(0).unwrap().send;
    p.main.read(&mut p.window, &one(&allow), 0).unwrap();
    assert_eq!(p.main.read(&mut p.window, &one(&allow), 0), Err(Error::Noise));

    // An old message 3 into a new handshake: the main's fresh ephemeral makes it fail, spending nothing.
    let mut window = PairingWindow::open(&code(), 0);
    let mut main = window.accept(1, &Keypair::from_private(MAIN), [11; 32], [50; 32], "studio", 0).unwrap();
    let (mut worker, msg1) =
        WorkerPairing::start(&Keypair::from_private(WORKER), &code(), [21; 32], [60; 32], hello("atlas"), 0).unwrap();
    let msg2 = main.read(&mut window, &one(&msg1), 0).unwrap().send;
    let old3 = frames(&worker.read(&one(&msg2), 0).unwrap().send)[0].clone();
    let mut again = window.accept(2, &Keypair::from_private(MAIN), [99; 32], [50; 32], "studio", 0).unwrap();
    again.read(&mut window, &one(&msg1), 0).unwrap();
    assert_eq!(again.read(&mut window, &old3, 0), Err(Error::Noise));
    assert!(window.is_open(0));
}

#[test]
fn a_handshake_from_another_window_cannot_claim_this_one() {
    let old_code = PairingCode::from_random([8; 13]);
    let mut old = PairingWindow::open(&old_code, 0);
    let mut main = old.accept(1, &Keypair::from_private(MAIN), [11; 32], [50; 32], "studio", 0).unwrap();
    let (mut worker, msg1) =
        WorkerPairing::start(&Keypair::from_private(WORKER), &old_code, [21; 32], [60; 32], hello("atlas"), 0).unwrap();
    let msg2 = main.read(&mut old, &one(&msg1), 0).unwrap().send;
    let msg3 = frames(&worker.read(&one(&msg2), 0).unwrap().send).remove(0);
    old.close();
    let mut new = PairingWindow::open(&code(), 0);
    assert_eq!(main.read(&mut new, &msg3, 0), Err(Error::Spent));
    assert!(new.is_open(0), "the new window is untouched");
}

#[test]
fn rejecting_before_message_3_still_burns_the_code() {
    let mut window = PairingWindow::open(&code(), 0);
    let keys = Keypair::from_private(MAIN);
    let mut a = window.accept(1, &keys, [11; 32], [50; 32], "studio", 0).unwrap();
    let mut b = window.accept(2, &keys, [12; 32], [50; 32], "studio", 0).unwrap();
    let (mut wb, b1) =
        WorkerPairing::start(&Keypair::from_private(WORKER), &code(), [22; 32], [60; 32], hello("atlas"), 0).unwrap();
    let b2 = b.read(&mut window, &one(&b1), 0).unwrap().send;
    assert_eq!(a.reject(&mut window), Vec::<u8>::new());
    let b3 = frames(&wb.read(&one(&b2), 0).unwrap().send).remove(0);
    assert_eq!(b.read(&mut window, &b3, 0), Err(Error::Spent));
}

#[test]
fn a_commit_that_crosses_the_window_end_still_finishes() {
    let (mut p, ..) = handshake(PairingWindow::open(&code(), 0), 1, WORKER, &code()).unwrap();
    confirm(&mut p);
    let from_main = p.main.committed(&mut p.window).unwrap();
    let from_worker = p.worker.committed().unwrap();
    assert_eq!(p.worker.read(&one(&from_main.send), WINDOW_MS + 1).unwrap().notice, Some(Notice::Paired));
    assert_eq!(
        p.main.read(&mut p.window, &one(&from_worker.send), WINDOW_MS + 1).unwrap().notice,
        Some(Notice::Paired)
    );
}

/// The worker's window opens when its code is shown, the main's when it is typed (later): once
/// the worker's user allowed, the main's window decides.
#[test]
fn a_pair_inside_the_mains_window_finishes_past_the_workers() {
    const TYPED: u64 = 40_000;
    let (mut p, ..) = handshake(PairingWindow::open(&code(), TYPED), 1, WORKER, &code()).unwrap();
    let allow = p.worker.allow(110_000).unwrap().send;
    assert_eq!(p.main.read(&mut p.window, &one(&allow), 110_000).unwrap().notice, Some(Notice::Allowed));
    let Step { send, notice: Some(Notice::Commit(_)) } = p.main.pair(&mut p.window, 125_000).unwrap() else { panic!() };
    assert!(matches!(p.worker.read(&one(&send), 125_000).unwrap().notice, Some(Notice::Commit(_))));
}

#[test]
fn the_code_lapses_on_the_worker_too() {
    let (mut p, ..) = handshake(PairingWindow::open(&code(), 0), 1, WORKER, &code()).unwrap();
    assert_eq!(p.worker.allow(WINDOW_MS), Err(Error::Expired));
    assert_eq!(p.worker.allow(0), Err(Error::Closed));
}

fn worker_hello(pin: &Pin) -> Hello {
    Hello {
        full: false,
        access: Default::default(),
        raises: false,
        pairing: pin.pairing,
        pin: pin.state,
        version: 1,
        os: "windows".into(),
        arch: "x86_64".into(),
        runners: vec!["claude".into()],
        aliases: vec!["code".into()],
        apps: vec![],
        policy_rev: 1,
        offline_limit: 0,
    }
}

/// A full pairing; each side's pin, active.
fn paired() -> (Pin, Pin) {
    let (mut p, ..) = handshake(PairingWindow::open(&code(), 0), 1, WORKER, &code()).unwrap();
    let (mut main_pin, mut worker_pin) = confirm(&mut p);
    main_pin.state = PinState::Active;
    worker_pin.state = PinState::Active;
    (main_pin, worker_pin)
}

/// The main reads every frame of the worker's `Hello`.
fn greet(mut greeting: Greeting, wire: &[u8], now: u64, pins: Option<Pin>) -> Result<Greeted, Error> {
    let fs = frames(wire);
    let (last, rest) = fs.split_last().unwrap();
    for f in rest {
        let Greeted::More(g) = greeting.read(f, now, |_| pins.clone())? else { panic!("done early") };
        greeting = g;
    }
    greeting.read(last, now, |_| pins.clone())
}

/// Reconnects with `IK`: the main's view of pins, the worker's pin of the main. Each side's session
/// for jobs, if paired.
fn reconnect_with(
    main_pins: &[Pin],
    worker_key: [u8; 32],
    worker_pin: &Pin,
    hello: &Hello,
    now: u64,
) -> Result<(Option<Session>, Option<Session>, Reconciled), Error> {
    let (dial, msg1) = Dial::start(&Keypair::from_private(worker_key), worker_pin, [31; 32], now)?;
    let accept = Accept::new(&Keypair::from_private(MAIN), [41; 32])?;
    let pin = main_pins.iter().find(|p| p.peer == Keypair::from_private(worker_key).public()).cloned();
    let (greeting, msg2) = accept.read(&one(&msg1), now, |k| main_pins.iter().find(|p| p.peer == *k).cloned())?;
    let (dialed, wire) = dial.finish(&one(&msg2), hello)?;
    let Greeted::Done { reconciled, send, session: main, .. } = greet(greeting, &wire, now, pin)? else { panic!() };
    let worker = match dialed.read(&one(&send), worker_pin, now)? {
        Welcomed::Paired(s) => Some(s),
        Welcomed::RePair => None,
        Welcomed::More(_) => panic!("Welcome is one frame"),
    };
    Ok((main, worker, reconciled))
}

fn reconnect(
    main_pins: &[Pin],
    worker_key: [u8; 32],
    worker_pin: &Pin,
) -> Result<(Option<Session>, Option<Session>, Reconciled), Error> {
    reconnect_with(main_pins, worker_key, worker_pin, &worker_hello(worker_pin), 0)
}

#[test]
fn ik_reconnects_with_pinned_keys_and_carries_jobs() {
    let (main_pin, worker_pin) = paired();
    let (Some(mut main), Some(mut worker), r) = reconnect(&[main_pin], WORKER, &worker_pin).unwrap() else { panic!() };
    assert_eq!(r, Reconciled::Active);
    let start = ToWorker::Start {
        job: JobId("j1".into()),
        runner: "claude".into(),
        model: None,
        alias: "code".into(),
        mode: None,
        prompt: "build the installer".into(),
        policy_rev: 1,
        effort: None,
        told: None,
        work: None,
        own: None,
    };
    let wire = main.seal(&start).unwrap();
    assert_eq!(worker.open::<ToWorker>(&one(&wire)), Ok(Some(start)));
    let wire = worker.seal(&ToMain::Accepted { job: JobId("j1".into()) }).unwrap();
    assert_eq!(main.open::<ToMain>(&one(&wire)), Ok(Some(ToMain::Accepted { job: JobId("j1".into()) })));
}

#[test]
fn a_hello_larger_than_one_frame_is_read_whole() {
    let (main_pin, worker_pin) = paired();
    let mut hello = worker_hello(&worker_pin);
    hello.apps = (0..5_000).map(|i| format!("Some Application {i}")).collect();
    let (main, worker, r) = reconnect_with(&[main_pin], WORKER, &worker_pin, &hello, 0).unwrap();
    assert_eq!((main.is_some(), worker.is_some(), r), (true, true, Reconciled::Active));
}

#[test]
fn ik_from_an_unknown_key_is_ended_before_any_reply() {
    let (main_pin, worker_pin) = paired();
    assert_eq!(reconnect(&[main_pin], OTHER_WORKER, &worker_pin).err(), Some(Error::UnknownPeer));
    // A worker that pinned another main's key cannot finish either.
    let wrong_main = Pin { peer: Keypair::from_private([9; 32]).public(), ..worker_pin };
    let (main_pin, _) = paired();
    assert_eq!(reconnect(&[main_pin], WORKER, &wrong_main).err(), Some(Error::Noise));
}

#[test]
fn ik_message_1_replayed_gets_a_reply_but_no_session() {
    let (main_pin, worker_pin) = paired();
    let (dial, msg1) = Dial::start(&Keypair::from_private(WORKER), &worker_pin, [31; 32], 0).unwrap();
    let pins = |k: &[u8; 32]| (main_pin.peer == *k).then(|| main_pin.clone());
    let (first, msg2) =
        Accept::new(&Keypair::from_private(MAIN), [41; 32]).unwrap().read(&one(&msg1), 0, pins).unwrap();
    let (_, hello) = dial.finish(&one(&msg2), &worker_hello(&worker_pin)).unwrap();
    assert!(matches!(greet(first, &hello, 0, Some(main_pin.clone())), Ok(Greeted::Done { .. })));
    // The attacker replays message 1 and then the worker's Hello: the main's new ephemeral
    // makes other keys, so the Hello fails and nothing is acted on.
    let (replayed, _) =
        Accept::new(&Keypair::from_private(MAIN), [42; 32]).unwrap().read(&one(&msg1), 0, pins).unwrap();
    assert_eq!(greet(replayed, &hello, 0, Some(main_pin.clone())).err(), Some(Error::Noise));
}

/// A pin removed on the main while the worker's `Hello` is on its way: no session.
#[test]
fn a_pin_removed_before_the_hello_gets_no_session() {
    let (main_pin, worker_pin) = paired();
    let (dial, msg1) = Dial::start(&Keypair::from_private(WORKER), &worker_pin, [31; 32], 0).unwrap();
    let (greeting, msg2) = Accept::new(&Keypair::from_private(MAIN), [41; 32])
        .unwrap()
        .read(&one(&msg1), 0, |_| Some(main_pin.clone()))
        .unwrap();
    let (_, hello) = dial.finish(&one(&msg2), &worker_hello(&worker_pin)).unwrap();
    assert_eq!(greet(greeting, &hello, 0, None).err(), Some(Error::UnknownPeer));
}

#[test]
fn an_interrupted_commit_is_reconciled_or_forces_pairing_again() {
    // Both pins written, the Paired messages lost: one or both still pending.
    let (mut p, ..) = handshake(PairingWindow::open(&code(), 0), 1, WORKER, &code()).unwrap();
    let (main_pin, worker_pin) = confirm(&mut p);
    let (main, worker, r) = reconnect(std::slice::from_ref(&main_pin), WORKER, &worker_pin).unwrap();
    assert_eq!((main.is_some(), worker.is_some(), r), (true, true, Reconciled::Activate));
    let active = Pin { state: PinState::Active, ..main_pin.clone() };
    let (.., r) = reconnect(&[active], WORKER, &worker_pin).unwrap();
    assert_eq!(r, Reconciled::Activate);

    // The main never wrote its pin: the worker's key is unknown, which looks like a network
    // fault to the worker. So a pending pin lapses on each side.
    assert_eq!(reconnect(&[], WORKER, &worker_pin).err(), Some(Error::UnknownPeer));
    assert!(!worker_pin.lapsed(PENDING_MS - 1));
    assert!(worker_pin.lapsed(PENDING_MS));
    let keys = Keypair::from_private(WORKER);
    assert_eq!(Dial::start(&keys, &worker_pin, [31; 32], PENDING_MS).err(), Some(Error::Expired));
    let (_, msg1) = Dial::start(&keys, &worker_pin, [31; 32], 0).unwrap();
    let accept = Accept::new(&Keypair::from_private(MAIN), [41; 32]).unwrap();
    let pending = main_pin.clone();
    assert_eq!(accept.read(&one(&msg1), PENDING_MS, |_| Some(pending.clone())).err(), Some(Error::UnknownPeer));
    assert!(!Pin { state: PinState::Active, ..main_pin.clone() }.lapsed(u64::MAX), "an active pin never lapses");

    // A pending pin that lapses between the handshake and the Hello: no session for jobs.
    let (dial, msg1) = Dial::start(&keys, &worker_pin, [31; 32], PENDING_MS - 1).unwrap();
    let pins = |_: &[u8; 32]| Some(main_pin.clone());
    let (greeting, msg2) =
        Accept::new(&Keypair::from_private(MAIN), [41; 32]).unwrap().read(&one(&msg1), PENDING_MS - 1, pins).unwrap();
    let (dialed, hello) = dial.finish(&one(&msg2), &worker_hello(&worker_pin)).unwrap();
    let Ok(Greeted::Done { reconciled, send, session, .. }) =
        greet(greeting, &hello, PENDING_MS, Some(main_pin.clone()))
    else {
        panic!()
    };
    assert_eq!((reconciled, session.is_none()), (Reconciled::RePair, true));
    assert!(matches!(dialed.read(&one(&send), &worker_pin, PENDING_MS), Ok(Welcomed::RePair)));

    // The main kept a pin of another pairing with the same keys: both discard.
    let stale = Pin { pairing: [5; 32], ..main_pin };
    let (main, worker, r) = reconnect(&[stale], WORKER, &worker_pin).unwrap();
    assert_eq!((main.is_none(), worker.is_none(), r), (true, true, Reconciled::RePair));
}

#[test]
fn malformed_and_oversized_messages_end_the_session() {
    let (main_pin, worker_pin) = paired();
    let (Some(mut main), Some(mut worker), _) =
        reconnect(std::slice::from_ref(&main_pin), WORKER, &worker_pin).unwrap()
    else {
        panic!()
    };

    // A message over 4 MB is refused before it is sent.
    let big = ToMain::Artifacts {
        job: JobId("j".into()),
        verdict: String::new(),
        report: "x".repeat(MAX_MESSAGE),
        notes: String::new(),
    };
    assert_eq!(worker.seal(&big).err(), Some(Error::TooLarge));

    // A large message goes as parts and comes back whole.
    let report = "y".repeat(200_000);
    let parts = ToMain::Artifacts { job: JobId("j".into()), verdict: "ok".into(), report, notes: String::new() };
    let wire = worker.seal(&parts).unwrap();
    let fs = frames(&wire);
    assert_eq!(fs.len(), 4);
    for f in &fs[..3] {
        assert_eq!(main.open::<ToMain>(f), Ok(None));
    }
    assert_eq!(main.open::<ToMain>(&fs[3]), Ok(Some(parts)));

    // An altered frame ends the session; it stays ended.
    let mut wire = frames(&worker.seal(&ToMain::Accepted { job: JobId("j".into()) }).unwrap()).remove(0);
    wire[3] ^= 1;
    assert_eq!(main.open::<ToMain>(&wire), Err(Error::Noise));
    assert_eq!(main.open::<ToMain>(&wire), Err(Error::Closed));

    // Not a message of this protocol: ended.
    let (Some(mut main), Some(mut worker), _) =
        reconnect(std::slice::from_ref(&main_pin), WORKER, &worker_pin).unwrap()
    else {
        panic!()
    };
    let wire = worker.seal(&serde_json::json!({"t": "launch_missiles"})).unwrap();
    assert_eq!(main.open::<ToMain>(&one(&wire)), Err(Error::Malformed));
}

#[test]
fn handshake_messages_never_exceed_the_pre_handshake_budget() {
    let mut window = PairingWindow::open(&code(), 0);
    let mut main = window.accept(1, &Keypair::from_private(MAIN), [11; 32], [50; 32], "studio", 0).unwrap();
    let (mut worker, msg1) =
        WorkerPairing::start(&Keypair::from_private(WORKER), &code(), [21; 32], [60; 32], hello("atlas"), 0).unwrap();
    let msg2 = main.read(&mut window, &one(&msg1), 0).unwrap().send;
    let msg3 = frames(&worker.read(&one(&msg2), 0).unwrap().send)[0].len() + 2;
    let limits = ottospace_link::limits::Limits::default();
    assert!(msg1.len() + msg3 <= limits.handshake_bytes);
}

/// An older worker's `Vitals` without `disk`, `ram` or `cores` reads as not read.
#[test]
fn an_older_workers_vitals_read_as_unknown() {
    let old = r#"{"t":"vitals","cpu":5,"memory":40,"on_battery":false,"locked":false,"jobs":[]}"#;
    let Ok(ToMain::Vitals(v)) = serde_json::from_str::<ToMain>(old) else { panic!("an older worker's vitals") };
    assert_eq!((v.cpu, v.disk, v.ram, v.cores), (5, (0, 0), (0, 0), vec![]));
}
