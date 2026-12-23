//! The only place that talks to the kernel: sysctl, the Mach host statistics and libproc, IOKit
//! and IOReport (in [`iokit`]), and waiting for the terminal and signals.
//!
//! Of the Mac it only reads; what it sets are this process's own signal handlers and alarm. Each
//! call is a thin, safe wrapper that turns a failure into `None` or an `io::Error`, so nothing
//! else touches `unsafe`.

#![allow(unsafe_code)]

mod clpc;
mod iokit;

use std::ffi::{CStr, c_char, c_int, c_void};
use std::io;
use std::mem::{self, MaybeUninit};
use std::os::fd::{AsRawFd, BorrowedFd};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub(crate) use self::iokit::{AneEnergy, Gpus, core_types};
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

/// A text sysctl, of up to 127 bytes.
pub(crate) fn sysctl_string(name: &CStr) -> io::Result<String> {
    let mut text = [0u8; 128];
    // The last byte stays 0.
    let mut len = text.len() - 1;
    // SAFETY: `text` is writable for `len` bytes, and the kernel writes at most `len`.
    let rc = unsafe {
        libc::sysctlbyname(name.as_ptr(), text.as_mut_ptr().cast::<c_void>(), &mut len, std::ptr::null_mut(), 0)
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    let text = CStr::from_bytes_until_nul(&text).map_err(io::Error::other)?;
    Ok(text.to_string_lossy().into_owned())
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

/// What [`wait_for_input`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Ready,
    /// The other end is gone, with or without input left to read.
    HungUp,
    /// The time passed, or a signal came.
    None,
}

/// Sleeps until `fd` has input or has hung up, a signal comes, or `timeout` passes.
pub fn wait_for_input(fd: BorrowedFd<'_>, timeout: Duration) -> Input {
    let mut fds = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // Rounded up, or the last fraction of a millisecond would be spent spinning.
    let ms = timeout.as_micros().div_ceil(1000).try_into().unwrap_or(c_int::MAX);
    // SAFETY: `fds` is one valid `pollfd`, and `fd` is open for the call.
    let ready = unsafe { libc::poll(&mut fds, 1, ms) };
    match fds.revents {
        _ if ready <= 0 => Input::None,
        found if found & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 => Input::HungUp,
        _ => Input::Ready,
    }
}

/// Blocks or unblocks one signal, as `how` says.
fn mask(how: c_int, signal: c_int) -> io::Result<()> {
    let mut set = MaybeUninit::<libc::sigset_t>::uninit();
    // SAFETY: `sigemptyset` fills `set` before it is read.
    let rc = unsafe {
        libc::sigemptyset(set.as_mut_ptr());
        libc::sigaddset(set.as_mut_ptr(), signal);
        libc::sigprocmask(how, set.as_ptr(), std::ptr::null_mut())
    };
    if rc == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// What to write, and the modes of the terminal as they were.
static LAST_WORDS: OnceLock<(&[u8], Option<libc::termios>)> = OnceLock::new();

/// What to write to the terminal (standard output) when the process is ended by [`end_if_spinning`]
/// or [`alarm_on`], which leave no time for anything else. The terminal then gets back the modes it
/// has now.
pub fn last_words(words: &'static [u8]) {
    let mut modes = MaybeUninit::<libc::termios>::zeroed();
    // SAFETY: `modes` is a termios to write to, and all zeroes is a valid one.
    let modes = unsafe { (libc::tcgetattr(libc::STDOUT_FILENO, modes.as_mut_ptr()) == 0).then(|| modes.assume_init()) };
    let _ = LAST_WORDS.set((words, modes));
}

/// Puts the terminal back, and ends the process by the signal it came for.
extern "C" fn on_forced_end(signal: c_int) {
    // SAFETY: all of it is async-signal-safe. The signals are back at their default action, so the
    // alarm ends a write that does not return, and `raise` does not either.
    unsafe {
        libc::signal(libc::SIGALRM, libc::SIG_DFL);
        libc::signal(signal, libc::SIG_DFL);
        libc::alarm(1);
        if let Some((words, modes)) = LAST_WORDS.get() {
            if let Some(modes) = modes {
                // In the background it would stop the process.
                libc::signal(libc::SIGTTOU, libc::SIG_IGN);
                libc::tcsetattr(libc::STDOUT_FILENO, libc::TCSANOW, modes);
            }
            libc::write(libc::STDOUT_FILENO, words.as_ptr().cast(), words.len());
        }
        libc::raise(signal);
    }
}

/// Has `signal` end the process, after its last words. Ignored or blocked is inherited from the
/// parent, and would end nothing.
fn make_fatal(signal: c_int) -> io::Result<()> {
    let handler: extern "C" fn(c_int) = on_forced_end;
    let mut action = MaybeUninit::<libc::sigaction>::zeroed();
    // SAFETY: all zeroes is a valid `sigaction` with an empty mask, and the handler keeps to what is
    // async-signal-safe. Not deferred, the signal can still end the handler itself.
    let rc = unsafe {
        let action = action.assume_init_mut();
        action.sa_sigaction = handler as libc::sighandler_t;
        action.sa_flags = libc::SA_NODEFER;
        libc::sigaction(signal, action, std::ptr::null_mut())
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    mask(libc::SIG_UNBLOCK, signal)
}

/// Has reads of the terminal on standard input give what is there and never wait for more, as
/// crossterm's do in the middle of an escape sequence, and after one it does not know (the side
/// buttons of a mouse). The terminal is opened again for that: the open file the shell gave is
/// shared with the shell and others, and would not wait for them either. Where it cannot be opened,
/// all stays as it is.
pub fn read_without_waiting() {
    let mut name = [0 as c_char; 128];
    // SAFETY: the name is written within the buffer, NUL at the end. The descriptor is ours, and
    // takes the place of standard input, which stays open throughout.
    unsafe {
        if libc::ttyname_r(libc::STDIN_FILENO, name.as_mut_ptr(), name.len()) != 0 {
            return;
        }
        let fd = libc::open(name.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK | libc::O_NOCTTY | libc::O_CLOEXEC);
        if fd > libc::STDIN_FILENO {
            libc::dup2(fd, libc::STDIN_FILENO);
            libc::close(fd);
        }
    }
}

/// Puts a NUL in front of what the terminal sends next. It ends an escape sequence of which no more
/// comes (Alt-[), or the next key would be taken for its rest. On its own it is Ctrl-Space.
pub fn end_sequence(tty: BorrowedFd<'_>) {
    let nul: c_char = 0;
    // SAFETY: `tty` is open for the call, which reads one byte.
    unsafe { libc::ioctl(tty.as_raw_fd(), libc::TIOCSTI, &raw const nul) };
}

/// Drops what was typed or sent by the terminal and not read yet.
pub fn drop_input(fd: BorrowedFd<'_>) {
    // SAFETY: `fd` is open for the call, which fails on what is no terminal.
    unsafe { libc::tcflush(fd.as_raw_fd(), libc::TCIFLUSH) };
}

/// Runs `call`, and the kernel ends the process if that takes more than a second of CPU time.
/// Time spent asleep does not count.
pub fn end_if_spinning<T>(call: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let limit = |secs| {
        let none = libc::timeval { tv_sec: 0, tv_usec: 0 };
        let timer = libc::itimerval { it_interval: none, it_value: libc::timeval { tv_sec: secs, tv_usec: 0 } };
        // SAFETY: `timer` is a valid timer to read, and the old one is not asked for.
        let rc = unsafe { libc::setitimer(libc::ITIMER_PROF, &timer, std::ptr::null_mut()) };
        if rc == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    };
    make_fatal(libc::SIGPROF)?;
    limit(1)?;
    let result = call();
    limit(0)?;
    result
}

/// Has each of `signals` also start an alarm: the kernel ends the process if it is still here
/// `secs` later, whatever it is stuck in.
pub fn alarm_on(signals: &[c_int], secs: u32) -> io::Result<()> {
    make_fatal(libc::SIGALRM)?;
    for &signal in signals {
        let start = move || {
            // SAFETY: only sets a timer.
            unsafe { libc::alarm(secs) };
        };
        // SAFETY: `alarm` is async-signal-safe, and the handler does nothing else.
        unsafe { signal_hook::low_level::register(signal, start) }?;
    }
    Ok(())
}

static RESIZED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_resize(_: c_int) {
    RESIZED.store(true, Ordering::Relaxed);
}

/// Runs `setup`, then has SIGWINCH do nothing but set what [`resized`] tells, in place of the
/// handler `setup` installed, which never sees one.
pub fn take_resizes_from(setup: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    mask(libc::SIG_BLOCK, libc::SIGWINCH)?;
    let taken = setup().and_then(|()| watch_resizes());
    mask(libc::SIG_UNBLOCK, libc::SIGWINCH)?;
    taken
}

fn watch_resizes() -> io::Result<()> {
    let handler: extern "C" fn(c_int) = on_resize;
    let mut action = MaybeUninit::<libc::sigaction>::zeroed();
    // SAFETY: all zeroes is a valid `sigaction` (no flags, an empty mask), and the handler only
    // stores to an atomic.
    let rc = unsafe {
        let action = action.assume_init_mut();
        action.sa_sigaction = handler as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        libc::sigaction(libc::SIGWINCH, action, std::ptr::null_mut())
    };
    if rc == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Whether the terminal was resized since the last call.
pub fn resized() -> bool {
    RESIZED.swap(false, Ordering::Relaxed)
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

/// Fills `cores` with the CPU ticks of each core since boot: user, system, idle, nice. 32-bit
/// counters that wrap.
pub(crate) fn core_ticks(cores: &mut Vec<[u32; 4]>) -> io::Result<()> {
    const STATES: usize = libc::CPU_STATE_MAX as usize;
    let (mut count, mut len) = (0, 0);
    let mut info: libc::processor_info_array_t = std::ptr::null_mut();
    // SAFETY: the kernel allocates the array, and writes where it is and how long.
    let kr =
        unsafe { libc::host_processor_info(host(), libc::PROCESSOR_CPU_LOAD_INFO, &mut count, &mut info, &mut len) };
    if kr != libc::KERN_SUCCESS || info.is_null() {
        return Err(io::Error::other(format!("host_processor_info failed: kern_return {kr}")));
    }
    // SAFETY: the array is `len` ints long, and stays until it is deallocated below.
    let ticks = unsafe { std::slice::from_raw_parts(info, len as usize) };
    cores.clear();
    cores.extend(ticks.chunks_exact(STATES).take(count as usize).map(|t| {
        [libc::CPU_STATE_USER, libc::CPU_STATE_SYSTEM, libc::CPU_STATE_IDLE, libc::CPU_STATE_NICE]
            .map(|state| t[state as usize].cast_unsigned())
    }));
    #[allow(deprecated)] // libc points at the mach2 crate; the symbol itself is fine.
    // SAFETY: the array is this task's own memory, of this size, and nothing refers to it any more.
    unsafe {
        libc::vm_deallocate(libc::mach_task_self(), info as libc::vm_address_t, len as usize * mem::size_of::<c_int>())
    };
    if cores.is_empty() { Err(io::Error::other("host_processor_info gave no cores")) } else { Ok(()) }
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
    fn input_and_hangup_are_told_apart() {
        use std::io::Write;
        use std::os::fd::AsFd;
        let (near, mut far) = std::os::unix::net::UnixStream::pair().unwrap();
        let look = || wait_for_input(near.as_fd(), Duration::from_millis(1));
        assert_eq!(look(), Input::None);
        far.write_all(b"q").unwrap();
        assert_eq!(look(), Input::Ready);
        drop(far);
        assert_eq!(look(), Input::HungUp);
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
