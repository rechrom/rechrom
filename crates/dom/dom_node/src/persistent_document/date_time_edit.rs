//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! The multiple-fields date/time UA shadow tree:
//! multiple_fields_temporal_input_type_view.cc CreateShadowSubtree (cc:283-307)
//! and UpdateView (cc:425-462); date_time_edit_element.cc DateTimeEditElement
//! ctor (cc:503-510), GetLayout (cc:723-775), DateTimeEditBuilder::VisitField /
//! VisitLiteral (cc:259-460); date_time_field_element.cc Initialize
//! (cc:157-170) and UpdateVisibleValue (cc:259-280);
//! date_time_numeric_field_element.cc FormatValue / VisibleValue (cc:117-124,
//! 271-275); date_time_symbolic_field_element.cc VisibleEmptyValue;
//! date_time_format.cc Parse; picker_indicator_element.cc ctor and
//! SetAXProperties (cc:47-54,159-168). The editing state of a field (typed
//! digits, partial values) belongs to Interaction's DateTimeEdit owner, which
//! writes the field text back through SetDateTimeEditFieldText.
use super::*;
use std::cell::RefCell;

/// Platform Locale format and symbol values (platform_locale.h DateFormat,
/// ShortTimeFormat, ShortMonthLabels, TimeAMPMLabels, ...).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DateTimeEditLocale {
    pub date_format: String,
    pub month_format: String,
    pub time_format: String,
    pub short_time_format: String,
    pub date_time_format: String,
    pub short_date_time_format: String,
    pub month_labels: Vec<String>,
    pub short_month_labels: Vec<String>,
    pub standalone_month_labels: Vec<String>,
    pub short_standalone_month_labels: Vec<String>,
    pub ampm_labels: [String; 2],
}

thread_local! {
    // Locale::DefaultLocale (platform_locale.cc): one per document thread.
    static DEFAULT_LOCALE: RefCell<Option<Rc<DateTimeEditLocale>>> = const { RefCell::new(None) };
}

/// Locale::DefaultLocale's platform data, installed by the embedder's Page on
/// its document thread.
pub fn SetDefaultDateTimeEditLocale(locale: Rc<DateTimeEditLocale>) {
    DEFAULT_LOCALE.with(|cell| *cell.borrow_mut() = Some(locale));
}
fn DefaultLocale() -> Rc<DateTimeEditLocale> {
    DEFAULT_LOCALE.with(|cell| {
        cell.borrow().clone().unwrap_or_else(|| {
            // LocaleICU's en-US defaults when the embedder supplied none.
            Rc::new(DateTimeEditLocale {
                date_format: "M/d/yyyy".into(),
                month_format: "MMMM yyyy".into(),
                time_format: "h:mm:ss a".into(),
                short_time_format: "h:mm a".into(),
                date_time_format: "M/d/yyyy h:mm:ss a".into(),
                short_date_time_format: "M/d/yyyy h:mm a".into(),
                month_labels: [
                    "January", "February", "March", "April", "May", "June", "July",
                    "August", "September", "October", "November", "December",
                ]
                .map(String::from)
                .to_vec(),
                short_month_labels: [
                    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct",
                    "Nov", "Dec",
                ]
                .map(String::from)
                .to_vec(),
                standalone_month_labels: Vec::new(),
                short_standalone_month_labels: Vec::new(),
                ampm_labels: ["AM".into(), "PM".into()],
            })
        })
    })
}

/// DateTimeFieldsState values (date_time_fields_state.h): hour is 0-23; the
/// AM/PM field may hold a value of its own before the hour is typed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DateTimeEditFieldValues {
    pub year: Option<i64>,
    pub month: Option<i64>,
    pub day: Option<i64>,
    pub week: Option<i64>,
    pub hour: Option<i64>,
    pub minute: Option<i64>,
    pub second: Option<i64>,
    pub millisecond: Option<i64>,
    pub ampm: Option<i64>,
}

