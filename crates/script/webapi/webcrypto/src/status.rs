//! components/webcrypto/status.h / status.cc: the error type and message of
//! a failed Web Crypto operation (Status::Error*), which Blink's
//! CryptoResultImpl::CompleteWithError turns into the rejected promise's
//! DOMException (or TypeError).

/// blink::WebCryptoErrorType (public/platform/web_crypto.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorType {
    Type,
    NotSupported,
    Syntax,
    InvalidAccess,
    Data,
    Operation,
}

impl ErrorType {
    /// The DOMException name (or "TypeError") the rejection carries
    /// (crypto_result_impl.cc WebCryptoErrorToExceptionCode).
    pub fn Name(self) -> &'static str {
        match self {
            Self::Type => "TypeError",
            Self::NotSupported => "NotSupportedError",
            Self::Syntax => "SyntaxError",
            Self::InvalidAccess => "InvalidAccessError",
            Self::Data => "DataError",
            Self::Operation => "OperationError",
        }
    }
}

/// webcrypto::Status of a failed operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub error: ErrorType,
    pub message: String,
}

impl Status {
    fn New(error: ErrorType, message: impl Into<String>) -> Self {
        Self {
            error,
            message: message.into(),
        }
    }

    /// Status::OperationError: a generic failure with no message.
    pub fn OperationError() -> Self {
        Self::New(ErrorType::Operation, "")
    }
    /// Status::DataError: a generic data failure with no message.
    pub fn DataError() -> Self {
        Self::New(ErrorType::Data, "")
    }
    pub fn ErrorUnexpected() -> Self {
        Self::New(ErrorType::Operation, "Unexpected error")
    }
    pub fn ErrorUnsupported() -> Self {
        Self::New(ErrorType::NotSupported, "The requested operation is unsupported")
    }
    pub fn ErrorUnsupportedImportKeyFormat() -> Self {
        Self::New(ErrorType::NotSupported, "Unsupported import key format for algorithm")
    }
    pub fn ErrorUnsupportedExportKeyFormat() -> Self {
        Self::New(ErrorType::NotSupported, "Unsupported export key format for algorithm")
    }
    pub fn ErrorUnexpectedKeyType() -> Self {
        Self::New(ErrorType::InvalidAccess, "The key is not of the expected type")
    }
    pub fn ErrorDataTooSmall() -> Self {
        Self::New(ErrorType::Operation, "The provided data is too small")
    }
    pub fn ErrorDataTooLarge() -> Self {
        Self::New(ErrorType::Operation, "The provided data is too large")
    }

    // ---- JWK (jwk.cc) ----
    pub fn ErrorJwkMemberMissing(member: &str) -> Self {
        Self::New(ErrorType::Data, format!("The required JWK member \"{member}\" was missing"))
    }
    pub fn ErrorJwkBase64Decode(member: &str) -> Self {
        Self::New(
            ErrorType::Data,
            format!("The JWK member \"{member}\" could not be base64url decoded or contained padding"),
        )
    }
    pub fn ErrorJwkIncorrectKeyLength() -> Self {
        Self::New(
            ErrorType::Data,
            "The JWK \"k\" member did not include the right length of key data for the given algorithm.",
        )
    }
    pub fn ErrorJwkEmptyBigInteger(member: &str) -> Self {
        Self::New(ErrorType::Data, format!("The JWK \"{member}\" member was empty."))
    }
    pub fn ErrorJwkBigIntegerHasLeadingZero(member: &str) -> Self {
        Self::New(ErrorType::Data, format!("The JWK \"{member}\" member contained a leading zero."))
    }
    pub fn ErrorJwkIncorrectCrv() -> Self {
        Self::New(
            ErrorType::Data,
            "The JWK's \"crv\" member specifies a different curve than requested",
        )
    }
    pub fn ErrorJwkOctetStringWrongLength(member: &str, expected: usize, actual: usize) -> Self {
        Self::New(
            ErrorType::Data,
            format!(
                "The JWK's \"{member}\" member defines an octet string of length {actual} bytes but should be {expected}"
            ),
        )
    }
    pub fn ErrorJwkUnsupportedOth() -> Self {
        Self::New(ErrorType::NotSupported, "The JWK \"oth\" member is not supported")
    }

    // ---- AES (aes.cc, aes_cbc.cc, aes_ctr.cc, aes_gcm.cc, aes_kw.cc) ----
    pub fn ErrorImportAesKeyLength() -> Self {
        Self::New(ErrorType::Data, "AES key data must be 128 or 256 bits")
    }
    pub fn ErrorGenerateAesKeyLength() -> Self {
        Self::New(ErrorType::Operation, "AES key length must be 128 or 256 bits")
    }
    pub fn ErrorAes192BitUnsupported() -> Self {
        Self::New(ErrorType::Operation, "192-bit AES keys are not supported")
    }
    pub fn ErrorIncorrectSizeAesCbcIv() -> Self {
        Self::New(ErrorType::Operation, "The \"iv\" has an unexpected length -- must be 16 bytes")
    }
    pub fn ErrorIncorrectSizeAesCtrCounter() -> Self {
        Self::New(
            ErrorType::Operation,
            "The \"counter\" has an unexpected length -- must be 16 bytes",
        )
    }
    pub fn ErrorInvalidAesCtrCounterLength() -> Self {
        Self::New(ErrorType::Operation, "The \"length\" member must be >= 1 and <= 128")
    }
    pub fn ErrorAesCtrInputTooLongCounterRepeated() -> Self {
        Self::New(ErrorType::Data, "The input is too large for the counter length.")
    }
    pub fn ErrorInvalidAesGcmTagLength() -> Self {
        Self::New(
            ErrorType::Operation,
            "The tag length is invalid: Must be 32, 64, 96, 104, 112, 120, or 128 bits",
        )
    }
    pub fn ErrorInvalidAesKwDataLength() -> Self {
        Self::New(
            ErrorType::Data,
            "The AES-KW input data length is invalid: not a multiple of 8 bytes",
        )
    }

