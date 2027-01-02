//! The element interfaces group 7b generated for the remaining tags the
//! HTML parser creates (Blink html_tag_names.json5): HTMLBaseElement,
//! HTMLBodyElement, HTMLBRElement, HTMLDataElement, HTMLDataListElement,
//! HTMLDListElement, HTMLEmbedElement, HTMLFieldSetElement, HTMLFontElement,
//! HTMLHeadElement, HTMLHRElement, HTMLHtmlElement, HTMLLegendElement,
//! HTMLMapElement, HTMLMenuElement, HTMLMeterElement, HTMLModElement,
//! HTMLObjectElement, HTMLOListElement, HTMLOptGroupElement,
//! HTMLOutputElement, HTMLParagraphElement, HTMLParamElement,
//! HTMLPictureElement, HTMLProgressElement, HTMLQuoteElement,
//! HTMLSourceElement, HTMLSpanElement, the table interfaces,
//! HTMLTimeElement, HTMLTitleElement, HTMLTrackElement and HTMLUListElement
//! (HTMLAreaElement shares the anchor's URL decomposition,
//! `anchor_element`). Plain [Reflect] attributes are the generated
//! defaults; this module holds the members Blink implements in C++.
//! The constraint-validation members of fieldset / object / output are the
//! deferred ListedElement calls the other form controls use; their
//! `validity` and the labelable elements' `labels` are host members of the
//! facade.

use javascript::javascript_runtime::HostObjectRef;
use webapi_bindings::idl::{DOMString, IDLResult, ParseHTMLNonNegativeInteger};

use crate::bindings::{HTMLElementBinding, Pending};
use crate::idl::{
    HTMLBRElementImpl, HTMLBaseElementImpl, HTMLBodyElementImpl, HTMLDListElementImpl,
    HTMLDataElementImpl, HTMLDataListElementImpl, HTMLEmbedElementImpl,
    HTMLFieldSetElementImpl, HTMLFontElementImpl, HTMLHRElementImpl, HTMLHeadElementImpl,
    HTMLHtmlElementImpl, HTMLLegendElementImpl, HTMLMapElementImpl, HTMLMenuElementImpl,
    HTMLMeterElementImpl, HTMLModElementImpl, HTMLOListElementImpl, HTMLObjectElementImpl,
    HTMLOptGroupElementImpl, HTMLOutputElementImpl, HTMLParagraphElementImpl,
    HTMLParamElementImpl, HTMLPictureElementImpl, HTMLProgressElementImpl,
    HTMLQuoteElementImpl, HTMLSourceElementImpl, HTMLSpanElementImpl,
    HTMLTableCaptionElementImpl, HTMLTableCellElementImpl, HTMLTableColElementImpl,
    HTMLTimeElementImpl, HTMLTitleElementImpl, HTMLTrackElementImpl, HTMLUListElementImpl,
    HTMLDirectoryElementImpl, HTMLFrameElementImpl, HTMLFrameSetElementImpl,
    HTMLMarqueeElementImpl, HTMLSelectedContentElementImpl, HTMLUnknownElementImpl,
};
use foundation::number_conversion::string_to_number::StringToIntLoose;

