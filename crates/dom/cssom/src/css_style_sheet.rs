#![allow(non_snake_case)]

use memory_allocator::{AllocatedString, MemoryAllocator};
use std::{
    any::Any,
    cell::OnceCell,
    fmt,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

#[cfg(test)]
use css_parser::css_parser_token::{BlockType, CSSParserTokenType};
#[cfg(test)]
use css_parser::css_tokenizer::CSSTokenizer;
#[cfg(test)]
use foundation::{InitStringStatics, String as BlinkString};

/// Shared by a Document's parser, CSSOM and style engine. A private
/// projection made on mutation retains the original allocation owners.
#[derive(Clone, Default)]
pub struct StyleSheetAllocators {
    pub parsed: MemoryAllocator,
    pub strings: MemoryAllocator,
    pub projection: MemoryAllocator,
}

impl StyleSheetAllocators {
    pub fn new(owner: MemoryAllocator) -> Self {
        Self {
            parsed: owner.child("ParsedRules"),
            strings: owner.child("BlinkString"),
            projection: owner.child("CSSOM"),
        }
    }
}

/// Parsed and projected rule data share the same slice interface. A
/// disabled module contributes no vector header or element drop code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleRuleList<T, const N: usize>([Vec<T>; N]);

impl<T, const N: usize> Default for ModuleRuleList<T, N> {
    fn default() -> Self {
        Self(std::array::from_fn(|_| Vec::new()))
    }
}

impl<T, const N: usize> FromIterator<T> for ModuleRuleList<T, N> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut rules = Self::default();
        if let Some(list) = rules.0.first_mut() {
            *list = iter.into_iter().collect();
        }
        rules
    }
}

impl<T, const N: usize> std::ops::Deref for ModuleRuleList<T, N> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        self.0.first().map(Vec::as_slice).unwrap_or_default()
    }
}

impl<T, const N: usize> std::ops::DerefMut for ModuleRuleList<T, N> {
    fn deref_mut(&mut self) -> &mut [T] {
        self.0.first_mut().map(Vec::as_mut_slice).unwrap_or_default()
    }
}

impl<T, const N: usize> ModuleRuleList<T, N> {
    pub fn push(&mut self, rule: T) {
        if let Some(list) = self.0.first_mut() {
            list.push(rule);
        }
    }
}

pub type FontFaceRules<T> = ModuleRuleList<T, {
    style_values::css_registry::CSS_REGISTRY.Contains(style_values::css_registry::CSSModule::Fonts) as usize
}>;

// cpp: cssom/css_style_sheet.h:11-15
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CSSDeclaration<Text = String> {
    pub property: Text,
    pub value: Text,
    pub important: bool,
}

// cpp: cssom/css_style_sheet.h:17-25
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CSSStyleRule {
    pub selector_text: AllocatedString,
    /// Exact source inside the rule block. Production Style parses this with
    /// the translated Blink declaration parser; `declarations` is retained
    /// only for the CSSOM-facing rule API during its ownership migration.
    pub declaration_text: AllocatedString,
    pub declarations: Vec<CSSDeclaration<AllocatedString>, MemoryAllocator>,
    pub media_conditions: Vec<String>,
    pub layer_name: String,
    pub scope_conditions: Vec<crate::CSSStyleScope>,
    pub container_conditions: crate::ContainerConditions<crate::CSSContainerQuerySet>,
}

impl Default for CSSStyleRule {
    fn default() -> Self {
        Self {
            selector_text: "".into(),
            declaration_text: "".into(),
            declarations: Vec::new_in(MemoryAllocator::default()),
            media_conditions: Vec::new(),
            layer_name: String::new(),
            scope_conditions: Vec::new(),
            container_conditions: Default::default(),
        }
    }
}

