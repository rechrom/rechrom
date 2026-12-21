//! The container-to-decoder bitstream steps of the demuxer's video stream:
//! media/formats/mp4/avc.cc and hevc.cc (the AVC / HEVC decoder
//! configuration records, ConvertFrameToAnnexB and InsertParamSetsAnnexB,
//! which Chromium's MP4StreamParser runs for the platform decoders that
//! take Annex B), and the keyframe tests of the parsers
//! (media/formats/webm/webm_cluster_parser.cc reads VP8 / VP9 frame headers;
//! the MP4 parser reads `stss`, which the Symphonia reader does not expose,
//! so H.264 / HEVC / AV1 keyframes are recognized from their NAL / OBU
//! types, as AVC::AnalyzeAnnexB does).

use crate::video_decoder::VideoCodec;

/// A configuration record's NAL length size and its parameter sets in
/// Annex B form (each behind a 4-byte start code).
#[derive(Clone, Debug, Default)]
pub struct ParameterSets {
    pub nal_length_size: usize,
    pub annexb: Vec<u8>,
}

const START_CODE: [u8; 4] = [0, 0, 0, 1];

fn ReadU16(data: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_be_bytes([*data.get(at)?, *data.get(at + 1)?]) as usize)
}

/// AVCDecoderConfigurationRecord::Parse (media/formats/mp4/box_definitions.cc).
pub fn ParseAVCDecoderConfigurationRecord(data: &[u8]) -> Option<ParameterSets> {
    if data.len() < 7 || data[0] != 1 {
        return None;
    }
    let nal_length_size = (data[4] & 0x3) as usize + 1;
    if nal_length_size == 3 {
        return None;
    }
    let mut annexb = Vec::new();
    let mut at = 5;
    let sps_count = (data[at] & 0x1f) as usize;
    at += 1;
    for _ in 0..sps_count {
        let length = ReadU16(data, at)?;
        at += 2;
        annexb.extend_from_slice(&START_CODE);
        annexb.extend_from_slice(data.get(at..at + length)?);
        at += length;
    }
    let pps_count = *data.get(at)? as usize;
    at += 1;
    for _ in 0..pps_count {
        let length = ReadU16(data, at)?;
        at += 2;
        annexb.extend_from_slice(&START_CODE);
        annexb.extend_from_slice(data.get(at..at + length)?);
        at += length;
    }
    Some(ParameterSets {
        nal_length_size,
        annexb,
    })
}

/// HEVCDecoderConfigurationRecord::Parse (media/formats/mp4/hevc.cc).
pub fn ParseHEVCDecoderConfigurationRecord(data: &[u8]) -> Option<ParameterSets> {
    if data.len() < 23 {
        return None;
    }
    let nal_length_size = (data[21] & 0x3) as usize + 1;
    if nal_length_size == 3 {
        return None;
    }
    let arrays = data[22] as usize;
    let mut annexb = Vec::new();
    let mut at = 23;
    for _ in 0..arrays {
        at += 1; // array_completeness, reserved, NAL_unit_type
        let count = ReadU16(data, at)?;
        at += 2;
        for _ in 0..count {
            let length = ReadU16(data, at)?;
            at += 2;
            annexb.extend_from_slice(&START_CODE);
            annexb.extend_from_slice(data.get(at..at + length)?);
            at += length;
        }
    }
    Some(ParameterSets {
        nal_length_size,
        annexb,
    })
}

/// Whether a NAL unit header starts a random access point (H.264 IDR;
/// HEVC IRAP, types 16..=23).
fn IsRandomAccessNal(codec: VideoCodec, header: u8) -> bool {
    match codec {
        VideoCodec::H264 => header & 0x1f == 5,
        VideoCodec::Hevc => (16..=23).contains(&((header >> 1) & 0x3f)),
        _ => false,
    }
}

/// AVC::ConvertFrameToAnnexB / HEVC (avc.cc, hevc.cc) with
/// InsertParamSetsAnnexB on a keyframe: the length-prefixed NAL units of
/// `frame` behind start codes in `out`. Returns whether the frame is a
/// random access point, or None for a malformed frame.
pub fn ConvertFrameToAnnexB(
    codec: VideoCodec,
    parameter_sets: &ParameterSets,
    frame: &[u8],
    out: &mut Vec<u8>,
) -> Option<bool> {
    out.clear();
    let length_size = parameter_sets.nal_length_size;
    let mut keyframe = false;
    let mut at = 0;
    let mut nals = Vec::new();
    while at < frame.len() {
        let header = frame.get(at..at + length_size)?;
        let length = header.iter().fold(0usize, |length, byte| (length << 8) | *byte as usize);
        at += length_size;
        let nal = frame.get(at..at + length)?;
        at += length;
        if let Some(&first) = nal.first() {
            keyframe |= IsRandomAccessNal(codec, first);
            nals.push(nal);
        }
    }
    out.reserve(frame.len() + parameter_sets.annexb.len() + nals.len() * 4);
    if keyframe {
        out.extend_from_slice(&parameter_sets.annexb);
    }
    for nal in nals {
        out.extend_from_slice(&START_CODE);
        out.extend_from_slice(nal);
    }
    Some(keyframe)
}

/// Whether a VP8, VP9 or AV1 frame is a keyframe (the frame header's
/// frame type: webm_cluster_parser.cc's VP8 / VP9 checks; for AV1, a
/// temporal unit that carries a sequence header).
pub fn IsKeyframe(codec: VideoCodec, frame: &[u8]) -> bool {
    match codec {
        // RFC 6386 9.1: the frame tag's key_frame bit is 0 for a keyframe.
        VideoCodec::Vp8 => frame.first().is_some_and(|tag| tag & 1 == 0),
        // VP9 bitstream 6.2 uncompressed_header.
        VideoCodec::Vp9 => {
            let Some(&byte) = frame.first() else {
                return false;
            };
            let bit = |index: u32| (byte >> (7 - index)) & 1;
            if (byte >> 6) != 2 {
                return false;
            }
            let profile = bit(2) | (bit(3) << 1);
            let mut next = 4;
            if profile == 3 {
                next += 1; // reserved_zero
            }
            if bit(next) == 1 {
                return false; // show_existing_frame
            }
            bit(next + 1) == 0
        }
        VideoCodec::Av1 => {
            let mut at = 0;
            while at < frame.len() {
                let header = frame[at];
                let obu_type = (header >> 3) & 0xf;
                let has_extension = header & 0x4 != 0;
                let has_size = header & 0x2 != 0;
                if obu_type == 1 {
                    return true;
                }
                at += 1 + has_extension as usize;
                if !has_size {
                    return false;
                }
                // leb128 obu_size.
                let mut size = 0usize;
                let mut shift = 0;
                loop {
                    let Some(&byte) = frame.get(at) else {
                        return false;
                    };
                    at += 1;
                    size |= ((byte & 0x7f) as usize) << shift;
                    shift += 7;
                    if byte & 0x80 == 0 || shift > 56 {
                        break;
                    }
                }
                at = at.saturating_add(size);
            }
            false
        }
        VideoCodec::H264 | VideoCodec::Hevc => false,
    }
}
