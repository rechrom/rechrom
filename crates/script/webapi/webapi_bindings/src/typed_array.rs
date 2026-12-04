//! Typed-array element readers over host byte buffers (moved from
//! crates/script/webapi/webapi/src/dom_bindings.rs; Blink NativeValueTraits for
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

/// A typed array's element type (Blink's DOMTypedArray<T> element), read
/// from the native-endian bytes the bootstrap copied out of the view.
pub trait TypedArrayElement: Sized {
    const SIZE: usize;
    fn FromNativeEndian(bytes: &[u8]) -> Self;
}

macro_rules! typed_array_element {
    ($($ty:ty),*) => {
        $(impl TypedArrayElement for $ty {
            const SIZE: usize = std::mem::size_of::<$ty>();
            #[allow(non_snake_case)]
            fn FromNativeEndian(bytes: &[u8]) -> Self {
                <$ty>::from_ne_bytes(bytes.try_into().unwrap())
            }
        })*
    };
}
typed_array_element!(i8, u8, i16, u16, i32, u32, f32, f64);

/// The elements of a typed array whose bytes are `bytes`; `None` when the
/// byte length is not a multiple of the element size.
#[allow(non_snake_case)]
pub fn TypedArrayValues<T: TypedArrayElement>(bytes: &[u8]) -> Option<Vec<T>> {
    if bytes.len() % T::SIZE != 0 {
        return None;
    }
    Some(bytes.chunks_exact(T::SIZE).map(T::FromNativeEndian).collect())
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
