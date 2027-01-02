// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Per-document style inputs. A producer publishes the latest values. Only
//! the consuming engine acknowledges a revision, after a successful pass.
use super::*;
use crate::media_queries::FrameMediaFacts;
use font_engine::FontEngineHandle;
use layout_style::style::menu_list_inner_style::MenuListNativeThemeMetrics;
use std::cell::OnceCell;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct StyleEnvironmentDirty {
    pub revision: u64,
    pub media: bool,
    pub theme: bool,
    pub fonts: bool,
    pub interaction: bool,
    pub focus: bool,
    pub containers: bool,
}

impl StyleEnvironmentDirty {
    pub fn IsEmpty(self) -> bool {
        !(self.media
            || self.theme
            || self.fonts
            || self.interaction
            || self.focus
            || self.containers)
    }
}

pub trait IStyleEnvironment {
    fn GetDirty(&self) -> StyleEnvironmentDirty;
    fn ClearDirty(&self, completed: StyleEnvironmentDirty);
    fn Media(&self) -> Rc<MediaValuesCachedData>;
    fn Theme(
        &self,
    ) -> (
        Option<MenuListNativeThemeMetrics>,
        Option<style_values::NativeSystemColors>,
    );
    fn FontEngine(&self) -> Option<&FontEngineHandle>;
    fn Interaction(&self) -> UserInteractionState;
    fn PageFocus(&self) -> (bool, bool);
    fn Containers(&self) -> Rc<[(u64, f64, f64)]>;
}

/// One producer per document, including isolated SVG and staging documents.
#[derive(Default)]
pub struct StyleEnvironment {
    dirty: Cell<StyleEnvironmentDirty>,
    media: RefCell<Rc<MediaValuesCachedData>>,
    metrics: Cell<Option<MenuListNativeThemeMetrics>>,
    colors: Cell<Option<style_values::NativeSystemColors>>,
    fonts: OnceCell<FontEngineHandle>,
    interaction: Cell<UserInteractionState>,
    focus: Cell<Option<(bool, bool)>>,
    containers: RefCell<Rc<[(u64, f64, f64)]>>,
}

impl StyleEnvironment {
    fn Mark(&self, mark: impl FnOnce(&mut StyleEnvironmentDirty)) -> bool {
        let mut next = self.dirty.get();
        next.revision = next.revision.wrapping_add(1);
        mark(&mut next);
        self.dirty.set(next);
        true
    }

    pub fn SetMedia(&self, media: MediaValuesCachedData) -> bool {
        if **self.media.borrow() == media {
            return false;
        }
        self.media.replace(Rc::new(media));
        self.Mark(|d| d.media = true)
    }

    pub fn SetTheme(&self, metrics: MenuListNativeThemeMetrics) -> bool {
        self.metrics.replace(Some(metrics)) != Some(metrics) && self.Mark(|d| d.theme = true)
    }

    pub fn SetFrameMedia(&self, facts: &FrameMediaFacts) -> bool {
        let metrics = MenuListNativeThemeMetrics {
            scrollbar_up_arrow_width_dip: facts.scrollbar_up_arrow_width_dip,
            window_to_viewport_scale: facts.device_pixel_ratio,
        };
        let colors = self.colors.replace(facts.native_system_colors) != facts.native_system_colors;
        let theme = self.metrics.replace(Some(metrics)) != Some(metrics);
        let changed = (theme || colors) && self.Mark(|d| d.theme = true);
        self.SetMedia(MediaValuesCachedData::FromFrame(facts)) || changed
    }

    pub fn SetFontEngine(&self, engine: FontEngineHandle) {
        if self.fonts.set(engine).is_ok() {
            self.FontsChanged();
        }
    }

    pub fn FontsChanged(&self) {
        self.Mark(|d| d.fonts = true);
    }

    pub fn SetInteraction(&self, state: UserInteractionState) -> bool {
        self.interaction.replace(state) != state && self.Mark(|d| d.interaction = true)
    }

    pub fn SetPageFocus(&self, focused: bool, active: bool) -> bool {
        let state = Some((focused, active));
        self.focus.replace(state) != state && self.Mark(|d| d.focus = true)
    }

    /// Reuse the previous allocation on clean layout passes.
    pub fn SetContainers(&self, sizes: impl Iterator<Item = (u64, f64, f64)> + Clone) -> bool {
        if self.containers.borrow().iter().copied().eq(sizes.clone()) {
            return false;
        }
        self.containers.replace(sizes.collect());
        self.Mark(|d| d.containers = true)
    }
}