/// One parsed @font-face descriptor owner. Like CSSStyleSheet's parsed backing,
/// this transfer slot preserves compiled CSSValue identity without introducing
/// a CSSOM dependency on the parsing or style engine.
#[derive(Clone)]
pub struct CSSFontFaceDescriptorBacking(Rc<dyn Any>);
impl CSSFontFaceDescriptorBacking {
    pub fn new<T: Any>(owner: Rc<T>) -> Self {
        Self(owner)
    }
    pub fn Get<T: Any>(&self) -> Option<Rc<T>> {
        self.0.clone().downcast::<T>().ok()
    }
}
impl fmt::Debug for CSSFontFaceDescriptorBacking {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CSSFontFaceDescriptorBacking")
    }
}
impl PartialEq for CSSFontFaceDescriptorBacking {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for CSSFontFaceDescriptorBacking {}
// cpp: cssom/css_style_sheet.h:27-31
#[derive(Clone, Debug, Default)]
pub struct CSSFontFaceRule {
    pub compiled_descriptors: Option<CSSFontFaceDescriptorBacking>,
    pub declaration_text: String,
    pub declarations: Vec<CSSDeclaration>,
    pub media_conditions: Vec<String>,
    pub layer_name: String,
}

impl PartialEq for CSSFontFaceRule {
    fn eq(&self, other: &Self) -> bool {
        self.declaration_text == other.declaration_text
            && self.declarations == other.declarations
            && self.media_conditions == other.media_conditions
            && self.layer_name == other.layer_name
    }
}
impl Eq for CSSFontFaceRule {}

/// One selector block inside an author `@keyframes` rule.  Keep the selector
/// text (rather than prematurely converting it to a single offset): CSS permits
/// comma-separated offsets and the `from`/`to` aliases.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CSSKeyframeRule {
    pub key_text: String,
    pub declaration_text: String,
    pub declarations: Vec<CSSDeclaration>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CSSKeyframesRule {
    pub name: String,
    pub keyframes: Vec<CSSKeyframeRule>,
    pub media_conditions: Vec<String>,
    pub layer_name: String,
}

/// Browser-owned user-agent stylesheet role. Blink keeps these as distinct
/// `CSSDefaultStyleSheets` owners and `StyleResolver::MatchUARules` selects one
/// from the element namespace. The role lives on the CSSOM owner so the
/// existing `StyleEngine::Update(..., &[CSSStyleSheet])` package boundary can
/// carry that distinction without exposing Style's RuleSet type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CSSUserAgentStyleSheetRole {
    kHTML,
    /// Supplemental HTML rules selected only for quirks-mode documents.
    /// Chromium owns these in `default_html_quirks_style_` rather than
    /// merging them into the ordinary HTML RuleSet.
    kHTMLQuirks,
    /// Supplemental theme rules selected when the document media environment
    /// is in forced-colors mode.
    kForcedColors,
    /// Default rules for generated `::marker` pseudos. Chromium loads this as
    /// its own `CSSDefaultStyleSheets::marker_style_sheet_` on first marker
    /// request; keeping the role on the CSSOM owner preserves that RuleSet
    /// boundary across `StyleEngine::Update`.
    kMarker,
    /// Source CSSDefaultStyleSheets::overscroll_style_sheet_.
    kOverscroll,
    /// Supplemental rules selected while the document retains at least one
    /// element with the Fullscreen API fullscreen flag.
    kFullscreen,
    /// CSSDefaultStyleSheets::media_controls_style_sheet_, including its
    /// independent normal and ua-forced-colors compiled RuleSets.
    kMediaControls,
    kSVG,
    kMathML,
}

// CSSStyleSheet::item (core/css/css_style_sheet.cc:395-412). The typed
// rules remain authoritative. Only consumers of the legacy contiguous rule
// array need a fully serialized view. The DOM CSSRule bindings read individual
// typed rules directly through CSSOMRule.
#[derive(Clone)]
pub struct StyleRuleProjection {
    pub rules: Vec<CSSStyleRule, MemoryAllocator>,
}

#[derive(Clone, Copy, Default)]
pub struct StyleRuleMetadata {
    pub count: usize,
    pub scoped: bool,
    pub container_queries: bool,
    pub media_queries: bool,
}

#[derive(Clone)]
struct DeferredRules {
    metadata: StyleRuleMetadata,
    project: Rc<dyn Fn() -> StyleRuleProjection>,
}

#[derive(Clone)]
enum SheetSource {
    Owned(Rc<AllocatedString>),
    Shared(foundation::String),
}

/// The immutable projection shared by the resource, CSSOM and active
/// sheet snapshots. Owner state and live CSSOM edits stay on the wrapper.
/// cpp: core/css/css_style_sheet.cc:234-249 (WillMutateRules).
#[derive(Clone)]
pub struct CSSStyleSheetContents {
    projection: OnceCell<StyleRuleProjection>,
    deferred: Option<DeferredRules>,
    pub font_faces: FontFaceRules<CSSFontFaceRule>,
    pub keyframes: Vec<CSSKeyframesRule>,
    pub scopes: Vec<crate::CSSScopeRule>,
    pub property_rules: Vec<crate::CSSPropertyRule>,
    pub layer_order: Vec<String>,
    source_text: Option<SheetSource>,
    parsed_backing: Option<Rc<dyn Any>>,
    resolved_base: Option<String>,
}

impl std::ops::Deref for CSSStyleSheetContents {
    type Target = StyleRuleProjection;

    fn deref(&self) -> &Self::Target {
        self.projection.get_or_init(|| {
            (self.deferred.as_ref().expect("missing stylesheet projection").project)()
        })
    }
}

impl std::ops::DerefMut for CSSStyleSheetContents {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // An edit to the array invalidates its original metadata. The
        // enclosing CSSStyleSheet has already made this contents private.
        let _ = std::ops::Deref::deref(self);
        self.deferred = None;
        self.projection.get_mut().unwrap()
    }
}

#[derive(Clone)]
pub struct CSSStyleSheet {
    contents: Rc<CSSStyleSheetContents>,
    pub owner_node_id: u64,
    /// Link-owned sheet state. Inline and constructed sheets retain the
    /// defaults. The owner document keeps inactive alternate sheets in CSSOM,
    /// while Style only consumes the active subset.
    pub disabled: bool,
    pub alternate: bool,
    pub title: String,
    /// Media attached to the owning `<link>`. Nested `@media` conditions stay
    /// on individual rules; this outer list is prepended when the sheet is
    /// attached so the existing media evaluator sees both levels.
    pub owner_media_conditions: Vec<String>,
    /// CSSStyleSheet::IsLoading (StyleSheetContents::IsLoading): the sheet
    /// exists for its owner (StyleElement::sheet, LinkStyle::sheet) while
    /// its @import children still load; StyleEngine keeps it pending, so it
    /// is not activated until they finish (`CanBeActivated`).
    pub loading: bool,
    // The projection stays independent of Style's concrete parser types.  The
    // erased owner is only a transfer slot: StyleEngine downcasts it into its
    // private typed-sheet sidecar, while CSSOM observes identity, revision and
    // exact source only.
    provenance: CSSStyleSheetProvenance,
}

