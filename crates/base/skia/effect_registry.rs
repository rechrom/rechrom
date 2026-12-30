//! Skia embedding policy. Supply actual factory functions at assembly time.
//! The registry is immutable across all raster workers, including workers that
//! run before a Browser instance exists. Absent providers have no link roots.
use crate::src::{
    core::{
        SkBlurEngine::{Algorithm, RasterShaderBlurAlgorithm},
        SkKnownRuntimeEffects::{self, StableKey},
        SkRuntimeEffect::{EffectResult, Options, SkRuntimeEffect},
    },
    ports::SkGlobalInitialization_default,
    sksl::SkSLProgramKind::ProgramKind,
};
use std::sync::Arc;

pub struct RuntimeEffects {
    pub compile: fn(Vec<u8>, &Options<'_>, ProgramKind) -> EffectResult,
    pub lookup: fn(StableKey) -> Option<&'static Arc<SkRuntimeEffect>>,
    pub shader_blur: &'static dyn Algorithm,
}

pub struct EffectDeserializers {
    pub effects: unsafe fn(),
    pub image_filters: unsafe fn(),
}

pub struct EffectRegistry {
    pub runtime: Option<RuntimeEffects>,
    pub deserializers: Option<EffectDeserializers>,
}

impl EffectRegistry {
    pub const fn raster() -> Self {
        Self {
            runtime: None,
            deserializers: None,
        }
    }

    pub const fn full() -> Self {
        Self {
            runtime: Some(RuntimeEffects {
                compile: SkRuntimeEffect::compile_source,
                lookup: SkKnownRuntimeEffects::lookup_builtin,
                shader_blur: &RasterShaderBlurAlgorithm,
            }),
            deserializers: if cfg!(sk_disable_effect_deserialization) {
                None
            } else {
                Some(EffectDeserializers {
                    effects: SkGlobalInitialization_default::InitEffects,
                    image_filters: SkGlobalInitialization_default::InitImageFilters,
                })
            },
        }
    }
}

// As with CSS_REGISTRY, select the preset once. A mutable global or a runtime
// branch here would retain both providers in every linked Web binary.
pub const EFFECTS: EffectRegistry = match option_env!("RECHROM_SKIA_RUNTIME_EFFECTS") {
    None => EffectRegistry::full(),
    Some(value) => match value.as_bytes() {
        b"1" => EffectRegistry::full(),
        b"0" => EffectRegistry::raster(),
        _ => panic!("RECHROM_SKIA_RUNTIME_EFFECTS must be 0 or 1"),
    },
};
