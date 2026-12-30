use style_parser::css_property_value_set::RulePropertySetRef;
use style_parser::css_value::ValueRef;
use super::*;
use crate::serialization_style_query::{SerializationRuleScope, SerializationStyleQuery};
impl DocumentStyleEngine {
    /// InspectorCSSAgent asks StyleResolver for the same matched rules as
    /// editing. Only the serialized, accepted declarations leave Style.
    #[cfg(feature = "inspector")]
    pub fn InspectorRulesForElement(
        &mut self,
        document: &Document,
        index: usize,
    ) -> Result<Vec<(String, Vec<cssom::CSSDeclaration>, Option<(u64,[u32;4],String)>)>, DocumentStyleError> {
        let matches = self.SerializationStyleQuery(document, index, SerializationRuleScope::Author, None)?;
        // Key by StyleRule identity. Equal selector text does not imply the
        // same sheet or source position. Only expose ranges we can edit.
        let mut sources = std::collections::HashMap::new();
        for sheet in document.StyleSheets(None) {
            let Some(parsed)=sheet.ParsedBacking::<crate::parsed_style_sheet::ParsedStyleSheet>() else {continue};
            for i in 0..parsed.contents.RuleCount() {
                let rule=parsed.contents.RuleAt(i);
                if let crate::style_rule::StyleRuleBase::Style(style)=rule.as_ref() {
                    sources.insert(std::rc::Rc::as_ptr(style),(sheet,i));
                }
            }
        }
        Ok(matches.declarations.iter().map(|entry| {
            let source=sources.get(&std::rc::Rc::as_ptr(&entry.rule))
                .and_then(|(sheet,i)|Self::InspectorRuleSource(sheet,*i));
            (entry.rule.SelectorsText().Utf8(), crate::style_sheet_projection::ProjectDeclarations(&entry.properties),source)
        }).collect())
    }

    /// The parser and CDP both count UTF-16 code units. Nested rules need
    /// separate ranges for the declaration and child blocks.
    #[cfg(feature = "inspector")]
    pub fn InspectorRuleSource(sheet:&cssom::CSSStyleSheet,i:usize)->Option<(u64,[u32;4],String)> {
        let parsed=sheet.ParsedBacking::<crate::parsed_style_sheet::ParsedStyleSheet>()?;
        let source=parsed.RuleExtents().get(i)?.source.as_ref()?;
        if !source.children.is_empty() || sheet.HasLiveEdits() {return None}
        let range=&source.range;
        let units=parsed.source.Span16()?;
        let start=range.body_start as usize;
        let end=range.body_end as usize;
        let text=String::from_utf16_lossy(units.get(start..end)?);
        let position=|offset:usize|{
            let prefix=&units[..offset];
            let line=prefix.iter().filter(|c|**c==10).count() as u32;
            let column=prefix.iter().rev().take_while(|c|**c!=10).count() as u32;
            (line,column)
        };
        let (a,b)=position(start);
        let (c,d)=position(end);
        Some((sheet.Identity(),[a,b,c,d],text))
    }

