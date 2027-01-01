//! Opt-in diagnostics use public APIs; original C JS-visible bytes stay equal.
use quickjs::{quickjs::*, quickjs_header::*};
use std::ffi::CStr;
unsafe fn fixture(test: impl FnOnce(*mut JSContext)) {
    let rt = JS_NewRuntime();
    assert!(!rt.is_null());
    let ctx = JS_NewContext(rt);
    assert!(!ctx.is_null());
    test(ctx);
    JS_FreeContext(ctx);
    JS_FreeRuntime(rt);
}
unsafe fn eval(ctx: *mut JSContext, source: &str) -> JSValue {
    let mut bytes = source.as_bytes().to_vec();
    bytes.push(0);
    JS_Eval(
        ctx,
        bytes.as_ptr().cast(),
        source.len(),
        c"parity.js".as_ptr(),
        JS_EVAL_TYPE_GLOBAL,
    )
}
unsafe fn text(ctx: *mut JSContext, v: JSValue) -> String {
    let p = JS_ToCString(ctx, v);
    assert!(!p.is_null());
    let text = CStr::from_ptr(p).to_string_lossy().into_owned();
    JS_FreeCString(ctx, p);
    text
}
#[test]
fn browser_sort_observes_equal_values_and_writes_back_unchanged_positions() {
    unsafe {
        fixture(|ctx| {
            let source = r#"(() => {
                const value = {};
                let seen = false, threw = false;
                const a = [value, value];
                a.sort((x, y) => { seen = x === y; a.length = 0; return 0; });
                try { a.toSorted(() => { throw value; }); }
                catch (error) { threw = error === value; }
                let stored = 0;
                const receiver = { get 0() { return 1; }, set 0(v) { stored = v; },
                                   1: 2, length: 2 };
                Array.prototype.sort.call(receiver);
                return [seen, a.length, a[0] === value, threw, stored].join(',');
            })()"#;
            let original = eval(ctx, source);
            assert_eq!(text(ctx, original), "false,2,true,false,0");
            JS_FreeValue(ctx, original);

            JS_EnableBrowserArraySort(ctx);
            let browser = eval(ctx, source);
            assert_eq!(text(ctx, browser), "true,2,true,true,1");
            JS_FreeValue(ctx, browser);
        });
    }
}

#[test]
fn browser_native_source_format_is_opt_in() {
    unsafe {
        fixture(|ctx| {
            let source = "Function.prototype.toString.call(Array.prototype.sort)";
            let original = eval(ctx, source);
            assert_eq!(text(ctx, original), "function sort() {\n    [native code]\n}");
            JS_FreeValue(ctx, original);
            assert!(JS_InstallBrowserFunctionToString(ctx) > 0);
            let browser = eval(ctx, source);
            assert_eq!(text(ctx, browser), "function sort() { [native code] }");
            JS_FreeValue(ctx, browser);
        });
    }
}

