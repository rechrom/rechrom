use super::Inspector;
use browser_inspection::wire::{Primitive as P, Probe};
use javascript::javascript_runtime::{ConsoleArgument as Arg, ConsoleSink};
use std::sync::Arc;

fn argument(v: Arg) -> P {
    match v {
        Arg::Null => P::Null,
        Arg::Undefined => P::Undefined,
        Arg::Number(n) => P::Number(n),
        Arg::Object => P::Object,
        Arg::Boolean(v) => P::Boolean(v),
        Arg::String(v) => P::String(v),
        Arg::Preview(p) => P::Preview(
            p.array_length,
            p.entries
                .into_iter()
                .map(|(name, v)| (name, v.map(argument)))
                .collect(),
        ),
    }
}
pub(crate) fn console(i: &Arc<Inspector>) -> ConsoleSink {
    let target = Arc::downgrade(i);
    Arc::new(move |method, args, source| {
        if let Some(i) = target.upgrade() {
            i.push(Probe::Console(
                method.into(),
                args.into_iter().map(argument).collect(),
                source
                    .as_ref()
                    .map(|s| (s.source_name.clone(), s.line, s.column)),
            ))
        }
    })
}