#[derive(Clone, Default)]
struct CSSStyleSheetProvenance {
    identity: u64,
    revision: u64,
    source_is_current: bool,
    user_agent_role: Option<CSSUserAgentStyleSheetRole>,
    // CSSOM rule edits applied in place to a private StyleSheetContents
    // (StyleSheetContents::CopyOnWrite + WrapperInsertRule), shared by the
    // clones of this owner until StyleEngine commits them
    // (CSSOM::CommitLiveEdits).
    live_edits: style_values::css_module_storage!(CSSOMEditing, Option<Rc<dyn Any>>),
}

impl std::ops::Deref for CSSStyleSheet {
    type Target = CSSStyleSheetContents;

    fn deref(&self) -> &Self::Target {
        &self.contents
    }
}

impl std::ops::DerefMut for CSSStyleSheet {
    fn deref_mut(&mut self) -> &mut Self::Target {
        let contents = Rc::make_mut(&mut self.contents);
        contents.resolved_base = None;
        contents
    }
}

/// A resource can reuse live contents without keeping a removed owner's
/// rules alive. Never put link metadata or a wrapper's edits in the cache.
pub struct CachedStyleSheet(std::rc::Weak<CSSStyleSheetContents>);

impl CachedStyleSheet {
    pub fn Restore(&self) -> Option<CSSStyleSheet> {
        let contents = self.0.upgrade()?;
        let mut sheet = CSSStyleSheet::FromContents(contents);
        sheet.InitializeIdentity();
        sheet.provenance.source_is_current = true;
        Some(sheet)
    }
}

static NEXT_STYLE_SHEET_IDENTITY: AtomicU64 = AtomicU64::new(1);

impl fmt::Debug for CSSStyleSheet {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CSSStyleSheet")
            .field("rules", &self.contents.projection.get().map(|view| &view.rules))
            .field("font_faces", &self.font_faces)
            .field("keyframes", &self.keyframes)
            .field("scopes", &self.scopes)
            .field("property_rules", &self.property_rules)
            .field("layer_order", &self.layer_order)
            .field("owner_node_id", &self.owner_node_id)
            .field("disabled", &self.disabled)
            .field("alternate", &self.alternate)
            .field("title", &self.title)
            .field("owner_media_conditions", &self.owner_media_conditions)
            .field("loading", &self.loading)
            .field("identity", &self.provenance.identity)
            .field("revision", &self.provenance.revision)
            .field("source_text", &self.SourceText())
            .field("source_is_current", &self.provenance.source_is_current)
            .field("user_agent_role", &self.provenance.user_agent_role)
            .finish()
    }
}

impl PartialEq for CSSStyleSheet {
    fn eq(&self, other: &Self) -> bool {
        // Retained active-sheet snapshots compare the same immutable sheet
        // object during ordinary recalc. Avoid walking every rule in that case;
        // distinct CSSOM projections still require the value comparison below.
        if std::ptr::eq(self, other) {
            return true;
        }
        self.owner_node_id == other.owner_node_id
            && self.disabled == other.disabled
            && self.alternate == other.alternate
            && self.title == other.title
            && self.owner_media_conditions == other.owner_media_conditions
            && self.loading == other.loading
            && self.provenance.user_agent_role == other.provenance.user_agent_role
            && (Rc::ptr_eq(&self.contents, &other.contents)
                || (self.SourceText() == other.SourceText()
                    && self.font_faces == other.font_faces
                    && self.keyframes == other.keyframes
                    && self.scopes == other.scopes
                    && self.property_rules == other.property_rules
                    && self.layer_order == other.layer_order
                    && self.rules == other.rules))
            && match (self.LiveEditOwner(), other.LiveEditOwner()) {
                (None, None) => true,
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                _ => false,
            }
    }
}

impl Eq for CSSStyleSheet {}

impl Default for CSSStyleSheet {
    fn default() -> Self {
        Self::new_in(MemoryAllocator::default())
    }
}

impl CSSStyleSheet {
    pub fn new_in(owner: MemoryAllocator) -> Self {
        Self::FromContents(Rc::new(CSSStyleSheetContents {
            projection: OnceCell::from(StyleRuleProjection { rules: Vec::new_in(owner) }),
            deferred: None,
            font_faces: Default::default(),
            keyframes: Vec::new(),
            scopes: Vec::new(),
            property_rules: Vec::new(),
            layer_order: Vec::new(),
            source_text: None,
            parsed_backing: None,
            resolved_base: None,
        }))
    }

    fn FromContents(contents: Rc<CSSStyleSheetContents>) -> Self {
        Self {
            contents,
            owner_node_id: 0,
            disabled: false,
            alternate: false,
            title: String::new(),
            owner_media_conditions: Vec::new(),
            loading: false,
            provenance: Default::default(),
        }
    }

    pub fn CacheContents(&self) -> CachedStyleSheet {
        CachedStyleSheet(Rc::downgrade(&self.contents))
    }

