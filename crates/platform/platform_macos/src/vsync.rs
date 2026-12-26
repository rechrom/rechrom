//! CoreVideo display timing and display changes. The link owns no frame IDs,
//! Page demand or browser scheduling decisions.
use platform::vsync::{VSyncCallback, VSyncProvider, VSyncTick};
use std::ffi::c_void;
use std::io;
use std::sync::atomic::Ordering;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Correlate a diagnostic external WindowServer timestamp with tracing's
/// Instant clock. Used only by the opt-in optical presentation probe.
pub fn sample_host_clock() -> (Instant, f64) {
    #[repr(C)]
    #[derive(Default)]
    struct Timebase {
        numer: u32,
        denom: u32,
    }
    extern "C" {
        fn mach_absolute_time() -> u64;
        fn mach_timebase_info(info: *mut Timebase) -> i32;
    }
    static TIMEBASE: std::sync::OnceLock<Timebase> = std::sync::OnceLock::new();
    let timebase = TIMEBASE.get_or_init(|| {
        let mut value = Timebase::default();
        // Darwin's system timebase is fixed; this does not read display state.
        assert_eq!(unsafe { mach_timebase_info(&mut value) }, 0);
        assert_ne!(value.denom, 0);
        value
    });
    let before = Instant::now();
    let ticks = unsafe { mach_absolute_time() };
    let after = Instant::now();
    let nanos = u128::from(ticks) * u128::from(timebase.numer) / u128::from(timebase.denom);
    (before + after.duration_since(before) / 2, nanos as f64)
}

// Exact CVBase.h ABI, including the embedded CVSMPTETime.
#[repr(C)]
struct SmpteTime {
    subframes: i16,
    subframe_divisor: i16,
    counter: u32,
    kind: u32,
    flags: u32,
    hours: i16,
    minutes: i16,
    seconds: i16,
    frames: i16,
}
#[repr(C)]
struct TimeStamp {
    version: u32,
    video_time_scale: i32,
    video_time: i64,
    host_time: u64,
    rate_scalar: f64,
    video_refresh_period: i64,
    smpte_time: SmpteTime,
    flags: u64,
    reserved: u64,
}
#[repr(C)]
struct CvTime {
    value: i64,
    scale: i32,
    flags: i32,
}
#[repr(C)]
#[derive(Default)]
struct MachTimebase {
    numer: u32,
    denom: u32,
}
type Link = *mut c_void;
type Callback = unsafe extern "C" fn(
    Link,
    *const TimeStamp,
    *const TimeStamp,
    u64,
    *mut u64,
    *mut c_void,
) -> i32;
#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    fn CVDisplayLinkCreateWithCGDisplay(display: u32, link: *mut Link) -> i32;
    fn CVDisplayLinkGetCurrentCGDisplay(link: Link) -> u32;
    fn CVDisplayLinkSetOutputCallback(link: Link, callback: Callback, context: *mut c_void) -> i32;
    fn CVDisplayLinkGetNominalOutputVideoRefreshPeriod(link: Link) -> CvTime;
    fn CVDisplayLinkStart(link: Link) -> i32;
    fn CVDisplayLinkStop(link: Link) -> i32;
    fn CVDisplayLinkIsRunning(link: Link) -> u8;
    fn CVDisplayLinkRelease(link: Link);
}
extern "C" {
    fn mach_absolute_time() -> u64;
    fn mach_timebase_info(info: *mut MachTimebase) -> i32;
}

struct CallbackState {
    switching_display: AtomicBool,
    active_link: AtomicUsize,
    enqueue: VSyncCallback,
    timebase: MachTimebase,
    nominal_interval: Mutex<Duration>,
}

impl CallbackState {
    fn host_duration(&self, ticks: u64) -> Option<Duration> {
        let nanos =
            u128::from(ticks) * u128::from(self.timebase.numer) / u128::from(self.timebase.denom);
        Some(Duration::from_nanos(u64::try_from(nanos).ok()?))
    }
    fn host_clock_sample(&self) -> (u64, Instant) {
        // The host clock is Mach absolute time (CVBase.h). Map its actual
        // timestamp into Instant, with a bracketed clock read so this also
        // remains valid across system sleep.
        let before = Instant::now();
        let host_now = unsafe { mach_absolute_time() };
        let after = Instant::now();
        (host_now, before + after.duration_since(before) / 2)
    }
    fn frame_time(&self, stamp: &TimeStamp, host_now: u64, instant: Instant) -> Option<Instant> {
        if stamp.flags & (1 << 1) == 0 {
            return None;
        }
        if stamp.host_time >= host_now {
            instant.checked_add(self.host_duration(stamp.host_time - host_now)?)
        } else {
            instant.checked_sub(self.host_duration(host_now - stamp.host_time)?)
        }
    }
}

