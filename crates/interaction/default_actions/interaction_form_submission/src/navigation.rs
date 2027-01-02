//! Chromium core/loader/form_submission.cc:83-104 (FormSubmission::Attributes).
//! The form's method/action/target/enctype attribute state; the submission
//! request itself is built by the embedding from the live entry list.

use super::{FormSubmissionEngine, FormSubmissionInput};
use text_codec::TextEncoding;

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
            "action" => self.action = trim_action(value).into(),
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmitMethod {
    Get,
    Post,
    Dialog,
}
/// The frame task retains the submission version and the source Document.
/// Form attachment is checked synchronously by FinishEntryList, including
/// after formdata dispatch (html_form_element.cc:892-899,942-952).
#[derive(Clone, Debug)]
pub struct FormSubmissionScheduling {
    pub task: super::FormSubmissionTaskToken,
    pub document_token: [u64; 2],
}
/// Navigation decisions frozen before the synchronous formdata event. DOM
/// entry construction stays in Interaction; the browser receives only values.
#[derive(Clone, Debug)]
pub struct FormSubmissionParameters {
    pub scheduling: Option<FormSubmissionScheduling>,
    pub form: u64,
    pub submitter: Option<u64>,
    pub action: String,
    pub base_href: Option<String>,
    /// Load and activation at submission time, before the target task runs.
    pub replace_history_if_self: bool,
    pub target: String,
    pub method: SubmitMethod,
    pub enctype: String,
}

/// FormSubmission::Create, form_submission.cc:243-286,400-414. Keep only
/// owned navigation values across formdata or a deferred layout update.
pub(super) enum Destination {
    Dialog,
    Navigation(FormSubmissionParameters, &'static str),
}

impl FormSubmissionEngine {
    pub(super) fn Destination(&self, input: &FormSubmissionInput<'_>) -> Option<Destination> {
        let has_activation = input.frame.HasTransientUserActivation();
        let document = input.frame.Document();
        let form = input.form;
        let submitter = input.submitter;
        let form_index = document.FindNodeById(form)?;
        let submitter_index = submitter.and_then(|id| document.FindNodeById(id));
        let attribute = |index: usize, name: &str| {
            document
                .Node(index)
                .FindAttribute(name)
                .map(|a| a.value.as_str())
        };
        // A present empty override still wins over the form attribute.
        let value = |name: &str, override_name: &str| {
            submitter_index
                .and_then(|i| attribute(i, override_name))
                .or_else(|| attribute(form_index, name))
                .unwrap_or_default()
        };
        let method = FormSubmissionAttributes::ParseMethod(value("method", "formmethod"));
        if method == SubmitMethod::Dialog {
            return Some(Destination::Dialog);
        }
        let target = value("target", "formtarget");
        // FormDataEncoder.cc:102-119. Only registered output encodings
        // can supply _charset_ and the bytes of the submitted form.
        let encoding = attribute(form_index, "accept-charset")
            .unwrap_or_default()
            .split(|c: char| c == ',' || c.is_ascii_whitespace())
            .filter(|part| !part.is_empty())
            .find_map(TextEncoding::for_form)
            .or_else(|| TextEncoding::for_form(document.EncodingName()))
            .unwrap_or(TextEncoding::UTF8)
            .name();
        let parameters = FormSubmissionParameters {
            scheduling: None,
            form,
            submitter,
            action: trim_action(value("action", "formaction")).into(),
            base_href: Some(document.BaseURL().AsStr().to_owned()),
            replace_history_if_self: !document.LoadEventFinished() && !has_activation,
            target: if target.is_empty() {
                document.HTMLDocumentBaseTarget()
            } else {
                target.into()
            },
            method,
            enctype: FormSubmissionAttributes::ParseEncodingType(value("enctype", "formenctype"))
                .into(),
        };
        Some(Destination::Navigation(parameters, encoding))
    }
}

fn trim_action(value: &str) -> &str {
    value.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c'))
}
