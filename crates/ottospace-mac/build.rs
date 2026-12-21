use std::env;
use std::fs;
use std::process::Command;

// screencapturekit's Swift bridge needs the system Swift runtime; its own rpath doesn't reach the
// examples or the unit tests.
//
// The recogniser's shim (`swift/listen`, `speech.rs`), built here as the `screencapturekit` crate
// builds its bridge: `swift build` into OUT_DIR, linked static. With an SDK of 26 or later it is
// built with `OTTOSPACE_SPEECH_SDK`; with an older one it is a stub that says "unavailable". The
// binary still launches on macOS 15: Speech.framework is there (SFSpeechRecognizer), and the
// macOS 26 symbols are weak because every call is behind `#available`.
fn main() {
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    println!("cargo:rerun-if-changed=swift/listen");
    println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");
    println!("cargo:rerun-if-env-changed=SDKROOT");
    let sdk = Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-version"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8_lossy(&out.stdout).trim().split('.').next()?.parse::<u32>().ok());
    let speech = sdk.is_some_and(|major| major >= 26);
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x86_64",
        _ => "arm64",
    };
    let out = env::var("OUT_DIR").expect("OUT_DIR");
    let scratch = format!("{out}/listen-{arch}-{}", if speech { "speech" } else { "stub" });
    let triple = format!("{arch}-apple-macosx15.0");
    // Built from a copy: SwiftPM rewrites a package's `Package.resolved`, never the tree's.
    let package = format!("{out}/listen-package");
    let _ = fs::remove_dir_all(&package);
    copy("swift/listen".as_ref(), package.as_ref());
    let mut args = vec!["build", "-c", "release", "--triple", &triple, "--package-path", &package];
    args.extend(["--scratch-path", &scratch]);
    // Swift 6.2 reads `Package@swift-6.2.swift`, with FluidAudio: at the revision `Package.resolved`
    // pins, or the build fails (a moved tag, a missing or stale lock). Older: no dependency.
    if swift_6_2() {
        args.push("--force-resolved-versions");
    }
    // The scratch folder's module cache records its path and fails once moved (a target folder
    // copied elsewhere: "missing required module 'SwiftShims'"). Built at another path: start again.
    let stamp = format!("{scratch}.path");
    if fs::read_to_string(&stamp).ok().as_deref() != Some(scratch.as_str()) {
        let _ = fs::remove_dir_all(&scratch);
    }
    if speech {
        args.extend(["-Xswiftc", "-DOTTOSPACE_SPEECH_SDK"]);
    }
    let built = Command::new("swift").args(&args).output().expect("swift build of swift/listen");
    assert!(
        built.status.success(),
        "swift build of swift/listen failed:\n{}\n{}",
        String::from_utf8_lossy(&built.stdout),
        String::from_utf8_lossy(&built.stderr)
    );
    fs::write(&stamp, &scratch).expect("write the scratch stamp");
    let bin = Command::new("swift").args(&args).arg("--show-bin-path").output().expect("swift --show-bin-path");
    let bin = String::from_utf8_lossy(&bin.stdout).trim().to_string();
    // Keep only the archive (~9 MB); the scratch folder (~900 MB: FluidAudio's clone, binary
    // artifacts) stays in every build folder otherwise. Its autolinks are system libraries only.
    let lib = format!("{out}/listen-lib");
    fs::create_dir_all(&lib).expect("the archive's folder");
    fs::rename(format!("{bin}/libOttospaceListen.a"), format!("{lib}/libOttospaceListen.a"))
        .expect("move libOttospaceListen.a");
    let _ = fs::remove_dir_all(&scratch);
    let _ = fs::remove_file(&stamp);
    println!("cargo:rustc-link-search=native={lib}");
    println!("cargo:rustc-link-lib=static=OttospaceListen");
    println!("cargo:rustc-link-lib=framework=AVFoundation");
    println!("cargo:rustc-link-lib=framework=VideoToolbox");
}

/// `swift --version` is 6.2 or later.
fn swift_6_2() -> bool {
    let out = Command::new("swift").arg("--version").output().expect("swift --version");
    let text = String::from_utf8_lossy(&out.stdout);
    let version = text.split("Swift version ").nth(1).and_then(|rest| rest.split_whitespace().next());
    let mut parts = version.unwrap_or_default().split('.').map(|part| part.parse::<u32>().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) >= (6, 2)
}

/// `from` into `to`, files and folders, but SwiftPM's own `.build`.
fn copy(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir_all(to).expect("the package's copy");
    for entry in fs::read_dir(from).expect("swift/listen").flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        if name == ".build" {
            continue;
        }
        if path.is_dir() {
            copy(&path, &to.join(&name));
        } else {
            fs::copy(&path, to.join(&name)).expect("a file of the package");
        }
    }
}
