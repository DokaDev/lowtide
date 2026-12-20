//! The only place that talks to the kernel: sysctl, the Mach host statistics and libproc.
//!
//! Everything here reads; nothing writes a sysctl. Each call is a thin, safe wrapper that turns
//! a failure into `None` or an `io::Error`, so the rest of the crate never touches `unsafe`.

#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_int, c_void};
use std::io;
use std::mem::{self, MaybeUninit};
use std::sync::OnceLock;

use crate::apps::Usage;

/// Reads a sysctl into a plain value of exactly its size.
fn sysctl<T: Copy>(name: &CStr) -> io::Result<T> {
    let mut value = MaybeUninit::<T>::zeroed();
    let mut len = mem::size_of::<T>();
    // SAFETY: `value` is writable for `len` bytes, and the kernel writes at most `len`.
    let rc = unsafe {
        libc::sysctlbyname(name.as_ptr(), value.as_mut_ptr().cast::<c_void>(), &mut len, std::ptr::null_mut(), 0)
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    if len != mem::size_of::<T>() {
        return Err(io::Error::other(format!("sysctl {name:?} is {len} bytes, not {}", mem::size_of::<T>())));
    }
    // SAFETY: the kernel filled all `size_of::<T>()` bytes, and every T used here (integers and
    // `xsw_usage`) is valid for any bit pattern.
    Ok(unsafe { value.assume_init() })
}

pub(crate) fn sysctl_i32(name: &CStr) -> io::Result<i32> {
    sysctl::<i32>(name)
}

pub(crate) fn sysctl_u64(name: &CStr) -> io::Result<u64> {
    sysctl::<u64>(name)
}

/// An unsigned integer sysctl that may be 4 or 8 bytes (some, like `vm.pagesize`, are given
/// either way depending on the release).
pub(crate) fn sysctl_uint(name: &CStr) -> io::Result<u64> {
    let mut value = 0u64;
    let mut len = mem::size_of::<u64>();
    // SAFETY: `value` is writable for 8 bytes, and the kernel writes at most `len` = 8.
    let rc = unsafe {
        libc::sysctlbyname(name.as_ptr(), (&raw mut value).cast::<c_void>(), &mut len, std::ptr::null_mut(), 0)
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    match len {
        // Little-endian: a 4-byte value fills the low half of the zeroed u64.
        4 | 8 => Ok(value),
        _ => Err(io::Error::other(format!("sysctl {name:?} is {len} bytes"))),
    }
}

/// Seconds since an arbitrary point, counting time the Mac spent asleep. (`Instant` on macOS
/// stops while asleep; Darwin's `CLOCK_MONOTONIC` is `mach_continuous_time`, which does not.)
pub fn awake_or_asleep_secs() -> f64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `ts` is a valid timespec to write to.
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    if rc != 0 {
        return 0.0;
    }
    ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9
}

/// Swap in use and allocated, in bytes. The total grows and shrinks with the swap files.
pub(crate) fn swap_usage() -> io::Result<(u64, u64)> {
    let usage = sysctl::<libc::xsw_usage>(c"vm.swapusage")?;
    Ok((usage.xsu_used, usage.xsu_total))
}

/// The page counts of `host_statistics64(HOST_VM_INFO64)` that lowtide uses.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RawPages {
    pub internal: u32,
    pub purgeable: u32,
    pub wired: u32,
    pub compressor: u32,
    pub external: u32,
}

/// The fields up to `internal_page_count` are in revision 1 of the structure: 38 ints.
const VM_INFO64_REV1_COUNT: libc::mach_msg_type_number_t = 38;

/// The host port, asked for once: each `mach_host_self` call adds a send right.
fn host() -> libc::mach_port_t {
    static HOST: OnceLock<libc::mach_port_t> = OnceLock::new();
    #[allow(deprecated)] // libc points at the mach2 crate; the symbol itself is fine.
    // SAFETY: no arguments, returns a port name.
    *HOST.get_or_init(|| unsafe { libc::mach_host_self() })
}