impl HTMLBodyElementImpl for HTMLElementBinding<'_> {}
impl HTMLBRElementImpl for HTMLElementBinding<'_> {}
impl HTMLDataElementImpl for HTMLElementBinding<'_> {}
impl HTMLDataListElementImpl for HTMLElementBinding<'_> {
    // cpp: html_data_list_element.cc:58-61. Cache a separate live
    // HTMLCollection for kDataListOptions, without the select mutators.
    fn options(&self) -> IDLResult<HostObjectRef> {
        self.Defer(Pending::LiveCollection("dataListOptions"))
    }
}
impl HTMLDListElementImpl for HTMLElementBinding<'_> {}
impl HTMLEmbedElementImpl for HTMLElementBinding<'_> {}
impl HTMLFontElementImpl for HTMLElementBinding<'_> {}
impl HTMLHeadElementImpl for HTMLElementBinding<'_> {}
impl HTMLHRElementImpl for HTMLElementBinding<'_> {}
impl HTMLHtmlElementImpl for HTMLElementBinding<'_> {}
impl HTMLMapElementImpl for HTMLElementBinding<'_> {}
impl HTMLMenuElementImpl for HTMLElementBinding<'_> {}
impl HTMLModElementImpl for HTMLElementBinding<'_> {}
impl HTMLOptGroupElementImpl for HTMLElementBinding<'_> {}
impl HTMLParagraphElementImpl for HTMLElementBinding<'_> {}
impl HTMLParamElementImpl for HTMLElementBinding<'_> {}
impl HTMLPictureElementImpl for HTMLElementBinding<'_> {}
impl HTMLQuoteElementImpl for HTMLElementBinding<'_> {}
impl HTMLSpanElementImpl for HTMLElementBinding<'_> {}
impl HTMLTableCaptionElementImpl for HTMLElementBinding<'_> {}
impl HTMLTimeElementImpl for HTMLElementBinding<'_> {}
impl HTMLUListElementImpl for HTMLElementBinding<'_> {}
impl HTMLUnknownElementImpl for HTMLElementBinding<'_> {}
impl HTMLDirectoryElementImpl for HTMLElementBinding<'_> {}
impl HTMLFrameElementImpl for HTMLElementBinding<'_> {}
impl HTMLFrameSetElementImpl for HTMLElementBinding<'_> {}
impl HTMLSelectedContentElementImpl for HTMLElementBinding<'_> {}

// html_marquee_element.h: kDefaultScrollAmount, kDefaultScrollDelayMS,
// kDefaultLoopLimit.
const MARQUEE_DEFAULT_SCROLL_AMOUNT: u32 = 6;
const MARQUEE_DEFAULT_SCROLL_DELAY_MS: u32 = 85;
const MARQUEE_DEFAULT_LOOP_LIMIT: i32 = -1;

impl HTMLElementBinding<'_> {
    /// HTMLMarqueeElement::scrollAmount / scrollDelay: the attribute's
    /// non-negative integer, `default` when missing, invalid or above
    /// 0x7fffffff.
    fn MarqueeUnsigned(&self, name: &str, default: u32) -> u32 {
        self.Node()
            .AttributeValueUTF16(name)
            .filter(|value| !value.is_empty())
            .and_then(|value| ParseHTMLNonNegativeInteger(&value))
            .filter(|value| *value <= 0x7fff_ffff)
            .unwrap_or(default)
    }
    /// Element::SetUnsignedIntegralAttribute(name, value, default).
    fn SetMarqueeUnsigned(&mut self, name: &str, value: u32, default: u32) -> IDLResult<()> {
        let value = if value > 0x7fff_ffff { default } else { value };
        self.SetAttribute(name, DOMString::Text(value.to_string()))
    }
}

// cpp: core/html/html_marquee_element.cc at 6c1d401f. The reflected
// attributes are the generated defaults. Rechrom runs no marquee animation
// (HTMLMarqueeElement::start's requestAnimationFrame loop over the shadow
// mover's transform), so start() and stop() have nothing to start or stop.
impl HTMLMarqueeElementImpl for HTMLElementBinding<'_> {
    // HTMLMarqueeElement::loop: StringToIntLoose of the loop attribute,
    // kDefaultLoopLimit when absent, invalid or not positive.
    fn r#loop(&self) -> IDLResult<i32> {
        Ok(self
            .Node()
            .AttributeValueUTF16("loop")
            .and_then(|value| StringToIntLoose(&value))
            .filter(|value| *value > 0)
            .unwrap_or(MARQUEE_DEFAULT_LOOP_LIMIT))
    }
    // HTMLMarqueeElement::setLoop: IndexSizeError unless positive or -1,
    // then SetIntegralAttribute.
    fn setLoop(&mut self, value: i32) -> IDLResult<()> {
        if value <= 0 && value != -1 {
            return Err(webapi_bindings::idl::IDLException::DOM(
                "IndexSizeError",
                format!("The provided value ({value}) is neither positive nor -1."),
            ));
        }
        self.SetAttribute("loop", DOMString::Text(value.to_string()))
    }
    fn scrollAmount(&self) -> IDLResult<u32> {
        Ok(self.MarqueeUnsigned("scrollamount", MARQUEE_DEFAULT_SCROLL_AMOUNT))
    }
    fn setScrollAmount(&mut self, value: u32) -> IDLResult<()> {
        self.SetMarqueeUnsigned("scrollamount", value, MARQUEE_DEFAULT_SCROLL_AMOUNT)
    }
    fn scrollDelay(&self) -> IDLResult<u32> {
        Ok(self.MarqueeUnsigned("scrolldelay", MARQUEE_DEFAULT_SCROLL_DELAY_MS))
    }
    fn setScrollDelay(&mut self, value: u32) -> IDLResult<()> {
        self.SetMarqueeUnsigned("scrolldelay", value, MARQUEE_DEFAULT_SCROLL_DELAY_MS)
    }
    fn start(&mut self) -> IDLResult<()> {
        Ok(())
    }
    fn stop(&mut self) -> IDLResult<()> {
        Ok(())
    }
}

