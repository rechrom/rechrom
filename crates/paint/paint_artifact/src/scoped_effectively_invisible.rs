//! Scoped propagation of PaintChunk's effectively-invisible state.
//!
//! Source: Chromium revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! `third_party/blink/renderer/platform/graphics/paint/scoped_effectively_invisible.h`.

use std::cell::RefCell;

use crate::graphics_context::GraphicsContextOwner;

pub struct ScopedEffectivelyInvisible<'a, C: GraphicsContextOwner> {
    context: &'a RefCell<C>,
    previous_effectively_invisible: bool,
}

impl<'a, C: GraphicsContextOwner> ScopedEffectivelyInvisible<'a, C> {
    pub fn new(context: &'a RefCell<C>) -> Self {
        let previous_effectively_invisible = context
            .borrow()
            .ReadGraphicsContext(|graphics| graphics.CurrentEffectivelyInvisible());
        context
            .borrow_mut()
            .WithGraphicsContext(|graphics| graphics.SetCurrentEffectivelyInvisible(true));
        Self {
            context,
            previous_effectively_invisible,
        }
    }
}

impl<C: GraphicsContextOwner> Drop for ScopedEffectivelyInvisible<'_, C> {
    fn drop(&mut self) {
        let previous = self.previous_effectively_invisible;
        self.context
            .borrow_mut()
            .WithGraphicsContext(|graphics| graphics.SetCurrentEffectivelyInvisible(previous));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics_context::GraphicsContext;
    use crate::PaintRecording;

    #[test]
    fn restores_the_previous_chunk_state() {
        let mut output = PaintRecording::default();
        let context = RefCell::new(GraphicsContext::new(&mut output));
        assert!(!context.borrow().CurrentEffectivelyInvisible());
        {
            let _scope = ScopedEffectivelyInvisible::new(&context);
            assert!(context.borrow().CurrentEffectivelyInvisible());
        }
        assert!(!context.borrow().CurrentEffectivelyInvisible());
    }
}