/// The UA shadow nodes of one temporal input.
#[derive(Clone, Copy, Debug)]
pub(super) struct DateTimeEditNodes {
    container: usize,
    edit: usize,
    wrapper: usize,
    picker: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FieldKind {
    Year,
    Month,
    SymbolicMonth(u8),
    Day,
    Hour11,
    Hour12,
    Hour23,
    Hour24,
    Minute,
    Second,
    Millisecond,
    AMPM,
    Week,
}

#[derive(Clone, Debug, PartialEq)]
enum EditPart {
    Literal(String),
    Field(FieldKind),
}

#[derive(Clone, Copy, Debug, Default)]
struct DateComponents {
    year: Option<i64>,
    month: Option<i64>,
    day: Option<i64>,
    hour: Option<i64>,
    minute: Option<i64>,
    second: Option<i64>,
    millisecond: Option<i64>,
    week: Option<i64>,
    ampm: Option<i64>,
}

fn ParseDigits(text: &str, count: usize) -> Option<i64> {
    (text.len() == count && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}
fn ParseYear(text: &str) -> Option<i64> {
    (text.len() >= 4 && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}
// DateComponents::ParseTime (date_components.cc): HH:MM[:SS[.fff]].
fn ParseTime(text: &str, date: &mut DateComponents) -> Option<()> {
    let mut parts = text.splitn(3, ':');
    date.hour = Some(ParseDigits(parts.next()?, 2)?);
    date.minute = Some(ParseDigits(parts.next()?, 2)?);
    if let Some(rest) = parts.next() {
        let (seconds, fraction) = rest.split_once('.').map_or((rest, None), |(s, f)| (s, Some(f)));
        date.second = Some(ParseDigits(seconds, 2)?);
        if let Some(fraction) = fraction {
            if fraction.is_empty() || fraction.len() > 3 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let padded = format!("{fraction:0<3}");
            date.millisecond = Some(padded.parse().ok()?);
        }
    }
    Some(())
}
// InputType::ParseToDateComponents over the sanitized value.
fn ParseValue(kind: DOMInputType, value: &str) -> Option<DateComponents> {
    let mut date = DateComponents::default();
    match kind {
        DOMInputType::kDate => {
            let mut parts = value.rsplitn(3, '-');
            date.day = Some(ParseDigits(parts.next()?, 2)?);
            date.month = Some(ParseDigits(parts.next()?, 2)?);
            date.year = Some(ParseYear(parts.next()?)?);
        }
        DOMInputType::kMonth => {
            let (year, month) = value.rsplit_once('-')?;
            date.year = Some(ParseYear(year)?);
            date.month = Some(ParseDigits(month, 2)?);
        }
        DOMInputType::kWeek => {
            let (year, week) = value.rsplit_once("-W")?;
            date.year = Some(ParseYear(year)?);
            date.week = Some(ParseDigits(week, 2)?);
        }
        DOMInputType::kTime => ParseTime(value, &mut date)?,
        DOMInputType::kDateTimeLocal => {
            let (day, time) = value.split_once(['T', ' '])?;
            date = ParseValue(DOMInputType::kDate, day)?;
            ParseTime(time, &mut date)?;
        }
        _ => return None,
    }
    // A full value's omitted seconds and milliseconds are zero.
    if date.hour.is_some() {
        date.second.get_or_insert(0);
        date.millisecond.get_or_insert(0);
    }
    Some(date)
}

fn IsTemporal(kind: Option<DOMInputType>) -> bool {
    matches!(
        kind,
        Some(
            DOMInputType::kDate
                | DOMInputType::kDateTimeLocal
                | DOMInputType::kMonth
                | DOMInputType::kTime
                | DOMInputType::kWeek
        )
    )
}

// DateTimeFormat::Parse (date_time_format.cc) visiting
// DateTimeEditBuilder::VisitField / VisitLiteral; an unsupported field fails
// DateTimeFormatValidator and selects the fallback format.
fn ParseFormat(format: &str, need_milliseconds: bool) -> Option<Vec<EditPart>> {
    let chars: Vec<char> = format.chars().collect();
    let mut parts = Vec::new();
    let mut literal = String::new();
    let mut index = 0;
    let flush = |literal: &mut String, parts: &mut Vec<EditPart>| {
        if !literal.is_empty() {
            parts.push(EditPart::Literal(std::mem::take(literal)));
        }
    };
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\'' {
            if chars.get(index + 1) == Some(&'\'') {
                literal.push('\'');
                index += 2;
                continue;
            }
            index += 1;
            while index < chars.len() {
                if chars[index] == '\'' {
                    if chars.get(index + 1) == Some(&'\'') {
                        literal.push('\'');
                        index += 2;
                        continue;
                    }
                    break;
                }
                literal.push(chars[index]);
                index += 1;
            }
            index += 1;
            continue;
        }
        if !ch.is_ascii_alphabetic() {
            literal.push(ch);
            index += 1;
            continue;
        }
        let mut count = 1;
        while chars.get(index + count) == Some(&ch) {
            count += 1;
        }
        index += count;
        let kind = match ch {
            'y' | 'Y' | 'u' => FieldKind::Year,
            'M' | 'L' => match count {
                3 | 5 => FieldKind::SymbolicMonth(if ch == 'M' { 3 } else { 13 }),
                4 => FieldKind::SymbolicMonth(if ch == 'M' { 4 } else { 14 }),
                _ => FieldKind::Month,
            },
            'd' => FieldKind::Day,
            'K' => FieldKind::Hour11,
            'h' => FieldKind::Hour12,
            'H' => FieldKind::Hour23,
            'k' => FieldKind::Hour24,
            'm' => FieldKind::Minute,
            's' => FieldKind::Second,
            'S' => FieldKind::Millisecond,
            'a' | 'b' | 'B' => FieldKind::AMPM,
            'w' => FieldKind::Week,
            _ => return None,
        };
        flush(&mut literal, &mut parts);
        parts.push(EditPart::Field(kind));
        // VisitField(kFieldTypeSecond): the millisecond field follows the
        // localized decimal separator when the step or value needs it.
        if kind == FieldKind::Second && need_milliseconds {
            parts.push(EditPart::Literal(".".into()));
            parts.push(EditPart::Field(FieldKind::Millisecond));
        }
    }
    flush(&mut literal, &mut parts);
    Some(parts)
}

// DateTimeFormatValidator: the input type's required fields are present.
fn ValidFor(kind: DOMInputType, parts: &[EditPart]) -> bool {
    let has = |test: &dyn Fn(FieldKind) -> bool| {
        parts
            .iter()
            .any(|part| matches!(part, EditPart::Field(field) if test(*field)))
    };
    let year = has(&|f| f == FieldKind::Year);
    let month = has(&|f| matches!(f, FieldKind::Month | FieldKind::SymbolicMonth(_)));
    let day = has(&|f| f == FieldKind::Day);
    let hour = has(&|f| {
        matches!(
            f,
            FieldKind::Hour11 | FieldKind::Hour12 | FieldKind::Hour23 | FieldKind::Hour24
        )
    });
    let minute = has(&|f| f == FieldKind::Minute);
    match kind {
        DOMInputType::kDate => year && month && day,
        DOMInputType::kMonth => year && month,
        DOMInputType::kWeek => year && has(&|f| f == FieldKind::Week),
        DOMInputType::kTime => hour && minute,
        DOMInputType::kDateTimeLocal => year && month && day && hour && minute,
        _ => false,
    }
}

fn Pseudo(kind: FieldKind) -> &'static str {
    match kind {
        FieldKind::Year => "-webkit-datetime-edit-year-field",
        FieldKind::Month | FieldKind::SymbolicMonth(_) => "-webkit-datetime-edit-month-field",
        FieldKind::Day => "-webkit-datetime-edit-day-field",
        FieldKind::Hour11 | FieldKind::Hour12 | FieldKind::Hour23 | FieldKind::Hour24 => {
            "-webkit-datetime-edit-hour-field"
        }
        FieldKind::Minute => "-webkit-datetime-edit-minute-field",
        FieldKind::Second => "-webkit-datetime-edit-second-field",
        FieldKind::Millisecond => "-webkit-datetime-edit-millisecond-field",
        FieldKind::AMPM => "-webkit-datetime-edit-ampm-field",
        FieldKind::Week => "-webkit-datetime-edit-week-field",
    }
}

fn SymbolicLabels(locale: &DateTimeEditLocale, kind: FieldKind) -> Vec<String> {
    let choose = |primary: &Vec<String>, fallback: &Vec<String>| {
        if primary.len() == 12 { primary.clone() } else { fallback.clone() }
    };
    match kind {
        FieldKind::SymbolicMonth(3) => locale.short_month_labels.clone(),
        FieldKind::SymbolicMonth(13) => {
            choose(&locale.short_standalone_month_labels, &locale.short_month_labels)
        }
        FieldKind::SymbolicMonth(14) => {
            choose(&locale.standalone_month_labels, &locale.month_labels)
        }
        FieldKind::SymbolicMonth(_) => locale.month_labels.clone(),
        FieldKind::AMPM => locale.ampm_labels.to_vec(),
        _ => Vec::new(),
    }
}

// (placeholder, aria value range) for numeric fields: VisitField's
// parameters_.placeholder_for_* (IDS_FORM_PLACEHOLDER_FOR_*_FIELD) and the
// "--" defaults in date_time_field_elements.cc.
fn NumericField(kind: FieldKind) -> (&'static str, i64, i64) {
    match kind {
        FieldKind::Year => ("yyyy", 1, 275760),
        FieldKind::Month => ("mm", 1, 12),
        FieldKind::Day => ("dd", 1, 31),
        FieldKind::Hour11 => ("--", 0, 11),
        FieldKind::Hour12 => ("--", 1, 12),
        FieldKind::Hour23 => ("--", 0, 23),
        FieldKind::Hour24 => ("--", 1, 24),
        FieldKind::Minute | FieldKind::Second => ("--", 0, 59),
        FieldKind::Millisecond => ("---", 0, 999),
        FieldKind::Week => ("--", 1, 53),
        FieldKind::SymbolicMonth(_) | FieldKind::AMPM => ("", 0, 0),
    }
}

// DateTimeNumericFieldElement::FormatValue: zero padded by the hard maximum.
fn FormatNumeric(value: i64, maximum: i64) -> String {
    if maximum > 999 {
        format!("{value:04}")
    } else if maximum > 99 {
        format!("{value:03}")
    } else {
        format!("{value:02}")
    }
}

fn FieldValue(kind: FieldKind, date: &DateComponents) -> Option<i64> {
    match kind {
        FieldKind::Year => date.year,
        FieldKind::Month | FieldKind::SymbolicMonth(_) => date.month,
        FieldKind::Day => date.day,
        FieldKind::Hour11 => date.hour.map(|h| h % 12),
        FieldKind::Hour12 => date.hour.map(|h| if h % 12 == 0 { 12 } else { h % 12 }),
        FieldKind::Hour23 => date.hour,
        FieldKind::Hour24 => date.hour.map(|h| if h == 0 { 24 } else { h }),
        FieldKind::Minute => date.minute,
        FieldKind::Second => date.second,
        FieldKind::Millisecond => date.millisecond,
        FieldKind::AMPM => date.ampm.or(date.hour.map(|h| i64::from(h >= 12))),
        FieldKind::Week => date.week,
    }
}

// DateTimeFieldElement::VisibleValue for a field holding `value`.
fn VisibleValue(locale: &DateTimeEditLocale, kind: FieldKind, value: Option<i64>) -> String {
    match kind {
        FieldKind::SymbolicMonth(_) | FieldKind::AMPM => {
            let labels = SymbolicLabels(locale, kind);
            let index = value.map(|v| if kind == FieldKind::AMPM { v } else { v - 1 });
            index
                .and_then(|i| labels.get(i as usize).cloned())
                .unwrap_or_else(|| {
                    // DateTimeSymbolicFieldElement::VisibleEmptyValue.
                    let width = labels.iter().map(|l| l.chars().count()).max().unwrap_or(1);
                    "-".repeat(width.max(1))
                })
        }
        _ => {
            let (placeholder, _, maximum) = NumericField(kind);
            value.map_or_else(|| placeholder.into(), |v| FormatNumeric(v, maximum))
        }
    }
}

fn StepSeconds(step: Option<&str>) -> Option<f64> {
    step.and_then(|s| s.trim().parse::<f64>().ok()).filter(|s| s.is_finite() && *s > 0.0)
}

// InputType::SetupLayoutParameters: the format and fallback for this type.
fn LayoutFormat(
    kind: DOMInputType,
    locale: &DateTimeEditLocale,
    date: Option<&DateComponents>,
    step: Option<&str>,
) -> (String, String, bool) {
    let step = StepSeconds(step);
    // TimeInputType / DateTimeLocalInputType ShouldHaveSecondField and
    // NeedMillisecondField: a value or step finer than a minute / second.
    let seconds = date.is_some_and(|d| d.second.unwrap_or(0) != 0 || d.millisecond.unwrap_or(0) != 0)
        || step.is_some_and(|s| (s % 60.0) != 0.0);
    let milliseconds = date.is_some_and(|d| d.millisecond.unwrap_or(0) != 0)
        || step.is_some_and(|s| (s % 1.0) != 0.0);
    match kind {
        DOMInputType::kDate => (locale.date_format.clone(), "yyyy-MM-dd".into(), false),
        DOMInputType::kMonth => (locale.month_format.clone(), "yyyy-MM".into(), false),
        // Locale::WeekFormatInLDML from IDS_FORM_INPUT_WEEK_TEMPLATE.
        DOMInputType::kWeek => ("'Week 'ww', 'yyyy".into(), "yyyy-'W'ww".into(), false),
        DOMInputType::kTime => (
            if seconds { locale.time_format.clone() } else { locale.short_time_format.clone() },
            if seconds { "HH:mm:ss".into() } else { "HH:mm".into() },
            milliseconds,
        ),
        _ => (
            if seconds {
                locale.date_time_format.clone()
            } else {
                locale.short_date_time_format.clone()
            },
            if seconds { "yyyy-MM-dd'T'HH:mm:ss".into() } else { "yyyy-MM-dd'T'HH:mm".into() },
            milliseconds,
        ),
    }
}

/// DateTimeEditElement::CustomStyleForLayoutObject (cc:545-576): the edit
/// element's width is the sum of each field's MaximumWidth and each literal's
/// text width. The candidates of a field are its texts at its widest:
/// DateTimeNumericFieldElement::MaximumWidth (placeholder, FormatValue of the
/// maximum) and DateTimeSymbolicFieldElement::MaximumWidth (empty value and
/// every symbol); DateTimeFieldElement::MaximumWidth adds the 2px padding.
struct DateTimeEditWidths {
    candidates: HashMap<u64, Vec<Vec<u16>>>,
}
impl super::DateTimeEditCustomStyle for DateTimeEditWidths {
    fn CustomStyleForLayoutObject<'a>(
        &self,
        original: &layout_style::style::computed_style::ComputedStyle,
        children: &mut dyn Iterator<Item = super::date_time_custom_style::DateTimeStyleChild<'a>>,
        metrics: &dyn super::DateTimeCustomStyleTextMetrics,
        device_pixel_ratio: f32,
    ) -> Result<foundation::Persistent<layout_style::style::computed_style::ComputedStyle>, super::DateTimeCustomStyleError>
    {
        let mut width = 0f32;
        for child in children {
            match self.candidates.get(&child.NodeId()) {
                Some(texts) => {
                    let mut widest = 0f32;
                    for text in texts {
                        widest = widest.max(metrics.TextWidth(text, original)?);
                    }
                    width += widest + 2.0 * device_pixel_ratio;
                }
                None => width += metrics.TextWidth(&child.TextContent(), original)?,
            }
        }
        let mut builder =
            layout_style::style::computed_style::ComputedStyleBuilder::from_style(original);
        if original.IsHorizontalWritingMode() {
            builder.SetWidth(&foundation::Length::Fixed(width.ceil()));
        } else {
            builder.SetHeight(&foundation::Length::Fixed(width.ceil()));
        }
        builder.SetCustomStyleCallbackDependsOnFont();
        Ok(foundation::Persistent::from_ptr(builder.TakeStyle().cast_mut()))
    }
}

