//! ContainerQueryEvaluator's document-tree owner moved below the resolver
//! (`style_resolve`), where StyleCascade evaluates @container conditions.
pub(crate) use style_resolve::production_container_runtime::*;