/// The constraint-validation members of a listed element (ListedElement:
/// willValidate, validationMessage, checkValidity, reportValidity,
/// setCustomValidity), deferred to the facade's form validation as for the
/// other form controls.
macro_rules! listed_element_validation {
    () => {
        fn willValidate(&self) -> IDLResult<bool> {
            self.DeferValidityRead("willValidate")
        }
        fn validationMessage(&self) -> IDLResult<DOMString> {
            self.DeferValidityRead("validationMessage")
        }
        fn checkValidity(&mut self) -> IDLResult<bool> {
            self.Defer(Pending::CheckValidity { report: false })
        }
        fn reportValidity(&mut self) -> IDLResult<bool> {
            self.Defer(Pending::CheckValidity { report: true })
        }
        fn setCustomValidity(&mut self, error: DOMString) -> IDLResult<()> {
            self.DeferSetCustomValidity(error)
        }
    };
}

impl HTMLFieldSetElementImpl for HTMLElementBinding<'_> {
    fn formForBinding(&self) -> IDLResult<Option<HostObjectRef>> {
        self.FormOwner()
    }
    // HTMLFieldSetElement::FormControlType: "fieldset".
    fn r#type(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text("fieldset".into()))
    }
    listed_element_validation!();
}

impl HTMLObjectElementImpl for HTMLElementBinding<'_> {
    fn formForBinding(&self) -> IDLResult<Option<HostObjectRef>> {
        self.FormOwner()
    }
    listed_element_validation!();
}

impl HTMLOutputElementImpl for HTMLElementBinding<'_> {
    fn formForBinding(&self) -> IDLResult<Option<HostObjectRef>> {
        self.FormOwner()
    }
    // HTMLOutputElement::FormControlType: "output".
    fn r#type(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text("output".into()))
    }
    // cpp: html_output_element.cc:94-123 value / setValue / defaultValue /
    // setDefaultValue. The element's value-mode flag and default value are
    // not kept by the DOM owner, so the element stays in the default mode:
    // both read the text content and both setters replace it.
    fn defaultValue(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Units(self.document.TextContentUTF16(self.index)))
    }
    fn setDefaultValue(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetTextContent(value)
    }
    fn value(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Units(self.document.TextContentUTF16(self.index)))
    }
    fn setValue(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetTextContent(value)
    }
    listed_element_validation!();
}

impl HTMLLegendElementImpl for HTMLElementBinding<'_> {
    // cpp: html_legend_element.cc:39-46 formForBinding: the parent
    // fieldset's form owner, else null.
    fn formForBinding(&self) -> IDLResult<Option<HostObjectRef>> {
        let Some(parent) = self.Node().Parent() else {
            return Ok(None);
        };
        if !self.document.Node(parent).IsHTMLElement("fieldset") {
            return Ok(None);
        }
        Ok(self
            .document
            .FormOwner(parent)
            .map(|form| self.NodeReference(form)))
    }
}

impl HTMLBaseElementImpl for HTMLElementBinding<'_> {
    // cpp: html_base_element.cc:64-89 href: the attribute resolved against
    // the document's fallback base URL (the document URL; not the base URL
    // this element may set), the stripped value when it does not parse,
    // the document URL without an href attribute.
    fn href(&self) -> IDLResult<DOMString> {
        let url = self.document.DocumentURL();
        let Some(value) = self.Node().AttributeValueUTF16("href") else {
            return Ok(DOMString::Text(url.into()));
        };
        let stripped = webapi_bindings::idl::StripHTMLSpaces(&value);
        let text = String::from_utf16_lossy(stripped);
        Ok(DOMString::Text(
            match url::Url::parse(url).and_then(|base| base.join(&text)) {
                Ok(resolved) => resolved.as_str().into(),
                Err(_) => text,
            },
        ))
    }
    // cpp: html_base_element.cc:91-93 setHref.
    fn setHref(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("href", value)
    }
}