    pub fn URLsResolvedFor(&self, base: &str) -> bool {
        self.contents.resolved_base.as_deref() == Some(base)
    }

    pub fn DidResolveURLs(&mut self, base: &str) {
        Rc::make_mut(&mut self.contents).resolved_base = Some(base.to_owned());
    }

    fn InitializeIdentity(&mut self) {
        if self.provenance.identity == 0 {
            self.provenance.identity = NEXT_STYLE_SHEET_IDENTITY.fetch_add(1, Ordering::Relaxed);
            assert_ne!(self.provenance.identity, 0, "stylesheet identity exhausted");
        }
        if self.provenance.revision == 0 {
            self.provenance.revision = 1;
        }
    }

    /// Attach the typed result which produced this CSSOM projection. CSSOM
    /// deliberately erases its type so the dependency remains Style -> CSSOM.
    pub fn AttachParsedBacking<T: Any>(&mut self, source_text: &str, parsed: Rc<T>) {
        self.InitializeIdentity();
        let contents = Rc::make_mut(&mut self.contents);
        contents.source_text = Some(SheetSource::Owned(Rc::new(AllocatedString::copy_in(
            source_text, contents.rules.allocator(),
        ))));
        contents.parsed_backing = Some(parsed);
        self.provenance.source_is_current = true;
    }

    /// Attach author contents without copying the parser's source or
    /// forcing StyleRule::Properties on every rule in the sheet.
    pub fn AttachDeferredRules<T: Any>(
        &mut self,
        source: foundation::String,
        parsed: Rc<T>,
        metadata: StyleRuleMetadata,
        project: fn(&T) -> Vec<CSSStyleRule, MemoryAllocator>,
    ) {
        self.InitializeIdentity();
        let contents = Rc::make_mut(&mut self.contents);
        contents.source_text = Some(SheetSource::Shared(source));
        contents.parsed_backing = Some(parsed.clone());
        contents.projection = OnceCell::new();
        contents.deferred = Some(DeferredRules {
            metadata,
            project: Rc::new(move || StyleRuleProjection { rules: project(&parsed) }),
        });
        self.provenance.source_is_current = true;
    }

    pub fn HasRuleProjection(&self) -> bool {
        self.contents.projection.get().is_some()
    }

    pub fn RuleCount(&self) -> usize {
        self.contents.deferred.as_ref().map_or_else(|| self.rules.len(), |d| d.metadata.count)
    }

    pub fn HasScopedRules(&self) -> bool {
        self.contents.deferred.as_ref().map_or_else(
            || self.rules.iter().any(|rule| !rule.scope_conditions.is_empty()),
            |d| d.metadata.scoped,
        )
    }

    pub fn HasContainerQueries(&self) -> bool {
        self.contents.deferred.as_ref().map_or_else(
            || self.rules.iter().any(|rule| !rule.container_conditions.is_empty()),
            |d| d.metadata.container_queries,
        )
    }

    pub fn HasMediaQueries(&self) -> bool {
        !self.owner_media_conditions.is_empty() || self.contents.deferred.as_ref().map_or_else(
            || self.rules.iter().any(|rule| !rule.media_conditions.is_empty()),
            |d| d.metadata.media_queries,
        )
    }

    /// URL rebasing and outer media apply to the serialized view only.
    /// Compose these operations with a pending projection on this owner.
    pub fn TransformRuleProjection(&mut self, transform: impl Fn(&mut [CSSStyleRule]) + 'static) {
        let contents = Rc::make_mut(&mut self.contents);
        if let Some(projection) = contents.projection.get_mut() {
            transform(&mut projection.rules);
        } else {
            let deferred = contents.deferred.as_mut().unwrap();
            let project = deferred.project.clone();
            deferred.project = Rc::new(move || {
                let mut projection = project();
                transform(&mut projection.rules);
                projection
            });
        }
    }

    pub fn Identity(&self) -> u64 {
        self.provenance.identity
    }

    pub fn Revision(&self) -> u64 {
        self.provenance.revision
    }

    pub fn SourceText(&self) -> &str {
        match &self.contents.source_text {
            Some(SheetSource::Shared(text)) => text.as_str(),
            Some(SheetSource::Owned(text)) => text.as_str(),
            None => "",
        }
    }

    pub fn HasCurrentSource(&self) -> bool {
        self.provenance.source_is_current
    }

    pub fn ParsedBacking<T: Any>(&self) -> Option<Rc<T>> {
        self.contents
            .parsed_backing
            .as_ref()
            .cloned()
            .and_then(|owner| owner.downcast::<T>().ok())
    }

    /// The CSSOM rule edits applied to this sheet since its last commit
    /// (`style::cssom_rules`' live StyleSheetContents), if any.
    pub fn LiveEdits<T: Any>(&self) -> Option<Rc<T>> {
        self.LiveEditOwner()?.clone().downcast::<T>().ok()
    }

    fn LiveEditOwner(&self) -> Option<&Rc<dyn Any>> {
        self.provenance.live_edits.first()?.as_ref()
    }

    pub fn HasLiveEdits(&self) -> bool {
        self.LiveEditOwner().is_some()
    }

    /// CSSStyleSheet::WillMutateRules: the first in-place rule edit gives
    /// the owner its private, mutable contents.
    pub fn AttachLiveEdits<T: Any>(&mut self, edits: Rc<T>) {
        if let Some(owner) = self.provenance.live_edits.first_mut() {
            *owner = Some(edits);
        }
    }

