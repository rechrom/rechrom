//! V8 Object::SetNativeDataProperty on the Document wrapper. A name is
//! installed when registered, not intercepted on every IDL property read.
//! See LocalWindowProxy::NamedItemAdded / NamedItemRemoved, local_window_proxy.cc:568-695.
use super::*;

pub(super) struct NativeProperties {
    // The host holds a weak reference. No realm or wrapper is retained by it.
    _observer: Rc<dyn Fn(&str, bool)>,
    changes: Rc<RefCell<Vec<(String, bool)>>>,
    getter: &'static str,
}

impl NativeProperties {
    pub(super) fn pending(&self) -> bool {
        !self.changes.borrow().is_empty()
    }
}

pub(super) fn install(
    ctx: &mut Context,
    state: &Rc<RefCell<State>>,
    id: HostObjectId,
    host: &dyn JavaScriptHostBindings,
) -> JsResult<()> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let queue = changes.clone();
    let observer: Rc<dyn Fn(&str, bool)> = Rc::new(move |name, add| {
        queue.borrow_mut().push((name.to_owned(), add));
    });
    if let Some(getter) = host.ObserveDocumentProperties(id, &observer) {
        state.borrow_mut().native_properties = Some(NativeProperties {
            _observer: observer,
            changes,
            getter,
        });
        apply(ctx, state)?;
    }
    Ok(())
}

// Publish before the next author callback, including a nested host entry.
// The host / DOM is not borrowed while installing or removing a property.
pub(super) fn apply(ctx: &mut Context, state: &Rc<RefCell<State>>) -> JsResult<()> {
    let (id, wrapper, getter, changes) = {
        let s = state.borrow();
        let Some(properties) = &s.native_properties else {
            return Ok(());
        };
        if !properties.pending() {
            return Ok(());
        }
        let changes = std::mem::take(&mut *properties.changes.borrow_mut());
        let Some(id) = s.document_object else {
            return Ok(());
        };
        let Some(target) = s.wrappers.get(&id).and_then(|w| w.target.get()) else {
            return Ok(());
        };
        (id, target, properties.getter, changes)
    };
    for (key, add) in changes {
        let atom = PropKey::from_string(&ctx.intern(&key));
        if add {
            let get = function(ctx, state, Action::NativeGetter(id, getter, key), "", 0);
            let set = function(ctx, state, Action::EmptySetter, "", 1);
            ctx.define_native_data_property(&wrapper, atom, get, set)?;
        } else {
            ctx.delete_own(&wrapper, atom)?;
        }
    }
    Ok(())
}

pub(super) fn get(
    ctx: &mut Context,
    state: &Rc<RefCell<State>>,
    receiver: HostObjectId,
    member: &'static str,
    key: &str,
) -> JsResult<Value> {
    let answer = invoke(
        ctx,
        state,
        &HostCall {
            receiver,
            operation: HostOperation::kCall,
            member,
            symbol: HostSymbol::kNone,
            arguments: &[],
            binding: None,
        },
        vec![HostValue::String(key.to_owned())],
        None,
    );
    if answer.handled || answer.exception.is_some() || answer.thrown.is_some() {
        return host_result(ctx, state, answer);
    }
    // A registered name can have zero exposed items (e.g. a nested object).
    let holder = state
        .borrow()
        .wrappers
        .get(&receiver)
        .and_then(|w| w.target.get());
    match holder {
        Some(holder) => ctx.get_inherited(&holder, key),
        None => Ok(Value::Undefined),
    }
}
