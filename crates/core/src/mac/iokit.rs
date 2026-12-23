//! IOKit and IOReport: the type of each core, how busy the GPU is, and the energy the Neural
//! Engine has used. Everything created or copied here is owned by a [`Cf`] or an [`Object`],
//! which releases it.

use std::ffi::{CStr, c_char, c_int, c_long, c_void};
use std::mem;
use std::ptr::{self, NonNull};
use std::sync::OnceLock;

use super::{clpc, sysctl_string};

type CfRef = *const c_void;
type IoObject = libc::mach_port_t;

const UTF8: u32 = 0x0800_0100;
const NUMBER_I64: c_long = 4;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeArrayCallBacks: c_void;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFRelease(object: CfRef);
    fn CFGetTypeID(object: CfRef) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFDataGetTypeID() -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFStringCreateWithCString(allocator: CfRef, text: *const c_char, encoding: u32) -> CfRef;
    fn CFStringGetCString(string: CfRef, buffer: *mut c_char, size: c_long, encoding: u32) -> u8;
    fn CFNumberCreate(allocator: CfRef, kind: c_long, value: *const c_void) -> CfRef;
    fn CFNumberGetValue(number: CfRef, kind: c_long, value: *mut c_void) -> u8;
    fn CFDataGetLength(data: CfRef) -> c_long;
    fn CFDataGetBytePtr(data: CfRef) -> *const u8;
    fn CFArrayCreateMutable(allocator: CfRef, capacity: c_long, callbacks: *const c_void) -> *mut c_void;
    fn CFArrayAppendValue(array: *mut c_void, value: CfRef);
    fn CFArrayGetCount(array: CfRef) -> c_long;
    fn CFArrayGetValueAtIndex(array: CfRef, index: c_long) -> CfRef;
    fn CFDictionaryCreateMutable(
        allocator: CfRef,
        capacity: c_long,
        keys: *const c_void,
        values: *const c_void,
    ) -> *mut c_void;
    fn CFDictionarySetValue(dictionary: *mut c_void, key: CfRef, value: CfRef);
    fn CFDictionaryGetValue(dictionary: CfRef, key: CfRef) -> CfRef;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(class: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingServices(main_port: IoObject, matching: *mut c_void, found: *mut IoObject) -> c_int;
    fn IOIteratorNext(iterator: IoObject) -> IoObject;
    fn IOObjectRelease(object: IoObject) -> c_int;
    fn IORegistryEntryFromPath(main_port: IoObject, path: *const c_char) -> IoObject;
    fn IORegistryEntryGetChildIterator(entry: IoObject, plane: *const c_char, found: *mut IoObject) -> c_int;
    fn IORegistryEntryGetRegistryEntryID(entry: IoObject, id: *mut u64) -> c_int;
    fn IORegistryEntryCreateCFProperty(entry: IoObject, key: CfRef, allocator: CfRef, options: u32) -> CfRef;
}

/// A CoreFoundation object of ours, released when dropped.
#[derive(Debug)]
struct Cf(NonNull<c_void>);

impl Drop for Cf {
    fn drop(&mut self) {
        // SAFETY: a `Cf` holds one reference, given up here and nowhere else.
        unsafe { CFRelease(self.0.as_ptr()) };
    }
}

impl Cf {
    /// Takes over what a function that creates or copies gave, if it gave anything.
    ///
    /// # Safety
    /// `object` is null, or a CoreFoundation object with a reference that is the caller's.
    unsafe fn owned(object: CfRef) -> Option<Self> {
        NonNull::new(object.cast_mut()).map(Self)
    }

    fn raw(&self) -> CfRef {
        self.0.as_ptr()
    }

    fn string(text: &CStr) -> Option<Self> {
        // SAFETY: `text` ends with a NUL, and the call copies it.
        unsafe { Self::owned(CFStringCreateWithCString(ptr::null(), text.as_ptr(), UTF8)) }
    }

    fn number(value: i64) -> Option<Self> {
        // SAFETY: `value` is the i64 the kind says, and the call copies it.
        unsafe { Self::owned(CFNumberCreate(ptr::null(), NUMBER_I64, (&raw const value).cast())) }
    }