    /// The lifecycle caller lends the original Document. Matching remains in
    /// this owner and reuses its retained RuleSets, compiled selectors, scope
    /// bindings and container inputs. There is no Browser selector pass or CSS
    /// text projection, and no document/layout tree is materialized.
    pub(crate) fn SerializationStyleQuery<'d>(
        &mut self,
        document: &'d Document,
        index: usize,
        scope: SerializationRuleScope,
        environment: Option<&dyn EnvironmentVariableResolver>,
    ) -> Result<SerializationStyleQuery<'d>, DocumentStyleError> {
        self.EnsureAttached()?;
        if document.RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        if document.StyleState().all_dirty || !document.StyleState().changes.is_empty() {
            return Err(DocumentStyleError::Unsupported(
                "serialization requires the source style-clean lifecycle",
            ));
        }
        let media = self
            .environment
            .as_ref()
            .ok_or(DocumentStyleError::Unsupported(
                "serialization has no prepared viewport environment",
            ))?
            .0
            .clone();
        let active = self.active_sheets.clone();
        let active_scopes = self.active_sheet_scopes.clone();
        // Build only the active-sheet scope index. This walks no DOM or Layout
        // nodes and retains references to the same canonical stylesheet owners.
        let mut roots = HashSet::new();
        roots.insert(document.TreeScopeRoot(index));
        roots.extend(active_scopes.iter().flatten().copied());
        let scoped = roots
            .into_iter()
            .map(|root| {
                let sheets = active
                    .iter()
                    .zip(active_scopes.iter())
                    .filter(|((_, origin), candidate)| {
                        *origin != CascadeOrigin::kAuthor || **candidate == Some(root)
                    })
                    .map(|((sheet, origin), _)| (sheet.as_ref(), *origin))
                    .collect::<Vec<_>>();
                (root, sheets)
            })
            .collect::<HashMap<_, _>>();
        let sheets = scoped
            .get(&document.TreeScopeRoot(index))
            .map_or(&[][..], Vec::as_slice);
        let mut matched = self.CollectRules(
            document,
            index,
            &media,
            sheets,
            &scoped,
            None,
            None,
            None,
            environment,
            Some(scope),
        )?;
        matched
            .serialization_declarations
            .retain(|declaration| scope.Includes(declaration.origin));
        let computed = document
            .ResolvedStyleFor(index)
            .and_then(|style| style.ComputedStyle());
        Ok(SerializationStyleQuery {
            computed,
            declarations: matched.serialization_declarations,
        })
    }
}

impl DocumentStyleEngine {
    /// Source StyleResolver::ComputeValue. Uses the live computed/custom values
    /// and the original viewport/font/container/registration owners; the one
    /// temporary style is never published onto the element.
    pub(crate) fn ResolveSerializationValue(
        &self,
        document: &Document,
        index: usize,
        name: &CSSPropertyName,
        value: ValueRef,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
    ) -> Result<Option<ValueRef>, crate::serialization_style_query::SerializationValueError> {
        use crate::resolver::document_cascade::{
            ComputeSerializationValue, StyleCascadeInputs,
        };
        use crate::serialization_style_query::SerializationValueError;
        self.EnsureAttached()?;
        if document.RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument.into());
        }
        if document.StyleState().all_dirty || !document.StyleState().changes.is_empty() {
            return Err(DocumentStyleError::Unsupported(
                "serialization requires the source style-clean lifecycle",
            )
            .into());
        }
        let Some(base) = document
            .ResolvedStyleFor(index)
            .map(|style| style.computed_style_owner.clone())
        else {
            return Ok(None);
        };
        let media = self
            .environment
            .as_ref()
            .ok_or(SerializationValueError::Style(
                DocumentStyleError::Unsupported(
                    "serialization has no prepared viewport environment",
                ),
            ))?
            .0
            .clone();
        let parent_index = document.FlatTreeParentElement(index);
        let parent = parent_index
            .and_then(|parent| document.ResolvedStyleFor(parent))
            .map(|style| style.computed_style_owner.clone());
        let root_style = document
            .DocumentElement()
            .and_then(|root| document.ResolvedStyleFor(root))
            .map(|style| style.computed_style_owner.clone());
        let root_font_size = unsafe { &*root_style.as_ref().unwrap_or(&base).Get() }
            .GetFontDescription()
            .ComputedSize();
        let environment = CascadeEnvironment::new(environment_variables, &media);
        let attribute_source = PersistentAttributeSource::new(
            document,
            index,
            document.Node(index).Namespace() == DOMNamespace::kHTML,
        );
        let attribute_state = AttributeResolutionState::new();
        let attributes = AttributeResolver::new(&attribute_source, &attribute_state, false);
        let images = crate::resolver::element_style_resources::ElementStyleResources::new(document, index);
        let containers =
            crate::container_query_evaluator::ContainerQueryEvaluator {
                document,
                media: &media,
                states: &self.container_states,
                snapped_dependencies: None,
                stored_custom: &self.custom_properties,
                current_styles: None,
                current_custom: None,
                environment: environment_variables,
                registered: Some(&self.property_registry),
            };
        let functions = style_model::css_registry::CSS_REGISTRY
            .Contains(style_model::css_registry::CSSModule::Functions)
            .then(|| {
                let rule_sets = self.active_sheets.iter()
                    .filter_map(|(sheet, _)| {
                        self.translated_rule_sets
                            .get(&(sheet.Identity(), sheet.Revision()))
                            .cloned()
                    })
                    .collect::<Vec<_>>();
                crate::parsed_style_sheet::ScopedFunctionRuleMap::FromRuleSets(&rule_sets)
            });
        ComputeSerializationValue(StyleCascadeInputs {
            document:Some(document),media:media.clone(),base,parent,root_style,match_result:MatchResult::default(),
            root_font_size,color_scheme_settings:self.color_scheme_settings,
            system_colors:self.system_colors,
            text_link_text_color:self.text_link_colors.text_link_text_color,
            link_color:self.text_link_colors.link_color,visited_link_color:self.text_link_colors.visited_link_color,
            active_link_color:self.text_link_colors.active_link_color,
            is_document_element:document.DocumentElement()==Some(index),pseudo_id:PseudoId::kPseudoIdNone,
            originating_style:None,subject_node:Some(index),container_runtime:Some(&containers),
            custom_properties:self.custom_properties.get(&index).map(Rc::as_ref),
            parent_custom_properties:parent_index.and_then(|parent| self.custom_properties.get(&parent)).map(Rc::as_ref),
            substitution_context:SubstitutionContext { environment:Some(&environment),attributes:Some(&attributes) },
            image_resolver:Some(&images),property_registry:Some(&self.property_registry),function_registry:functions.as_ref(),
            animations:None,transitions:None,font_metrics:self.font_metrics.as_deref(),
        },name,value)
    }
}