impl HTMLSourceElementImpl for HTMLElementBinding<'_> {
    // cpp: html_source_element.cc type / setType: the type content
    // attribute.
    fn r#type(&self) -> IDLResult<DOMString> {
        self.ReflectString("type")
    }
    fn setType(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("type", value)
    }
}

impl HTMLOListElementImpl for HTMLElementBinding<'_> {
    // cpp: html_olist_element.h:53 start: the parsed start attribute
    // (ParseHTMLInteger in ParseAttribute), 1 without a valid one.
    fn start(&self) -> IDLResult<i32> {
        Ok(self
            .Node()
            .AttributeValueUTF16("start")
            .and_then(|value| webapi_bindings::idl::ParseHTMLInteger(&value))
            .unwrap_or(1))
    }
    // cpp: html_olist_element.cc:148-150 setStart (SetIntegralAttribute).
    fn setStart(&mut self, value: i32) -> IDLResult<()> {
        self.SetAttribute("start", DOMString::Text(value.to_string()))
    }
}

impl HTMLTitleElementImpl for HTMLElementBinding<'_> {
    // cpp: html_title_element.cc:59-68 text: the Text children's data.
    fn text(&self) -> IDLResult<DOMString> {
        Ok(self.ChildTextContent())
    }
    // cpp: html_title_element.cc:70-84 setText: the children replaced by
    // one Text node (none for the empty string), Node::setTextContent.
    fn setText(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetTextContent(value)
    }
}

/// The text track kinds (text_track.cc IsValidKindKeyword).
const TRACK_KINDS: &[&str] = &["subtitles", "captions", "descriptions", "chapters", "metadata"];

impl HTMLTrackElementImpl for HTMLElementBinding<'_> {
    // cpp: html_track_element.cc:121-127 kind: the track's kind, which
    // ParseAttribute sets from the kind attribute (TextTrack::SetKind:
    // "subtitles" when missing, "metadata" for an invalid keyword).
    fn kind(&self) -> IDLResult<DOMString> {
        Ok(self
            .ReflectEnumerated("kind", TRACK_KINDS, Some("subtitles"), "metadata", None)
            .unwrap_or_default())
    }
    fn setKind(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("kind", value)
    }
    // cpp: html_track_element.cc:379-382 getReadyState: NONE without a
    // loading track (Rechrom loads no text tracks).
    fn getReadyState(&self) -> IDLResult<u16> {
        Ok(0)
    }
}

// cpp: core/html/table_constants.h.
const MIN_COL_SPAN: u32 = 1;
const MAX_COL_SPAN: u32 = 1000;
const DEFAULT_COL_SPAN: u32 = 1;
const MIN_ROW_SPAN: u32 = 0;
const MAX_ROW_SPAN: u32 = 65534;
const DEFAULT_ROW_SPAN: u32 = 1;

impl HTMLElementBinding<'_> {
    /// ParseHTMLClampedNonNegativeInteger of the content attribute `name`
    /// (html_parser_idioms.cc): the non-negative integer clamped to
    /// `min..=max`, `default` when missing or not a non-negative integer.
    fn ClampedNonNegative(&self, name: &str, min: u32, max: u32, default: u32) -> u32 {
        self.Node()
            .AttributeValueUTF16(name)
            .and_then(|value| ParseHTMLNonNegativeInteger(&value))
            .map_or(default, |value| value.clamp(min, max))
    }

    /// Element::SetUnsignedIntegralAttribute(name, value, default): a value
    /// above 2147483647 stores `default`.
    fn SetUnsignedIntegral(&self, name: &str, value: u32, default: u32) -> IDLResult<()> {
        let value = if value > i32::MAX as u32 { default } else { value };
        self.SetAttribute(name, DOMString::Text(value.to_string()))
    }

    /// Element::GetFloatingPointAttribute's ParseHTMLFloatingPointNumber of
    /// the content attribute `name`, `fallback` when missing or invalid.
    fn FloatingPointAttribute(&self, name: &str, fallback: f64) -> f64 {
        self.AttributeText(name)
            .map_or(fallback, |value| ParseHTMLFloatingPointNumber(&value, fallback))
    }

    /// Element::SetFloatingPointAttribute (element.cc:11699-11703): the
    /// value serialized by SerializeForNumberType.
    fn SetFloatingPoint(&self, name: &str, value: f64) -> IDLResult<()> {
        self.SetAttribute(name, DOMString::Text(SerializeForNumberType(value)))
    }

    // cpp: html_meter_element.cc:95-147.
    fn MeterMin(&self) -> f64 {
        self.FloatingPointAttribute("min", 0.0)
    }
    fn MeterMax(&self) -> f64 {
        let min = self.MeterMin();
        self.FloatingPointAttribute("max", f64::max(1.0, min)).max(min)
    }
    fn MeterLow(&self) -> f64 {
        let (min, max) = (self.MeterMin(), self.MeterMax());
        self.FloatingPointAttribute("low", min).max(min).min(max)
    }

    // cpp: html_progress_element.cc:106-141.
    fn ProgressMax(&self) -> f64 {
        let max = self.FloatingPointAttribute("max", 1.0);
        if !max.is_finite() || max <= 0.0 { 1.0 } else { max }
    }
    fn ProgressValue(&self) -> f64 {
        let value = self.FloatingPointAttribute("value", 0.0);
        if !value.is_finite() || value < 0.0 { 0.0 } else { value.min(self.ProgressMax()) }
    }
}

