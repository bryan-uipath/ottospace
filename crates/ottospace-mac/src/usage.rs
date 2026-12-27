//! The Mac's load, for the status bar (`system_usage`): CPU and memory from the Mach host,
//! the GPU's utilization from IOKit's accelerator statistics, the startup disk's room from Foundation.

use std::ffi::{c_char, c_void};

use objc2_foundation::{
    NSArray, NSNumber, NSString, NSURL, NSURLVolumeAvailableCapacityForImportantUsageKey, NSURLVolumeTotalCapacityKey,
};
use ottospace_core::load::{busy, share};
use ottospace_core::status_bar::Usage;

unsafe extern "C" {
    fn mach_host_self() -> u32;
    fn mach_port_deallocate(task: u32, port: u32) -> i32;
    static mach_task_self_: u32;
    fn host_processor_info(host: u32, flavor: i32, cores: *mut u32, info: *mut *mut i32, len: *mut u32) -> i32;
    fn vm_deallocate(task: u32, address: usize, size: usize) -> i32;
    fn host_statistics64(host: u32, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
    fn sysctlbyname(name: *const c_char, old: *mut c_void, len: *mut usize, new: *const c_void, newlen: usize) -> i32;
    static vm_kernel_page_size: usize;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingServices(main: u32, matching: *mut c_void, iter: *mut u32) -> i32;
    fn IOIteratorNext(iter: u32) -> u32;
    fn IOObjectRelease(object: u32) -> i32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: *const c_void,
        alloc: *const c_void,
        options: u32,
    ) -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(alloc: *const c_void, s: *const c_char, encoding: u32) -> *const c_void;
    fn CFGetTypeID(cf: *const c_void) -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFDictionaryGetValue(dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberGetValue(number: *const c_void, kind: i32, out: *mut c_void) -> bool;
    fn CFRelease(cf: *const c_void);
}

const PROCESSOR_CPU_LOAD_INFO: i32 = 2;
const HOST_VM_INFO64: i32 = 4;
const UTF8: u32 = 0x0800_0100;
const SINT64: i32 = 4;

/// `vm_statistics64`, as `<mach/vm_statistics.h>` lays it out.
#[repr(C)]
#[derive(Default)]
struct VmStats {
    free: u32,
    active: u32,
    inactive: u32,
    wire: u32,
    _counters: [u64; 9],
    purgeable: u32,
    speculative: u32,
    _swaps: [u64; 4],
    compressor: u32,
    throttled: u32,
    external: u32,
    internal: u32,
    _uncompressed: u64,
}

/// Samples the load; CPU is the share busy since the sample before, so the first says none.
pub struct Sampler {
    /// The host's port, taken once: each `mach_host_self` adds a reference to it.
    host: u32,
    /// Each core's ticks at the last sample: user, system, idle, nice. Empty before the first.
    ticks: Vec<[u32; 4]>,
}

impl Default for Sampler {
    fn default() -> Self {
        // SAFETY: no arguments; the port is released on drop.
        Self { host: unsafe { mach_host_self() }, ticks: Vec::new() }
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        // SAFETY: the reference `default` took.
        unsafe { mach_port_deallocate(mach_task_self_, self.host) };
    }
}

impl Sampler {
    pub fn sample(&mut self) -> Usage {
        let ticks = cpu_ticks(self.host);
        let moved = ticks.iter().zip(&self.ticks).map(|(now, before)| {
            // Each counter is 32 bits and wraps: its change, taken past a wrap.
            let [user, system, idle, nice] = std::array::from_fn(|n| u64::from(now[n].wrapping_sub(before[n])));
            (user + system + nice, user + system + idle + nice)
        });
        let (cpu, cores) = busy(&moved.collect::<Vec<_>>()).unzip();
        if !ticks.is_empty() {
            self.ticks = ticks;
        }
        let ram = memory(self.host);
        let memory = ram.map(|(used, total)| share(used, total));
        Usage { cpu, cores: cores.unwrap_or_default(), gpu: gpu(), memory, ram, disk: disk(), network: None }
    }
}

/// Each core's user, system, idle and nice ticks.
fn cpu_ticks(host: u32) -> Vec<[u32; 4]> {
    let (mut cores, mut info, mut len) = (0, std::ptr::null_mut::<i32>(), 0);
    // SAFETY: the kernel fills `info` with `len` integers, 4 a core, and gives them to this task: read, then freed.
    unsafe {
        if host_processor_info(host, PROCESSOR_CPU_LOAD_INFO, &mut cores, &mut info, &mut len) != 0 || info.is_null() {
            return Vec::new();
        }
        let (ticks, _) = std::slice::from_raw_parts(info.cast::<u32>(), len as usize).as_chunks::<4>();
        let ticks = ticks.to_vec();
        vm_deallocate(mach_task_self_, info as usize, len as usize * size_of::<i32>());
        ticks
    }
}

/// Used as Activity Monitor counts it: app memory (internal less purgeable), wired and compressed.
/// In bytes, with all there is.
fn memory(host: u32) -> Option<(u64, u64)> {
    let mut stats = VmStats::default();
    let mut count = (size_of::<VmStats>() / size_of::<i32>()) as u32;
    // SAFETY: `stats` is `vm_statistics64`, `count` its size in integers.
    let ok = unsafe { host_statistics64(host, HOST_VM_INFO64, (&raw mut stats).cast(), &mut count) };
    let mut total = 0u64;
    let mut len = size_of::<u64>();
    // SAFETY: `hw.memsize` is a 64-bit integer.
    let sized = unsafe { sysctlbyname(c"hw.memsize".as_ptr(), (&raw mut total).cast(), &mut len, std::ptr::null(), 0) };
    if ok != 0 || sized != 0 {
        return None;
    }
    let pages =
        u64::from(stats.internal.saturating_sub(stats.purgeable)) + u64::from(stats.wire) + u64::from(stats.compressor);
    // SAFETY: a constant the kernel sets at start.
    Some((pages * unsafe { vm_kernel_page_size } as u64, total))
}

/// The busiest accelerator's `Device Utilization %`, as Activity Monitor's GPU history reads it.
fn gpu() -> Option<u8> {
    let mut iter = 0;
    // SAFETY: IOKit calls with their documented ownership: `matching` is consumed, each object released.
    unsafe {
        if IOServiceGetMatchingServices(0, IOServiceMatching(c"IOAccelerator".as_ptr()), &mut iter) != 0 {
            return None;
        }
        let stats = CFStringCreateWithCString(std::ptr::null(), c"PerformanceStatistics".as_ptr(), UTF8);
        let used = CFStringCreateWithCString(std::ptr::null(), c"Device Utilization %".as_ptr(), UTF8);
        let mut most: Option<u8> = None;
        loop {
            let service = IOIteratorNext(iter);
            if service == 0 {
                break;
            }
            let dict = IORegistryEntryCreateCFProperty(service, stats, std::ptr::null(), 0);
            if !dict.is_null() {
                if CFGetTypeID(dict) == CFDictionaryGetTypeID() {
                    let n = CFDictionaryGetValue(dict, used);
                    let mut value = 0i64;
                    if !n.is_null()
                        && CFGetTypeID(n) == CFNumberGetTypeID()
                        && CFNumberGetValue(n, SINT64, (&raw mut value).cast())
                    {
                        most = most.max(Some(value.clamp(0, 100) as u8));
                    }
                }
                CFRelease(dict);
            }
            IOObjectRelease(service);
        }
        IOObjectRelease(iter);
        CFRelease(stats);
        CFRelease(used);
        most
    }
}

/// The startup disk's room for important use (counting what macOS can purge, as Finder does), and its size.
fn disk() -> Option<(u64, u64)> {
    // A thread of its own has no pool: what Foundation autoreleases is let go here.
    objc2::rc::autoreleasepool(|_| disk_room())
}

fn disk_room() -> Option<(u64, u64)> {
    let url = NSURL::fileURLWithPath(&NSString::from_str("/"));
    // SAFETY: Foundation's own keys.
    let keys = unsafe { [NSURLVolumeAvailableCapacityForImportantUsageKey, NSURLVolumeTotalCapacityKey] };
    let values = url.resourceValuesForKeys_error(&NSArray::from_slice(&keys)).ok()?;
    let number = |key| values.objectForKey(key)?.downcast::<NSNumber>().ok().map(|n| n.longLongValue().max(0) as u64);
    Some((number(keys[0])?, number(keys[1])?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each figure is read and in range; the CPU from the second sample, once the counters moved
    /// (they can stand still for a second). A VM may have no GPU's statistics.
    #[test]
    fn a_sample_reads_the_cpu_memory_and_disk() {
        let mut sampler = Sampler::default();
        assert_eq!(sampler.sample().cpu, None, "no ticks before");
        let mut usage = sampler.sample();
        for _ in 0..30 {
            if usage.cpu.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            usage = sampler.sample();
        }
        eprintln!("{usage:?} {}", usage.text());
        assert!(usage.cpu.is_some_and(|n| n <= 100) && usage.memory.is_some_and(|n| (1..=100).contains(&n)));
        assert!(!usage.cores.is_empty() && usage.cores.iter().all(|n| *n <= 100), "{:?}", usage.cores);
        assert!(usage.ram.is_some_and(|(used, total)| used > 0 && used <= total));
        assert!(usage.gpu.is_none_or(|n| n <= 100));
        assert!(usage.disk.is_some_and(|(free, total)| free <= total && total > 0));
    }
}