fn WidthCandidates(locale: &DateTimeEditLocale, kind: FieldKind) -> Vec<Vec<u16>> {
    let texts: Vec<String> = match kind {
        FieldKind::SymbolicMonth(_) | FieldKind::AMPM => {
            let mut texts = SymbolicLabels(locale, kind);
            texts.push(VisibleValue(locale, kind, None));
            texts
        }
        _ => {
            let (placeholder, _, maximum) = NumericField(kind);
            vec![placeholder.to_owned(), FormatNumeric(maximum, maximum)]
        }
    };
    texts.iter().map(|text| text.encode_utf16().collect()).collect()
}

impl PersistentDocument {
    /// MultipleFieldsTemporalInputTypeView::CreateShadowSubtree / Destroy,
    /// beside the other InputType UA subtrees.
    pub(super) fn EnsureTemporalUAShadowTree(&mut self, element: usize) {
        if !foundation::RuntimeEnabledFeatures::InputMultipleFieldsUIEnabled() {
            return;
        }
        if !IsTemporal(self.InputType(element)) {
            self.RemoveTemporalUAShadowTree(element);
            return;
        }
        if self.date_time_edits.contains_key(&element) {
            self.SyncDateTimeEditView(element);
            return;
        }
        let root = self
            .ShadowRoot(element)
            .unwrap_or_else(|| self.AttachShadowRoot(element, DOMShadowRootMode::kUserAgent));
        let bidi = || DOMAttribute {
            local_name: "style".into(),
            value: "unicode-bidi: normal;".into(),
            ..Default::default()
        };
        let container = self.CreateElement(DOMNamespace::kHTML, "div".into(), vec![bidi()]);
        self.SetUAShadowPseudoElementIdentity(element, container, "-internal-datetime-container");
        self.AppendChild(root, container);
        let edit = self.CreateElement(
            DOMNamespace::kHTML,
            "div".into(),
            vec![
                DOMAttribute {
                    local_name: "id".into(),
                    value: "date-time-edit".into(),
                    ..Default::default()
                },
                bidi(),
            ],
        );
        self.SetUAShadowPseudoElementIdentity(element, edit, "-webkit-datetime-edit");
        // DateTimeEditElement ctor: SetHasCustomStyleCallbacks().
        self.SetHasCustomStyleCallbacks(edit);
        self.AppendChild(container, edit);
        let wrapper = self.CreateElement(DOMNamespace::kHTML, "div".into(), vec![bidi()]);
        self.SetUAShadowPseudoElementIdentity(
            element,
            wrapper,
            "-webkit-datetime-edit-fields-wrapper",
        );
        self.AppendChild(edit, wrapper);
        // PickerIndicatorElement ctor and SetAXProperties.
        let title = match self.InputType(element) {
            Some(DOMInputType::kTime) => "Show time picker",
            Some(DOMInputType::kMonth) => "Show month picker",
            Some(DOMInputType::kWeek) => "Show week picker",
            Some(DOMInputType::kDateTimeLocal) => "Show local date and time picker",
            _ => "Show date picker",
        };
        let picker = self.CreateElement(
            DOMNamespace::kHTML,
            "div".into(),
            [("id", "picker"), ("tabindex", "0"), ("aria-haspopup", "menu"), ("role", "button"), ("title", title)]
                .into_iter()
                .map(|(name, value)| DOMAttribute {
                    local_name: name.into(),
                    value: value.into(),
                    ..Default::default()
                })
                .collect(),
        );
        self.SetUAShadowPseudoElementIdentity(element, picker, "-webkit-calendar-picker-indicator");
        self.AppendChild(container, picker);
        self.date_time_edits.insert(
            element,
            DateTimeEditNodes {
                container,
                edit,
                wrapper,
                picker,
            },
        );
        self.SyncDateTimeEditView(element);
    }

