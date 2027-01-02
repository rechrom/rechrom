//! The ExceptionState outcomes of the Canvas2D operations (Blink throws
//! through ExceptionState; the WebAPI canvas area turns these into DOM
//! exceptions and ECMAScript errors).
#![allow(non_snake_case)]

#[derive(Clone, Debug, PartialEq)]
pub enum CanvasException {
    /// DOMExceptionCode::kIndexSizeError.
    IndexSizeError(String),
    /// DOMExceptionCode::kSyntaxError.
    SyntaxError(String),
    /// DOMExceptionCode::kInvalidStateError.
    InvalidStateError(String),
    /// DOMExceptionCode::kSecurityError.
    SecurityError(String),
    /// DOMExceptionCode::kNotSupportedError.
    NotSupportedError(String),
    /// ThrowRangeError.
    RangeError(String),
    /// ThrowTypeError.
    TypeError(String),
    /// DOMExceptionCode::kUnknownError (OffscreenCanvas::
    /// transferToImageBitmap's undocumented construction failure).
    UnknownError(String),
    /// DOMExceptionCode::kNotReadableError (OffscreenCanvas::convertToBlob's
    /// failed readback).
    NotReadableError(String),
}
