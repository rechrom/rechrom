//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! Retained editor fields: date_time_edit_element.cc:97-351,469-506,
//! 683-698,723-775; date_time_field_elements.cc:41-74,168-397,579-624,
//! 673-712; date_time_numeric_field_element.cc:117-174,217-284;
//! date_time_symbolic_field_element.cc:98-126,169-193.
use input_values::{
    date::{DateTimeField, DateTimeFieldsState},
    kind::Type,
};
use interaction_output::core::editing::editing_behavior::InteractionTextSettings;
use interaction_type_ahead::{
    kCycleFirstChar, kMatchIndex, kMatchPrefix, TypeAhead, TypeAheadDataSource,
};
use std::rc::Rc;

/// The UA pseudo id of a field's DateTimeFieldElement
/// (date_time_field_elements.cc: each field class's ShadowPseudoId).
pub fn FieldPseudo(field: DateTimeField) -> &'static str {
    use DateTimeField::*;
    match field {
        Year => "-webkit-datetime-edit-year-field",
        Month | SymbolicMonth => "-webkit-datetime-edit-month-field",
        Day => "-webkit-datetime-edit-day-field",
        Week => "-webkit-datetime-edit-week-field",
        Hour | Hour11 | Hour12 | Hour24 => "-webkit-datetime-edit-hour-field",
        AmPm => "-webkit-datetime-edit-ampm-field",
        Minute => "-webkit-datetime-edit-minute-field",
        Second => "-webkit-datetime-edit-second-field",
        Millisecond => "-webkit-datetime-edit-millisecond-field",
    }
}
/// The literal fallback formats in each subclass's SetupLayoutParameters.
pub fn FallbackFieldOrder(kind: Type, seconds: bool, milliseconds: bool) -> Vec<DateTimeField> {
    use DateTimeField::*;
    let mut order = match kind {
        Type::kDate => vec![Year, Month, Day],
        Type::kMonth => vec![Year, Month],
        Type::kWeek => vec![Year, Week],
        Type::kTime => vec![Hour, Minute],
        Type::kDateTimeLocal => vec![Year, Month, Day, Hour, Minute],
        _ => unreachable!("temporal type"),
    };
    if seconds {
        order.push(Second);
    }
    if milliseconds {
        order.push(Millisecond);
    }
    order
}
/// DateTimeEditElement retains numeric/symbolic field owners and their own
/// typeahead sessions. Locale ordering uses the source ISO layout only when
/// the native format cannot build the input subclass's required fields.
pub struct TemporalInputType {
    kind: Type,
    fields: DateTimeFieldsState,
    order: Vec<DateTimeField>,
    focused: usize,
    typeahead: String,
    value_revision: u64,
    layout_dirty: bool,
    layout_minimum: Vec<u16>,
    layout_maximum: Vec<u16>,
    layout_value_attribute: Vec<u16>,
    layout_step: String,
    ranges: Vec<(u32, u32)>,
    steps: Vec<(i64, i64)>,
    month_labels: Vec<Rc<[u16]>>,
    ampm_labels: Vec<Rc<[u16]>>,
    symbolic_typeahead: Vec<TypeAhead>,
    current_year: Option<u32>,
    // Whether a locale layout replaced the constructor's placeholder order:
    // DateTimeEditElement::GetLayout preserves the focused field only when
    // one exists (focused_field_index != kInvalidFieldIndex).
    laid_out: bool,
}
impl TemporalInputType {
    pub fn new(kind: Type, value: &[u16], revision: u64) -> Self {
        let order = FallbackFieldOrder(kind, false, false);
        Self {
            kind,
            fields: DateTimeFieldsState::Parse(kind, value),
            order,
            focused: 0,
            typeahead: String::new(),
            value_revision: revision,
            layout_dirty: true,
            layout_minimum: Vec::new(),
            layout_maximum: Vec::new(),
            layout_value_attribute: Vec::new(),
            layout_step: String::new(),
            ranges: Vec::new(),
            steps: Vec::new(),
            month_labels: Vec::new(),
            ampm_labels: vec![Rc::from([65, 77]), Rc::from([80, 77])],
            symbolic_typeahead: Vec::new(),
            current_year: None,
            laid_out: false,
        }
    }
    pub fn SynchronizeValue(&mut self, kind: Type, value: &[u16], revision: u64) {
        if self.kind != kind {
            *self = Self::new(kind, value, revision);
        } else if self.value_revision != revision {
            self.fields = DateTimeFieldsState::Parse(kind, value);
            self.typeahead.clear();
            self.value_revision = revision;
            self.layout_dirty = true;
        }
    }
    pub fn DidCommitValue(&mut self, revision: u64) {
        self.value_revision = revision;
    }
    /// DateTimeEditElement::GetLayout replaces the locale-ordered field list,
    /// preserving the focused field by type. Unsupported formats must use the
    /// subclass's source fallback rather than a guessed locale ordering.
    pub fn NeedsLayout(
        &self,
        minimum: &[u16],
        maximum: &[u16],
        value_attribute: &[u16],
        step: &str,
    ) -> bool {
        self.layout_dirty
            || self.layout_minimum != minimum
            || self.layout_maximum != maximum
            || self.layout_value_attribute != value_attribute
            || self.layout_step != step
    }
    pub fn InvalidateLayout(&mut self) {
        self.layout_dirty = true;
    }
    pub fn SetFieldOrder(&mut self, order: Vec<DateTimeField>, minimum: &[u16], step: &str) {
        assert!(!order.is_empty(), "date-time layout needs fields");
        self.layout_dirty = false;
        self.layout_minimum = minimum.to_vec();
        self.layout_step = step.to_owned();
        if !self.laid_out {
            self.laid_out = true;
            self.focused = 0;
            self.order = order.clone();
        }
        if self.order != order {
            let focused = self.order[self.focused];
            let identity = |field| match field {
                DateTimeField::SymbolicMonth => DateTimeField::Month,
                DateTimeField::Hour11 | DateTimeField::Hour12 | DateTimeField::Hour24 => {
                    DateTimeField::Hour
                }
                _ => field,
            };
            self.focused = order
                .iter()
                .position(|field| identity(*field) == identity(focused))
                .unwrap_or(self.focused.min(order.len() - 1));
            self.order = order;
            self.typeahead.clear();
            self.symbolic_typeahead.clear();
        }
        if self.symbolic_typeahead.len() != self.order.len() {
            self.symbolic_typeahead = (0..self.order.len()).map(|_| TypeAhead::new()).collect();
        }
        if !self.order.contains(&DateTimeField::Second) {
            self.fields.second = None;
        }
        if !self.order.contains(&DateTimeField::Millisecond) {
            self.fields.millisecond = None;
        }
        self.ranges = self
            .order
            .iter()
            .map(|field| {
                let (min, max, _) = Self::Limits(*field);
                (min, max)
            })
            .collect();
        self.steps = vec![(1, 0); self.order.len()];
    }
    /// DateTimeEditBuilder constructor/VisitField/CreateStep. Range limits
    /// affect stepping; numeric typing is clamped only to the hard limits.
    /// The source Should*FieldDisabled helpers have no production call sites.
    pub fn ConfigureFields(
        &mut self,
        maximum: &[u16],
        value_attribute: &[u16],
        step: foundation::number_conversion::decimal::Decimal,
        base: foundation::number_conversion::decimal::Decimal,
        month_labels: Vec<Rc<[u16]>>,
        ampm_labels: Vec<Rc<[u16]>>,
        current_year: Option<u32>,
    ) {
        use foundation::number_conversion::decimal::Decimal;
        use DateTimeField::*;
        self.layout_maximum = maximum.to_vec();
        self.layout_value_attribute = value_attribute.to_vec();
        self.month_labels = month_labels;
        self.current_year = current_year;
        if ampm_labels.len() == 2 {
            self.ampm_labels = ampm_labels;
        }
        let minimum = DateTimeFieldsState::Parse(self.kind, &self.layout_minimum);
        let maximum = DateTimeFieldsState::Parse(self.kind, maximum);
        let both =
            minimum != DateTimeFieldsState::default() && maximum != DateTimeFieldsState::default();
        let same_year = both && minimum.year == maximum.year;
        let range =
            |min: Option<u32>, max: Option<u32>, condition: bool, fallback: (u32, u32)| match (
                min, max,
            ) {
                (Some(a), Some(b)) if condition && a <= b => (a, b),
                _ => fallback,
            };
        let day = range(
            minimum.day,
            maximum.day,
            same_year && minimum.month == maximum.month,
            (1, 31),
        );
        let hour = range(
            minimum.hour,
            maximum.hour,
            both && (self.kind == Type::kTime || day.0 == day.1),
            (0, 23),
        );
        let minute = range(minimum.minute, maximum.minute, hour.0 == hour.1, (0, 59));
        let second = range(
            minimum.second,
            maximum.second,
            minute.0 == minute.1,
            (0, 59),
        );
        let millisecond = range(
            minimum.millisecond,
            maximum.millisecond,
            second.0 == second.1,
            (0, 999),
        );
        for (index, field) in self.order.iter().copied().enumerate() {
            self.ranges[index] = match field {
                Year => {
                    let mut range = (minimum.year.unwrap_or(1), maximum.year.unwrap_or(275760));
                    if range.0 > range.1 {
                        range = (range.1, range.0);
                    }
                    range
                }
                Month | SymbolicMonth => range(minimum.month, maximum.month, same_year, (1, 12)),
                Week => range(minimum.week, maximum.week, same_year, (1, 53)),
                Day => day,
                Hour => hour,
                Hour11 | Hour12 => {
                    let (mut min, mut max) = if hour.1 < 12 {
                        hour
                    } else if hour.0 >= 12 {
                        (hour.0 - 12, hour.1 - 12)
                    } else {
                        (0, 11)
                    };
                    if field == Hour12 {
                        if min == 0 {
                            min = 12;
                        }
                        if max == 0 {
                            max = 12;
                        }
                        if min > max {
                            min = 1;
                            max = 12;
                        }
                    }
                    (min, max)
                }
                Hour24 => {
                    let (min, max) = hour;
                    let min = if min == 0 { 24 } else { min };
                    let max = if max == 0 { 24 } else { max };
                    if min > max {
                        (1, 24)
                    } else {
                        (min, max)
                    }
                }
                Minute => minute,
                Second => second,
                Millisecond => millisecond,
                AmPm => (0, 1),
            };
            let units = match field {
                Hour11 | Hour12 => Some((3600000, 43200000)),
                Hour | Hour24 => Some((3600000, 86400000)),
                Minute => Some((60000, 3600000)),
                Second => Some((1000, 60000)),
                Millisecond => Some((1, 1000)),
                _ => None,
            };
            if let Some((unit, size)) = units {
                let unit = Decimal::FromInt(unit);
                let size = Decimal::FromInt(size);
                let mut field_step = step;
                if field_step.Remainder(size).IsZero() {
                    field_step = size;
                }
                if size.Remainder(field_step).IsZero() && field_step.Remainder(unit).IsZero() {
                    let integer = |value: Decimal| {
                        // CreateStep's results are integral and bounded by
                        // the subfield size; read Decimal's value directly.
                        let data = value.Value();
                        if data.Coefficient() == 0 {
                            return 0;
                        }
                        let magnitude = if data.Exponent() < 0 {
                            data.Coefficient() / 10u64.pow((-data.Exponent()) as u32)
                        } else {
                            data.Coefficient() * 10u64.pow(data.Exponent() as u32)
                        } as i64;
                        if value.IsNegative() {
                            -magnitude
                        } else {
                            magnitude
                        }
                    };
                    self.steps[index] = (
                        integer(field_step / unit),
                        integer((base / unit).Floor().Remainder(size / unit)),
                    );
                }
            }
        }
    }
    /// DateTimeEditElement::FocusedFieldIndex: the field the Document's
    /// focused DateTimeFieldElement is.
    pub fn FocusedFieldIndex(&self) -> usize {
        self.focused
    }
    /// The field whose DateTimeFieldElement now has focus; its typeahead
    /// state resets on a change of field (DateTimeNumericFieldElement::
    /// HandleBlurEvent resets the typeahead buffer).
    pub fn SetFocusedFieldIndex(&mut self, index: usize) {
        if index < self.order.len() && index != self.focused {
            self.focused = index;
            self.typeahead.clear();
        }
    }
    /// The index of the field shown by the DateTimeFieldElement with UA pseudo
    /// id `pseudo` (each field type appears once in a layout).
    pub fn FieldIndexForPseudo(&self, pseudo: &str) -> Option<usize> {
        self.order
            .iter()
            .position(|field| FieldPseudo(*field) == pseudo)
    }
    /// The UA pseudo id of the field at `index`.
    pub fn FieldPseudoAt(&self, index: usize) -> Option<&'static str> {
        self.order.get(index).map(|field| FieldPseudo(*field))
    }
    pub fn AnyEditableFieldsHaveValues(&self) -> bool {
        self.order
            .iter()
            .any(|field| self.fields.Field(*field).is_some())
    }
    pub fn HasBadInput(&self, value: &[u16]) -> bool {
        value.is_empty() && self.AnyEditableFieldsHaveValues()
    }
    pub fn Fields(&self) -> DateTimeFieldsState {
        self.fields
    }
    pub fn Value(&self) -> Vec<u16> {
        if self.order.contains(&DateTimeField::AmPm) && self.fields.ampm.is_none() {
            return Vec::new();
        }
        self.fields.Value(self.kind)
    }
    /// DateTimeFieldElement::DefaultKeyboardEventHandler and numeric-field
    /// HandleKeyboardEvent/StepUp/StepDown. Locale conversion is supplied as a
    /// digit by the caller, keeping nonnumeric text out of this source owner.
    pub fn HandleKeydown(&mut self, key: &str, alt: bool, readonly: bool) -> bool {
        if key == "ArrowLeft" && self.focused > 0 {
            self.focused -= 1;
            self.typeahead.clear();
            return true;
        }
        if key == "ArrowRight" && self.focused + 1 < self.order.len() {
            self.focused += 1;
            self.typeahead.clear();
            return true;
        }
        if readonly {
            return false;
        }
        let field = self.order[self.focused];
        let (min, max) = self.ranges.get(self.focused).copied().unwrap_or_else(|| {
            let (min, max, _) = Self::Limits(field);
            (min, max)
        });
        if key == "Backspace" || key == "Delete" {
            self.fields.SetField(field, None);
            self.typeahead.clear();
            return true;
        }
        if key == "ArrowUp" || (key == "ArrowDown" && !alt) {
            let current = self.fields.Field(field);
            let (step, base) = self.steps.get(self.focused).copied().unwrap_or((1, 0));
            let round = |value: i64| {
                let n = value - base;
                if key == "ArrowUp" {
                    -(-n).div_euclid(step) * step + base
                } else {
                    n.div_euclid(step) * step + base
                }
            };
            let default = if field == DateTimeField::Year
                && DateTimeFieldsState::Parse(
                    self.kind,
                    if key == "ArrowUp" {
                        &self.layout_minimum
                    } else {
                        &self.layout_maximum
                    },
                )
                .year
                .is_none()
            {
                self.current_year
            } else {
                None
            };
            let mut next = round(if key == "ArrowUp" {
                current.map_or(default.unwrap_or(min) as i64, |v| v as i64 + 1)
            } else {
                current.map_or(default.unwrap_or(max) as i64, |v| v as i64 - 1)
            });
            if next < min as i64 || next > max as i64 {
                next = round(if key == "ArrowUp" {
                    min as i64
                } else {
                    max as i64
                });
            }
            if field == DateTimeField::Hour12
                && current.is_some_and(|old| {
                    (key == "ArrowUp" && old as i64 + step == next && next == 12)
                        || (key == "ArrowDown"
                            && old as i64 - step == next
                            && old == 12
                            && next <= 11)
                })
            {
                self.fields.SetField(
                    DateTimeField::AmPm,
                    Some(if self.fields.ampm == Some(0) { 1 } else { 0 }),
                );
            }
            self.fields.SetField(field, Some(next as u32));
            self.typeahead.clear();
            return true;
        }
        false
    }
    fn Limits(field: DateTimeField) -> (u32, u32, usize) {
        use DateTimeField::*;
        match field {
            Year => (1, 275760, 6),
            Month | SymbolicMonth => (1, 12, 2),
            Day => (1, 31, 2),
            Week => (1, 53, 2),
            Hour => (0, 23, 2),
            Hour11 => (0, 11, 2),
            Hour12 => (1, 12, 2),
            Hour24 => (1, 24, 2),
            AmPm => (0, 1, 1),
            Minute | Second => (0, 59, 2),
            Millisecond => (0, 999, 3),
        }
    }
    pub fn HandleDigit(&mut self, digit: u32) -> bool {
        if digit > 9 {
            return false;
        }
        let field = self.order[self.focused];
        if matches!(field, DateTimeField::AmPm | DateTimeField::SymbolicMonth) {
            return false;
        }
        let (min, max, length) = Self::Limits(field);
        let (_, max_range) = self.ranges.get(self.focused).copied().unwrap_or((min, max));
        let length = if field == DateTimeField::Year {
            format!("{max_range:04}").len()
        } else {
            length
        };
        if self.typeahead.len() >= length {
            self.typeahead.remove(0);
        }
        self.typeahead.push((b'0' + digit as u8) as char);
        let new_value = self.typeahead.parse::<u32>().unwrap();
        if matches!(field, DateTimeField::Hour11 | DateTimeField::Hour12) {
            if new_value > 12 {
                self.fields.SetField(DateTimeField::AmPm, Some(1));
            }
            self.fields.SetField(
                field,
                (new_value >= min).then_some(new_value.min(if field == DateTimeField::Hour12 {
                    24
                } else {
                    23
                })),
            );
        } else {
            self.fields.SetField(
                field,
                (new_value >= min).then_some(new_value.clamp(min, max)),
            );
        }
        if self.typeahead.len() >= length || new_value * 10 > max_range {
            if self.focused + 1 < self.order.len() {
                self.focused += 1;
                self.typeahead.clear();
            }
        }
        true
    }
    pub fn HandleSymbol(
        &mut self,
        code: u32,
        platform_time_us: i64,
        settings: Option<InteractionTextSettings>,
    ) -> bool {
        let field = self.order[self.focused];
        if !matches!(field, DateTimeField::AmPm | DateTimeField::SymbolicMonth)
            || code < 32
            || code > 0xffff
        {
            return false;
        }
        let symbols = if field == DateTimeField::AmPm {
            &self.ampm_labels
        } else {
            &self.month_labels
        };
        if symbols.is_empty() {
            return false;
        }
        struct Symbols<'a> {
            settings: Option<InteractionTextSettings>,
            labels: &'a [Rc<[u16]>],
            selected: i32,
        }
        impl TypeAheadDataSource for Symbols<'_> {
            fn TextSettings(&self) -> Option<InteractionTextSettings> {
                self.settings.clone()
            }
            fn IndexOfSelectedOption(&self) -> i32 {
                self.selected
            }
            fn OptionCount(&self) -> i32 {
                self.labels.len() as i32
            }
            fn OptionAtIndex(&self, index: i32) -> Rc<[u16]> {
                self.labels[index as usize].clone()
            }
        }
        if field == DateTimeField::AmPm {
            self.symbolic_typeahead[self.focused].ResetSession();
        }
        let offset = if field == DateTimeField::SymbolicMonth {
            1
        } else {
            0
        };
        let source = Symbols {
            settings,
            labels: symbols,
            selected: self
                .fields
                .Field(field)
                .map_or(-1, |value| value as i32 - offset),
        };
        let event = interaction_type_ahead::ControlKeyEvent {
            platform_time_us,
            ..Default::default()
        };
        let index = self.symbolic_typeahead[self.focused].HandleEvent(
            &source,
            &event,
            code as u16,
            kMatchPrefix | kCycleFirstChar | kMatchIndex,
        );
        if index >= 0 {
            self.fields.SetField(field, Some((index + offset) as u32));
        }
        true
    }
}

impl TemporalInputType {
    pub fn RestoreFields(&mut self, state: DateTimeFieldsState) {
        self.fields = state;
        self.typeahead.clear();
    }
}
