//! Source modules for consumers of the translated Chromium types.
pub mod surfaces {
    pub use surface_store::{
        allocation as surface_allocation_group, deadline as surface_dependency_deadline,
        manager as surface_manager, reference as surface_reference, surface,
    };
}

pub mod display {
    pub use aggregator::frame as aggregated_frame;
    pub use ::display_scheduler::{
        client as display_scheduler_base, deadline as frame_deadline_decider,
        engine as display_scheduler,
    };
}
