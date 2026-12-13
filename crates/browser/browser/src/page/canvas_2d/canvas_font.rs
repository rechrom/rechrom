//! CanvasRenderingContext2D::setFont's parse and compute
//! (third_party/blink/renderer/modules/canvas/canvas2d/
//! canvas_rendering_context_2d.cc setFont / font at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): the string parses as the
//! `font` shorthand through Style's CSS parser (CanvasFontCache::ParseFont,
//! which admits no CSS-wide keyword), and its longhands are applied over the
//! canvas element's FontDescription, or over the "10px sans-serif" default
//! style for a canvas without computed style (StyleEngine::ComputeFont /
//! CanvasFontCache::GetFontUsingDefaultStyle).
//!
//! Gap: Blink runs the longhands through StyleResolver's font builder; this
//! applies the `font` shorthand's longhands (family, size, weight, style,
//! stretch, small-caps) directly, with `em` / `%` / `ex` / `ch` relative to
//! the canvas's font size and `rem` to the root's.
use canvas::canvas_rendering_context_2d_state::Canvas2DFont;
use font_engine::description::{
    kBoldWeightValue, kItalicSlopeValue, kNormalSlopeValue, kNormalWeightValue, FontDescription,
    FontFamily, FontFamilyType, FontSelectionValue, FontVariantCaps, GenericFamilyType,
    SharedFontFamily,
};
use std::sync::Arc;

/// The default font size of the "10px sans-serif" default style.
pub(super) const DEFAULT_CANVAS_FONT_SIZE: f32 = 10.0;

/// Blink's absolute-size keyword table at the 16px medium default
/// (FontSizeFunctions::FontSizeForKeyword, font_size_functions.cc).
fn KeywordSize(keyword: &str) -> Option<f32> {
    Some(match keyword {
        "xx-small" => 9.0,
        "x-small" => 10.0,
        "small" => 13.0,
        "medium" => 16.0,
        "large" => 18.0,
        "x-large" => 24.0,
        "xx-large" => 32.0,
        "xxx-large" => 48.0,
        _ => return None,
    })
}

/// The computed px size of a serialized `font-size` value.
fn ComputeFontSize(value: &str, parent: f32, root: f32) -> Option<f32> {
    let value = value.trim().to_ascii_lowercase();
    if let Some(size) = KeywordSize(&value) {
        return Some(size);
    }
    match value.as_str() {
        // FontSizeFunctions' larger / smaller ratio.
        "larger" => return Some(parent * 1.2),
        "smaller" => return Some(parent / 1.2),
        _ => {}
    }
    let split = value
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+' || c == 'e'))
        .unwrap_or(value.len());
    // "1e1px" style exponents are rare; a trailing unit starting with 'e'
    // ("em", "ex") must not be eaten as an exponent.
    let (mut number, mut unit) = value.split_at(split);
    if unit.is_empty() || number.ends_with('e') {
        if let Some(stripped) = number.strip_suffix('e') {
            number = stripped;
            unit = &value[stripped.len()..];
        }
    }
    let number: f32 = number.parse().ok()?;
    let size = match unit {
        "px" | "" => number,
        "pt" => number * 96.0 / 72.0,
        "pc" => number * 16.0,
        "in" => number * 96.0,
        "cm" => number * 96.0 / 2.54,
        "mm" => number * 96.0 / 25.4,
        "q" => number * 96.0 / 101.6,
        "em" => number * parent,
        "%" => number * parent / 100.0,
        "rem" => number * root,
        // The font's x-height and "0" advance are approximated by half an em.
        "ex" | "ch" => number * parent / 2.0,
        _ => return None,
    };
    (size.is_finite() && size >= 0.0).then_some(size)
}

/// The serialized `font-family` list as (name, is generic keyword).
fn ParseFamilyList(list: &str) -> Vec<(String, bool)> {
    let mut families = Vec::new();
    let mut chars = list.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace() || *c == ',') {
            chars.next();
        }
        let Some(&first) = chars.peek() else {
            break;
        };
        if first == '"' || first == '\'' {
            chars.next();
            let mut name = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => {
                        if let Some(escaped) = chars.next() {
                            name.push(escaped);
                        }
                    }
                    c if c == first => break,
                    c => name.push(c),
                }
            }
            families.push((name, false));
        } else {
            let mut name = String::new();
            while let Some(&c) = chars.peek() {
                if c == ',' {
                    break;
                }
                name.push(c);
                chars.next();
            }
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            let generic = matches!(
                name.to_ascii_lowercase().as_str(),
                "serif" | "sans-serif" | "cursive" | "fantasy" | "monospace" | "system-ui" | "math"
            );
            families.push((if generic { name.to_ascii_lowercase() } else { name }, generic));
        }
    }
    families
}

/// StyleBuilderConverter::ConvertFontFamily's generic family type.
fn GenericFamily(name: &str) -> GenericFamilyType {
    match name {
        "serif" => GenericFamilyType::kSerifFamily,
        "sans-serif" => GenericFamilyType::kSansSerifFamily,
        "monospace" => GenericFamilyType::kMonospaceFamily,
        "cursive" => GenericFamilyType::kCursiveFamily,
        "fantasy" => GenericFamilyType::kFantasyFamily,
        _ => GenericFamilyType::kNoFamily,
    }
}

/// FontStretch keywords as percentages (font_selection_types.h).
fn Stretch(value: &str) -> f32 {
    match value.trim() {
        "ultra-condensed" => 50.0,
        "extra-condensed" => 62.5,
        "condensed" => 75.0,
        "semi-condensed" => 87.5,
        "semi-expanded" => 112.5,
        "expanded" => 125.0,
        "extra-expanded" => 150.0,
        "ultra-expanded" => 200.0,
        other => other
            .strip_suffix('%')
            .and_then(|number| number.trim().parse().ok())
            .unwrap_or(100.0),
    }
}

