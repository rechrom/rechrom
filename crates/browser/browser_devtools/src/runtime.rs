//! Read script results once on the Page sequence. The caller decides whether
//! to retain each handle locally or bind it to a Web session.
use crate::inspection::runtime::{Evaluation, Promise, Properties, Property};
use browser::Page;
use javascript::javascript_runtime::{
    ConsoleArgument as Arg, ConsoleSink, HostValue, InspectorPromise, JavaScriptValue,
};
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use crate::inspection::runtime::{self, ConsoleArgument, RemoteValue as Remote};
#[cfg(target_arch = "wasm32")]
use browser_inspection::wire::{Primitive as Remote, Probe};

pub(super) fn evaluate<V>(
    page: &mut Page, source: &str, url: &str, wait: bool,
    bind: impl FnOnce(JavaScriptValue) -> V,
) -> Result<Evaluation<V>, String> {
    let r = page.EvaluateForInspector(source, url, wait).map_err(|e| e.to_string())?;
    Ok(match r.exception {
        Some(e) => Evaluation::Exception {
            message: e.message, line: e.line, column: e.column, url: e.source_name, stack: e.stack,
        },
        None => Evaluation::Value(bind(r.value)),
    })
}

pub(super) fn value(page: &Page, handle: JavaScriptValue) -> Result<Remote, String> {
    Ok(match page.InspectorValue(handle).map_err(|e| e.to_string())? {
        HostValue::Undefined(_) => Remote::Undefined,
        HostValue::Null(_) => Remote::Null,
        HostValue::String(s) => Remote::String(s),
        HostValue::String16(s) => Remote::String(String::from_utf16_lossy(&s)),
        HostValue::Boolean(b) => Remote::Boolean(b),
        HostValue::Number(n) => Remote::Number(n),
        HostValue::JavaScriptFunction(_) => Remote::Function,
        _ => Remote::Object,
    })
}

pub(super) fn promise<V>(
    page: &Page, handle: &JavaScriptValue, bind: impl FnOnce(JavaScriptValue) -> V,
) -> Result<Promise<V>, String> {
    Ok(match page.InspectorPromise(handle)? {
        InspectorPromise::Pending => Promise::Pending,
        InspectorPromise::Other => Promise::Other,
        InspectorPromise::Settled { value, rejected } => Promise::Settled { value: bind(value), rejected },
    })
}

pub(super) fn properties<V>(
    page: &Page, handle: &JavaScriptValue, limit: usize, bind: impl Fn(JavaScriptValue) -> V,
) -> Result<Properties<impl ExactSizeIterator<Item = Property<V>>>, String> {
    let props = page.InspectorProperties(handle, limit)?;
    Ok(Properties {
        array_length: props.array_length,
        entries: props.entries.into_iter().map(move |p| Property {
            name: p.name, value: p.value.map(&bind), writable: p.writable, configurable: p.configurable,
        }),
    })
}

#[cfg(not(target_arch = "wasm32"))]
impl runtime::Access<JavaScriptValue> for crate::document::Engines<'_> {
    fn evaluate(&mut self, source: &str, url: &str, wait: bool) -> Result<Evaluation<JavaScriptValue>, String> {
        evaluate(self.0, source, url, wait, std::convert::identity)
    }
    fn value(&self, handle: &JavaScriptValue) -> Result<Remote, String> {
        value(self.0, handle.clone())
    }
    fn json(&self, handle: &JavaScriptValue) -> Result<String, String> {
        self.0.InspectorJSON(handle)
    }
    fn promise(&self, handle: &JavaScriptValue) -> Result<Promise<JavaScriptValue>, String> {
        promise(self.0, handle, std::convert::identity)
    }
    fn properties(
        &self, handle: &JavaScriptValue, limit: usize,
    ) -> Result<Properties<impl ExactSizeIterator<Item = Property<JavaScriptValue>>>, String> {
        properties(self.0, handle, limit, std::convert::identity)
    }
}

#[cfg(not(target_arch = "wasm32"))]
type Argument = ConsoleArgument<Arg>;
#[cfg(target_arch = "wasm32")]
type Argument = Remote;

fn argument(arg: Arg) -> Argument {
    let value = match arg {
        Arg::Undefined => Remote::Undefined,
        Arg::Null => Remote::Null,
        Arg::Boolean(v) => Remote::Boolean(v),
        Arg::Number(n) => Remote::Number(n),
        Arg::String(s) => Remote::String(s),
        Arg::Object => Remote::Object,
        #[cfg(not(target_arch = "wasm32"))]
        Arg::Preview(p) => return ConsoleArgument::Preview { length: p.array_length, entries: p.entries },
        #[cfg(target_arch = "wasm32")]
        Arg::Preview(p) => Remote::Preview(p.array_length,
            p.entries.into_iter().map(|(name, v)| (name, v.map(argument))).collect()),
    };
    #[cfg(not(target_arch = "wasm32"))]
    let value = ConsoleArgument::Value(value);
    value
}

impl crate::DocumentTools {
    pub fn console(&self) -> ConsoleSink {
        let target = Arc::downgrade(&self.inspector);
        Arc::new(move |method, args, source| {
            let Some(inspector) = target.upgrade() else { return };
            #[cfg(not(target_arch = "wasm32"))]
            inspector.console(method, args, source.as_ref().map(|s| (s.source_name.as_str(), s.line, s.column)), argument);
            #[cfg(target_arch = "wasm32")]
            inspector.push(Probe::Console(method.into(), args.into_iter().map(argument).collect(),
                source.map(|s| (s.source_name, s.line, s.column))));
        })
    }
}
