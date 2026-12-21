//! The key-material half of components/webcrypto/jwk.cc: base64url members
//! of a JSON Web Key. The bindings checked kty, ext, use, key_ops and alg
//! against the call (JwkReader::Init); they hand the members as strings.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;

use crate::status::Status;

/// The JWK's string members by name ("k", "n", "crv", ...).
#[derive(Default)]
pub struct JwkMembers(pub Vec<(String, String)>);

impl JwkMembers {
    pub fn Get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(member, _)| member == name)
            .map(|(_, value)| value.as_str())
    }
    pub fn Has(&self, name: &str) -> bool {
        self.Get(name).is_some()
    }
    /// JwkReader::GetString.
    pub fn Text(&self, name: &str) -> Result<&str, Status> {
        self.Get(name).ok_or_else(|| Status::ErrorJwkMemberMissing(name))
    }
    /// JwkReader::GetBytes: a required base64url member.
    pub fn Bytes(&self, name: &str) -> Result<Vec<u8>, Status> {
        Decode(self.Text(name)?).ok_or_else(|| Status::ErrorJwkBase64Decode(name))
    }
}

/// JwkReader::GetBigInteger: non-empty, without a leading zero byte.
pub fn BigInteger(members: &JwkMembers, name: &str) -> Result<Vec<u8>, Status> {
    let bytes = members.Bytes(name)?;
    if bytes.is_empty() {
        return Err(Status::ErrorJwkEmptyBigInteger(name));
    }
    if bytes.len() > 1 && bytes[0] == 0 {
        return Err(Status::ErrorJwkBigIntegerHasLeadingZero(name));
    }
    Ok(bytes)
}

/// Base64UrlDecode without padding (jwk.cc).
pub fn Decode(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text).ok()
}

/// Base64UrlEncode without padding (jwk.cc JwkWriter::SetBytes).
pub fn Encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}