pub(crate) fn vm_pages() -> io::Result<RawPages> {
    let mut stats = MaybeUninit::<libc::vm_statistics64>::zeroed();
    let mut count = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: `stats` is zeroed and `count` ints long; the kernel writes at most `count` ints
    // and lowers `count` to what it wrote.
    let kr = unsafe {
        libc::host_statistics64(host(), libc::HOST_VM_INFO64, stats.as_mut_ptr().cast::<libc::integer_t>(), &mut count)
    };
    if kr != libc::KERN_SUCCESS {
        return Err(io::Error::other(format!("host_statistics64 failed: kern_return {kr}")));
    }
    if count < VM_INFO64_REV1_COUNT {
        return Err(io::Error::other(format!(
            "host_statistics64 gave {count} ints, lowtide needs {VM_INFO64_REV1_COUNT}"
        )));
    }
    // SAFETY: zeroed integers are valid, and the kernel overwrote the fields lowtide reads.
    let stats = unsafe { stats.assume_init() };
    // The structure is packed(8); copy each field out rather than borrow it.
    Ok(RawPages {
        internal: { stats.internal_page_count },
        purgeable: { stats.purgeable_count },
        wired: { stats.wire_count },
        compressor: { stats.compressor_page_count },
        external: { stats.external_page_count },
    })
}

/// Nanoseconds of uptime, not counting sleep: the clock of `mach_absolute_time`, which process
/// start times are on, and over which process CPU time can grow.
pub(crate) fn awake_ns() -> u64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `ts` is a valid timespec to write to.
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_UPTIME_RAW, &mut ts) };
    if rc != 0 {
        return 0;
    }
    (ts.tv_sec as u64).saturating_mul(1_000_000_000).saturating_add(ts.tv_nsec as u64)
}

/// The CPU ticks of all cores since boot: user, system, idle, nice. 32-bit counters that wrap.
pub(crate) fn cpu_ticks() -> io::Result<[u32; 4]> {
    let mut info = MaybeUninit::<libc::host_cpu_load_info>::zeroed();
    let mut count = libc::HOST_CPU_LOAD_INFO_COUNT;
    // SAFETY: `info` is HOST_CPU_LOAD_INFO_COUNT ints long, which is what the kernel writes.
    let kr = unsafe {
        libc::host_statistics(host(), libc::HOST_CPU_LOAD_INFO, info.as_mut_ptr().cast::<libc::integer_t>(), &mut count)
    };
    if kr != libc::KERN_SUCCESS || count < libc::HOST_CPU_LOAD_INFO_COUNT {
        return Err(io::Error::other(format!("host_statistics(HOST_CPU_LOAD_INFO) failed: kern_return {kr}")));
    }
    // SAFETY: the kernel filled the structure.
    let info = unsafe { info.assume_init() };
    let t = info.cpu_ticks;
    Ok([
        t[libc::CPU_STATE_USER as usize],
        t[libc::CPU_STATE_SYSTEM as usize],
        t[libc::CPU_STATE_IDLE as usize],
        t[libc::CPU_STATE_NICE as usize],
    ])
}

/// The load averages over 1, 5 and 15 minutes.
pub(crate) fn load_average() -> Option<[f64; 3]> {
    let mut load = [0f64; 3];
    // SAFETY: `load` holds the 3 values asked for.
    let n = unsafe { libc::getloadavg(load.as_mut_ptr(), 3) };
    (n == 3).then_some(load)
}

/// Mach absolute time units to nanoseconds: `ri_user_time` and `ri_system_time` are in them
/// (41.67 ns a unit on Apple Silicon, 1 ns on Intel).
fn ticks_to_ns(ticks: u64) -> u64 {
    static TIMEBASE: OnceLock<(u64, u64)> = OnceLock::new();
    // libc marks the timebase deprecated in favour of the mach2 crate; the call itself is fine.
    #[allow(deprecated)]
    let &(numer, denom) = TIMEBASE.get_or_init(|| {
        let mut tb = libc::mach_timebase_info { numer: 0, denom: 0 };
        // SAFETY: `tb` is a valid structure to write to.
        let rc = unsafe { libc::mach_timebase_info(&mut tb) };
        if rc != 0 || tb.numer == 0 || tb.denom == 0 { (1, 1) } else { (u64::from(tb.numer), u64::from(tb.denom)) }
    });
    (u128::from(ticks) * u128::from(numer) / u128::from(denom)).min(u128::from(u64::MAX)) as u64
}

