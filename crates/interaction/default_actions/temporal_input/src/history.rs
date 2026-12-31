//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
use input_values::date::DateTimeFieldsState;
/// date_time_fields_state.cc:93-121. Source 12-hour + AM/PM state is
/// preserved at the serialization boundary even with a 24-hour field UI.
pub fn SaveFormControlState(fields: &DateTimeFieldsState) -> Vec<std::rc::Rc<[u16]>> {
    let mut values = vec![
        fields.year,
        fields.month,
        fields.day,
        fields.hour.map(|v| if v % 12 == 0 { 12 } else { v % 12 }),
        fields.minute,
        fields.second,
        fields.millisecond,
        fields.week,
    ]
    .into_iter()
    .map(|value| {
        value
            .map_or_else(String::new, |v| v.to_string())
            .encode_utf16()
            .collect::<Vec<_>>()
            .into()
    })
    .collect::<Vec<std::rc::Rc<[u16]>>>();
    values.push(
        fields
            .ampm
            .map_or("", |v| if v == 0 { "A" } else { "P" })
            .encode_utf16()
            .collect::<Vec<_>>()
            .into(),
    );
    values
}
pub fn RestoreFormControlState(state: &[std::rc::Rc<[u16]>]) -> DateTimeFieldsState {
    let number = |index: usize| -> Option<u32> {
        let units = state.get(index)?;
        if units.is_empty() || !units.iter().all(|c| (48..=57).contains(c)) {
            return None;
        }
        String::from_utf16(units).ok()?.parse().ok()
    };
    let ampm = state.get(8).and_then(|ampm| {
        if ampm.as_ref() == [65] {
            Some(0)
        } else if ampm.as_ref() == [80] {
            Some(1)
        } else {
            None
        }
    });
    let hour = number(3).and_then(|hour| {
        if !(1..=12).contains(&hour) {
            return None;
        }
        Some(hour % 12 + ampm.unwrap_or(0) * 12)
    });
    DateTimeFieldsState {
        year: number(0),
        month: number(1),
        day: number(2),
        hour,
        ampm,
        minute: number(4),
        second: number(5),
        millisecond: number(6),
        week: number(7),
    }
}
