//! CSS agent responses consume the provider's native rule and property results.
use serde_json::{json, Value};

pub fn computed(properties: Vec<(impl AsRef<str>, String)>) -> Value {
    let values = properties
        .into_iter()
        .map(|(name, value)| json!({"name":name.as_ref(),"value":value}))
        .collect();
    let mut result = json!({});
    result["computedStyle"] = Value::Array(values);
    result
}

pub type Source = Option<(u64, [u32; 4], String)>;
pub struct MatchedStyles<D> {
    pub inline: Vec<D>,
    pub rules: Vec<(String, Vec<D>, Source)>,
}

// Kept: style engine access on the document sequence, impl in browser_app.
pub trait Access<N> {
    type Declaration;
    fn declaration(value: Self::Declaration) -> (String, String, bool);
    fn sheet_text(&self, id: u64) -> Result<String, String>;
    fn set_style(
        &mut self,
        sheet: u64,
        range: [u32; 4],
        text: &str,
    ) -> Result<(Vec<Self::Declaration>, Source), String>;
    fn computed_style(&self, node: N) -> Result<Vec<(impl AsRef<str>, String)>, String>;
    fn matched_styles(&self, node: N) -> Result<MatchedStyles<Self::Declaration>, String>;
}

pub fn style<D>(
    declarations: Vec<D>,
    source: Source,
    into_parts: fn(D) -> (String, String, bool),
) -> Value {
    let properties = declarations
        .into_iter()
        .map(|d| {
            let (name, value, important) = into_parts(d);
            json!({"name":name,"value":value,"important":important})
        })
        .collect();
    let mut result = json!({"shorthandEntries":[]});
    result["cssProperties"] = Value::Array(properties);
    if let Some((id, [a, b, c, d], text)) = source {
        result["styleSheetId"] = id.to_string().into();
        result["range"] = json!({"startLine":a,"startColumn":b,"endLine":c,"endColumn":d});
        result["cssText"] = text.into();
    }
    result
}
pub fn matched<D>(
    inline: Vec<D>,
    rules: Vec<(String, Vec<D>, Source)>,
    into_parts: fn(D) -> (String, String, bool),
) -> Value {
    let rules:Vec<_>=rules.into_iter().map(|(selector,properties,source)|{
        let mut entry=json!({"rule":{"origin":"regular","selectorList":{"text":selector,"selectors":[{"text":selector}]}}});
        if let Some((id,_,_))=&source {entry["rule"]["styleSheetId"]=id.to_string().into();}
        entry["rule"]["style"]=style(properties,source,into_parts);
        entry
    }).collect();
    let mut result = json!({});
    result["inlineStyle"] = style(inline, None, into_parts);
    result["matchedCSSRules"] = Value::Array(rules);
    result
}
pub(super) fn sheet(params: &Value) -> Result<u64, String> {
    params["styleSheetId"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "Expected styleSheetId".into())
}
pub(super) fn edit(params: &Value) -> Result<super::DocumentCommand, String> {
    let [entry] = params["edits"]
        .as_array()
        .ok_or("Expected edits")?
        .as_slice()
    else {
        return Err("Expected a single declaration edit".into());
    };
    let number = |name: &str| {
        entry["range"][name]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or("Invalid range")
    };
    Ok(super::DocumentCommand::SetStyle {
        sheet: sheet(entry)?,
        range: [
            number("startLine")?,
            number("startColumn")?,
            number("endLine")?,
            number("endColumn")?,
        ],
        text: entry["text"]
            .as_str()
            .ok_or("Expected declaration text")?
            .into(),
    })
}
