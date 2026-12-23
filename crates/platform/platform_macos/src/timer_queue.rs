//! Darwin's precise one-shot timer and wake event.
use std::{
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    time::Instant,
};

const TIMER_WAKE_IDENT: u64 = 1;
const TIMER_TICK_IDENT: u64 = 2;

// Chromium's kPrecise DeadlineTimer reaches MessagePumpKqueue as a one-shot
// EVFILT_TIMER with no timer slack.  This standalone queue does not inherit
// Chromium's message-pump wake policy, so encode the same no-slack intent with
// NOTE_CRITICAL; otherwise Darwin applies about 5ms of default coalescing and
// consumes the compositor's late-input window before BeginFrame is delivered.

fn timer_event(ident: u64, filter: i16, flags: u16, fflags: u32, data: i64) -> libc::kevent64_s {
    libc::kevent64_s {
        ident,
        filter,
        flags,
        fflags,
        data,
        udata: 0,
        ext: [0; 2],
    }
}

fn change_timer_event(timer_queue: std::os::fd::RawFd, event: &libc::kevent64_s) -> io::Result<()> {
    let result = unsafe {
        libc::kevent64(
            timer_queue,
            event,
            1,
            std::ptr::null_mut(),
            0,
            libc::KEVENT_FLAG_NONE,
            std::ptr::null(),
        )
    };
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Both the worker and its control handle hold the queue alive until the
/// last wake has finished, including worker startup or wait failures.
pub struct TimerQueue(OwnedFd);

impl TimerQueue {
    pub fn new() -> io::Result<Self> {
        let fd = unsafe { libc::kqueue() };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: kqueue returned a fresh descriptor owned by this queue.
        let queue = Self(unsafe { OwnedFd::from_raw_fd(fd) });
        let wake = timer_event(
            TIMER_WAKE_IDENT,
            libc::EVFILT_USER,
            libc::EV_ADD | libc::EV_CLEAR,
            0,
            0,
        );
        change_timer_event(queue.0.as_raw_fd(), &wake)?;
        Ok(queue)
    }

    pub fn wake(&self) {
        let wake = timer_event(
            TIMER_WAKE_IDENT,
            libc::EVFILT_USER,
            0,
            libc::NOTE_TRIGGER,
            0,
        );
        let _ = change_timer_event(self.0.as_raw_fd(), &wake);
    }

    pub fn arm(&self, frame_time: Instant) -> io::Result<()> {
        let remaining = frame_time.saturating_duration_since(Instant::now());
        let microseconds = remaining
            .as_nanos()
            .div_ceil(1_000)
            .max(1)
            .min(i64::MAX as u128) as i64;
        let timer = timer_event(
            TIMER_TICK_IDENT,
            libc::EVFILT_TIMER,
            libc::EV_ADD | libc::EV_ONESHOT,
            libc::NOTE_USECONDS | libc::NOTE_CRITICAL,
            microseconds,
        );
        change_timer_event(self.0.as_raw_fd(), &timer)
    }

    /// True for the deadline, false for an explicit wake.
    pub fn wait(&self) -> io::Result<bool> {
        loop {
            let mut event = timer_event(0, 0, 0, 0, 0);
            let result = unsafe {
                libc::kevent64(
                    self.0.as_raw_fd(),
                    std::ptr::null(),
                    0,
                    &mut event,
                    1,
                    libc::KEVENT_FLAG_NONE,
                    std::ptr::null(),
                )
            };
            if result > 0 {
                if event.flags & libc::EV_ERROR != 0 && event.data != 0 {
                    return Err(io::Error::from_raw_os_error(event.data as i32));
                }
                return Ok(event.ident == TIMER_TICK_IDENT);
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }
}

impl platform::DeadlineTimer for TimerQueue {
    fn wake(&self) {
        TimerQueue::wake(self);
    }

    fn wait_until(&self, deadline: Option<Instant>) -> io::Result<()> {
        if let Some(deadline) = deadline {
            self.arm(deadline)?;
        }
        self.wait().map(|_| ())
    }
}
