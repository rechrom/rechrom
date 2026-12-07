#![allow(non_snake_case)]

//! Embedding platform services the Page is given as typed values (AGENTS.md
//! 1.5): the per-OS system font providers (DirectWrite, CoreText,
//! Fontconfig) and the installed-font catalog. Engines never call the OS;
//! the embedding injects these.

pub mod font_catalog;
pub mod system_font_provider;
