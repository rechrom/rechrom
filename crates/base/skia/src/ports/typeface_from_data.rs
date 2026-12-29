//! SkFontMgr::makeFromData over the compiled Skia ports. A named instance
//! reaches DirectWrite as explicit coordinates and Fontations as a packed
//! collection index. Feed both backends the same underlying data.
use crate::include::core::SkFontArguments::SkFontArguments;
use crate::src::core::{SkData::SkData, SkTypeface::SkTypefaceRef};
use std::sync::Arc;

/// The WASI Canvas build compiles neither DirectWrite nor Fontations: its
/// typefaces are host Canvas fonts attached to the face
/// (SharedFontBytes::with_platform_typeface), so SkFontMgr::makeFromData
/// has no backend and answers no typeface, as SkFontMgr_empty does.
#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
pub fn make(
    _data: Arc<SkData>,
    _args: SkFontArguments,
    _face_index: u32,
    _prefer_fontations: bool,
) -> Option<SkTypefaceRef> {
    None
}

#[cfg(not(all(target_arch = "wasm32", target_os = "wasi")))]
pub fn make(
    data: Arc<SkData>,
    mut args: SkFontArguments,
    face_index: u32,
    prefer_fontations: bool,
) -> Option<SkTypefaceRef> {
    #[cfg(windows)]
    if !prefer_fontations {
        args.setCollectionIndex((face_index & 0xffff) as i32);
        if let Some(face) =
            super::SkTypeface_win_dw::DWriteFontTypeface::MakeFromData(data.clone(), &args)
        {
            return Some(face);
        }
    }
    #[cfg(not(windows))]
    let _ = prefer_fontations;
    args.setCollectionIndex(face_index as i32);
    super::SkTypeface_fontations::SkTypeface_Make_Fontations(data, &args)
}
