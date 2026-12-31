//! Chromium core/loader/form_submission.cc:83-104 (FormSubmission::Attributes).
//! The form's method/action/target/enctype attribute state; the submission
//! request itself is built by the embedding from the live entry list.
use crate::core::html::forms::html_form_element::SubmitMethod;
#[derive(Clone)]
pub struct FormSubmissionAttributes {
    pub method: SubmitMethod,
    pub action: String,
    pub target: String,
    pub encoding_type: String,
    pub accept_charset: String,
    pub relations: u32,
}
impl Default for FormSubmissionAttributes {
    fn default() -> Self {
        Self {
            method: SubmitMethod::Get,
            action: String::new(),
            target: String::new(),
            encoding_type: "application/x-www-form-urlencoded".into(),
            accept_charset: String::new(),
            relations: 0,
        }
    }
}
impl FormSubmissionAttributes {
    pub fn ParseAttribute(&mut self, name: &str, value: Option<&str>) {
        let value = value.unwrap_or("");
        match name {
            "method" => self.method = Self::ParseMethod(value),
            "action" => {
                self.action = value
                    .trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c'))
                    .into()
            }
            "target" => self.target = value.into(),
            "enctype" => self.encoding_type = Self::ParseEncodingType(value).into(),
            "accept-charset" => self.accept_charset = value.into(),
            "rel" => {
                self.relations = 0;
                for token in value.split_ascii_whitespace() {
                    match token.to_ascii_lowercase().as_str() {
                        "noreferrer" => self.relations |= 0x1000,
                        "noopener" => self.relations |= 0x40000,
                        "opener" => self.relations |= 0x80000,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    pub fn ParseMethod(value: &str) -> SubmitMethod {
        if value.eq_ignore_ascii_case("post") {
            SubmitMethod::Post
        } else if value.eq_ignore_ascii_case("dialog") {
            SubmitMethod::Dialog
        } else {
            SubmitMethod::Get
        }
    }
    pub fn ParseEncodingType(value: &str) -> &'static str {
        if value.eq_ignore_ascii_case("multipart/form-data") {
            "multipart/form-data"
        } else if value.eq_ignore_ascii_case("text/plain") {
            "text/plain"
        } else {
            "application/x-www-form-urlencoded"
        }
    }
}