/// String::Number(float) as Blink appends it: at most six significant
/// digits, no trailing zeros.
fn Number(value: f32) -> String {
    let value = f64::from(value);
    if value == value.trunc() && value.abs() < 1e15 {
        return format!("{}", value as i64);
    }
    let digits = 6 - (value.abs().log10().floor() as i32 + 1);
    let mut text = format!("{:.*}", digits.clamp(0, 6) as usize, value);
    while text.contains('.') && text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

/// CanvasRenderingContext2D::font (canvas_rendering_context_2d.cc): the
/// realized FontDescription's serialization.
fn SerializeFont(description: &FontDescription, families: &[(String, bool)]) -> String {
    let mut serialized = String::new();
    if description.Style() == kItalicSlopeValue {
        serialized.push_str("italic ");
    }
    let weight = description.Weight();
    if weight == kBoldWeightValue {
        serialized.push_str("bold ");
    } else if weight != kNormalWeightValue {
        serialized.push_str(&format!("{} ", weight.ToFloat().round() as i32));
    }
    if description.VariantCaps() == FontVariantCaps::kSmallCaps {
        serialized.push_str("small-caps ");
    }
    serialized.push_str(&Number(description.ComputedSize()));
    serialized.push_str("px ");
    let names: Vec<String> = families
        .iter()
        .map(|(name, _)| {
            if name.contains(' ') {
                format!("\"{name}\"")
            } else {
                name.clone()
            }
        })
        .collect();
    serialized.push_str(&names.join(", "));
    serialized
}

/// setFont's parse and compute: None for a string that is not a `font`
/// value. `base` is the canvas element's FontDescription (None: the
/// default style), `parent_size` its computed font size and `root_size` the
/// root element's.
pub(super) fn ResolveCanvasFont(
    font: &str,
    base: Option<&FontDescription>,
    parent_size: f32,
    root_size: f32,
) -> Option<Canvas2DFont> {
    let trimmed = font.trim();
    if trimmed.is_empty()
        || matches!(
            trimmed.to_ascii_lowercase().as_str(),
            "inherit" | "initial" | "unset" | "revert" | "revert-layer" | "default"
        )
    {
        return None;
    }
    let style = cssom::CSSInlineStyle::new("");
    let parsed = match style::SetInlineCSSDeclaration(&style, "font", trimmed, "", true)? {
        style::CSSInlineDeclarationMutation::Changed(parsed)
        | style::CSSInlineDeclarationMutation::ChangedIndependent(parsed) => parsed,
        style::CSSInlineDeclarationMutation::Unchanged => return None,
    };
    let longhand = |name: &str| style::GetInlineCSSDeclaration(&parsed, name, true);
    let families = ParseFamilyList(&longhand("font-family"));
    if families.is_empty() {
        return None;
    }
    let size = ComputeFontSize(&longhand("font-size"), parent_size, root_size)?;
    let parent_weight = base.map_or(400.0, |base| base.Weight().ToFloat());
    let weight = match longhand("font-weight").trim().to_ascii_lowercase().as_str() {
        "normal" | "" => 400.0,
        "bold" => 700.0,
        // FontDescription::BolderWeight / LighterWeight.
        "bolder" => {
            if parent_weight < 350.0 {
                400.0
            } else if parent_weight < 550.0 {
                700.0
            } else {
                parent_weight.max(900.0)
            }
        }
        "lighter" => {
            if parent_weight < 550.0 {
                100.0
            } else if parent_weight < 750.0 {
                400.0
            } else {
                700.0
            }
        }
        number => number.parse::<f32>().ok().filter(|w| (1.0..=1000.0).contains(w))?,
    };
    let slope = longhand("font-style").to_ascii_lowercase();
    let italic = slope.starts_with("italic") || slope.starts_with("oblique");
    let small_caps = longhand("font-variant-caps").trim().eq_ignore_ascii_case("small-caps")
        || longhand("font-variant").trim().eq_ignore_ascii_case("small-caps");
    let stretch = Stretch(&longhand("font-stretch").to_ascii_lowercase());

    let mut description = base.cloned().unwrap_or_default();
    // ConvertFontFamily: the list is built back to front; the generic type
    // is the one Style's converter records.
    let mut generic = GenericFamilyType::kNoFamily;
    let mut next: Option<Arc<SharedFontFamily>> = None;
    let mut family = None;
    for (index, (name, is_generic)) in families.iter().enumerate().rev() {
        let kind = if *is_generic {
            if generic == GenericFamilyType::kNoFamily {
                generic = GenericFamily(name);
            }
            FontFamilyType::kGenericFamily
        } else {
            FontFamilyType::kFamilyName
        };
        let atom = foundation::AtomicString::from_str(name);
        if index == 0 {
            family = Some(FontFamily::new(atom, kind, next.take()));
        } else {
            next = Some(SharedFontFamily::Create(atom, kind, next.take()));
        }
    }
    description.SetFamily(&family?);
    description.SetGenericFamily(generic);
    description.SetSpecifiedSize(size);
    description.SetComputedSize(size);
    description.SetIsAbsoluteSize(true);
    description.SetKeywordSize(0);
    description.SetWeight(FontSelectionValue::from_float(weight));
    description.SetStyle(if italic { kItalicSlopeValue } else { kNormalSlopeValue });
    description.SetStretch(FontSelectionValue::from_float(stretch));
    description.SetVariantCaps(if small_caps {
        FontVariantCaps::kSmallCaps
    } else {
        FontVariantCaps::kCapsNormal
    });
    Some(Canvas2DFont {
        serialized: SerializeFont(&description, &families),
        description,
    })
}
