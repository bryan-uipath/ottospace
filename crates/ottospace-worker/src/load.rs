//! This machine's load, for its mains: each core's share busy between two readings, and its memory.

use ottospace_core::load;

/// A core's ticks: busy, idle, and waiting on a disk (idle too, but Linux may count it back down).
type Ticks = [u64; 3];

/// The load as last read. Read on the worker's own beat, so every main is told the same.
#[derive(Default)]
pub(crate) struct Load {
    /// Each core's at the last reading.
    ticks: Vec<Ticks>,
    /// Percent busy: all the cores together, then each.
    pub(crate) cpu: u8,
    pub(crate) cores: Vec<u8>,
}

impl Load {
    /// Reads the cores again. The first reading, and one after a core came or went, is since boot.
    pub(crate) fn read(&mut self) {
        self.take(ticks());
    }

    fn take(&mut self, now: Vec<Ticks>) {
        if now.is_empty() {
            return;
        }
        if self.ticks.len() != now.len() {
            self.ticks = vec![[0; 3]; now.len()];
        }
        let moved = now.iter().zip(&self.ticks).map(|(now, before)| {
            let [busy, idle, wait] = std::array::from_fn(|n| since(now[n], before[n]));
            (busy, busy + idle + wait)
        });
        if let Some((cpu, cores)) = load::busy(&moved.collect::<Vec<_>>()) {
            (self.cpu, self.cores) = (cpu, cores);
        }
        // Kept even when no tick passed: counters that started over are the next reading's start.
        self.ticks = now;
    }
}

/// A counter's change. A Mac's are 32 bits and wrap (a sum of them likewise); elsewhere one that went down says 0.
fn since(now: u64, before: u64) -> u64 {
    if cfg!(target_os = "macos") {
        u64::from((now as u32).wrapping_sub(before as u32))
    } else {
        now.saturating_sub(before)
    }
}

/// `/proc/stat`'s `cpu<n>` lines: user, nice, system, idle, iowait, irq, softirq, steal. (`guest`, after them, is
/// in user already.)
#[cfg(target_os = "linux")]
fn ticks() -> Vec<Ticks> {
    ticks_of(&std::fs::read_to_string("/proc/stat").unwrap_or_default())
}

#[cfg(target_os = "linux")]
fn ticks_of(stat: &str) -> Vec<Ticks> {
    let core = |line: &str| {
        let (name, ticks) = line.split_once(' ')?;
        name.strip_prefix("cpu")?.parse::<u32>().ok()?;
        let ticks: Vec<u64> = ticks.split_whitespace().take(8).map_while(|n| n.parse().ok()).collect();
        let at = |n: usize| ticks.get(n).copied().unwrap_or(0);
        Some([ticks.iter().sum::<u64>() - at(3) - at(4), at(3), at(4)])
    };
    stat.lines().filter_map(core).collect()
}

/// The Mach host's port, taken once: each call adds a reference to it.
#[cfg(target_os = "macos")]
fn host() -> libc::mach_port_t {
    static HOST: std::sync::OnceLock<libc::mach_port_t> = std::sync::OnceLock::new();
    // SAFETY: no arguments.
    #[allow(deprecated)] // As `ticks`'.
    *HOST.get_or_init(|| unsafe { libc::mach_host_self() })
}

/// Each core's user, system, idle and nice ticks, from the Mach host.
#[cfg(target_os = "macos")]
fn ticks() -> Vec<Ticks> {
    let (mut cores, mut info, mut len) = (0, std::ptr::null_mut::<libc::c_int>(), 0);
    // SAFETY: the kernel fills `info` with `len` integers, 4 a core, and gives them to this task: read, then freed.
    #[allow(deprecated)] // libc's own port calls: `mach2` is no dependency here.
    unsafe {
        let got = libc::host_processor_info(host(), libc::PROCESSOR_CPU_LOAD_INFO, &mut cores, &mut info, &mut len);
        if got != 0 || info.is_null() {
            return Vec::new();
        }
        let ticks = std::slice::from_raw_parts(info.cast::<u32>(), len as usize)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|t| {
                let idle = u64::from(t[libc::CPU_STATE_IDLE as usize]);
                [t.iter().map(|n| u64::from(*n)).sum::<u64>() - idle, idle, 0]
            })
            .collect();
        libc::vm_deallocate(libc::mach_task_self(), info as usize, len as usize * size_of::<libc::c_int>());
        ticks
    }
}

/// Each core's times, a processor group (at most 64 cores) at a time. Kernel time includes idle time.
#[cfg(windows)]
fn ticks() -> Vec<Ticks> {
    use windows_sys::Wdk::System::SystemInformation::SystemProcessorPerformanceInformation;
    use windows_sys::Win32::System::Threading::GetActiveProcessorGroupCount;
    use windows_sys::Win32::System::WindowsProgramming::SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION as Core;
    // Not in windows-sys: `NtQuerySystemInformation` for the group `input` names.
    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn NtQuerySystemInformationEx(
            class: i32,
            input: *const core::ffi::c_void,
            input_len: u32,
            out: *mut core::ffi::c_void,
            out_len: u32,
            len: *mut u32,
        ) -> i32;
    }
    let mut all = Vec::new();
    // SAFETY: no arguments.
    for group in 0..unsafe { GetActiveProcessorGroupCount() } {
        let mut cores = [Core::default(); 64];
        let mut len = 0;
        // SAFETY: the group's number, and an array of the structs asked for, each with its size in bytes.
        let got = unsafe {
            NtQuerySystemInformationEx(
                SystemProcessorPerformanceInformation,
                (&raw const group).cast(),
                size_of_val(&group) as u32,
                cores.as_mut_ptr().cast(),
                size_of_val(&cores) as u32,
                &mut len,
            )
        };
        if got != 0 {
            return Vec::new();
        }
        all.extend(cores.iter().take(len as usize / size_of::<Core>()).map(|c| {
            let [kernel, user, idle] = [c.KernelTime, c.UserTime, c.IdleTime].map(|n| n.max(0) as u64);
            [(kernel + user).saturating_sub(idle), idle, 0]
        }));
    }
    all
}

