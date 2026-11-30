//! Typed-array element readers over host byte buffers (moved from
//! crates/webapi/webapi/src/dom_bindings.rs; Blink NativeValueTraits for
//! Float32Array / Int32Array / Uint32Array views).

pub fn webgl_f32_values(bytes: &[u8]) -> Option<Vec<f32>> {
    if bytes.len() % std::mem::size_of::<f32>() != 0 {
        return None;
    }
    Some(
        bytes
            .chunks_exact(4)
            .map(|chunk| f32::from_ne_bytes(chunk.try_into().unwrap()))
            .collect(),
    )
}

pub fn webgl_i32_values(bytes: &[u8]) -> Option<Vec<i32>> {
    if bytes.len() % std::mem::size_of::<i32>() != 0 {
        return None;
    }
    Some(
        bytes
            .chunks_exact(4)
            .map(|chunk| i32::from_ne_bytes(chunk.try_into().unwrap()))
            .collect(),
    )
}

pub fn webgl_u32_values(bytes: &[u8]) -> Option<Vec<u32>> {
    if bytes.len() % std::mem::size_of::<u32>() != 0 {
        return None;
    }
    Some(
        bytes
            .chunks_exact(4)
            .map(|chunk| u32::from_ne_bytes(chunk.try_into().unwrap()))
            .collect(),
    )
}