    pub fn SetUserAgentStyleSheetRole(&mut self, role: CSSUserAgentStyleSheetRole) {
        self.provenance.user_agent_role = Some(role);
    }

    pub fn UserAgentStyleSheetRole(&self) -> Option<CSSUserAgentStyleSheetRole> {
        self.provenance.user_agent_role
    }

    pub(crate) fn PrepareOwnerReplacement(&mut self, previous: &Self) {
        let replacement_has_fresh_owner = self.provenance.identity != previous.provenance.identity
            || self.provenance.revision > previous.provenance.revision;
        // A replacement carrying its own typed result never needs to
        // serialize either sheet to detect edits to an old projection.
        let projection_edited = !replacement_has_fresh_owner
            && !Rc::ptr_eq(&self.contents, &previous.contents)
            && (self.SourceText() != previous.SourceText()
                || self.font_faces != previous.font_faces
                || self.keyframes != previous.keyframes
                || self.scopes != previous.scopes
                || self.property_rules != previous.property_rules
                || self.layer_order != previous.layer_order
                || self.rules != previous.rules);
        self.provenance.identity = previous.provenance.identity;
        self.provenance.user_agent_role = previous.provenance.user_agent_role;
        self.provenance.revision = previous
            .provenance
            .revision
            .checked_add(1)
            .expect("stylesheet revision exhausted");
        if projection_edited {
            // A caller edited a cloned CSSOM projection directly. Never expose
            // the old typed owner under the new revision; StyleEngine can
            // recover once from exact source when one is available.
            Rc::make_mut(&mut self.contents).parsed_backing = None;
            self.provenance.source_is_current = false;
        }
    }

    // cpp: CSSStyleSheet::SetMediaQueries; LinkStyle::NotifyFinished.
    pub fn SetLinkMetadata(
        &mut self,
        owner_node_id: u64,
        alternate: bool,
        disabled: bool,
        title: String,
        media: String,
    ) {
        self.owner_node_id = owner_node_id;
        self.alternate = alternate;
        self.disabled = disabled;
        self.title = title;
        self.SetMediaQueries(&media);
    }

    /// LinkStyle::Process (link_style.cc:327-338). Replace just the outer
    /// condition. Keep nested @media, parsed contents, CSSOM edits and the
    /// identity of the sheet, including when the rule view is still deferred.
    pub fn SetMediaQueries(&mut self, media: &str) -> bool {
        let media = media.trim();
        let next = (!media.is_empty() && !media.eq_ignore_ascii_case("all")).then_some(media);
        if self.owner_media_conditions.first().map(String::as_str) == next {
            return false;
        }
        let old_len = self.owner_media_conditions.len();
        self.owner_media_conditions.clear();
        self.owner_media_conditions.extend(next.map(str::to_owned));
        let outer = self.owner_media_conditions.clone();
        let replace = move |conditions: &mut Vec<String>| {
            conditions.splice(..old_len, outer.iter().cloned());
        };
        for face in self.font_faces.iter_mut() {
            replace(&mut face.media_conditions);
        }
        for keyframes in &mut self.keyframes {
            replace(&mut keyframes.media_conditions);
        }
        for property in &mut self.property_rules {
            replace(&mut property.media_conditions);
        }
        self.TransformRuleProjection(move |rules| {
            for rule in rules {
                replace(&mut rule.media_conditions);
            }
        });
        true
    }

    // cpp: CSSStyleSheet::CanBeActivated. A title identifies a stylesheet
    // set. Persistent untitled sheets are always active; titled sheets are
    // active only when their title is the document's preferred set. An
    // alternate sheet without a title is never activatable.
    pub fn CanBeActivated(&self, preferred_set_name: &str) -> bool {
        // A sheet whose @import children still load stays pending in
        // StyleEngine (Rechrom: not activated until they finish).
        !self.loading
            && !self.disabled
            && (self.title.is_empty() || self.title == preferred_set_name)
            && (!self.alternate || !self.title.is_empty())
    }
}

// cpp: cssom/css_style_sheet.cc:16-37
#[cfg(test)]
fn Trim(text: &str) -> String {
    text.trim_matches(|character: char| character.is_ascii_whitespace())
        .to_owned()
}

#[cfg(test)]
fn LowerASCII(text: &str) -> String {
    text.to_ascii_lowercase()
}

#[cfg(test)]
fn AppendUnique(values: &mut Vec<String>, value: String) {
    if !value.is_empty() && !values.contains(&value) {
        values.push(value);
    }
}

// cpp: cssom/css_style_sheet.cc:39-57
#[cfg(test)]
fn SplitLayerNames(input: &str) -> Vec<String> {
    input
        .split(',')
        .map(Trim)
        .filter(|name| !name.is_empty())
        .collect()
}

#[cfg(test)]
fn QualifiedLayerName(outer: &str, inner: &str) -> String {
    match (outer.is_empty(), inner.is_empty()) {
        (true, _) => inner.to_owned(),
        (_, true) => outer.to_owned(),
        _ => format!("{outer}.{inner}"),
    }
}

