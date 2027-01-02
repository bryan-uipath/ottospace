//! What this Mac runs on a provider's machine over SSH, in its system's own words: a POSIX shell's on
//! Linux, PowerShell's on Windows. Each is a constant but for words checked before: nothing a machine or a
//! listing said is in one.

use base64::Engine;
use ottospace_core::runner::RunnerId;
use ottospace_core::workers::Os;

pub(super) enum There<'a> {
    /// What it is (`is:Linux x86_64`), and the checksum of the worker it has (`has:`; none: empty). Marked: a
    /// shell's own greeting may come first.
    Check,
    /// The worker from stdin, as `sent` packs it, whole or not at all: its checksum, in hex.
    Install(&'a str),
    /// Its service on now, at each boot, and once no SSH session is open.
    Start,
    /// The worker with these arguments, plain words.
    Worker(&'a str),
    /// Whether a task there finds each runner installed signed in (`claude:signed-in:yes` or `no`; `claude:none`:
    /// not installed), then its `gh`: `github:in`, `out` or `none`. That asks GitHub nothing, and never renews a
    /// token (cut off, it would be lost): a `gh` that does not know `--no-refresh` renews none.
    /// A worker from before a runner says nothing of it.
    Signed,
    /// By a code typed on GitHub's page, no key pressed here: it says the code and waits. `git` there then
    /// uses it too, or its terminal stays to say why not.
    SignInGitHub,
    Shell,
    /// `desktop:up`, then nothing until stdin ends.
    Desktop,
}

impl There<'_> {
    /// The one command SSH is given.
    pub(super) fn command(&self, os: Os) -> String {
        match os {
            Os::Windows => encoded(&format!("{WINDOWS}{}", self.powershell())),
            Os::Linux | Os::Mac => format!("{LINUX}{}", self.sh()),
        }
    }

    fn sh(&self) -> String {
        match self {
            Self::Check => r#"echo "is:$(uname -sm)"; echo "has:$(sha256sum "$b" 2>/dev/null | cut -c1-64)""#.into(),
            Self::Install(sum) => format!(
                r#"mkdir -p "$d" && n="$d/new.$$" && cat > "$n" && chmod 755 "$n" && [ "$(sha256sum < "$n" | cut -c1-64)" = {sum} ] && mv "$n" "$b" || {{ rm -f "$n"; echo "the worker did not arrive whole" >&2; exit 1; }}"#
            ),
            Self::Start => r#"loginctl enable-linger 2>/dev/null; "$b" start-at-login on >/dev/null && systemctl --user daemon-reload && systemctl --user restart ottospace-worker"#.into(),
            Self::Worker("carry") => r#"exec "$b" carry"#.into(),
            Self::Worker(args) => format!(r#""$b" {args}"#),
            Self::Signed => {
                let ask = |p| {
                    format!(
                        r#"if command -v {p} >/dev/null; then echo "{p}:$("$b" signed-in {p})"; else echo {p}:none; fi; "#
                    )
                };
                let github = r#"t() { gh auth token --hostname github.com "$@" >/dev/null 2>&1; }; if ! command -v gh >/dev/null; then echo github:none; elif t --no-refresh || t; then echo github:in; else echo github:out; fi"#;
                programs().map(ask).chain([github.to_string()]).collect()
            }
            Self::SignInGitHub => "GH_PROMPT_DISABLED=1 gh auth login --hostname github.com --git-protocol https --web && { gh auth setup-git --hostname github.com || { echo; echo 'Signed in, but git there cannot use it. Press return to close.'; read -r _; }; }".into(),
            Self::Shell => r#"exec "${SHELL:-/bin/sh}" -l"#.into(),
            Self::Desktop => "echo desktop:up; exec cat >/dev/null".into(),
        }
    }

    fn powershell(&self) -> String {
        match self {
            Self::Check => r#""is:Windows $env:PROCESSOR_ARCHITECTURE"; "has:$(if (Test-Path $b) { (Get-FileHash $b).Hash.ToLower() })""#.into(),
            // By Windows' own tar: PowerShell 5 stalls once it reads more than some 100 KB from SSH. A worker that
            // runs cannot be written over or deleted, only renamed: it goes at the next install.
            Self::Install(sum) => format!(
                r#"[void](mkdir $d -Force); del "$d\new.*", "$d\old.*" -ErrorAction SilentlyContinue; $n = "$d\{SENT}"
& "$env:SystemRoot\System32\tar.exe" -xf - -C $d
if ($LASTEXITCODE -or (Get-FileHash $n).Hash -ne '{sum}') {{
  del $n -ErrorAction SilentlyContinue; throw 'the worker did not arrive whole'
}}
if (Test-Path $b) {{ move $b "$d\old.$PID" }}
move $n $b"#
            ),
            // A task at boot, as this user with no password kept (S4U): start at login would wait for someone
            // to sign in at its screen, and what SSH starts ends with its session. Named by its account: a task's
            // name is the whole machine's, and another account's worker keeps its own.
            Self::Start => r#"$who = [Security.Principal.WindowsIdentity]::GetCurrent()
$t = "ottospace-worker-$($who.User)"
if (Get-ScheduledTask $t -ErrorAction SilentlyContinue) {
  Stop-ScheduledTask $t; while ((Get-ScheduledTask $t).State -eq 'Running') { sleep -Milliseconds 200 }
}
$run = New-ScheduledTaskAction -Execute "`"$b`"" -Argument run
$me = New-ScheduledTaskPrincipal -UserId $who.Name -LogonType S4U
$how = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit 0 -RestartCount 9 -RestartInterval (New-TimeSpan -Minutes 1)
[void](Register-ScheduledTask $t -Action $run -Trigger (New-ScheduledTaskTrigger -AtStartup) -Principal $me -Settings $how -Force)
Start-ScheduledTask $t; sleep 2
if ((Get-ScheduledTask $t).State -ne 'Running') { throw 'its worker ended as it started' }"#.into(),
            Self::Worker(args) => format!("& $b {args}; exit $LASTEXITCODE"),
            Self::Signed => {
                // By `.exe`, as the worker starts it: npm's scripts are none.
                let ask = |p| {
                    format!(
                        "if (Get-Command {p}.exe -ErrorAction SilentlyContinue) {{ \"{p}:$(& $b signed-in {p})\" }} else {{ '{p}:none' }}\n"
                    )
                };
                let github = r#"$ErrorActionPreference = 'Continue'
function t { gh auth token --hostname github.com @args >$null 2>&1; $LASTEXITCODE -eq 0 }
if (!(Get-Command gh -ErrorAction SilentlyContinue)) { 'github:none' } elseif ((t --no-refresh) -or (t)) { 'github:in' } else { 'github:out' }
exit 0"#;
                programs().map(ask).chain([github.to_string()]).collect()
            }
            Self::SignInGitHub => r#"$env:GH_PROMPT_DISABLED = 1
gh auth login --hostname github.com --git-protocol https --web
if ($LASTEXITCODE) { exit 1 }
gh auth setup-git --hostname github.com
if ($LASTEXITCODE) { ''; 'Signed in, but git there cannot use it. Press return to close.'; [void][Console]::ReadLine() }
exit 0"#.into(),
            Self::Shell => "$ErrorActionPreference = 'Continue'; if (Get-Command pwsh -ErrorAction SilentlyContinue) { pwsh -NoLogo } else { powershell -NoLogo }; exit $LASTEXITCODE".into(),
            Self::Desktop => "'desktop:up'; [Console]::OpenStandardInput().CopyTo([IO.Stream]::Null)".into(),
        }
    }
}

/// The runners a worker can hold to what they may do.
fn programs() -> impl Iterator<Item = &'static str> {
    RunnerId::ALL.iter().filter(|r| r.spec().confined.is_some()).map(|r| r.spec().terminal.program)
}

/// The machine's worker, where it is kept there; and the user's service manager, which SSH may not name.
const LINUX: &str = r#"d="$HOME/.local/share/ottospace"; b="$d/ottospace-worker"; export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"; "#;
/// The worker's place, beside its home; an error is its words alone, on a line of stderr.
const WINDOWS: &str = r#"$ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'
trap { [Console]::Error.WriteLine($_.Exception.Message); exit 1 }
$d = "$env:LOCALAPPDATA\ottospace\bin"; $b = "$d\ottospace-worker.exe"
"#;

/// `script` for the PowerShell every Windows has, in words any shell SSH may open there passes on as they are.
fn encoded(script: &str) -> String {
    let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let script = base64::engine::general_purpose::STANDARD.encode(utf16);
    // No input format: the script's own stdin is what this Mac sends.
    format!("powershell -NoLogo -NoProfile -InputFormat None -OutputFormat Text -EncodedCommand {script}")
}

/// The file `sent` holds.
const SENT: &str = "new.exe";

/// `worker` as `There::Install` takes it on stdin: as it is, or on Windows a tar of that one file.
pub(super) fn sent(os: Os, worker: &[u8]) -> Vec<u8> {
    if os != Os::Windows {
        return worker.to_vec();
    }
    let mut head = [0u8; 512];
    let mut put = |at: usize, text: &str| head[at..at + text.len()].copy_from_slice(text.as_bytes());
    // ustar: name, mode, owner, group, size, time, then the sum of the whole head, itself as spaces.
    put(0, SENT);
    for (at, text) in [(100, "0000755"), (108, "0000000"), (116, "0000000"), (136, "00000000000")] {
        put(at, text);
    }
    put(124, &format!("{:011o}", worker.len()));
    put(148, "        ");
    put(257, "ustar\u{0}00");
    let sum: u32 = head.iter().map(|b| u32::from(*b)).sum();
    head[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut tar = [&head[..], worker].concat();
    // Whole blocks, then two empty ones.
    tar.resize(tar.len().next_multiple_of(512) + 1024, 0);
    tar
}

/// What `encoded` was given.
#[cfg(test)]
pub(super) fn decoded(command: &str) -> Option<String> {
    let script = command.strip_prefix("powershell ")?.rsplit(' ').next()?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(script).ok()?;
    let utf16: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    String::from_utf16(&utf16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_command_is_plain_words_and_fits_its_shortest_line() {
        let sum = "a".repeat(64);
        let all = [
            There::Check,
            There::Install(&sum),
            There::Start,
            There::Worker("join"),
            There::Signed,
            There::SignInGitHub,
            There::Shell,
            There::Desktop,
        ];
        for there in all {
            let command = there.command(Os::Windows);
            let plain = |c: char| c.is_ascii_alphanumeric() || " -+/=".contains(c);
            assert!(command.chars().all(plain), "{command}");
            // `cmd.exe` takes 8191.
            assert!(command.len() < 8000, "{} is too long", command.len());
            assert_eq!(decoded(&command), Some(format!("{WINDOWS}{}", there.powershell())));
        }
    }

    #[test]
    fn a_windows_worker_is_sent_as_a_tar_of_one_file() {
        let dir = crate::dictate_card::Fresh::new("otto-tar").unwrap();
        for worker in [&b"MZ\r\n\0"[..], &[7; 1024]] {
            let tar = dir.0.join("t");
            std::fs::write(&tar, sent(Os::Windows, worker)).unwrap();
            let out = std::process::Command::new("/usr/bin/tar").arg("-xf").arg(&tar).arg("-C").arg(&dir.0).output();
            let out = out.unwrap();
            assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
            assert_eq!(std::fs::read(dir.0.join(SENT)).unwrap(), worker);
        }
        assert_eq!(sent(Os::Linux, b"worker"), b"worker");
    }
}
