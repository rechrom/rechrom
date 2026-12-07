//! HTMLImageElement source selection: srcset, sizes and <picture> media over
//! the document's MediaValues (html_image_element.cc SelectSourceURL,
//! html_srcset_parser.cc BestFitSourceForImageAttributes). Shared by the
//! image loader and the preload scanner.
#![allow(non_snake_case)]

use dom::Document;

pub fn ResponsiveMediaMatches(
    query: &str,
    values: &style::media_queries::MediaValuesCached,
) -> bool {
    if query.trim().is_empty() {
        return true;
    }
    let set = style::parser::media_query_parser::ParseMediaQuerySet(query);
    style::media_queries::MediaQueryEvaluator::new(values).Eval(&set)
}

fn SupportedResponsiveImageType(value: Option<&str>) -> bool {
    // ContentType(type).GetType(): MIME parameters do not participate in the
    // supported-image registry lookup.
    let Some(value) = value
        .map(|value| value.split_once(';').map_or(value, |(mime, _)| mime))
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return true;
    };
    matches!(
        value.to_ascii_lowercase().as_str(),
        "image/avif"
            | "image/bmp"
            | "image/gif"
            | "image/jpeg"
            | "image/jpg"
            | "image/pjpeg"
            | "image/png"
            | "image/apng"
            | "image/svg+xml"
            | "image/vnd.microsoft.icon"
            | "image/webp"
            | "image/x-icon"
            | "image/x-png"
            | "image/x-xbitmap"
    )
}

// cpp: html_image_element.cc:1052-1082 SelectSourceURL / 254-257 ImageSourceURL and
// html_srcset_parser.cc:500-545 BestFitSourceForImageAttributes. Browser is the
// composition root: HTML owns source-list parsing, Style owns CSS media and
// length evaluation, and DocumentResourceFetcher receives only the selected URL/DPR.
pub fn SelectResponsiveImage(
    document: &Document,
    index: usize,
    values: &style::media_queries::MediaValuesCached,
    is_loaded: &dyn Fn(&str) -> bool,
) -> Option<dom::persistent_document::ResponsiveImageSelection> {
    let image = document.Node(index);
    let attribute = |name| {
        image
            .FindAttribute(name)
            .map(|attribute| attribute.value.clone())
    };
    let allows_auto_sizes = document.AllowsResponsiveImageAutoSizes(index);
    let mut input = crate::ResponsiveImageInput {
        src: attribute("src"),
        srcset: attribute("srcset"),
        sizes: attribute("sizes"),
        allows_auto_sizes,
        auto_size: allows_auto_sizes
            .then(|| document.ResponsiveImageAutoSize(index))
            .flatten(),
        lazy: attribute("loading").is_some_and(|value| value.eq_ignore_ascii_case("lazy")),
        ..Default::default()
    };
    if let Some(parent) = image
        .Parent()
        .filter(|parent| document.Node(*parent).IsHTMLElement("picture"))
    {
        for &child in document.Node(parent).Children() {
            if child == index {
                break;
            }
            let source = document.Node(child);
            if !source.IsHTMLElement("source") {
                continue;
            }
            let attribute = |name| {
                source
                    .FindAttribute(name)
                    .map(|attribute| attribute.value.clone())
            };
            input
                .picture_sources
                .push(crate::ResponsiveImageSourceInput {
                    srcset: attribute("srcset"),
                    sizes: attribute("sizes"),
                    media: attribute("media"),
                    image_type: attribute("type"),
                });
        }
    }
    SelectResponsiveImageFromAttributes(
        &input,
        values,
        is_loaded,
    )
}

/// The native srcset/sizes/media path is shared by HTMLImageElement and the
/// preload scanner, so speculation does not pick a different density/source.
/// Loading policy is handled by the request owner; this entry only selects.
pub fn SelectResponsiveImageFromAttributes(
    input: &crate::ResponsiveImageInput,
    values: &style::media_queries::MediaValuesCached,
    is_loaded: &dyn Fn(&str) -> bool,
) -> Option<dom::persistent_document::ResponsiveImageSelection> {
    use style::media_queries::MediaValues;

    let fallback = input.src.as_deref();
    let image_sizes = input.sizes.as_deref();
    let auto_size = input.allows_auto_sizes.then_some(input.auto_size).flatten();
    let source_size = |sizes: Option<&str>| {
        html_parser::parser::sizes_attribute_parser::ParseSizesAttribute(
            sizes,
            values.Width().unwrap_or(values.ViewportWidth()),
            auto_size,
            |component| {
                use html_parser::parser::sizes_attribute_parser::SizesComponent;
                match style::responsive_image::EvaluateSizesComponent(component, values) {
                    style::responsive_image::SizesEvaluation::Auto => SizesComponent::Auto,
                    style::responsive_image::SizesEvaluation::Length(length) => {
                        SizesComponent::Length(length)
                    }
                    style::responsive_image::SizesEvaluation::Invalid => SizesComponent::Invalid,
                    style::responsive_image::SizesEvaluation::FatalInvalid => {
                        SizesComponent::FatalInvalid
                    }
                }
            },
        )
    };
    for source in &input.picture_sources {
        if !ResponsiveMediaMatches(source.media.as_deref().unwrap_or(""), values)
            || !SupportedResponsiveImageType(source.image_type.as_deref())
        {
            continue;
        }
        let Some(srcset) = source.srcset.as_deref().filter(|value| !value.is_empty()) else {
            continue;
        };
        let sizes = source.sizes.as_deref();
        let sizes = if sizes.is_none() && input.allows_auto_sizes {
            Some("auto")
        } else {
            sizes
        };
        if let Some(candidate) =
            html_parser::parser::html_srcset_parser::BestFitSourceForImageAttributesWithCache(
                values.DevicePixelRatio() as f64,
                source_size(sizes),
                None,
                Some(srcset),
                is_loaded,
            )
        {
            return Some(dom::persistent_document::ResponsiveImageSelection {
                source: candidate.source,
                density: Some(candidate.density),
            });
        }
    }
    let Some(srcset) = input.srcset.as_deref() else {
        return fallback.filter(|source| !source.is_empty()).map(|source| {
            dom::persistent_document::ResponsiveImageSelection {
                source: source.to_owned(),
                density: None,
            }
        });
    };
    let candidate = html_parser::parser::html_srcset_parser::BestFitSourceForImageAttributesWithCache(
        values.DevicePixelRatio() as f64,
        source_size(image_sizes),
        fallback,
        Some(srcset),
        is_loaded,
    )?;
    Some(dom::persistent_document::ResponsiveImageSelection {
        source: candidate.source,
        density: Some(candidate.density),
    })
}

