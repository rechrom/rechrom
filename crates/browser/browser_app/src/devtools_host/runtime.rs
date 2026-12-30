//! Project VM handles and console observations without executing getters.
use super::document::Engines;
use crate::inspection::{
    runtime::{
        self, ConsoleArgument, Evaluation, Promise, Properties, Property, RemoteValue as Remote,
    },
    Inspector,
};
use javascript::javascript_runtime::{
    ConsoleArgument as Arg, ConsoleSink, HostValue, InspectorPromise, JavaScriptValue,
};
use std::sync::Arc;

impl runtime::Access<JavaScriptValue> for Engines<'_> {
    fn evaluate(
        &mut self,
        source: &str,
        url: &str,
        await_promise: bool,
    ) -> Result<Evaluation<JavaScriptValue>, String> {
        let result = self
            .0
            .EvaluateForInspector(source, url, await_promise)
            .map_err(|e| e.to_string())?;
        Ok(match result.exception {
            Some(e) => Evaluation::Exception {
                message: e.message,
                line: e.line,
                column: e.column,
                url: e.source_name,
                stack: e.stack,
            },
            None => Evaluation::Value(result.value),
        })
    }
    fn value(&self, handle: &JavaScriptValue) -> Result<Remote, String> {
        Ok(
            match self
                .0
                .InspectorValue(handle.clone())
                .map_err(|e| e.to_string())?
            {
                HostValue::Undefined(_) => Remote::Undefined,
                HostValue::Null(_) => Remote::Null,
                HostValue::String(s) => Remote::String(s),
                HostValue::String16(s) => Remote::String(String::from_utf16_lossy(&s)),
                HostValue::Boolean(b) => Remote::Boolean(b),
                HostValue::Number(n) => Remote::Number(n),
                HostValue::JavaScriptFunction(_) => Remote::Function,
                _ => Remote::Object,
            },
        )
    }
    fn json(&self, handle: &JavaScriptValue) -> Result<String, String> {
        self.0.InspectorJSON(handle)
    }
    fn promise(&self, handle: &JavaScriptValue) -> Result<Promise<JavaScriptValue>, String> {
        Ok(match self.0.InspectorPromise(handle)? {
            InspectorPromise::Pending => Promise::Pending,
            InspectorPromise::Other => Promise::Other,
            InspectorPromise::Settled { value, rejected } => Promise::Settled { value, rejected },
        })
    }
    fn properties(
        &self,
        handle: &JavaScriptValue,
        limit: usize,
    ) -> Result<Properties<impl ExactSizeIterator<Item = Property<JavaScriptValue>>>, String> {
        let props = self.0.InspectorProperties(handle, limit)?;
        Ok(Properties {
            array_length: props.array_length,
            entries: props.entries.into_iter().map(|p| Property {
                name: p.name,
                value: p.value,
                writable: p.writable,
                configurable: p.configurable,
            }),
        })
    }
}

fn argument(arg: Arg) -> ConsoleArgument<Arg> {
    ConsoleArgument::Value(match arg {
        Arg::Undefined => Remote::Undefined,
        Arg::Null => Remote::Null,
        Arg::Boolean(v) => Remote::Boolean(v),
        Arg::Number(n) => Remote::Number(n),
        Arg::String(s) => Remote::String(s),
        Arg::Object => Remote::Object,
        Arg::Preview(p) => {
            return ConsoleArgument::Preview {
                length: p.array_length,
                entries: p.entries,
            }
        }
    })
}
pub(crate) fn console(inspector: &Arc<Inspector>) -> ConsoleSink {
    let target = Arc::downgrade(inspector);
    Arc::new(move |method, args, source| {
        if let Some(inspector) = target.upgrade() {
            let location = source
                .as_ref()
                .map(|s| (s.source_name.as_str(), s.line, s.column));
            inspector.console(method, args, location, argument);
        }
    })
}