    fn array(values: &[&Cf]) -> Option<Self> {
        // SAFETY: the callbacks are CoreFoundation's own and have the array retain its values, each
        // a live object.
        unsafe {
            let array = Self::owned(CFArrayCreateMutable(ptr::null(), 0, &raw const kCFTypeArrayCallBacks))?;
            for value in values {
                CFArrayAppendValue(array.0.as_ptr(), value.raw());
            }
            Some(array)
        }
    }

    /// A dictionary that can be changed, as IOReport asks for.
    fn dictionary(pairs: &[(&CStr, &Cf)]) -> Option<Self> {
        // SAFETY: as in `array`, for the keys too.
        unsafe {
            let dictionary = Self::owned(CFDictionaryCreateMutable(
                ptr::null(),
                0,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            ))?;
            for (key, value) in pairs {
                CFDictionarySetValue(dictionary.0.as_ptr(), Self::string(key)?.raw(), value.raw());
            }
            Some(dictionary)
        }
    }

    fn view(&self) -> View<'_> {
        View { object: self.0, owner: std::marker::PhantomData }
    }
}

/// A CoreFoundation object that belongs to another, and lives as long as that one.
#[derive(Clone, Copy)]
struct View<'a> {
    object: NonNull<c_void>,
    owner: std::marker::PhantomData<&'a Cf>,
}

impl<'a> View<'a> {
    /// # Safety
    /// `object` is null, or a CoreFoundation object that lives as long as `'a`.
    unsafe fn borrowed(object: CfRef) -> Option<Self> {
        NonNull::new(object.cast_mut()).map(|object| Self { object, owner: std::marker::PhantomData })
    }

    /// The object, when it is of the type `id` names.
    fn of(self, id: unsafe extern "C" fn() -> usize) -> Option<CfRef> {
        // SAFETY: the object is live, and the type functions take nothing.
        unsafe { (CFGetTypeID(self.object.as_ptr()) == id()).then_some(self.object.as_ptr().cast_const()) }
    }

    fn get(self, key: &CStr) -> Option<View<'a>> {
        let dictionary = self.of(CFDictionaryGetTypeID)?;
        let key = Cf::string(key)?;
        // SAFETY: a live dictionary, which keeps the value it gives.
        unsafe { Self::borrowed(CFDictionaryGetValue(dictionary, key.raw())) }
    }

    fn items(self) -> Vec<View<'a>> {
        let Some(array) = self.of(CFArrayGetTypeID) else { return Vec::new() };
        // SAFETY: a live array, which keeps its values, asked for within its count.
        unsafe {
            (0..CFArrayGetCount(array)).filter_map(|i| Self::borrowed(CFArrayGetValueAtIndex(array, i))).collect()
        }
    }

    fn integer(self) -> Option<i64> {
        let number = self.of(CFNumberGetTypeID)?;
        let mut value = 0i64;
        // SAFETY: a live number, and room for the i64 the kind says.
        let exact = unsafe { CFNumberGetValue(number, NUMBER_I64, (&raw mut value).cast()) };
        (exact != 0).then_some(value)
    }

    fn text(self) -> Option<String> {
        let string = self.of(CFStringGetTypeID)?;
        let mut buffer = [0u8; 128];
        // SAFETY: a live string, and a buffer of the length given.
        let fits = unsafe { CFStringGetCString(string, buffer.as_mut_ptr().cast(), buffer.len() as c_long, UTF8) };
        if fits == 0 {
            return None;
        }
        Some(CStr::from_bytes_until_nul(&buffer).ok()?.to_string_lossy().into_owned())
    }

    /// Text that the device tree keeps as bytes, NUL at the end.
    fn text_of_data(self) -> Option<String> {
        let data = self.of(CFDataGetTypeID)?;
        // SAFETY: a live data object, whose bytes are as many as its length and stay for the call.
        let bytes = unsafe {
            let (bytes, len) = (CFDataGetBytePtr(data), CFDataGetLength(data));
            if bytes.is_null() || len <= 0 {
                return None;
            }
            std::slice::from_raw_parts(bytes, len as usize)
        };
        Some(String::from_utf8_lossy(bytes).trim_end_matches('\0').to_owned())
    }
}

/// An IOKit object of ours, released when dropped.
#[derive(Debug)]
struct Object(IoObject);

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: an `Object` holds one reference, given up here and nowhere else.
        unsafe { IOObjectRelease(self.0) };
    }
}

impl Object {
    fn owned(object: IoObject) -> Option<Self> {
        (object != 0).then_some(Self(object))
    }