impl DocumentStyleEngine {
    /// Element's original inline declaration handle, including a CSSOM write's
    /// retained compiled backing. No CSSOM string projection is involved.
    pub(crate) fn InlineSerializationStyle(
        &self,
        document: &Document,
        index: usize,
    ) -> Result<
        Option<RulePropertySetRef>,
        DocumentStyleError,
    > {
        self.EnsureAttached()?;
        if document.RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        let node = document.Node(index);
        if node.FindAttributeWithoutUpdate("style").is_none() {
            return Ok(None);
        }
        let inline = node.InlineStyle();
        // CSSParserImpl::ParseInlineStyleDeclarationForElement
        // (css_parser_impl.cc:370-387): standard mode only for an HTML
        // element outside quirks mode, the mode StyleResolver's inline-style
        // read and the CSSOM context use, so all three share one retained
        // parse (Element::InlineStyle()).
        let mode = if node.Namespace() == DOMNamespace::kHTML
            && DocumentParserMode(document) == CSSParserMode::kHTMLStandardMode
        {
            CSSParserMode::kHTMLStandardMode
        } else {
            CSSParserMode::kHTMLQuirksMode
        };
        let parsed = match crate::style_sheet_projection::RetainedInlineStyle(&inline, mode) {
            Some(parsed) => parsed,
            None => self
                .CSSOMSource()
                .ContextForCurrentElement(document, index)
                .as_ref()
                .map_or_else(
                    || crate::style_sheet_projection::ResolveInlineStyle(&inline, mode),
                    |context| {
                        crate::style_sheet_projection::ResolveInlineStyleWithContext(
                            &inline, context,
                        )
                    },
                ),
        };
        // The element's retained declaration handle, shared (no copy).
        Ok(Some(parsed.Declarations()))
    }
}