// cpp: cssom/css_style_sheet.cc:59-78
#[cfg(test)]
fn AppendNestedSheet(
    destination: &mut CSSStyleSheet,
    nested: CSSStyleSheet,
    outer_layer: &str,
    media_condition: Option<&str>,
) {
    if !outer_layer.is_empty() {
        AppendUnique(&mut destination.layer_order, outer_layer.to_owned());
    }
    let mut nested = Rc::unwrap_or_clone(nested.contents);
    for layer in &nested.layer_order {
        AppendUnique(
            &mut destination.layer_order,
            QualifiedLayerName(outer_layer, layer),
        );
    }
    for mut rule in nested.rules.drain(..) {
        rule.layer_name = QualifiedLayerName(outer_layer, &rule.layer_name);
        if let Some(condition) = media_condition {
            rule.media_conditions.insert(0, condition.to_owned());
        }
        destination.rules.push(rule);
    }
    for (dest, src) in destination.font_faces.0.iter_mut().zip(nested.font_faces.0) {
        dest.extend(src);
    }
    for mut keyframes in nested.keyframes {
        if let Some(condition) = media_condition {
            keyframes.media_conditions.insert(0, condition.to_owned());
        }
        destination.keyframes.push(keyframes);
    }
}

#[cfg(test)]
fn ParseKeyframes(name: String, body: &str) -> Option<CSSKeyframesRule> {
    let source = BlinkString::FromUtf8(body.as_bytes());
    let mut tokenizer = CSSTokenizer::new(&source, 0);
    let mut keyframes = Vec::new();
    loop {
        let mut token = tokenizer.TokenizeSingleWithComments();
        while matches!(
            token.GetType(),
            CSSParserTokenType::kWhitespaceToken | CSSParserTokenType::kSemicolonToken
        ) {
            token = tokenizer.TokenizeSingleWithComments();
        }
        if token.IsEOF() {
            break;
        }
        let selector_start = tokenizer.PreviousOffset();
        let mut selector_end = selector_start;
        while !token.IsEOF() {
            if token.GetType() == CSSParserTokenType::kLeftBraceToken {
                selector_end = tokenizer.PreviousOffset();
                break;
            }
            token = tokenizer.TokenizeSingleWithComments();
        }
        if token.IsEOF() {
            break;
        }
        let body_start = tokenizer.Offset();
        let mut body_end = body_start;
        let mut depth = 1;
        while depth > 0 {
            let token = tokenizer.TokenizeSingleWithComments();
            if token.IsEOF() {
                body_end = tokenizer.PreviousOffset();
                break;
            }
            match token.GetBlockType() {
                BlockType::kBlockStart => depth += 1,
                BlockType::kBlockEnd => {
                    depth -= 1;
                    if depth == 0 {
                        body_end = tokenizer.PreviousOffset();
                        break;
                    }
                }
                _ => {}
            }
        }
        let key_text = Trim(&Range(&tokenizer, selector_start, selector_end));
        let declaration_text = Range(&tokenizer, body_start, body_end);
        let declarations = ParseDeclarations(&declaration_text);
        if !key_text.is_empty() && !declarations.is_empty() {
            keyframes.push(CSSKeyframeRule {
                key_text,
                declaration_text,
                declarations,
            });
        }
    }
    (!name.is_empty() && !keyframes.is_empty()).then_some(CSSKeyframesRule {
        name,
        keyframes,
        media_conditions: Vec::new(),
        layer_name: String::new(),
    })
}

// cpp: cssom/css_style_sheet.cc:115-119
#[cfg(test)]
fn Range(tokenizer: &CSSTokenizer, start: u32, end: u32) -> String {
    tokenizer
        .StringRangeAt(start, end - start)
        .ToString()
        .Utf8()
}

// cpp: cssom/css_style_sheet.cc:121-193
#[cfg(test)]
fn ParseDeclarations(input: &str) -> Vec<CSSDeclaration> {
    let source = BlinkString::FromUtf8(input.as_bytes());
    let mut tokenizer = CSSTokenizer::new(&source, 0);
    let mut declarations = Vec::new();
    loop {
        let mut token = tokenizer.TokenizeSingleWithComments();
        if token.IsEOF() {
            break;
        }
        if matches!(
            token.GetType(),
            CSSParserTokenType::kWhitespaceToken | CSSParserTokenType::kSemicolonToken
        ) {
            continue;
        }
        if token.GetType() != CSSParserTokenType::kIdentToken {
            while !token.IsEOF() && token.GetType() != CSSParserTokenType::kSemicolonToken {
                token = tokenizer.TokenizeSingleWithComments();
            }
            continue;
        }
        let mut property = token.Value().Utf8();
        if !property.starts_with("--") {
            property = LowerASCII(&property);
            property = match property.as_str() {
                "grid-gap" => "gap".to_owned(),
                "grid-row-gap" => "row-gap".to_owned(),
                "grid-column-gap" => "column-gap".to_owned(),
                _ => property,
            };
        }
        loop {
            token = tokenizer.TokenizeSingleWithComments();
            if token.GetType() != CSSParserTokenType::kWhitespaceToken {
                break;
            }
        }
        if token.GetType() != CSSParserTokenType::kColonToken {
            while !token.IsEOF() && token.GetType() != CSSParserTokenType::kSemicolonToken {
                token = tokenizer.TokenizeSingleWithComments();
            }
            continue;
        }

        let value_start = tokenizer.Offset();
        let mut value_end;
        let mut nested = 0;
        loop {
            token = tokenizer.TokenizeSingleWithComments();
            if token.IsEOF() {
                value_end = tokenizer.PreviousOffset();
                break;
            }
            if nested == 0 && token.GetType() == CSSParserTokenType::kSemicolonToken {
                value_end = tokenizer.PreviousOffset();
                break;
            }
            match token.GetBlockType() {
                BlockType::kBlockStart => nested += 1,
                BlockType::kBlockEnd if nested > 0 => nested -= 1,
                _ => {}
            }
            value_end = tokenizer.Offset();
        }
        let mut value = Trim(&Range(&tokenizer, value_start, value_end));
        let lower = LowerASCII(&value);
        let mut important = false;
        if let Some(marker) = lower.rfind("!important") {
            if Trim(&lower[marker..]) == "!important" {
                important = true;
                value = Trim(&value[..marker]);
            }
        }
        if !property.is_empty() && (!value.is_empty() || property.starts_with("--")) {
            declarations.push(CSSDeclaration {
                property,
                value,
                important,
            });
        }
    }
    declarations
}