    /// What is left in an iterator.
    fn rest(&self) -> Vec<Object> {
        // SAFETY: a live iterator, which gives a reference of ours, and 0 at its end.
        std::iter::from_fn(|| Self::owned(unsafe { IOIteratorNext(self.0) })).collect()
    }

    fn property(&self, key: &CStr) -> Option<Cf> {
        let key = Cf::string(key)?;
        // SAFETY: a live entry; the call gives a copy or null.
        unsafe { Cf::owned(IORegistryEntryCreateCFProperty(self.0, key.raw(), ptr::null(), 0)) }
    }
}

/// Every service of a driver class, those of its subclasses too.
fn services(class: &CStr) -> Vec<Object> {
    let mut found = 0;
    // SAFETY: the class name ends with a NUL; the call takes over the dictionary, null or not, and
    // writes an iterator to `found`.
    let rc = unsafe { IOServiceGetMatchingServices(0, IOServiceMatching(class.as_ptr()), &mut found) };
    if rc != 0 {
        return Vec::new();
    }
    Object::owned(found).map(|i| i.rest()).unwrap_or_default()
}

/// The number of each core and the type of its cluster (`P`, `M` or `E`), as the device tree of a
/// Mac with Apple Silicon has them. Cores that do not say both are left out.
pub(crate) fn core_types() -> Vec<(usize, String)> {
    // SAFETY: the path ends with a NUL.
    let Some(cpus) = Object::owned(unsafe { IORegistryEntryFromPath(0, c"IODeviceTree:/cpus".as_ptr()) }) else {
        return Vec::new();
    };
    let mut found = 0;
    // SAFETY: a live entry and a name of a plane; the call writes an iterator to `found`.
    let rc = unsafe { IORegistryEntryGetChildIterator(cpus.0, c"IODeviceTree".as_ptr(), &mut found) };
    if rc != 0 {
        return Vec::new();
    }
    let cores = Object::owned(found).map(|i| i.rest()).unwrap_or_default();
    let core = |c: &Object| {
        let number = c.property(c"logical-cpu-id")?.view().integer()?;
        Some((usize::try_from(number).ok()?, c.property(c"cluster-type")?.view().text_of_data()?))
    };
    cores.iter().filter_map(core).collect()
}

/// The GPUs of this Mac.
#[derive(Debug)]
pub(crate) struct Gpus(Vec<Object>);

impl Gpus {
    pub(crate) fn open() -> Self {
        Self(services(c"IOAccelerator"))
    }

    /// How busy the busiest one is, in percent, or `None` when no driver says.
    pub(crate) fn busy(&self) -> Option<u8> {
        let busy = |gpu: &Object| {
            let figures = gpu.property(c"PerformanceStatistics")?;
            let percent = figures.view().get(c"Device Utilization %")?.integer()?;
            u8::try_from(percent.min(100)).ok()
        };
        self.0.iter().filter_map(busy).max()
    }
}

type CopyGroup = unsafe extern "C" fn(CfRef, CfRef, u64, u64, u64) -> CfRef;
type Subscribe = unsafe extern "C" fn(CfRef, *mut c_void, *mut CfRef, u64, CfRef) -> CfRef;
type Take = unsafe extern "C" fn(CfRef, *mut c_void, CfRef) -> CfRef;
type Describe = unsafe extern "C" fn(CfRef) -> CfRef;
type Value = unsafe extern "C" fn(CfRef, c_int) -> i64;

/// The functions of IOReport. It is a private library with no header, so it is loaded at run time
/// and lowtide works without it.
struct IoReport {
    copy_group: CopyGroup,
    subscribe: Subscribe,
    take: Take,
    name: Describe,
    unit: Describe,
    value: Value,
}

/// Looks `name` up in a loaded library.
///
/// # Safety
/// `F` is the type of the function pointer of that name.
unsafe fn function<F>(library: *mut c_void, name: &CStr) -> Option<F> {
    const { assert!(mem::size_of::<F>() == mem::size_of::<*mut c_void>()) };
    // SAFETY: the library is loaded, and the name ends with a NUL.
    let found = unsafe { libc::dlsym(library, name.as_ptr()) };
    // SAFETY: as the caller says, for a pointer that is there.
    (!found.is_null()).then(|| unsafe { mem::transmute_copy::<*mut c_void, F>(&found) })
}