fn interval(stamp: &TimeStamp) -> Option<Duration> {
    if stamp.flags & (1 << 3) == 0 || stamp.video_refresh_period <= 0 || stamp.video_time_scale <= 0
    {
        return None;
    }
    let nanos = u128::try_from(stamp.video_refresh_period).ok()? * 1_000_000_000
        / u128::try_from(stamp.video_time_scale).ok()?;
    let duration = Duration::from_nanos(u64::try_from(nanos).ok()?);
    if duration.is_zero() {
        None
    } else {
        Some(duration)
    }
}

unsafe extern "C" fn callback(
    link: Link,
    now: *const TimeStamp,
    output: *const TimeStamp,
    _flags: u64,
    _flags_out: *mut u64,
    context: *mut c_void,
) -> i32 {
    // CVDisplayLinkStop synchronizes callbacks before the context is freed.
    // Only enqueue on the owner thread, as Chromium's PostTask does here.
    let state = unsafe { &*context.cast::<CallbackState>() };
    if state.switching_display.load(Ordering::Acquire)
        || state.active_link.load(Ordering::Acquire) != link as usize
    {
        return 0;
    }
    let now = unsafe { now.as_ref() };
    let output = unsafe { output.as_ref() };
    // Use one clock mapping for both callback and output timestamps so
    // their difference retains the source target-display phase.
    let (host_now, instant) = state.host_clock_sample();
    let frame_time = now
        .and_then(|stamp| state.frame_time(stamp, host_now, instant))
        .unwrap_or_else(Instant::now);
    let display_time = output.and_then(|stamp| state.frame_time(stamp, host_now, instant));
    let interval = now
        .and_then(interval)
        .or_else(|| output.and_then(interval))
        .unwrap_or_else(|| *state.nominal_interval.lock().unwrap());
    // CVDisplayLinkStop waits for in-flight callbacks. During a switch the
    // replacement link can be running before it becomes the active link.
    if !state.switching_display.load(Ordering::Acquire)
        && state.active_link.load(Ordering::Acquire) == link as usize
    {
        (state.enqueue)(VSyncTick {
            timestamp: frame_time,
            interval,
            display_time,
            animation_tick: true,
            timer_fallback: false,
        });
    }
    0
}

struct DisplayLinkState {
    link: usize,
    display_id: u32,
}

struct DisplaySource {
    // Opaque CoreVideo handle: used only through the thread-safe display-link
    // API and released after stopping. No unsafe Send/Sync implementations.
    source: Mutex<DisplayLinkState>,
    context: usize,
    state: Arc<CallbackState>,
}
impl VSyncProvider for DisplaySource {
    // Keep sampling the physical phase for missed BeginFrame demand.
    fn request_vsync(&self) {}

    fn set_display(&self, display_id: u32) -> io::Result<()> {
        let mut source = self.source.lock().unwrap();
        if source.display_id == display_id {
            return Ok(());
        }
        let link = open_link(display_id)?;
        let result =
            unsafe { CVDisplayLinkSetOutputCallback(link, callback, self.context as *mut c_void) };
        if result != 0 {
            unsafe {
                CVDisplayLinkRelease(link);
            }
            return Err(io::Error::other(format!(
                "CVDisplayLinkSetOutputCallback: {result}"
            )));
        }
        // Verify the new source before stopping the old one. Inactive links
        // cannot consume demand; a failed switch keeps the old valid source.
        self.state.switching_display.store(true, Ordering::Release);
        let result = (|| {
            if let Err(error) = start_link(link) {
                discard_link(link, &self.state);
                return Err(error);
            }
            let previous = source.link as Link;
            let stopped = unsafe { CVDisplayLinkStop(previous) };
            if unsafe { CVDisplayLinkIsRunning(previous) } != 0 {
                discard_link(link, &self.state);
                return Err(io::Error::other(format!(
                    "CVDisplayLinkStop previous display: {stopped}"
                )));
            }
            let fallback = *self.state.nominal_interval.lock().unwrap();
            *self.state.nominal_interval.lock().unwrap() = nominal_interval(link, fallback);
            source.link = link as usize;
            source.display_id = display_id;
            self.state
                .active_link
                .store(link as usize, Ordering::Release);
            unsafe {
                CVDisplayLinkRelease(previous);
            }
            if std::env::var_os("BROWSER_PROFILE_FRAMES").is_some() {
                let interval = *self.state.nominal_interval.lock().unwrap();
                eprintln!("begin-frame-source mode=cv-display-link event=rebind display_id={display_id} nominal_interval_ms={:.3}", interval.as_secs_f64() * 1000.0);
            }
            Ok(())
        })();
        self.state.switching_display.store(false, Ordering::Release);
        result
    }
}