impl IStyleEnvironment for StyleEnvironment {
    fn GetDirty(&self) -> StyleEnvironmentDirty {
        self.dirty.get()
    }
    fn ClearDirty(&self, completed: StyleEnvironmentDirty) {
        if self.dirty.get() == completed {
            self.dirty.set(StyleEnvironmentDirty {
                revision: completed.revision,
                ..Default::default()
            });
        }
    }
    fn Media(&self) -> Rc<MediaValuesCachedData> {
        self.media.borrow().clone()
    }
    fn Theme(
        &self,
    ) -> (
        Option<MenuListNativeThemeMetrics>,
        Option<style_values::NativeSystemColors>,
    ) {
        (self.metrics.get(), self.colors.get())
    }
    fn FontEngine(&self) -> Option<&FontEngineHandle> {
        self.fonts.get()
    }
    fn Interaction(&self) -> UserInteractionState {
        self.interaction.get()
    }
    fn PageFocus(&self) -> (bool, bool) {
        self.focus.get().expect("dirty page focus")
    }
    fn Containers(&self) -> Rc<[(u64, f64, f64)]> {
        self.containers.borrow().clone()
    }
}

impl DocumentStyleEngine {
    // Blink StyleEngine::MediaQueryAffectingValueChanged, PlatformColorsChanged,
    // FontsNeedUpdate and UpdateStyleAndLayoutTreeForContainer. Read only
    // changed inputs, preserving the existing selector invalidation rules.
    pub(super) fn ReadEnvironment(
        &mut self,
        document: &mut StyleDocument,
    ) -> Result<StyleEnvironmentDirty, DocumentStyleError> {
        self.EnsureAttached()?;
        if document.Query(document.Root()).DocumentInfo().handle != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        let dirty = self.inputs.GetDirty();
        if dirty.media {
            self.media_values = self.inputs.Media();
        }
        if dirty.theme {
            let (metrics, native_system_colors) = self.inputs.Theme();
            if let Some(metrics) = metrics {
                if self
                    .menu_list_native_theme_metrics
                    .is_some_and(|old| old != metrics)
                {
                    document.InvalidateStyle(StyleInvalidationScope::All);
                }
                self.SetMenuListNativeThemeMetrics(metrics);
            }
            let colors = ::resolver::layout_theme::SystemColorContext {
                native_system_colors,
            };
            if self.system_colors != colors {
                self.system_colors = colors;
                self.resolver_state.InvalidateMatchedPropertiesCache();
                document.InvalidateStyle(StyleInvalidationScope::All);
            }
        }
        if dirty.fonts {
            if self.font_selector.FontEngine().is_none() {
                if let Some(fonts) = self.inputs.FontEngine().cloned() {
                    self.AttachFontEngine(fonts);
                }
            }
            document.GetDirtyTraverser().TakeFontUpdate();
            self.resolver_state.InvalidateMatchedPropertiesCache();
            document.InvalidateStyle(StyleInvalidationScope::FontMetrics);
        }
        if dirty.interaction {
            self.SetUserInteractionState(document, self.inputs.Interaction())?;
        }
        if dirty.focus {
            let (focused, active) = self.inputs.PageFocus();
            self.SetPageFocusState(document, focused, active)?;
        }
        if dirty.containers {
            let sizes = self.inputs.Containers();
            self.SetContainerSizes(
                document,
                sizes.iter().filter_map(|&(id, width, height)| {
                    let index = document.FindNodeById(id)?;
                    document.ElementHandle(index)?;
                    Some((index, width, height))
                }),
            )?;
        }
        Ok(dirty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn acknowledgement_preserves_newer_changes() {
        let inputs = StyleEnvironment::default();
        assert!(inputs.GetDirty().IsEmpty());
        inputs.SetPageFocus(true, true);
        let pass = inputs.GetDirty();
        assert!(pass.focus && !pass.fonts);
        inputs.FontsChanged();
        inputs.ClearDirty(pass);
        let retry = inputs.GetDirty();
        assert!(retry.fonts && retry.focus);
        inputs.ClearDirty(retry);
        assert!(inputs.GetDirty().IsEmpty());
        assert!(!inputs.SetPageFocus(true, true));
    }
}
