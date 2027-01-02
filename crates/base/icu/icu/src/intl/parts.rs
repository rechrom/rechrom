//! ECMA-402 field boundaries shared by ICU formatters and the script runtime.
use std::fmt;
use writeable::{Part, PartsWrite, Writeable};

struct PartsWriter {
    text: String,
    regions: Vec<(usize, usize, Part)>,
}

impl fmt::Write for PartsWriter {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.text.push_str(text);
        Ok(())
    }

    fn write_char(&mut self, character: char) -> fmt::Result {
        self.text.push(character);
        Ok(())
    }
}

impl PartsWrite for PartsWriter {
    type SubPartsWrite = Self;

    fn with_part(
        &mut self,
        part: Part,
        mut write: impl FnMut(&mut Self::SubPartsWrite) -> fmt::Result,
    ) -> fmt::Result {
        let start = self.text.len();
        write(self)?;
        let end = self.text.len();
        if start < end {
            self.regions.push((start, end, part));
        }
        Ok(())
    }
}

pub type Parts = Vec<(&'static str, String)>;

// V8's js-number-format.cc FlattenRegionsToParts gives the most specific ICU
// field priority over an enclosing one. ICU4X exposes the same nested field
// regions through Writeable::write_to_parts; `select` picks the ECMA-402
// type of each flat segment from the regions enclosing it, innermost first.
pub fn flatten(
    formatted: &impl Writeable,
    select: impl Fn(&[Part]) -> &'static str,
) -> Result<Parts, fmt::Error> {
    let mut writer = PartsWriter {
        text: String::new(),
        regions: Vec::new(),
    };
    formatted.write_to_parts(&mut writer)?;
    let mut boundaries = vec![0, writer.text.len()];
    for (start, end, _) in &writer.regions {
        boundaries.push(*start);
        boundaries.push(*end);
    }
    boundaries.sort_unstable();
    boundaries.dedup();
    let mut parts: Parts = Vec::new();
    for window in boundaries.windows(2) {
        let [start, end] = [window[0], window[1]];
        if start == end {
            continue;
        }
        let mut enclosing: Vec<&(usize, usize, Part)> = writer
            .regions
            .iter()
            .filter(|(region_start, region_end, _)| *region_start <= start && end <= *region_end)
            .collect();
        enclosing.sort_by_key(|(region_start, region_end, _)| region_end - region_start);
        let enclosing: Vec<Part> = enclosing.into_iter().map(|(_, _, part)| *part).collect();
        let kind = select(&enclosing);
        let value = &writer.text[start..end];
        match parts.last_mut() {
            Some((last, text)) if *last == kind && kind == "literal" => text.push_str(value),
            _ => parts.push((kind, value.to_owned())),
        }
    }
    Ok(parts)
}

pub fn innermost(parts: &[Part]) -> &'static str {
    parts.first().map_or("literal", |part| part.value)
}