    pub(super) fn RemoveTemporalUAShadowTree(&mut self, element: usize) {
        let Some(nodes) = self.date_time_edits.remove(&element) else {
            return;
        };
        self.date_time_custom_styles.remove(&self.arena[nodes.edit].id);
        for field in self.arena[nodes.wrapper].children.clone() {
            self.date_time_fields.remove(&field);
            self.RemoveUAShadowPseudoElementIdentity(element, field);
        }
        for node in [nodes.picker, nodes.wrapper, nodes.edit, nodes.container] {
            self.RemoveUAShadowPseudoElementIdentity(element, node);
        }
        self.Remove(nodes.container);
    }

    /// MultipleFieldsTemporalInputTypeView::UpdateView: lay the fields out
    /// for the locale format and show the value, or the placeholders.
    pub(super) fn SyncDateTimeEditView(&mut self, element: usize) {
        let Some(nodes) = self.date_time_edits.get(&element).copied() else {
            return;
        };
        let Some(kind) = self.InputType(element) else {
            return;
        };
        let locale = DefaultLocale();
        let value = self.ControlValue(element);
        let date = ParseValue(kind, &value);
        let step = self.arena[element].FindAttribute("step").map(|a| a.value.clone());
        let (format, fallback, milliseconds) =
            LayoutFormat(kind, &locale, date.as_ref(), step.as_deref());
        let parts = ParseFormat(&format, milliseconds)
            .filter(|parts| ValidFor(kind, parts))
            .or_else(|| ParseFormat(&fallback, milliseconds))
            .unwrap_or_default();
        self.SetAttribute(
            nodes.edit,
            DOMAttribute {
                local_name: "datetimeformat".into(),
                value: format,
                ..Default::default()
            },
        );
        let date = date.unwrap_or_default();
        let rendered: Vec<(Option<FieldKind>, String)> = parts
            .iter()
            .map(|part| match part {
                EditPart::Literal(text) => (None, text.clone()),
                EditPart::Field(field) => {
                    (Some(*field), VisibleValue(&locale, *field, FieldValue(*field, &date)))
                }
            })
            .collect();
        // DateTimeEditElement::GetLayout rebuilds the fields for a new layout;
        // the same layout keeps its field elements and only updates their
        // visible values (DateTimeFieldElement::UpdateVisibleValue).
        let children = self.arena[nodes.wrapper].children.clone();
        let same_layout = children.len() == rendered.len()
            && children.iter().zip(&rendered).all(|(&child, (field, text))| match field {
                Some(field) => self.date_time_fields.get(&child) == Some(field),
                None => {
                    !self.date_time_fields.contains_key(&child)
                        && String::from_utf16_lossy(&self.DescendantTextUTF16(child)) == *text
                }
            });
        if same_layout {
            for (&child, (field, text)) in children.iter().zip(&rendered) {
                if let Some(field) = field {
                    self.SetDateTimeFieldVisibleValue(child, *field, text, FieldValue(*field, &date));
                }
            }
            return;
        }
        for child in children {
            self.date_time_fields.remove(&child);
            self.RemoveUAShadowPseudoElementIdentity(element, child);
            self.Remove(child);
        }
        for (field, text) in rendered {
            match field {
                // DateTimeEditBuilder::VisitLiteral.
                None => {
                    let literal = self.CreateElement(
                        DOMNamespace::kHTML,
                        "div".into(),
                        vec![DOMAttribute {
                            local_name: "style".into(),
                            value: "unicode-bidi: normal;".into(),
                            ..Default::default()
                        }],
                    );
                    self.SetUAShadowPseudoElementIdentity(element, literal, "-webkit-datetime-edit-text");
                    self.AppendText(literal, &text);
                    self.AppendChild(nodes.wrapper, literal);
                }
                // DateTimeFieldElement::Initialize.
                Some(kind) => {
                    let (placeholder, minimum, maximum) = NumericField(kind);
                    let (placeholder, minimum, maximum) = match kind {
                        FieldKind::SymbolicMonth(_) | FieldKind::AMPM => {
                            let labels = SymbolicLabels(&locale, kind);
                            let width = labels.iter().map(|l| l.chars().count()).max().unwrap_or(1);
                            ("-".repeat(width.max(1)), 1, labels.len() as i64)
                        }
                        _ => (placeholder.to_owned(), minimum, maximum),
                    };
                    let field = self.CreateElement(
                        DOMNamespace::kHTML,
                        "span".into(),
                        [
                            ("role", "spinbutton".to_owned()),
                            ("aria-placeholder", placeholder),
                            ("aria-valuemin", minimum.to_string()),
                            ("aria-valuemax", maximum.to_string()),
                        ]
                        .into_iter()
                        .map(|(name, value)| DOMAttribute {
                            local_name: name.into(),
                            value,
                            ..Default::default()
                        })
                        .collect(),
                    );
                    self.SetUAShadowPseudoElementIdentity(element, field, Pseudo(kind));
                    self.AppendText(field, &text);
                    self.date_time_fields.insert(field, kind);
                    self.AppendChild(nodes.wrapper, field);
                    self.SetDateTimeFieldVisibleValue(field, kind, &text, FieldValue(kind, &date));
                }
            }
        }
        // The new layout's field widths drive the edit element's custom style.
        let candidates = self.arena[nodes.wrapper]
            .children
            .iter()
            .filter_map(|child| {
                let kind = *self.date_time_fields.get(child)?;
                Some((self.arena[*child].id, WidthCandidates(&locale, kind)))
            })
            .collect();
        let edit_id = self.arena[nodes.edit].id;
        let wrapper_id = self.arena[nodes.wrapper].id;
        self.date_time_custom_styles.remove(&edit_id);
        self.RegisterDateTimeEditCustomStyle(edit_id, wrapper_id, Rc::new(DateTimeEditWidths { candidates }));
    }

