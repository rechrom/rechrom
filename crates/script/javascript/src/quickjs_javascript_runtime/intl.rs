//! Realm-local Intl.Locale records use the context’s likely-subtag provider.
use super::adapter::*;
use std::sync::Arc;
mod zone;
use icu::intl::{LocaleOperation, LocaleProvider};
mod format;

struct LocaleService(Arc<dyn LocaleProvider>);

impl HostCallable for LocaleService {
    fn call(
        &self,
        ctx: &mut Context,
        _: &Value,
        args: &[Value],
        _: &[Value],
        _: &Value,
    ) -> JsResult<Value> {
        let tag = ctx.to_rust_string(args.first().unwrap_or(&Value::Undefined))?;
        let operation = match args.get(1).and_then(Value::as_f64).unwrap_or(0.0) as u8 {
            1 => LocaleOperation::Maximize,
            2 => LocaleOperation::Minimize,
            _ => LocaleOperation::Canonicalize,
        };
        // V8 intl-objects.cc:765-859, js-locale.cc:193-195. Validate with
        // the same locale implementation that supplies the locale record.
        let locale = self
            .0
            .resolve_locale(&tag, operation)
            .ok_or_else(|| ctx.range_error("Incorrect locale information provided"))?;
        let out = ctx.new_object();
        for (name, text) in [
            ("tag", locale.tag),
            ("baseName", locale.base_name),
            ("language", locale.language),
        ] {
            let value = Value::Str(ctx.intern(&text));
            ctx.define_value(&out, name, value, PropFlags::C_W_E);
        }
        for (name, text) in [("script", locale.script), ("region", locale.region)] {
            let value = text
                .map(|text| Value::Str(ctx.intern(&text)))
                .unwrap_or(Value::Undefined);
            ctx.define_value(&out, name, value, PropFlags::C_W_E);
        }
        Ok(Value::Object(out))
    }
}

pub(super) fn install(
    ctx: &mut Context,
    host_zone: Option<&super::HostTimeZone>,
    provider: Arc<icu::intl::IntlProvider>,
) -> JsResult<()> {
    let service = Value::Object(ctx.new_host_function(
        LocaleService(provider.locale.clone()),
        vec![],
        "locale",
        2,
    ));
    let factory = ctx.eval(r#"(service=>{
        const records=new WeakMap();
        class Locale {
            constructor(tag){
                if(typeof tag!=='string' && (tag===null || (typeof tag!=='object' && typeof tag!=='function')))throw new TypeError('Locale identifier must be a string or object');
                records.set(this,service(''+tag,0));
            }
            toString(){return records.get(this).tag}
            get baseName(){return records.get(this).baseName}
            get language(){return records.get(this).language}
            get script(){return records.get(this).script}
            get region(){return records.get(this).region}
            maximize(){return new Locale(service(records.get(this).tag,1).tag)}
            minimize(){return new Locale(service(records.get(this).tag,2).tag)}
        }
        Object.defineProperty(Locale.prototype,Symbol.toStringTag,{value:'Intl.Locale',configurable:true});
        return Locale;
    })"#)?;
    let constructor = ctx.call(factory, Value::Undefined, &[service])?;
    let intl = ctx.new_object();
    ctx.define_value(&intl, "Locale", constructor, PropFlags::C_W);
    let global = ctx.global();
    ctx.define_value(&global, "Intl", Value::Object(intl), PropFlags::C_W);
    let default_time_zone = zone::ResolveHostDefault(host_zone);
    format::install(ctx, &default_time_zone, provider)
}
