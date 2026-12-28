//! Stack budgets for browser-owned threads. WASI charges each full stack
//! against the shared heap, including idle tabs and pool lanes.

use std::num::NonZeroUsize;

const MIB: usize = 1024 * 1024;

const fn stack_bytes(linear_mib: usize) -> usize {
    if platform::THREAD_STACKS_IN_LINEAR_MEMORY {
        linear_mib * MIB
    } else {
        16 * MIB
    }
}

// Documents can re-enter layout from JS. Script compilation also inherits
// the document runtime's stack limit, so all three script roles must agree.
pub(crate) const SCRIPT: usize = stack_bytes(8);
pub(crate) const VM: NonZeroUsize = NonZeroUsize::new(SCRIPT / 2).unwrap();

// Compositor scheduling and input run separately from Skia playback.
// Raster, image decode and display need more room for recursive draw calls.
pub(crate) const COMPOSITOR: usize = stack_bytes(2);
pub(crate) const RENDER: usize = stack_bytes(4);
