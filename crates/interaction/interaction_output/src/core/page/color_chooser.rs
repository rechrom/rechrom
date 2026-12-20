//! The color chooser request and reply values ChromeClient::OpenColorChooser
//! carries between a color input's ColorInputType (its ColorChooserClient)
//! and the embedder's color chooser: the mojom ColorChooserFactory /
//! ColorChooser / ColorChooserClient values (blink.mojom.ColorSuggestion,
//! the SkColor `uint32` colors).
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/public/mojom/choosers/color_chooser.mojom:7-33,
//! third_party/blink/renderer/core/html/forms/color_chooser_client.h:42-57,
//! third_party/blink/renderer/core/html/forms/color_chooser_ui_controller.cc:
//! 74-102,
//! third_party/blink/renderer/core/html/forms/color_input_type.cc:280-290,
//! 341-358,413-438.

/// blink.mojom.ColorSuggestion (color_chooser.mojom:7-10): one `<datalist>`
/// option of the color input (ColorInputType::Suggestions,
/// color_input_type.cc:417-438).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColorSuggestion {
    /// The suggested color as an opaque SkColor (0xAARRGGBB).
    pub color: u32,
    /// HTMLOptionElement::label(), at most kMaxSuggestionLabelLength
    /// characters.
    pub label: String,
}

/// ColorChooserFactory::OpenColorChooser's arguments (color_chooser.mojom:
/// 18-21; ColorChooserUIController::OpenColorChooser, color_chooser_ui_
/// controller.cc:92-105) as ChromeClient::OpenColorChooser receives them:
/// the ColorChooserClient (the color input `input` of the Document
/// `document`), its CurrentColor() and Suggestions().
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorChooserRequest {
    /// The DOM owner identity of the input's Document.
    pub document: u128,
    /// The color input's node id.
    pub input: u64,
    /// ColorChooserClient::CurrentColor().Rgb(): the input's value as an
    /// SkColor (0xAARRGGBB).
    pub color: u32,
    /// ColorChooserClient::Suggestions(); empty without a `list` datalist.
    pub suggestions: Vec<ColorSuggestion>,
}

/// What the browser's ColorChooser reports back to the input's
/// ColorChooserClient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorChooserReply {
    /// ColorChooserClient::DidChooseColor(uint32 color) (color_chooser.mojom:
    /// 30-33 → ColorChooserUIController::DidChooseColor, color_chooser_ui_
    /// controller.cc:87-89): the user picked `0xAARRGGBB` while the chooser
    /// stays open.
    DidChooseColor(u32),
    /// The chooser closed (the ColorChooserClient pipe's disconnect →
    /// ColorChooserUIController::EndChooser → ColorChooserClient::
    /// DidEndChooser, color_chooser_ui_controller.cc:74-77,103-104).
    DidEndChooser,
}

/// Color::FromRGBA32 of a valid simple color `#rrggbb` (the sanitized value
/// of a color input, color_input_type.cc:69-78,210-213) as an opaque
/// SkColor; None for any other string.
pub fn SimpleColorToSkColor(value: &str) -> Option<u32> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(|rgb| 0xFF00_0000 | rgb)
}

/// Color::FromRGBA32(color).MakeOpaque().SerializeAsCanvasColor()
/// .ToAsciiLower(): the valid lower-case simple color `#rrggbb` of an
/// SkColor (ColorInputType::SerializeColorForColorSpaceAndAlpha's
/// limited-srgb, no-alpha arm, color_input_type.cc:149-155).
pub fn SkColorToSimpleColor(color: u32) -> String {
    format!("#{:06x}", color & 0x00FF_FFFF)
}