// cpp: cssom/css_style_sheet.cc:197-328
#[cfg(test)]
pub fn ParseCSS(input: &str) -> CSSStyleSheet {
    InitStringStatics();
    // Preserve comments in the source range. Blink tokenization discards them
    // at grammar boundaries without concatenating the surrounding tokens.
    let source = BlinkString::FromUtf8(input.as_bytes());
    let mut tokenizer = CSSTokenizer::new(&source, 0);
    let mut sheet = CSSStyleSheet::default();

    loop {
        let mut first = tokenizer.TokenizeSingleWithComments();
        while matches!(
            first.GetType(),
            CSSParserTokenType::kWhitespaceToken | CSSParserTokenType::kSemicolonToken
        ) {
            first = tokenizer.TokenizeSingleWithComments();
        }
        if first.IsEOF() {
            break;
        }

        if first.GetType() == CSSParserTokenType::kAtKeywordToken {
            let at_name = LowerASCII(&first.Value().Utf8());
            let prelude_start = tokenizer.Offset();
            let mut prelude_end = prelude_start;
            let mut found_block = false;
            let mut found_semicolon = false;
            let mut nesting = 0;
            loop {
                let token = tokenizer.TokenizeSingleWithComments();
                if token.IsEOF() {
                    break;
                }
                if nesting == 0 && token.GetType() == CSSParserTokenType::kLeftBraceToken {
                    prelude_end = tokenizer.PreviousOffset();
                    found_block = true;
                    break;
                }
                if nesting == 0 && token.GetType() == CSSParserTokenType::kSemicolonToken {
                    prelude_end = tokenizer.PreviousOffset();
                    found_semicolon = true;
                    break;
                }
                match token.GetBlockType() {
                    BlockType::kBlockStart => nesting += 1,
                    BlockType::kBlockEnd if nesting > 0 => nesting -= 1,
                    _ => {}
                }
            }
            if !found_block {
                if at_name == "layer" && found_semicolon {
                    for name in SplitLayerNames(&Range(&tokenizer, prelude_start, prelude_end)) {
                        AppendUnique(&mut sheet.layer_order, name);
                    }
                }
                continue;
            }

            let body_start = tokenizer.Offset();
            let mut body_end = body_start;
            let mut depth = 1;
            while depth > 0 {
                let token = tokenizer.TokenizeSingleWithComments();
                if token.IsEOF() {
                    body_end = tokenizer.PreviousOffset();
                    break;
                }
                match token.GetBlockType() {
                    BlockType::kBlockStart => depth += 1,
                    BlockType::kBlockEnd => {
                        depth -= 1;
                        if depth == 0 {
                            body_end = tokenizer.PreviousOffset();
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let body = Range(&tokenizer, body_start, body_end);
            if at_name == "media" {
                let condition = Trim(&Range(&tokenizer, prelude_start, prelude_end));
                AppendNestedSheet(&mut sheet, ParseCSS(&body), "", Some(&condition));
            } else if at_name == "layer" {
                let mut layer = Trim(&Range(&tokenizer, prelude_start, prelude_end));
                if layer.is_empty() {
                    layer = format!("__anonymous_{}", sheet.layer_order.len());
                }
                AppendNestedSheet(&mut sheet, ParseCSS(&body), &layer, None);
            } else if at_name == "font-face" {
                let declaration_text = body;
                let declarations = ParseDeclarations(&declaration_text);
                if !declarations.is_empty() {
                    sheet.font_faces.push(CSSFontFaceRule {
                        declaration_text,
                        declarations,
                        ..CSSFontFaceRule::default()
                    });
                }
            } else if matches!(at_name.as_str(), "keyframes" | "-webkit-keyframes") {
                let name = Trim(&Range(&tokenizer, prelude_start, prelude_end));
                if let Some(rule) = ParseKeyframes(name, &body) {
                    sheet.keyframes.push(rule);
                }
            }
            continue;
        }

        let selector_start = tokenizer.PreviousOffset();
        let mut selector_end = selector_start;
        let mut found_block = false;
        loop {
            if first.IsEOF() || first.GetType() == CSSParserTokenType::kSemicolonToken {
                break;
            }
            if first.GetType() == CSSParserTokenType::kLeftBraceToken {
                selector_end = tokenizer.PreviousOffset();
                found_block = true;
                break;
            }
            first = tokenizer.TokenizeSingleWithComments();
        }
        if !found_block {
            continue;
        }
        let body_start = tokenizer.Offset();
        let mut body_end = body_start;
        let mut depth = 1;
        while depth > 0 {
            let token = tokenizer.TokenizeSingleWithComments();
            if token.IsEOF() {
                body_end = tokenizer.PreviousOffset();
                break;
            }
            match token.GetBlockType() {
                BlockType::kBlockStart => depth += 1,
                BlockType::kBlockEnd => {
                    depth -= 1;
                    if depth == 0 {
                        body_end = tokenizer.PreviousOffset();
                        break;
                    }
                }
                _ => {}
            }
        }
        let selector_text = Trim(&Range(&tokenizer, selector_start, selector_end));
        let declaration_text = Range(&tokenizer, body_start, body_end);
        let declarations = ParseDeclarations(&declaration_text);
        if !selector_text.is_empty() {
            let rules = &mut sheet.rules;
            rules.push(CSSStyleRule {
                selector_text: selector_text.as_str().into(),
                declaration_text: declaration_text.as_str().into(),
                declarations: rules.allocator().adopt_vec(declarations.into_iter()
                    .map(|item| CSSDeclaration {
                        property: item.property.as_str().into(),
                        value: item.value.as_str().into(),
                        important: item.important,
                    }).collect()),
                ..CSSStyleRule::default()
            });
        }
    }
    sheet
}

// cpp: cssom/css_style_sheet.cc:330-334
#[cfg(test)]
pub fn ParseCSSDeclarationList(input: &str) -> Vec<CSSDeclaration> {
    InitStringStatics();
    // Preserve token boundaries exactly as the stylesheet path does.  The
    // tokenizer consumes comments as CSS whitespace; deleting them first
    // would incorrectly turn `1/**/0px` into `10px`.
    ParseDeclarations(input)
}

#[cfg(test)]
mod tests {
    use super::{ParseCSS, ParseCSSDeclarationList};

    // Behavioral assertions translated from css/css_style_sheet_test.cc:8-69.
    #[test]
    fn preserves_qualified_rules_layers_media_and_font_faces() {
        let sheet = ParseCSS(
            r#"
            main > .card, #hero { display: flex; width: calc(100% - 2rem); }
            [dir="rtl"] p { color: #123456 !important; margin: 1px 2px; }
            @media print { .screen { display: none; }
                @media (min-width: 600px) { .wide-print { width: 600px; } }
            }
            footer { --CardGap: ; --Accent: RED; padding: 8px }
            @font-face {
                font-family: "Fixture Icons";
                src: url(icons.woff2) format("woff2"),
                     url(icons.ttf) format("truetype");
                font-weight: 700;
            }
            @layer reset, components;
            @layer components {
                .button { color: red; }
                @media screen { .layer-wide { width: 10px; } }
            }
        "#,
        );
        assert_eq!(sheet.rules.len(), 7);
        assert_eq!(sheet.rules[0].selector_text, "main > .card, #hero");
        assert_eq!(sheet.rules[0].declarations.len(), 2);
        assert_eq!(sheet.rules[0].declarations[1].value, "calc(100% - 2rem)");
        assert!(sheet.rules[1].declarations[0].important);
        assert_eq!(sheet.rules[2].selector_text, ".screen");
        assert_eq!(sheet.rules[2].media_conditions, ["print"]);
        assert_eq!(sheet.rules[3].selector_text, ".wide-print");
        assert_eq!(
            sheet.rules[3].media_conditions,
            ["print", "(min-width: 600px)"]
        );
        assert_eq!(sheet.rules[4].declarations.len(), 3);
        assert_eq!(sheet.rules[4].declarations[0].property, "--CardGap");
        assert!(sheet.rules[4].declarations[0].value.is_empty());
        assert_eq!(sheet.rules[4].declarations[1].property, "--Accent");
        assert_eq!(sheet.rules[4].declarations[2].property, "padding");
        assert_eq!(sheet.layer_order, ["reset", "components"]);
        assert_eq!(sheet.rules[5].selector_text, ".button");
        assert_eq!(sheet.rules[5].layer_name, "components");
        assert_eq!(sheet.rules[6].selector_text, ".layer-wide");
        assert_eq!(sheet.rules[6].layer_name, "components");
        assert_eq!(sheet.rules[6].media_conditions, ["screen"]);
        assert_eq!(sheet.font_faces.len(), 1);
        assert_eq!(sheet.font_faces[0].declarations.len(), 3);
        assert_eq!(sheet.font_faces[0].declarations[0].property, "font-family");
        assert_eq!(
            sheet.font_faces[0].declarations[0].value,
            "\"Fixture Icons\""
        );
        assert_eq!(sheet.font_faces[0].declarations[1].property, "src");
        assert_eq!(sheet.font_faces[0].declarations[2].value, "700");
    }

    #[test]
    fn declaration_lists_preserve_comment_token_boundaries() {
        let declarations = ParseCSSDeclarationList("width:1/**/0px;color:r/**/ed");
        assert_eq!(declarations[0].value, "1/**/0px");
        assert_eq!(declarations[1].value, "r/**/ed");
    }
}