/// Memory used and all there is, in bytes; `(0, 0)`: not read. Used: what a new process could not have.
#[cfg(target_os = "linux")]
pub(crate) fn ram() -> (u64, u64) {
    ram_of(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default()).unwrap_or((0, 0))
}

#[cfg(target_os = "linux")]
fn ram_of(meminfo: &str) -> Option<(u64, u64)> {
    let bytes = |name: &str| -> Option<u64> {
        let kb: u64 = meminfo.lines().find_map(|l| l.strip_prefix(name)?.trim().strip_suffix(" kB")?.parse().ok())?;
        Some(kb * 1024)
    };
    let (total, free) = (bytes("MemTotal:")?, bytes("MemAvailable:")?);
    Some((total.saturating_sub(free), total))
}

/// Memory used and all there is, in bytes; `(0, 0)`: not read. Used as Activity Monitor counts it: app memory
/// (internal less purgeable), wired and compressed.
#[cfg(target_os = "macos")]
pub(crate) fn ram() -> (u64, u64) {
    let (mut total, mut size) = (0u64, size_of::<u64>());
    let mut len = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: `hw.memsize` is a 64-bit integer; `stats` is the struct asked for, `len` its size in integers.
    unsafe {
        let mut stats: libc::vm_statistics64 = std::mem::zeroed();
        let sized =
            libc::sysctlbyname(c"hw.memsize".as_ptr(), (&raw mut total).cast(), &mut size, std::ptr::null_mut(), 0);
        let read = libc::host_statistics64(host(), libc::HOST_VM_INFO64, (&raw mut stats).cast(), &mut len);
        if sized != 0 || read != 0 {
            return (0, 0);
        }
        let pages = u64::from(stats.internal_page_count.saturating_sub(stats.purgeable_count))
            + u64::from(stats.wire_count)
            + u64::from(stats.compressor_page_count);
        ((pages * libc::vm_page_size as u64).min(total), total)
    }
}

/// Memory used and all there is, in bytes; `(0, 0)`: not read.
#[cfg(windows)]
pub(crate) fn ram() -> (u64, u64) {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: a zeroed struct with its length set, as the call asks.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    let got = unsafe { GlobalMemoryStatusEx(&mut m) };
    if got == 0 { (0, 0) } else { (m.ullTotalPhys.saturating_sub(m.ullAvailPhys), m.ullTotalPhys) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_core_is_as_busy_as_it_was_between_two_readings() {
        let mut load = Load::default();
        load.take(vec![[10, 90, 0], [30, 60, 10]]);
        assert_eq!((load.cpu, load.cores.clone()), (20, vec![10, 30]), "since boot");
        load.take(vec![[110, 90, 0], [30, 160, 10]]);
        assert_eq!((load.cpu, load.cores.clone()), (50, vec![100, 0]));
        load.take(vec![[110, 90, 0], [30, 160, 10]]);
        assert_eq!(load.cpu, 50, "no tick since: as it was");
        load.take(vec![[1, 3, 0]]);
        assert_eq!((load.cpu, load.cores.clone()), (25, vec![25]), "a core went: since boot");
        load.take(Vec::new());
        assert_eq!(load.cores, [25], "not read: as it was");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_macs_counter_that_wrapped_still_counts() {
        let max = u64::from(u32::MAX);
        let mut load = Load::default();
        load.take(vec![[50, max - 49, 0]]);
        load.take(vec![[60, 40, 0]]);
        assert_eq!(load.cores, [10], "10 busy, 90 idle past the wrap");
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn counters_that_started_over_are_read_from_there() {
        let mut load = Load::default();
        load.take(vec![[500, 500, 0]]);
        load.take(vec![[0, 0, 0]]);
        load.take(vec![[20, 80, 0]]);
        assert_eq!(load.cores, [20]);
        // Linux counts a core's wait on a disk back down: its idle time still counts.
        load.take(vec![[20, 80, 480]]);
        load.take(vec![[40, 560, 0]]);
        assert_eq!(load.cores, [4]);
    }

    #[test]
    fn this_machines_cores_and_memory_are_read() {
        let mut load = Load::default();
        load.read();
        assert!(!load.cores.is_empty() && load.cores.iter().all(|c| *c <= 100), "{:?}", load.cores);
        let (used, total) = ram();
        eprintln!("{} {:?} {}", load.cpu, load.cores, load::ram_text((used, total)));
        assert!(used > 0 && used <= total, "{used} of {total}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_says_its_cores_and_memory_in_proc() {
        let stat =
            "cpu  9 9 9 9 9 9 9 9 0 0\ncpu0 10 0 10 70 10 0 0 0 5 0\ncpu1 90 0 5 0 0 0 0 5 0 0\nintr 5\ncpufreq 1\n";
        assert_eq!(
            ticks_of(stat),
            [[20, 70, 10], [100, 0, 0]],
            "waiting on a disk is idle; the first line is their sum"
        );
        assert!(ticks_of("").is_empty());
        let read = "MemTotal:        8000 kB\nMemFree:          100 kB\nMemAvailable:    6000 kB\n";
        assert_eq!(ram_of(read), Some((2000 * 1024, 8000 * 1024)));
        assert_eq!(ram_of(""), None);
    }
}
