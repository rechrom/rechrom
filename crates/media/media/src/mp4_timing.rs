//! MP4 sample timing for the video decoder. Symphonia 0.6.1 reads stts
//! but skips ctts, so its packet.pts is a decode timestamp. As in Chromium's
//! media/formats/mp4/track_run_iterator.cc, apply composition offsets before
//! handing samples to a decoder that reorders pictures by presentation time.

use crate::data_source::MultiBufferDataSource;
use symphonia::core::units::Timestamp;

fn U32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

// The header may be cached separately from the next box (notably mdat).
fn Header(bytes: &[u8]) -> Option<([u8; 4], usize, u64)> {
    let kind = bytes.get(4..8)?.try_into().ok()?;
    let (header, size) = match U32(bytes, 0)? {
        0 => (8, bytes.len() as u64),
        1 => (16, u64::from_be_bytes(bytes.get(8..16)?.try_into().ok()?)),
        size => (8, u64::from(size)),
    };
    (size >= header as u64).then_some((kind, header, size))
}

fn Children(mut bytes: &[u8], kind: [u8; 4]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || loop {
        let (name, header, size) = Header(bytes)?;
        let (item, rest) = bytes.split_at_checked(usize::try_from(size).ok()?)?;
        bytes = rest;
        if name == kind {
            return Some(&item[header..]);
        }
    })
}

fn Entries(bytes: &[u8]) -> Option<impl Iterator<Item = (u32, u32)> + '_> {
    let count = U32(bytes, 4)? as usize;
    let rows = bytes.get(8..)?.get(..count.checked_mul(8)?)?;
    Some(rows.chunks_exact(8).map(|row| {
        (
            u32::from_be_bytes(row[..4].try_into().unwrap()),
            u32::from_be_bytes(row[4..].try_into().unwrap()),
        )
    }))
}

/// A run starts at a decode time, so a seek needs no sample counter or
/// decoder state. The index never expands a run into individual frames.
pub(crate) struct CompositionOffsets {
    runs: Vec<(i64, i64)>,
    end: i64,
}

impl CompositionOffsets {
    /// The format reader already probed moov. Never fetch or wait for a
    /// second copy, and never interpret bytes inside mdat as timing boxes.
    pub(crate) fn FromSource(source: &MultiBufferDataSource, track: u32) -> Option<Self> {
        let mut at = 0u64;
        loop {
            let (kind, header, size) = source.WithCachedBytes(at, Header)?;
            if kind == *b"moov" {
                return source.WithCachedBytes(at, |bytes| {
                    let movie = bytes.get(header..usize::try_from(size).ok()?)?;
                    let trak = Children(movie, *b"trak").find(|trak| {
                        let Some(tkhd) = Children(trak, *b"tkhd").next() else {
                            return false;
                        };
                        let id = match tkhd.first() {
                            Some(0) => 12,
                            Some(1) => 20,
                            _ => return false,
                        };
                        U32(tkhd, id) == Some(track)
                    })?;
                    let mdia = Children(trak, *b"mdia").next()?;
                    let minf = Children(mdia, *b"minf").next()?;
                    let stbl = Children(minf, *b"stbl").next()?;
                    Self::Parse(
                        Children(stbl, *b"stts").next()?,
                        Children(stbl, *b"ctts").next()?,
                    )
                });
            }
            at = at.checked_add(size)?;
        }
    }

    fn Parse(stts: &[u8], ctts: &[u8]) -> Option<Self> {
        if *stts.first()? != 0 || *ctts.first()? > 1 {
            return None;
        }
        let mut durations = Entries(stts)?;
        let mut remaining = 0;
        let mut delta = 0;
        let mut dts = 0i64;
        let mut runs = Vec::new();
        let mut origin = None;
        for (mut count, raw) in Entries(ctts)? {
            if count == 0 {
                return None;
            }
            // Version 1 permits negative offsets. Keep the first picture
            // at the demuxer's time origin (it ignores the edit list too).
            let offset = if ctts[0] == 1 {
                i64::from(raw as i32)
            } else {
                i64::from(raw)
            };
            let shift = offset - *origin.get_or_insert(offset);
            runs.push((dts, shift));
            while count > 0 {
                if remaining == 0 {
                    (remaining, delta) = durations.next()?;
                    if remaining == 0 || delta == 0 {
                        return None;
                    }
                }
                let n = count.min(remaining);
                dts = dts.checked_add(i64::from(n).checked_mul(i64::from(delta))?)?;
                remaining -= n;
                count -= n;
            }
        }
        (remaining == 0 && durations.next().is_none() && !runs.is_empty())
            .then_some(Self { runs, end: dts })
    }

    pub(crate) fn PresentationTime(&self, dts: Timestamp) -> Timestamp {
        let t = dts.get();
        if !(0..self.end).contains(&t) {
            return dts;
        }
        let index = self.runs.partition_point(|&(start, _)| start <= t) - 1;
        t.checked_add(self.runs[index].1)
            .map(Timestamp::new)
            .unwrap_or(dts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(version: u8, rows: &[(u32, i32)]) -> Vec<u8> {
        let mut bytes = vec![version, 0, 0, 0];
        bytes.extend((rows.len() as u32).to_be_bytes());
        for (count, value) in rows {
            bytes.extend(count.to_be_bytes());
            bytes.extend(value.to_be_bytes());
        }
        bytes
    }

    #[test]
    fn b_frames_keep_their_presentation_times_across_seeks() {
        let stts = table(0, &[(5, 40)]);
        // I P B P B in decode order. The signed version omits the 80 ms lead.
        for (version, lead) in [(0, 80), (1, 0)] {
            let ctts = table(
                version,
                &[
                    (1, lead),
                    (1, lead + 40),
                    (1, lead - 40),
                    (1, lead + 40),
                    (1, lead - 40),
                ],
            );
            let timing = CompositionOffsets::Parse(&stts, &ctts).unwrap();
            let pts =
                [0, 40, 80, 120, 160, 40].map(|t| timing.PresentationTime(Timestamp::new(t)).get());
            assert_eq!(pts, [0, 80, 40, 160, 120, 80]);
        }
    }

    #[test]
    fn variable_durations_and_incomplete_tables() {
        let stts = table(0, &[(1, 10), (2, 20), (1, 30)]);
        let ctts = table(1, &[(2, 0), (1, 30), (1, -20)]);
        let timing = CompositionOffsets::Parse(&stts, &ctts).unwrap();
        assert_eq!(timing.PresentationTime(Timestamp::new(30)).get(), 60);
        assert_eq!(timing.PresentationTime(Timestamp::new(50)).get(), 30);
        assert_eq!(timing.PresentationTime(Timestamp::new(80)).get(), 80);
        assert!(CompositionOffsets::Parse(&stts, &ctts[..ctts.len() - 1]).is_none());
        assert!(CompositionOffsets::Parse(&stts, &table(0, &[(3, 1)])).is_none());
        assert!(CompositionOffsets::Parse(&stts, &table(0, &[(u32::MAX, 1)])).is_none());
    }
}