/// The footprint of `pid`, or `None` when it cannot be read: another user's process (EPERM), one
/// that has gone (ESRCH), or a zombie, whose footprint is 0 and whose exit time is set.
pub(crate) fn usage(pid: c_int) -> Option<Usage> {
    let mut info = MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // SAFETY: `info` is a zeroed rusage_info_v4, which is what flavor V4 writes.
    let rc = unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, info.as_mut_ptr().cast()) };
    if rc != 0 {
        return None;
    }
    // SAFETY: the call succeeded and filled the structure; zeroed integers are valid anyway.
    let info = unsafe { info.assume_init() };
    if info.ri_proc_exit_abstime != 0 {
        return None;
    }
    Some(Usage {
        footprint: info.ri_phys_footprint,
        start: info.ri_proc_start_abstime,
        started_ns: ticks_to_ns(info.ri_proc_start_abstime),
        cpu_ns: ticks_to_ns(info.ri_user_time.saturating_add(info.ri_system_time)),
    })
}

/// Fills `pids` with every process id, reusing its allocation. The kernel silently cuts the
/// list at the buffer's end, so a full buffer is taken as a sign of more and asked again.
pub(crate) fn list_pids(pids: &mut Vec<c_int>) {
    // SAFETY: a null buffer asks for the number of pids, and writes nothing.
    let estimate = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let mut want = usize::try_from(estimate).unwrap_or(0) + 64;
    for _ in 0..3 {
        pids.clear();
        pids.reserve(want);
        let room = pids.capacity();
        let bytes = c_int::try_from(room * mem::size_of::<c_int>()).unwrap_or(c_int::MAX);
        // SAFETY: the buffer holds `capacity` ints, and `bytes` says no more than that.
        let filled = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast::<c_void>(), bytes) };
        let filled = usize::try_from(filled).unwrap_or(0).min(room);
        // SAFETY: the kernel wrote `filled` ints into the start of the buffer.
        unsafe { pids.set_len(filled) };
        if filled < room {
            break;
        }
        want = room * 2;
    }
    pids.retain(|&pid| pid > 0);
}

/// The executable path of `pid`, or `None` when it cannot be had.
pub(crate) fn path(pid: c_int) -> Option<String> {
    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is `buf.len()` bytes and the call writes at most that.
    let len = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast::<c_void>(), buf.len() as u32) };
    let len = usize::try_from(len).ok().filter(|&n| n > 0)?;
    Some(String::from_utf8_lossy(&buf[..len.min(buf.len())]).into_owned())
}

/// The parent pid and process name (`p_comm`, up to 16 bytes) of `pid`, from the short BSD
/// info, which, unlike `proc_name`, is also given for other users' processes.
pub(crate) fn short_info(pid: c_int) -> Option<(c_int, String)> {
    let mut info = MaybeUninit::<libc::proc_bsdshortinfo>::zeroed();
    let size = mem::size_of::<libc::proc_bsdshortinfo>() as c_int;
    // SAFETY: `info` is `size` bytes, which is what this flavor writes.
    let n = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDT_SHORTBSDINFO, 0, info.as_mut_ptr().cast(), size) };
    if n != size {
        return None;
    }
    // SAFETY: the call wrote the whole structure.
    let info = unsafe { info.assume_init() };
    let comm: Vec<u8> = info.pbsi_comm.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    let ppid = c_int::try_from(info.pbsi_ppid).unwrap_or(0);
    Some((ppid, String::from_utf8_lossy(&comm).into_owned()))
}