fn io_report() -> Option<&'static IoReport> {
    static LIBRARY: OnceLock<Option<IoReport>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            // SAFETY: a system library, loaded once and never closed, and the functions have these
            // types in every tool that uses them.
            unsafe {
                let library = libc::dlopen(c"/usr/lib/libIOReport.dylib".as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
                if library.is_null() {
                    return None;
                }
                Some(IoReport {
                    copy_group: function(library, c"IOReportCopyChannelsInGroup")?,
                    subscribe: function(library, c"IOReportCreateSubscription")?,
                    take: function(library, c"IOReportCreateSamples")?,
                    name: function(library, c"IOReportChannelGetChannelName")?,
                    unit: function(library, c"IOReportChannelGetUnitLabel")?,
                    value: function(library, c"IOReportSimpleGetIntegerValue")?,
                })
            }
        })
        .as_ref()
}

impl IoReport {
    /// The name or the unit of a channel.
    fn describe(&self, how: Describe, channel: View<'_>) -> Option<String> {
        let channel = channel.of(CFDictionaryGetTypeID)?;
        // SAFETY: a live channel, which keeps the string it gives.
        unsafe { View::borrowed(how(channel)) }?.text()
    }
}

const CHANNELS: &CStr = c"IOReportChannels";

/// Where a release of macOS keeps the energy of the Neural Engine.
#[derive(Debug, PartialEq, Eq)]
enum Source {
    EnergyModel,
    Clpc27,
}

/// `None` for a release that lowtide does not know: its counters may have moved again, and the
/// wrong one would pass for the Neural Engine.
fn source(release: &str) -> Option<Source> {
    match release.split('.').next()?.parse::<u32>().ok()? {
        ..=26 => Some(Source::EnergyModel),
        27 => Some(Source::Clpc27),
        _ => None,
    }
}

/// The names are `ANE`, `ANE0` and, on an Ultra, `ANE0_1`.
fn is_ane(channel: &str) -> bool {
    channel.starts_with("ANE")
}

/// Nanojoules in one of `unit`.
fn nanojoules(unit: &str) -> Option<u64> {
    match unit.trim() {
        "mJ" => Some(1_000_000),
        "uJ" => Some(1_000),
        "nJ" => Some(1),
        _ => None,
    }
}

/// The energy counter of the Neural Engine, subscribed to on its own.
#[derive(Debug)]
pub(crate) struct AneEnergy {
    subscription: Cf,
    channels: Cf,
}

impl AneEnergy {
    /// `None` where it cannot be read: a chip or a macOS lowtide does not know, or no IOReport.
    pub(crate) fn open() -> Option<Self> {
        let report = io_report()?;
        let wanted = match source(&sysctl_string(c"kern.osproductversion").ok()?)? {
            Source::EnergyModel => Self::listed(report)?,
            Source::Clpc27 => Self::unlisted()?,
        };
        Self::subscribe(report, &wanted)
    }

    /// `wanted` is a dictionary of channels that can be changed.
    fn subscribe(report: &IoReport, wanted: &Cf) -> Option<Self> {
        let mut channels = ptr::null();
        // SAFETY: what the call gives, and what it writes to `channels`, are ours.
        let (subscription, channels) = unsafe {
            let made = (report.subscribe)(ptr::null(), wanted.0.as_ptr(), &mut channels, 0, ptr::null());
            (Cf::owned(made), Cf::owned(channels))
        };
        Some(Self { subscription: subscription?, channels: channels? })
    }

    /// Up to macOS 26: the channels of the group `Energy Model` that are the Neural Engine's.
    fn listed(report: &IoReport) -> Option<Cf> {
        let group = Cf::string(c"Energy Model")?;
        // SAFETY: a live string; the call gives a copy or null.
        let all = unsafe { Cf::owned((report.copy_group)(group.raw(), ptr::null(), 0, 0, 0)) }?;
        let list = Cf::array(&[])?;
        let mut any = false;
        for channel in all.view().get(CHANNELS)?.items() {
            if report.describe(report.name, channel).is_some_and(|name| is_ane(&name)) {
                // SAFETY: an array that can be changed, which retains the live channel.
                unsafe { CFArrayAppendValue(list.0.as_ptr(), channel.object.as_ptr()) };
                any = true;
            }
        }
        if !any {
            return None;
        }
        Cf::dictionary(&[(CHANNELS, &list)])
    }

