//! Browser legacy RegExp statics (RegExp.$1..$9, input, lastMatch, ...).
//! The native matcher records each successful match in its context
//! (`JS_GetRegExpLegacyStatic`, as V8 keeps RegExpLastMatchInfo beside its
//! matcher); these accessors only read that record. RegExp.prototype.exec
//! stays the original native function, so QuickJS keeps its
//! js_is_standard_regexp fast paths (Symbol.replace) and no substring is
//! built until a static is read.
use super::adapter::*;
use std::rc::Rc;
struct Accessor {
    index: usize,
    set: bool,
}
impl HostCallable for Accessor {
    fn call(
        &self,
        ctx: &mut Context,
        _: &Value,
        args: &[Value],
        _: &[Value],
        _: &Value,
    ) -> JsResult<Value> {
        if self.set {
            if self.index == 0 {
                ctx.set_regexp_legacy_input(args.first().unwrap_or(&Value::Undefined))?;
            }
            Ok(Value::Undefined)
        } else {
            ctx.regexp_legacy_static(self.index)
        }
    }
}
struct Source;
impl HostCallable for Source {
    fn call(
        &self,
        ctx: &mut Context,
        this: &Value,
        args: &[Value],
        data: &[Value],
        _: &Value,
    ) -> JsResult<Value> {
        if Value::strict_equals(this, &data[1]) {
            Ok(Value::Str(ctx.intern("function exec() { [native code] }")))
        } else {
            ctx.call(data[0].clone(), this.clone(), args)
        }
    }
}
pub(super) fn install(ctx: &mut Context) -> JsResult<()> {
    let ctor = ctx.global_value("RegExp");
    let constructor = ctor.as_object().expect("RegExp constructor").clone();
    let key = PropKey::from_string(&ctx.intern("prototype"));
    let proto = ctx.get_property(&ctor, &key)?;
    let key = PropKey::from_string(&ctx.intern("exec"));
    let exec = ctx.get_property(&proto, &key)?;
    let mut names = vec![
        ("input".to_owned(), 0),
        ("$_".into(), 0),
        ("lastMatch".into(), 1),
        ("$&".into(), 1),
        ("lastParen".into(), 2),
        ("$+".into(), 2),
        ("leftContext".into(), 3),
        ("$`".into(), 3),
        ("rightContext".into(), 4),
        ("$'".into(), 4),
    ];
    for i in 1..=9 {
        names.push((format!("${i}"), i + 4));
    }
    for (name, index) in names {
        let get = Value::Object(ctx.new_host_function(
            Rc::new(Accessor { index, set: false }),
            Vec::new(),
            &format!("get {name}"),
            0,
        ));
        let set = Value::Object(ctx.new_host_function(
            Rc::new(Accessor { index, set: true }),
            Vec::new(),
            &format!("set {name}"),
            1,
        ));
        let key = PropKey::from_string(&ctx.intern(&name));
        ctx.define_own(
            &constructor,
            key,
            Property::accessor(Some(get), Some(set), PropFlags::CONFIGURABLE),
        );
    }
    // V8 spells the native exec source on one line; QuickJS's native
    // Function.prototype.toString breaks it over three.
    let function_proto = ctx.eval("Function.prototype")?;
    let key = PropKey::from_string(&ctx.intern("toString"));
    let original = ctx.get_property(&function_proto, &key)?;
    let source =
        Value::Object(ctx.new_host_function(Rc::new(Source), vec![original, exec], "toString", 0));
    ctx.define_value(
        function_proto.as_object().unwrap(),
        "toString",
        source,
        PropFlags::C_W,
    );
    Ok(())
}
#[cfg(test)]
mod tests {
    use crate::{
        javascript_runtime::*,
        quickjs_javascript_runtime::{JsValue, QuickJsJavaScriptRuntime},
    };
    use std::{cell::RefCell, rc::Rc};
    struct Host;
    impl JavaScriptHostBindings for Host {
        fn GlobalNames(&self) -> Vec<String> {
            Vec::new()
        }
        fn Invoke(&mut self, _: &HostCall<'_>) -> HostResult {
            HostResult {
                handled: false,
                ..Default::default()
            }
        }
    }
    #[test]
    fn legacy_regexp_state_matches_original_v8_27_observations() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(Host)));
        let result = runtime.Evaluate(
            &realm,
            include_str!("../../tests/fixtures/regexp_statics.js"),
            "regexp-reference.js",
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
        let text = result
            .value
            .Implementation::<JsValue>()
            .unwrap()
            .as_string()
            .unwrap()
            .to_string_lossy();
        assert_eq!(
            text,
            include_str!("../../tests/fixtures/regexp_statics_v8.json").trim()
        );
    }
    #[test]
    fn legacy_regexp_state_isolated_and_retained_across_evaluations() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let first = runtime.CreateRealm(Rc::new(RefCell::new(Host)));
        let second = runtime.CreateRealm(Rc::new(RefCell::new(Host)));
        assert!(runtime
            .Evaluate(&first, "/(first)/.test('xfirsty')", "first.js")
            .Succeeded());
        assert!(runtime
            .Evaluate(
                &second,
                "if(RegExp.$1 !== '') throw Error('leaked'); /(second)/.test('second');",
                "second.js"
            )
            .Succeeded());
        assert!(runtime.Evaluate(&first,"if(RegExp.$1 !== 'first') throw Error('lost'); /(never)/.test('no'); if(RegExp.$1 !== 'first') throw Error('cleared');","retained.js").Succeeded());
    }
}