    // DateTimeFieldElement::UpdateVisibleValue: the text and the ARIA value.
    fn SetDateTimeFieldVisibleValue(&mut self, field: usize, _kind: FieldKind, text: &str, value: Option<i64>) {
        if String::from_utf16_lossy(&self.DescendantTextUTF16(field)) != text {
            self.SetTextContent(field, text.into());
        }
        if let Some(value) = value {
            for (name, value) in [("aria-valuenow", value.to_string()), ("aria-valuetext", text.to_owned())] {
                if self.arena[field].FindAttribute(name).map(|a| a.value.as_str()) != Some(value.as_str()) {
                    self.SetAttribute(
                        field,
                        DOMAttribute {
                            local_name: name.into(),
                            value,
                            ..Default::default()
                        },
                    );
                }
            }
        } else {
            for name in ["aria-valuenow", "aria-valuetext"] {
                if self.arena[field].FindAttribute(name).is_some() {
                    self.RemoveAttributeDefault(field, name);
                }
            }
        }
    }

    /// The field elements of a temporal input, in layout order, with their
    /// UA pseudo ids (DateTimeEditElement::fields_).
    pub fn DateTimeEditFields(&self, element: usize) -> Vec<(usize, &'static str)> {
        let Some(nodes) = self.date_time_edits.get(&element) else {
            return Vec::new();
        };
        self.arena[nodes.wrapper]
            .children
            .iter()
            .filter_map(|child| self.date_time_fields.get(child).map(|kind| (*child, Pseudo(*kind))))
            .collect()
    }

