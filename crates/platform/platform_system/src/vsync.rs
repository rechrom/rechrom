//! Default clock selection for desktop and offscreen hosts.
use platform::vsync::{VSyncCallback, VSyncProvider};
use std::{
    io,
    time::{Duration, Instant},
};

mod timer;

fn validate_interval(interval: Duration) -> io::Result<()> {
    if interval.is_zero() || Instant::now().checked_add(interval).is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid frame interval",
        ));
    }
    Ok(())
}

/// Connect a desktop window's monitor. Fall back to its nominal interval
/// when the platform cannot supply hardware pulses.
pub fn display(
    display_id: Option<u32>,
    fallback_interval: Duration,
    create_timer: &platform::TimerProvider,
    notify: VSyncCallback,
) -> io::Result<Box<dyn VSyncProvider>> {
    validate_interval(fallback_interval)?;
    #[cfg(target_os = "macos")]
    match platform_macos::vsync::create(notify.clone(), fallback_interval, display_id) {
        Ok(source) => return Ok(source),
        Err(error) => eprintln!("vsync: CVDisplayLink unavailable; timer fallback: {error}"),
    }
    #[cfg(not(target_os = "macos"))]
    let _ = display_id;
    timer::TimerSource::create(notify, fallback_interval, create_timer()?)
}

/// Offscreen timing never opens a native display.
pub fn timer(
    interval: Duration,
    create_timer: &platform::TimerProvider,
    notify: VSyncCallback,
) -> io::Result<Box<dyn VSyncProvider>> {
    validate_interval(interval)?;
    timer::TimerSource::create(notify, interval, create_timer()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{mpsc, Arc};

    #[test]
    fn invalid_intervals_are_rejected_before_opening_a_clock() {
        let notify: VSyncCallback = Arc::new(|_| panic!("no clock should start"));
        let never: platform::TimerProvider = Arc::new(|| panic!("unexpected timer"));
        assert!(timer(Duration::ZERO, &never, notify.clone()).is_err());
        assert!(display(None, Duration::MAX, &never, notify).is_err());
    }

    #[test]
    fn offscreen_clock_propagates_timer_creation_failure() {
        let create: platform::TimerProvider = Arc::new(|| Err(io::ErrorKind::Unsupported.into()));
        let notify: VSyncCallback = Arc::new(|_| panic!("no timer was created"));
        let result = timer(Duration::from_millis(16), &create, notify);
        assert!(matches!(result, Err(error) if error.kind() == io::ErrorKind::Unsupported));
    }

    #[test]
    fn monitor_change_retimes_an_outstanding_pulse_without_another_request() {
        let (tx, rx) = mpsc::channel();
        let source = timer(
            Duration::from_secs(30),
            &platform::portable_timer_provider(),
            Arc::new(move |tick| tx.send(tick).unwrap()),
        )
        .unwrap();
        source.request_vsync();
        let interval = Duration::from_millis(8);
        source.set_interval(interval);
        let tick = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(tick.interval, interval);
        assert!(rx.recv_timeout(interval * 3).is_err());
    }

    #[test]
    fn offscreen_pulses_require_demand_and_stop_on_drop() {
        let (tx, rx) = mpsc::channel();
        let interval = Duration::from_millis(4);
        let source = timer(
            interval,
            &platform::portable_timer_provider(),
            Arc::new(move |tick| tx.send(tick).unwrap()),
        )
        .unwrap();
        for _ in 0..2 {
            assert!(matches!(
                rx.recv_timeout(interval * 3),
                Err(mpsc::RecvTimeoutError::Timeout)
            ));
            source.request_vsync();
            let pulse = rx.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(pulse.timer_fallback && pulse.display_time.is_none());
            assert_eq!(pulse.interval, interval);
        }
        drop(source);
        assert!(matches!(
            rx.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }
}