#[test]
fn browser_caller_tracks_active_functions_and_respects_realm_boundaries() {
    unsafe {
        fixture(|ctx| {
            let initial = eval(ctx, "(function f(){ return f.caller })()");
            assert_ne!(JS_IsUndefined(initial), 0);
            JS_FreeValue(ctx, initial);
            assert!(JS_InstallLegacyFunctionCaller(ctx) > 0);
            let result = eval(ctx, r#"
                function callerOf(fn) { return fn.caller }
                function loader() { return callerOf(loader) }
                function callback() { return loader() }
                function viaApply() { return loader.apply(null, []) }
                function strict() { 'use strict'; return loader() }
                function nested(n) { return n ? nested(n-1) : nested.caller }
                function denied(fn) {
                    try { fn.caller; return false } catch (e) { return e instanceof TypeError }
                }
                loader.caller = callback;
                [loader.caller === null, loader() === null, callback() === callback,
                 viaApply() === viaApply, strict() === null, nested(1) === nested,
                 [0].map(loader)[0] === null, denied(strict), denied(()=>0),
                 denied(Array)].every(Boolean)
            "#);
            assert_eq!(text(ctx, result), "true");
            JS_FreeValue(ctx, result);

            let other = JS_NewContext(JS_GetRuntime(ctx));
            assert!(!other.is_null());
            let foreign = eval(other, "(function foreign(fn){ return fn() })");
            let mut loader = eval(ctx, "loader");
            let result = JS_Call(other, foreign, JS_UNDEFINED, 1, &mut loader);
            assert_ne!(JS_IsNull(result), 0);
            JS_FreeValue(other, result);
            JS_FreeValue(ctx, loader);
            JS_FreeValue(other, foreign);
            JS_FreeContext(other);
        });
    }
}
#[test]
fn default_and_enabled_diagnostics_match_unchanged_c_js_visible_output() {
    let sources=[
 "var e=new Error('kept');JSON.stringify([e.stack,Object.getOwnPropertyDescriptor(e,'stack'),Object.keys(e)])",
 "try{try{throw 'first'}finally{try{throw 'cleanup'}catch(e){}}}catch(e){JSON.stringify(e)}",
 "var old=new Error('old');try{throw old}catch(e){JSON.stringify([e===old,e.stack])}",
 "var events=[];try{for(const x of {[Symbol.iterator](){return {next(){return {value:1,done:false}},return(){events.push('close');throw 'ignored'}}}}){throw 'original'}}catch(e){JSON.stringify([e,events])}",
 "var result=[];try{throw 'a'}catch(e){result.push(e)}try{throw 'b'}catch(e){result.push(e)}JSON.stringify(result)"
 ];
    for enabled in [false, true] {
        unsafe {
            fixture(|ctx| {
                JS_EnableExceptionMetadata(JS_GetRuntime(ctx), enabled);
                let mut output = String::new();
                for source in sources {
                    let v = eval(ctx, source);
                    assert_eq!(JS_IsException(v), 0);
                    output.push_str(&text(ctx, v));
                    output.push('\n');
                    JS_FreeValue(ctx, v);
                }
                assert_eq!(
                    output,
                    include_str!("quickjs_embedding_exceptions_c_expected.txt")
                );
            });
        }
    }
}
#[test]
fn public_diagnostics_are_opt_in_and_exception_transfer_clears_them() {
    unsafe {
        fixture(|ctx| {
            let v = eval(ctx, "\nthrow 'primitive';");
            assert_ne!(JS_IsException(v), 0);
            assert!(JS_GetExceptionMetadata(ctx).is_none());
            JS_FreeValue(ctx, JS_GetException(ctx));
            JS_EnableExceptionMetadata(JS_GetRuntime(ctx), true);
            let v = eval(ctx, "\nthrow 'primitive';");
            assert_ne!(JS_IsException(v), 0);
            let p = JS_GetExceptionMetadata(ctx).unwrap();
            assert_eq!(
                (
                    p.filename.as_str(),
                    p.line,
                    p.column,
                    p.source_line.as_str()
                ),
                ("parity.js", 2, 0, "throw 'primitive';")
            );
            let thrown = JS_GetException(ctx);
            assert_eq!(text(ctx, thrown), "primitive");
            assert!(JS_GetExceptionMetadata(ctx).is_none());
            JS_FreeValue(ctx, thrown);
            JS_EnableExceptionMetadata(JS_GetRuntime(ctx), false);
            let v = eval(ctx, "throw 'disabled';");
            assert_ne!(JS_IsException(v), 0);
            assert!(JS_GetExceptionMetadata(ctx).is_none());
            JS_FreeValue(ctx, JS_GetException(ctx));
        });
    }
}
#[test]
fn stack_consumption_policy_is_an_explicit_host_choice() {
    unsafe {
        fixture(|ctx| {
            JS_EnableExceptionMetadata(JS_GetRuntime(ctx), true);
            for consume in [false, true] {
                JS_SetExceptionMetadataStackReadPolicy(JS_GetRuntime(ctx), consume);
                let value = eval(ctx, "var error=new Error('creation');error");
                assert_eq!(JS_IsException(value), 0);
                let before = JS_GetErrorCreationMetadata(ctx, value).unwrap();
                assert_eq!(before.filename, "parity.js");
                let stack = JS_GetPropertyStr(ctx, value, c"stack".as_ptr());
                assert_eq!(JS_IsException(stack), 0);
                assert!(text(ctx, stack).contains("parity.js:1:"));
                JS_FreeValue(ctx, stack);
                assert_eq!(JS_GetErrorCreationMetadata(ctx, value).is_none(), consume);
                JS_FreeValue(ctx, value);
            }
        });
    }
}
#[test]
fn retained_function_uses_its_original_source_even_when_filename_is_reused() {
    unsafe {
        fixture(|ctx| {
            JS_EnableExceptionMetadata(JS_GetRuntime(ctx), true);
            let function = eval(ctx, "(function first(){\n throw 'original function';\n})");
            assert_eq!(JS_IsException(function), 0);
            let other = eval(ctx, "'different source same URL'");
            JS_FreeValue(ctx, other);
            let v = JS_Call(ctx, function, JS_UNDEFINED, 0, std::ptr::null_mut());
            assert_ne!(JS_IsException(v), 0);
            let p = JS_GetExceptionMetadata(ctx).unwrap();
            assert_eq!(
                (p.line, p.column, p.source_line.as_str()),
                (2, 1, " throw 'original function';")
            );
            JS_FreeValue(ctx, JS_GetException(ctx));
            JS_FreeValue(ctx, function);

            // Only read creation metadata after the defining bytecode is freed
            // and a different script has reused its filename. Source ownership
            // and UTF-16 columns must survive without eagerly copied text.
            let creator = eval(
                ctx,
                "(function create(){\r\n const smile='😀'; return new Error('saved');\r\n})",
            );
            assert_eq!(JS_IsException(creator), 0);
            let error = JS_Call(ctx, creator, JS_UNDEFINED, 0, std::ptr::null_mut());
            assert_eq!(JS_IsException(error), 0);
            JS_FreeValue(ctx, creator);
            let other = eval(ctx, "'new source under the same filename'");
            JS_FreeValue(ctx, other);
            let expected_line = " const smile='😀'; return new Error('saved');";
            let location = JS_GetErrorCreationMetadata(ctx, error).unwrap();
            assert_eq!(
                (
                    location.filename.as_str(),
                    location.line,
                    location.source_line.as_str()
                ),
                ("parity.js", 2, expected_line)
            );
            let expected_column = expected_line[..expected_line.find("new Error").unwrap()]
                .encode_utf16()
                .count();
            assert_eq!(location.column, expected_column);
            JS_FreeValue(ctx, error);
        });
    }
}
