//! Array.fromAsync (ECMA-262 2024, 23.1.2.2), which the translated QuickJS
//! does not provide. Each realm gets it at creation, before author code, as
//! the ECMA-402 surface is installed (`intl/format.js`): the spec steps in
//! JavaScript over the realm's intrinsics (`array_from_async.js`), an async
//! function so that every abrupt step rejects the returned promise.
use super::adapter::*;

pub(super) fn install(ctx: &mut Context) -> JsResult<()> {
    let factory = ctx.eval(include_str!("array_from_async.js"))?;
    ctx.call(factory, Value::Undefined, &[])?;
    Ok(())
}
