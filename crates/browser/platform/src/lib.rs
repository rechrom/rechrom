#![allow(non_snake_case)]

//! Embedding platform services the Page is given as typed values (AGENTS.md
//! 1.5): the per-OS system font providers (DirectWrite, CoreText,
//! Fontconfig), the installed-font catalog and the host's pointer devices
//! (ui/base/pointer). Engines never call the OS; the embedding injects
//! these.

pub mod font_catalog;
pub mod native_system_colors;
pub mod pointer_device;
pub mod system_font_provider;