impl HTMLTableColElementImpl for HTMLElementBinding<'_> {
    // cpp: html_table_col_element.cc:62-72 (span_ from ParseAttribute) and
    // 99-101 setSpan.
    fn span(&self) -> IDLResult<u32> {
        Ok(self.ClampedNonNegative("span", MIN_COL_SPAN, MAX_COL_SPAN, DEFAULT_COL_SPAN))
    }
    fn setSpan(&mut self, value: u32) -> IDLResult<()> {
        self.SetUnsignedIntegral("span", value, DEFAULT_COL_SPAN)
    }
}

impl HTMLTableCellElementImpl for HTMLElementBinding<'_> {
    // html_table_cell_element.cc:65-77. Only td/th siblings of a tr count.
    fn cellIndex(&self) -> IDLResult<i32> {
        let Some(row) = self.Node().Parent().filter(|&i| self.document.Node(i).IsHTMLElement("tr")) else {
            return Ok(-1);
        };
        Ok(self.document.TableRowCells(row).iter().position(|&cell| cell == self.index)
            .map_or(-1, |i| i as i32))
    }
    // cpp: html_table_cell_element.cc:45-63 colSpan / rowSpan and 151-162
    // setColSpan / setRowSpan.
    fn colSpan(&self) -> IDLResult<u32> {
        Ok(self.ClampedNonNegative("colspan", MIN_COL_SPAN, MAX_COL_SPAN, DEFAULT_COL_SPAN))
    }
    fn setColSpan(&mut self, value: u32) -> IDLResult<()> {
        self.SetUnsignedIntegral("colspan", value, DEFAULT_COL_SPAN)
    }
    fn rowSpan(&self) -> IDLResult<u32> {
        Ok(self.ClampedNonNegative("rowspan", MIN_ROW_SPAN, MAX_ROW_SPAN, DEFAULT_ROW_SPAN))
    }
    fn setRowSpan(&mut self, value: u32) -> IDLResult<()> {
        self.SetUnsignedIntegral("rowspan", value, DEFAULT_ROW_SPAN)
    }
    // [Reflect, ReflectOnly=("row", "col", "rowgroup", "colgroup")] scope
    // (missing and invalid values read as "").
    fn scope(&self) -> IDLResult<DOMString> {
        Ok(self
            .ReflectEnumerated("scope", &["row", "col", "rowgroup", "colgroup"], Some(""), "", None)
            .unwrap_or_default())
    }
    fn setScope(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("scope", value)
    }
}

