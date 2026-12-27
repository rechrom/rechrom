//! core/page/link_highlight.cc. The page has one highlight. Paint owns
//! the geometry and the property node, cc owns the fade between commits.
use super::PageState;
use std::time::{Duration, Instant};

const MIN_VISIBLE: Duration = Duration::from_millis(100);
const FADE: Duration = Duration::from_millis(100);

#[derive(Clone, Copy)]
pub(in crate::page) struct LinkHighlight {
    client: u64,
    shown: Instant,
    fade_requested: bool,
    finish: Option<Instant>,
}

impl PageState {
    pub(in crate::page) fn SetTapHighlight(&self, target: Option<u64>) {
        let old = self.link_highlight.take();
        if target.is_none() && old.is_none() {
            return;
        }
        let frame = self.MainFrame();
        if let Some(old) = old {
            if old.finish.is_some() {
                if let Some(doc) = frame.CurrentDocument() {
                    doc.pending_property_animation_removals
                        .borrow_mut()
                        .insert(old.client);
                }
            }
        }
        let target = target.map(|node| {
            let client = foundation::NewUniqueObjectId();
            self.link_highlight.set(Some(LinkHighlight {
                client,
                shown: Instant::now(),
                fade_requested: false,
                finish: None,
            }));
            paint::mutation::TapHighlight {
                node_id: node,
                client_id: client,
            }
        });
        frame.ApplyInvalidation(
            self.ApplyPaintMutation(paint::PaintMutation::SetTapHighlight(target)),
        );
    }

    pub(in crate::page) fn FadeTapHighlight(&self) {
        let Some(mut highlight) = self.link_highlight.get() else {
            return;
        };
        if !highlight.fade_requested {
            highlight.fade_requested = true;
            self.link_highlight.set(Some(highlight));
            self.ScheduleVisualUpdate();
        }
    }

    pub(in crate::page) fn StartLinkHighlightAnimation(&self) -> std::io::Result<()> {
        let Some(mut highlight) = self.link_highlight.get() else {
            return Ok(());
        };
        if !highlight.fade_requested || highlight.finish.is_some() {
            return Ok(());
        }
        let now = Instant::now();
        let hold = MIN_VISIBLE.saturating_sub(now.saturating_duration_since(highlight.shown));
        let element = foundation::CompositorElementIdFromUniqueObjectId(
            highlight.client,
            foundation::CompositorElementIdNamespace::kPrimaryEffect,
        );
        let mutation = animation::compositor_animations::LinkHighlightFade(
            highlight.client,
            element.GetInternalValue(),
            hold,
            FADE,
            self.compositor_executor.TimeTicks(now),
        );
        if self.widget.ApplySourcePropertyAnimation(mutation)? {
            self.widget.DidMutateMainCompositor()?;
        }
        // No per-frame document updates. The page scheduler only needs
        // the end of the curve to release the recording and keyframe model.
        highlight.finish = Some(now + hold + FADE);
        self.link_highlight.set(Some(highlight));
        Ok(())
    }

    pub(in crate::page) fn LinkHighlightDeadline(&self) -> Option<Instant> {
        self.link_highlight.get()?.finish
    }
}
