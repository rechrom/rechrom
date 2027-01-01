//! Snapshot a completed native frame or request readback from an offscreen display.
use crate::{Command, Frame, TabTarget};
use std::{sync::mpsc, time::Duration};
use window_compositor::{CopyOutputResult, CopyOutputTarget, WindowFrame};

fn target(id: u64) -> Result<CopyOutputTarget, String> {
    match id {
        crate::CONTENT_TRACE_TARGET => Ok(CopyOutputTarget::Page),
        crate::TOOLBAR_TRACE_TARGET => Ok(CopyOutputTarget::Toolbar),
        3 => Ok(CopyOutputTarget::Root),
        _ => Err("target_id must be 1 (page), 2 (browser toolbar), or 3 (browser root)".into()),
    }
}

impl TabTarget {
    pub(super) fn read_frame(&self, target_id: u64) -> Result<Frame, String> {
        let target = target(target_id)?;
        let frame = if let Some(mailbox) = &self.window.mailbox {
            // Copy just one completed frame under both locks. The backend
            // encodes it after Display is free to publish the next frame.
            let _copy = browser_tracing::span("devtools", "Screenshot.CopyPixels");
            let active = self.window.target.lock().unwrap();
            if active.info.id != self.tab {
                return Err("Target is not active".into());
            }
            let frame = mailbox.lock().unwrap();
            copy_screenshot(frame.as_ref().ok_or("No completed frame")?, target)?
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
                target_id,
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

fn copy_screenshot(
    frame: &WindowFrame,
    target: CopyOutputTarget,
) -> Result<CopyOutputResult, String> {
    let surface = match target {
        CopyOutputTarget::Page => &frame.content,
        CopyOutputTarget::Toolbar if frame.toolbar.size().1 == 0 => {
            return Err("no toolbar in this window".into())
        }
        CopyOutputTarget::Toolbar => &frame.toolbar,
        CopyOutputTarget::Root => {
            let (toolbar_width, toolbar_height) = frame.toolbar.size();
            let (content_width, content_height) = frame.content.size();
            if toolbar_width != content_width {
                return Err("browser root child widths do not match".into());
            }
            let mut pixels =
                Vec::with_capacity(frame.toolbar.pixels().len() + frame.content.pixels().len());
            let regions = if frame.viewport.toolbar_at_bottom {
                [&frame.content, &frame.toolbar]
            } else {
                [&frame.toolbar, &frame.content]
            };
            for region in regions {
                pixels.extend_from_slice(region.pixels());
            }
            return Ok(CopyOutputResult {
                width: toolbar_width,
                height: toolbar_height + content_height,
                pixels,
                provenance: frame.provenance,
            });
        }
    };
    let (width, height) = surface.size();
    Ok(CopyOutputResult {
        width,
        height,
        pixels: surface.pixels().to_vec(),
        provenance: frame.provenance,
    })
}