impl Drop for DisplaySource {
    fn drop(&mut self) {
        self.state.switching_display.store(true, Ordering::Release);
        unsafe {
            let link = self.source.get_mut().unwrap().link as Link;
            CVDisplayLinkStop(link);
            if CVDisplayLinkIsRunning(link) == 0 {
                CVDisplayLinkRelease(link);
                drop(Arc::from_raw(self.context as *const CallbackState));
            } else {
                // An unexpected OS stop failure must not free callback memory.
                // Keep the source handle/context alive rather than permit UAF.
                eprintln!(
                    "begin_frame_source: CVDisplayLinkStop failed; retaining callback context"
                );
            }
        }
    }
}

fn open_link(display_id: u32) -> io::Result<Link> {
    if display_id == 0 {
        return Err(io::Error::other("window has no valid display ID"));
    }
    let mut link: Link = std::ptr::null_mut();
    let result = unsafe { CVDisplayLinkCreateWithCGDisplay(display_id, &mut link) };
    if result != 0 || link.is_null() {
        return Err(io::Error::other(format!(
            "CVDisplayLinkCreateWithCGDisplay: {result}"
        )));
    }
    if unsafe { CVDisplayLinkGetCurrentCGDisplay(link) } == 0 {
        unsafe {
            CVDisplayLinkRelease(link);
        }
        return Err(io::Error::other("CVDisplayLink has no current display"));
    }
    Ok(link)
}

fn nominal_interval(link: Link, fallback_interval: Duration) -> Duration {
    let nominal = unsafe { CVDisplayLinkGetNominalOutputVideoRefreshPeriod(link) };
    let interval = if nominal.flags & 1 == 0 && nominal.value > 0 && nominal.scale > 0 {
        Duration::from_secs_f64(nominal.value as f64 / nominal.scale as f64)
    } else {
        fallback_interval
    };
    if interval.is_zero() {
        fallback_interval
    } else {
        interval
    }
}

fn start_link(link: Link) -> io::Result<()> {
    let result = unsafe { CVDisplayLinkStart(link) };
    if result != 0 && unsafe { CVDisplayLinkIsRunning(link) } == 0 {
        Err(io::Error::other(format!("CVDisplayLinkStart: {result}")))
    } else {
        Ok(())
    }
}

fn discard_link(link: Link, state: &Arc<CallbackState>) {
    unsafe {
        if CVDisplayLinkIsRunning(link) != 0 {
            CVDisplayLinkStop(link);
        }
        if CVDisplayLinkIsRunning(link) == 0 {
            CVDisplayLinkRelease(link);
        } else {
            // An OS stop failure leaves an inactive callback alive. Its
            // active_link check suppresses demand, and this extra strong
            // reference protects the original raw callback context.
            let _ = Arc::into_raw(state.clone());
            eprintln!(
                "begin_frame_source: inactive CVDisplayLinkStop failed; retaining callback context"
            );
        }
    }
}

pub fn create(
    enqueue: VSyncCallback,
    fallback_interval: Duration,
    display_id: Option<u32>,
) -> io::Result<Box<dyn VSyncProvider>> {
    let mut timebase = MachTimebase::default();
    if unsafe { mach_timebase_info(&mut timebase) } != 0
        || timebase.denom == 0
        || timebase.numer == 0
    {
        return Err(io::Error::other("mach_timebase_info failed"));
    }
    let display_id = display_id.ok_or_else(|| io::Error::other("window has no current display"))?;
    let link = open_link(display_id)?;
    let state = Arc::new(CallbackState {
        switching_display: AtomicBool::new(false),
        active_link: AtomicUsize::new(link as usize),
        enqueue,
        timebase,
        nominal_interval: Mutex::new(nominal_interval(link, fallback_interval)),
    });
    let context = Arc::into_raw(state.clone()) as usize;
    let source = DisplaySource {
        source: Mutex::new(DisplayLinkState {
            link: link as usize,
            display_id,
        }),
        context,
        state,
    };
    let result = unsafe { CVDisplayLinkSetOutputCallback(link, callback, context as *mut c_void) };
    if result != 0 {
        return Err(io::Error::other(format!(
            "CVDisplayLinkSetOutputCallback: {result}"
        )));
    }
    start_link(link)?;
    if std::env::var_os("BROWSER_PROFILE_FRAMES").is_some() {
        let interval = *source.state.nominal_interval.lock().unwrap();
        eprintln!("begin-frame-source mode=cv-display-link event=create display_id={display_id} nominal_interval_ms={:.3}", interval.as_secs_f64() * 1000.0);
    }
    Ok(Box::new(source))
}