impl HTMLMeterElementImpl for HTMLElementBinding<'_> {
    fn value(&self) -> IDLResult<f64> {
        let value = self.FloatingPointAttribute("value", 0.0);
        Ok(value.max(self.MeterMin()).min(self.MeterMax()))
    }
    fn setValue(&mut self, value: f64) -> IDLResult<()> {
        self.SetFloatingPoint("value", value)
    }
    fn min(&self) -> IDLResult<f64> {
        Ok(self.MeterMin())
    }
    fn setMin(&mut self, value: f64) -> IDLResult<()> {
        self.SetFloatingPoint("min", value)
    }
    fn max(&self) -> IDLResult<f64> {
        Ok(self.MeterMax())
    }
    fn setMax(&mut self, value: f64) -> IDLResult<()> {
        self.SetFloatingPoint("max", value)
    }
    fn low(&self) -> IDLResult<f64> {
        Ok(self.MeterLow())
    }
    fn setLow(&mut self, value: f64) -> IDLResult<()> {
        self.SetFloatingPoint("low", value)
    }
    fn high(&self) -> IDLResult<f64> {
        let max = self.MeterMax();
        let high = self.FloatingPointAttribute("high", max);
        Ok(high.max(self.MeterLow()).min(max))
    }
    fn setHigh(&mut self, value: f64) -> IDLResult<()> {
        self.SetFloatingPoint("high", value)
    }
    fn optimum(&self) -> IDLResult<f64> {
        let (min, max) = (self.MeterMin(), self.MeterMax());
        let optimum = self.FloatingPointAttribute("optimum", (max + min) / 2.0);
        Ok(optimum.max(min).min(max))
    }
    fn setOptimum(&mut self, value: f64) -> IDLResult<()> {
        self.SetFloatingPoint("optimum", value)
    }
}

impl HTMLProgressElementImpl for HTMLElementBinding<'_> {
    fn value(&self) -> IDLResult<f64> {
        Ok(self.ProgressValue())
    }
    fn setValue(&mut self, value: f64) -> IDLResult<()> {
        self.SetFloatingPoint("value", value.max(0.0))
    }
    fn max(&self) -> IDLResult<f64> {
        Ok(self.ProgressMax())
    }
    fn setMax(&mut self, value: f64) -> IDLResult<()> {
        if value <= 0.0 {
            return Ok(());
        }
        self.SetFloatingPoint("max", value)
    }
    // kIndeterminatePosition (-1) without a value attribute.
    fn position(&self) -> IDLResult<f64> {
        if self.Node().AttributeValueUTF16("value").is_none() {
            return Ok(-1.0);
        }
        Ok(self.ProgressValue() / self.ProgressMax())
    }
}

fn IsHTMLSpace(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0C' | '\r' | ' ')
}

// cpp: core/html/parser/html_parser_idioms.cc ParseHTMLFloatingPointNumber
// (the HTML "rules for parsing floating-point number values"): leading
// HTML whitespace skipped, then the longest valid prefix of
// -?digits(.digits)?([eE][+-]?digits)?, `fallback` without digits or for a
// non-finite value; -0 parses as 0.
pub(crate) fn ParseHTMLFloatingPointNumber(value: &str, fallback: f64) -> f64 {
    let value = value.trim_start_matches(IsHTMLSpace);
    // A leading "+" is skipped; a leading "-" belongs to the number.
    let value = value.strip_prefix('+').unwrap_or(value);
    let bytes = value.as_bytes();
    let mut end = 0;
    if bytes.first() == Some(&b'-') {
        end = 1;
    }
    let digits_start = end;
    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
        end += 1;
    }
    let mut has_digits = end > digits_start;
    if bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
        end += 1;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        has_digits = true;
    }
    if !has_digits {
        return fallback;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exponent = end + 1;
        if matches!(bytes.get(exponent), Some(b'+' | b'-')) {
            exponent += 1;
        }
        if bytes.get(exponent).is_some_and(u8::is_ascii_digit) {
            while bytes.get(exponent).is_some_and(u8::is_ascii_digit) {
                exponent += 1;
            }
            end = exponent;
        }
    }
    match value[..end].parse::<f64>() {
        Ok(number) if number.is_finite() => {
            if number == 0.0 {
                0.0
            } else {
                number
            }
        }
        _ => fallback,
    }
}

// cpp: core/html/parser/html_parser_idioms.cc SerializeForNumberType(double)
// (Decimal's ECMAScript Number::toString form: the shortest round-trip
// digits, exponent notation outside 1e-6 .. 1e21).
pub(crate) fn SerializeForNumberType(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let magnitude = value.abs();
    if (1e-6..1e21).contains(&magnitude) {
        return format!("{value}");
    }
    let text = format!("{value:e}");
    match text.split_once('e') {
        Some((mantissa, exponent)) if !exponent.starts_with('-') => format!("{mantissa}e+{exponent}"),
        _ => text,
    }
}