    /// macOS 27: the counter of the chip's CLPC driver, which IOReport does not list but gives when
    /// it is asked for by id. One it does not have is left out of the samples.
    fn unlisted() -> Option<Cf> {
        let driver = services(c"AppleCLPC").into_iter().next()?;
        let id = clpc::ane_id_27(&driver.property(c"CFBundleIdentifier")?.view().text()?)?;
        let mut entry = 0u64;
        // SAFETY: a live entry, and room for its id.
        if unsafe { IORegistryEntryGetRegistryEntryID(driver.0, &mut entry) } != 0 {
            return None;
        }
        // One plain integer, of the category power, counted in nJ (IOReportTypes.h of XNU).
        let (kind, unit) = (1 | 2 << 16 | 1 << 32, 3 << 56 | 118 << 32);
        let legend = Cf::array(&[&Cf::number(id.cast_signed())?, &Cf::number(kind)?, &Cf::string(c"ANE")?])?;
        let channel = Cf::dictionary(&[
            (c"DriverID", &Cf::number(entry.cast_signed())?),
            (c"DriverName", &Cf::string(c"AppleCLPC")?),
            (c"IOReportGroupName", &Cf::string(c"CLPC")?),
            (c"IOReportSubGroupName", &Cf::string(c"Energy Counters")?),
            (c"IOReportChannelInfo", &Cf::dictionary(&[(c"IOReportChannelUnit", &Cf::number(unit)?)])?),
            (c"LegendChannel", &legend),
        ])?;
        Cf::dictionary(&[(CHANNELS, &Cf::array(&[&channel])?)])
    }

    /// Nanojoules used since some moment before, or `None` when the counter is not there.
    pub(crate) fn nanojoules(&self) -> Option<u64> {
        let report = io_report()?;
        // SAFETY: the subscription and the channels it gave; the sample is ours.
        let sample =
            unsafe { Cf::owned((report.take)(self.subscription.raw(), self.channels.0.as_ptr(), ptr::null())) }?;
        let mut sum = None;
        for channel in sample.view().get(CHANNELS)?.items() {
            if !report.describe(report.name, channel).is_some_and(|name| is_ane(&name)) {
                continue;
            }
            let unit = nanojoules(&report.describe(report.unit, channel)?)?;
            // SAFETY: a live channel with a plain integer in it. An error is a negative value.
            let value = unsafe { (report.value)(channel.object.as_ptr(), 0) };
            sum = Some(u64::try_from(value).ok()?.checked_mul(unit)?.checked_add(sum.unwrap_or(0))?);
        }
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_releases_have_a_source() {
        assert_eq!(source("15.7.1"), Some(Source::EnergyModel));
        assert_eq!(source("26.6.2"), Some(Source::EnergyModel));
        assert_eq!(source("27.0"), Some(Source::Clpc27));
        assert_eq!(source("27.2.1"), Some(Source::Clpc27));
        for unknown in ["28.0", "127.1", "", "beta"] {
            assert_eq!(source(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn energy_is_counted_in_nanojoules() {
        assert_eq!(nanojoules("mJ"), Some(1_000_000));
        assert_eq!(nanojoules(" nJ "), Some(1));
        assert_eq!(nanojoules("events"), None);
    }

    #[test]
    fn objects_give_back_what_went_in() {
        let list = Cf::array(&[&Cf::number(-7).unwrap(), &Cf::string(c"ANE").unwrap()]).unwrap();
        let all = Cf::dictionary(&[(CHANNELS, &list)]).unwrap();
        let items = all.view().get(CHANNELS).unwrap().items();
        assert_eq!((items[0].integer(), items[1].text().as_deref()), (Some(-7), Some("ANE")));
        // Of another type, or not there.
        assert_eq!((items[0].text(), items[1].integer(), items[1].text_of_data()), (None, None, None));
        assert!(all.view().get(c"nothing").is_none() && items[0].get(CHANNELS).is_none());
        assert!(all.view().items().is_empty());
    }

    /// The path of macOS 26, on any Mac that has the group: on macOS 27 its counter stays at 0.
    #[test]
    fn the_energy_model_can_be_sampled_where_it_is_listed() {
        let Some(report) = io_report() else { return };
        let Some(wanted) = AneEnergy::listed(report) else { return };
        let Some(energy) = AneEnergy::subscribe(report, &wanted) else { return };
        assert!(energy.nanojoules().is_some());
    }
}
