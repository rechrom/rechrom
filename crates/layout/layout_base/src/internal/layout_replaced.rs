//! LayoutReplaced, LayoutImage, LayoutMedia and LayoutVideo: Chromium
//! core/layout/layout_replaced.{h,cc}, layout_image.{h,cc}, layout_media.cc and
//! layout_video.cc. Object-model classes owned by base (R7a); the replaced
//! layout algorithm stays in `replaced_layout`.

#![allow(non_snake_case)]

mod objects;

pub use objects::*;

pub mod layout_replaced_core;
pub mod layout_video;
pub mod layout_media;