    // ---- HMAC (hmac.cc) ----
    pub fn ErrorGenerateHmacKeyLengthZero() -> Self {
        Self::New(ErrorType::Operation, "HMAC key length must not be zero")
    }
    pub fn ErrorHmacImportEmptyKey() -> Self {
        Self::New(ErrorType::Data, "HMAC key data must not be empty")
    }
    pub fn ErrorHmacImportBadLength() -> Self {
        Self::New(
            ErrorType::Data,
            "The optional HMAC key length must be shorter than the key data, and by no more than 7 bits.",
        )
    }

    // ---- RSA (rsa.cc) ----
    pub fn ErrorGenerateRsaUnsupportedModulus() -> Self {
        Self::New(
            ErrorType::Operation,
            "The modulus length must be a multiple of 8 bits and >= 256 and <= 16384",
        )
    }
    pub fn ErrorGenerateKeyPublicExponent() -> Self {
        Self::New(ErrorType::Operation, "The \"publicExponent\" must be either 3 or 65537")
    }
    pub fn ErrorRsaOaepNonUtf8Label() -> Self {
        Self::New(ErrorType::NotSupported, "RSA-OAEP labels that are not UTF-8 are not supported")
    }

    // ---- EC (ec.cc, ecdh.cc) ----
    pub fn ErrorEcKeyInvalid() -> Self {
        Self::New(ErrorType::Data, "The imported EC key is invalid")
    }
    pub fn ErrorImportedEcKeyIncorrectCurve() -> Self {
        Self::New(
            ErrorType::Data,
            "The imported EC key specifies a different curve than requested",
        )
    }
    pub fn ErrorUnsupportedNamedCurve() -> Self {
        Self::New(ErrorType::NotSupported, "The named curve is not supported")
    }
    pub fn ErrorEcdhPublicKeyWrongType() -> Self {
        Self::New(
            ErrorType::InvalidAccess,
            "The public parameter for ECDH key derivation is not a public EC key",
        )
    }
    pub fn ErrorEcdhPublicKeyWrongAlgorithm() -> Self {
        Self::New(
            ErrorType::InvalidAccess,
            "The public parameter for ECDH key derivation must be for ECDH",
        )
    }
    pub fn ErrorEcdhCurveMismatch() -> Self {
        Self::New(
            ErrorType::InvalidAccess,
            "The public parameter for ECDH key derivation is for a different named curve",
        )
    }
    pub fn ErrorEcdhLengthTooBig(max_bits: usize) -> Self {
        Self::New(
            ErrorType::Operation,
            format!(
                "Length specified for ECDH key derivation is too large. Maximum allowed is {max_bits} bits"
            ),
        )
    }
    pub fn ErrorX25519PublicKeyWrongType() -> Self {
        Self::New(
            ErrorType::InvalidAccess,
            "The public parameter for X25519 key derivation is not a public X25519 key",
        )
    }
    pub fn ErrorX25519PublicKeyWrongAlgorithm() -> Self {
        Self::New(
            ErrorType::InvalidAccess,
            "The public parameter for X25519 key derivation must be for X25519",
        )
    }
    pub fn ErrorX25519LengthTooBig(max_bits: usize) -> Self {
        Self::New(
            ErrorType::Operation,
            format!(
                "Length specified for X25519 key derivation is too large. Maximum allowed is {max_bits} bits"
            ),
        )
    }

    // ---- PBKDF2 / HKDF (pbkdf2.cc, hkdf.cc) ----
    pub fn ErrorPbkdf2InvalidLength() -> Self {
        Self::New(
            ErrorType::Operation,
            "Length for PBKDF2 key derivation must be a multiple of 8 bits.",
        )
    }
    pub fn ErrorPbkdf2DeriveBitsLengthNotSpecified() -> Self {
        Self::New(
            ErrorType::Operation,
            "No length was specified for the PBKDF2 Derive Bits operation.",
        )
    }
    pub fn ErrorPbkdf2Iterations0() -> Self {
        Self::New(ErrorType::Operation, "PBKDF2 requires iterations > 0")
    }
    pub fn ErrorHkdfLengthTooLong() -> Self {
        Self::New(ErrorType::Operation, "The length provided for HKDF is too large.")
    }
    pub fn ErrorHkdfLengthNotWholeByte() -> Self {
        Self::New(ErrorType::Operation, "The length provided for HKDF is not a multiple of 8 bits.")
    }
    pub fn ErrorHkdfDeriveBitsLengthNotSpecified() -> Self {
        Self::New(
            ErrorType::Operation,
            "No length was specified for the HKDF Derive Bits operation.",
        )
    }
}
