//! Snapshot a completed native frame or request readback from an offscreen display.
use crate::inspection::ScreenshotTarget;
use crate::{Command, Frame, TabTarget};
use std::{sync::mpsc, time::Duration};
use window_compositor::CopyOutputTarget;

impl TabTarget {
    pub(super) fn read_frame(&self, surface: ScreenshotTarget) -> Result<Frame, String> {
        let target = match surface {
            ScreenshotTarget::Page => CopyOutputTarget::Page,
            ScreenshotTarget::Toolbar => CopyOutputTarget::Toolbar,
            ScreenshotTarget::Root => CopyOutputTarget::Root,
        };
        let frame = if let Some(mailbox) = &self.window.mailbox {
            // Copy just one completed frame under both locks. The backend
            // encodes it after Display is free to publish the next frame.
            let _copy = browser_tracing::span("devtools", "Screenshot.CopyPixels");
            let active = self.window.target.lock().unwrap();
            if active.info.id != self.tab {
                return Err("Target is not active".into());
            }
            let frame = mailbox.lock().unwrap();
            frame
                .as_ref()
                .ok_or("No completed frame")?
                .copy_output(target)?
        } else {
            // Offscreen Display retains the target. Read back on demand.
            let expected_viewport = *self.window.viewport.lock().unwrap();
            let (reply, result) = mpsc::channel();
            self.send(Command::CopyOutput {
                expected_viewport,
                target,
                reply,
            })?;
            result
                .recv_timeout(Duration::from_secs(10))
                .map_err(|e| e.to_string())??
        };
        if window_compositor::memory_diagnostics_enabled() {
            eprintln!(
                "pipeline-capture time_ns={} target={} provenance={:?}",
                window_compositor::diagnostic_time_ns(),
                surface as u64,
                frame.provenance
            );
        }
        Ok(Frame {
            width: frame.width,
            height: frame.height,
            pixels: frame.pixels,
            preserve_alpha: std::env::var("RECHROM_TRANSPARENT_BACKGROUND").as_deref() == Ok("1"),
        })
    }
}