    /// DateTimeEditElement::SetValueAsDateTimeFieldsState: each field shows
    /// its value from the fields state Interaction's DateTimeEdit owner holds
    /// while editing, partial values included
    /// (DateTimeFieldElement::UpdateVisibleValue).
    pub fn SetDateTimeEditFieldValues(&mut self, element: usize, values: DateTimeEditFieldValues) {
        let locale = DefaultLocale();
        let date = DateComponents {
            year: values.year,
            month: values.month,
            day: values.day,
            hour: values.hour,
            minute: values.minute,
            second: values.second,
            millisecond: values.millisecond,
            week: values.week,
            ampm: values.ampm,
        };
        let Some(nodes) = self.date_time_edits.get(&element).copied() else {
            return;
        };
        for child in self.arena[nodes.wrapper].children.clone() {
            let Some(&kind) = self.date_time_fields.get(&child) else {
                continue;
            };
            let value = FieldValue(kind, &date);
            let text = VisibleValue(&locale, kind, value);
            self.SetDateTimeFieldVisibleValue(child, kind, &text, value);
        }
    }

    /// The temporal input that owns DateTimeFieldElement `node` (the host
    /// of its user-agent shadow tree); None for any other node.
    pub fn DateTimeFieldOwner(&self, node: usize) -> Option<usize> {
        if !self.date_time_fields.contains_key(&node) {
            return None;
        }
        let root = self.ContainingShadowRoot(node)?;
        self.ShadowHost(root)
    }

    /// The UA pseudo id naming DateTimeFieldElement `node`'s field type
    /// (DateTimeFieldElement::Type), None for any other node.
    pub fn DateTimeFieldPseudo(&self, node: usize) -> Option<&'static str> {
        self.date_time_fields.get(&node).map(|kind| Pseudo(*kind))
    }

    /// The picker indicator of a temporal input (PickerIndicatorElement).
    pub fn DateTimePickerIndicator(&self, element: usize) -> Option<usize> {
        self.date_time_edits.get(&element).map(|nodes| nodes.picker)
    }
}
