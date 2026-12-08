//! The frame-tree walks of user activation: Frame::
//! NotifyUserActivationInFrameTree (frame.cc:306-344) and LocalFrame::
//! ConsumeHistoryUserActivation (local_frame.cc:3083-3092), over the Page's
//! FrameTree as the frame's FrameHost exposes it. Each frame's own
//! activation state (UserActivationState, the history activation) stays on
//! that frame's Interaction; these walks only decide which frames it reaches,
//! in Blink's order.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/frame/frame.cc,
//! third_party/blink/renderer/core/frame/local_frame.cc.
use interaction_hit_testing::frame::{FrameHost, InteractionFrameId};

/// The frame's SecurityOrigin (its Document's SecurityContext), read
/// through its view; None for a frame without a view.
fn FrameOrigin(
    host: &dyn FrameHost,
    frame: InteractionFrameId,
) -> Option<std::rc::Rc<dyn weborigin::security::SecurityOriginOwner>> {
    host.ReadFrameView(frame, |view| {
        let origin: std::rc::Rc<dyn weborigin::security::SecurityOriginOwner> =
            view.dom.GetDocument().SecurityContext().Origin().clone();
        origin
    })
    .ok()
}

/// Every LocalFrame of the Page's tree in tree order (Frame::Tree().
/// TraverseNext from Page::MainFrame).
pub fn LocalFramesInTreeOrder(host: &dyn FrameHost) -> Vec<InteractionFrameId> {
    let mut frames = Vec::new();
    let mut pending = vec![host.Root()];
    while let Some(frame) = pending.pop() {
        frames.push(frame);
        let children = host.Children(frame);
        pending.extend(children.into_iter().rev());
    }
    frames
}

/// Frame::NotifyUserActivationInFrameTree (frame.cc:306-344): `frame` and
/// its ancestors first, then every local frame of the Page whose origin the
/// source frame's origin can access. `activate` runs once per reached frame
/// visit, in that order (a same-origin ancestor is reached again, as Blink's
/// second walk reaches it).
pub fn NotifyUserActivationInFrameTree(
    host: &dyn FrameHost,
    frame: InteractionFrameId,
    activate: &mut dyn FnMut(InteractionFrameId),
) {
    let mut current = Some(frame);
    while let Some(ancestor) = current {
        activate(ancestor);
        current = host.Parent(ancestor);
    }
    // The source frame's origin, then each local frame it can access
    // (frame.cc:322-341, SecurityOrigin::CanAccess).
    let Some(origin) = FrameOrigin(host, frame) else {
        return;
    };
    for other in LocalFramesInTreeOrder(host) {
        let accessible = FrameOrigin(host, other).is_some_and(|other| {
            weborigin::security::CanAccessSecurityOrigin(origin.as_ref(), other.as_ref())
        });
        if accessible {
            activate(other);
        }
    }
}

/// LocalFrame::ConsumeHistoryUserActivation (local_frame.cc:3083-3092): the
/// history user activation of every local frame of the Page is consumed
/// (`consume` runs once per frame); transient activation is left unchanged.
pub fn ConsumeHistoryUserActivationInFrameTree(
    host: &dyn FrameHost,
    consume: &mut dyn FnMut(InteractionFrameId),
) {
    for frame in LocalFramesInTreeOrder(host) {
        consume(frame);
    }
}