/// The arguments `pid` was started with (`argv`, without the environment), from
/// `KERN_PROCARGS2`. Only the user's own processes can be read. The kernel gives the tail of
/// the area when the buffer is short, so the buffer is `kern.argmax` long; it is kept and
/// reused, and only the part the kernel writes is ever touched.
pub(crate) fn args(pid: c_int) -> Option<Vec<String>> {
    static ARGMAX: OnceLock<usize> = OnceLock::new();
    thread_local! {
        static BUF: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let argmax = *ARGMAX.get_or_init(|| sysctl_uint(c"kern.argmax").map_or(1 << 20, |n| n as usize).max(4096));
    BUF.with_borrow_mut(|buf| {
        buf.clear();
        buf.reserve(argmax);
        let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
        let mut len = buf.capacity();
        // SAFETY: the buffer has `len` bytes of room, and the kernel writes at most `len`.
        let rc = unsafe {
            libc::sysctl(mib.as_mut_ptr(), 3, buf.as_mut_ptr().cast::<c_void>(), &mut len, std::ptr::null_mut(), 0)
        };
        if rc != 0 {
            return None;
        }
        // SAFETY: the kernel wrote `len` bytes (no more than the capacity).
        unsafe { buf.set_len(len.min(buf.capacity())) };
        parse_procargs2(buf)
    })
}

/// `KERN_PROCARGS2`: a 4-byte argc, the executable path, NUL padding, then argc NUL-ended
/// strings (and the environment after them).
fn parse_procargs2(buf: &[u8]) -> Option<Vec<String>> {
    let argc = usize::try_from(i32::from_ne_bytes(buf.get(..4)?.try_into().ok()?)).ok()?;
    let rest = &buf[4..];
    let path_end = rest.iter().position(|&b| b == 0)?;
    let mut strings = rest[path_end..].split(|&b| b == 0).filter(|s| !s.is_empty());
    let argv: Vec<String> = strings.by_ref().take(argc).map(|s| String::from_utf8_lossy(s).into_owned()).collect();
    (argv.len() == argc && argc > 0).then_some(argv)
}

type ResponsibleFn = unsafe extern "C" fn(c_int) -> c_int;

/// `responsibility_get_pid_responsible_for_pid`: which app answers for a process (Chrome for its
/// renderers, the terminal for a shell). It is private API with no header, so it is looked up at
/// run time and lowtide works without it.
fn responsible_fn() -> Option<ResponsibleFn> {
    static FN: OnceLock<Option<ResponsibleFn>> = OnceLock::new();
    *FN.get_or_init(|| {
        let name: &CStr = c"responsibility_get_pid_responsible_for_pid";
        // SAFETY: a lookup by name in the images already loaded.
        let sym = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr().cast::<c_char>()) };
        // SAFETY: the symbol, when present, has this signature (pid in, pid out).
        (!sym.is_null()).then(|| unsafe { mem::transmute::<*mut c_void, ResponsibleFn>(sym) })
    })
}

/// The pid responsible for `pid`, or `None` when the call is missing or does not know.
pub(crate) fn responsible(pid: c_int) -> Option<c_int> {
    let f = responsible_fn()?;
    // SAFETY: takes a pid, returns a pid or a value ≤ 0.
    let owner = unsafe { f(pid) };
    (owner > 0).then_some(owner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn procargs2_gives_argv_and_not_the_environment() {
        let mut buf = 3i32.to_ne_bytes().to_vec();
        buf.extend_from_slice(b"/usr/bin/node\0\0\0node\0/x/server.js\0--stdio\0HOME=/u\0");
        assert_eq!(parse_procargs2(&buf), Some(vec!["node".into(), "/x/server.js".into(), "--stdio".into()]));
        assert_eq!(parse_procargs2(&buf[..10]), None);
        assert_eq!(parse_procargs2(&[]), None);
    }

    #[test]
    fn reads_this_process() {
        let me = std::process::id() as c_int;
        let argv = args(me).expect("own args");
        assert!(!argv.is_empty());
        let (ppid, name) = short_info(me).expect("own info");
        assert!(ppid > 0 && !name.is_empty());
        assert!(sysctl_uint(c"vm.pagesize").unwrap() >= 4096);
        let mut pids = Vec::new();
        list_pids(&mut pids);
        assert!(pids.contains(&me));
    }
}
