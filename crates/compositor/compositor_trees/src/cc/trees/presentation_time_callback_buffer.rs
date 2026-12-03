pub mod callback;
// Compatibility aliases for frame-owned presentation callback ordering.

use crate::cc::trees::presentation_time_callback_buffer::callback::Callback;
use crate::cc::trees::presentation_time_callback_buffer::callback::SuccessfulCallback;
use crate::cc::trees::presentation_time_callback_buffer::callback::SuccessfulCallbackWithDetails;

pub type PendingCallbacks<F, D> = compositor_draw::presentation_callback_buffer::PendingCallbacks<
    Callback<F>,
    SuccessfulCallbackWithDetails<D>,
    SuccessfulCallback,
>;

pub type PresentationTimeCallbackBuffer<F, D, Q> =
    compositor_draw::presentation_callback_buffer::PresentationTimeCallbackBuffer<
        Callback<F>,
        SuccessfulCallbackWithDetails<D>,
        SuccessfulCallback,
        Q,
    >;
