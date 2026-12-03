//! DOM-owned facts a LayoutObject reads from its node. Blink's LayoutObjects
//! read these straight from their Element (DisplayLockContext,
//! HTMLVideoElement, the media UA shadow children, editing state); they are
//! declared here, with the node owner that produces them, so Layout names
//! them from below without a value copy of its own. `layout_base` re-exports
//! each one at its established path.

#![allow(non_camel_case_types)]

// cpp: layoutng/internal/layout_input.h:769-778
// DisplayLockContext lock state (core/display_lock/display_lock_context.h
// ShouldLayoutChildren / ShouldPrePaintChildren / ShouldPaintChildren).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentLockState {
    pub is_locked: bool,
    pub should_layout_children: bool,
    pub should_prepaint_children: bool,
    pub should_paint_children: bool,
}
impl ContentLockState {
    pub const fn new(
        locked: bool,
        layout_children: bool,
        prepaint_children: bool,
        paint_children: bool,
    ) -> Self {
        Self {
            is_locked: locked,
            should_layout_children: layout_children,
            should_prepaint_children: prepaint_children,
            should_paint_children: paint_children,
        }
    }
}

/// HTMLVideoElement/player facts captured at the element update boundary.
/// Source: core/layout/layout_video.cc:78-132,175-185. None natural size
/// means there is no WebMediaPlayer; Some(empty) is a player without metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoLayoutState {
    pub show_poster: bool,
    pub has_available_video_frame: bool,
    pub poster_url_present: bool,
    pub is_default_poster: bool,
    pub player_natural_size: Option<foundation::gfx::Size>,
    pub in_active_document: bool,
    pub is_media_document: bool,
    pub has_compositor_layer: bool,
    pub would_taint_origin: bool,
    pub has_controls: bool,
    pub is_fullscreen: bool,
}

/// Native media UA subclass identity, never inferred from a CSS pseudo name.
/// Source: core/layout/layout_media.cc:62-92.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaChildKind {
    Controls,
    TextTrackContainer,
    RemotingInterstitial,
    PictureInPictureInterstitial,
}

/// DOM-owned facts needed by Layout's source position providers. The embedding
/// refreshes them with the same node mutation as text/style metadata.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditingNodeFacts {
    /// Canonical DOM UserActionElements state used by snap-target selection.
    pub has_focus_within: bool,
    pub is_editable: bool,
    pub ignores_content: bool,
    /// IsDisplayInsideTable checks native HTMLTableElement identity, not CSS
    /// display:table (editing_utilities.cc:1260-1262).
    pub is_html_table: bool,
    /// DOM UTF-16 length or DOM child count, never rendered text length.
    pub last_offset: usize,
    /// Source TextControlElement::IsTextControl and Node::GetShadowRoot.
    pub is_text_control: bool,
    pub has_user_agent_shadow_root: bool,
    /// Present only when this node's canonical containing TreeScope is UA.
    pub user_agent_shadow_host_id: Option<u64>,
    /// Canonical DOM TreeScope identity; attachment parents may cross a shadow
    /// boundary while DOM Node::IsDescendantOf never crosses that boundary.
    pub tree_scope_id: u64,
}
