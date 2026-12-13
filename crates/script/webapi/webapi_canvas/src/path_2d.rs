//! Path2D's script face (Blink modules/canvas/canvas2d/path_2d.h/.idl and
//! the CanvasPath mixin, canvas_path.idl, at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) over the canvas engine's
//! Path2D (`canvas::path_2d`, which runs CanvasPath and PathBuilder).
//!
//! A Path2D is a native object of the Window's wrapper store (its
//! ScriptWrappable); the generated Path2D members on such a wrapper, and
//! its constructor, are prepared here ([`PreparePath2DMember`]) and run by
//! [`Path2DBinding`], which implements the generated `Path2DImpl`. The
//! binding converts what Blink's bindings and core/geometry convert before
//! the engine runs: the (Path2D or DOMString) union, DOMMatrix2DInit through
//! DOMMatrixReadOnly::fromMatrix2D (dom_matrix_read_only.cc:26-76,
//! 179-190) and the (unrestricted double or DOMPointInit) radii.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use canvas::canvas_path::{CanvasPathException, CanvasRoundRectRadius};
use canvas::path_2d::Path2D;
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostCall, HostContinuation, HostObjectRef, HostResult, HostValue, JavaScriptExceptionKind,
};
use webapi_bindings::idl::{
    ConvertUnrestrictedDouble, DOMString, FromIDLValue, IDLContext, IDLException, IDLOperation,
    IDLResult,
};
use webapi_bindings::wrapper_store::{GeneratedCall, NativeObjectStore};

use crate::idl::{DOMMatrix2DInit, DOMPointInit, Path2DImpl};

/// The interface this module binds.
pub const PATH_2D_INTERFACE: &str = "Path2D";

/// The Window store's native object of one Path2D (its ScriptWrappable;
/// the wrapper's identity is this object's).
pub struct Path2DObject(pub RefCell<Path2D>);

impl ScriptNativeObject for Path2DObject {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        PATH_2D_INTERFACE
    }
}

/// The Window's wrapper store as the Path2D members borrow it.
pub trait Path2DStore: NativeObjectStore<Native = dyn ScriptNativeObject> {}
impl<S: NativeObjectStore<Native = dyn ScriptNativeObject> + ?Sized> Path2DStore for S {}

/// The Path2D bound to wrapper `id` of `store` (V8Path2D::ToWrappable).
pub fn Path2DOf<S: Path2DStore + ?Sized>(store: &S, id: u64) -> Option<Rc<Path2DObject>> {
    let object: Rc<dyn Any> = store.ScriptObject(id)?;
    object.downcast().ok()
}

/// Whether wrapper `id` of `store` implements `interface` (the generated
/// brand checks); `None` for another interface.
pub fn Implements<S: Path2DStore + ?Sized>(store: &S, id: u64, interface: &str) -> Option<bool> {
    (interface == PATH_2D_INTERFACE).then(|| Path2DOf(store, id).is_some())
}

/// The ExceptionState of a CanvasPath operation.
pub(crate) fn Exception(exception: CanvasPathException) -> IDLException {
    match exception {
        CanvasPathException::IndexSizeError(message) => IDLException::DOM("IndexSizeError", message),
        CanvasPathException::RangeError(message) => IDLException::RangeError(message),
    }
}

fn Context(member: &'static str, operation: IDLOperation, argument: usize, type_name: &'static str) -> IDLContext {
    IDLContext {
        interface: PATH_2D_INTERFACE,
        member,
        operation,
        argument,
        type_name,
    }
}

/// DOMMatrixReadOnly::ValidateAndFixup2D (dom_matrix_read_only.cc:26-76)
/// then fromMatrix2D (179-190): the (m11, m12, m21, m22, m41, m42) of a
/// DOMMatrix2DInit, or the TypeError of a member mismatch.
pub(crate) fn FromMatrix2D(init: &DOMMatrix2DInit) -> IDLResult<[f64; 6]> {
    // A member pair conflicts when both are present, differ, and are not
    // both NaN.
    let conflicts = |alias: Option<f64>, member: Option<f64>| match (alias, member) {
        (Some(alias), Some(member)) => alias != member && !(alias.is_nan() && member.is_nan()),
        _ => false,
    };
    if conflicts(init.a, init.m11)
        || conflicts(init.b, init.m12)
        || conflicts(init.c, init.m21)
        || conflicts(init.d, init.m22)
        || conflicts(init.e, init.m41)
        || conflicts(init.f, init.m42)
    {
        return Err(IDLException::TypeError(
            "Failed to execute 'addPath' on 'Path2D': Property mismatch on matrix initialization."
                .into(),
        ));
    }
    // SetDictionaryMembers (dom_matrix_read_only.cc:26-44).
    Ok([
        init.m11.unwrap_or(init.a.unwrap_or(1.0)),
        init.m12.unwrap_or(init.b.unwrap_or(0.0)),
        init.m21.unwrap_or(init.c.unwrap_or(0.0)),
        init.m22.unwrap_or(init.d.unwrap_or(1.0)),
        init.m41.unwrap_or(init.e.unwrap_or(0.0)),
        init.m42.unwrap_or(init.f.unwrap_or(0.0)),
    ])
}

/// One converted (unrestricted double or DOMPointInit) radius: the number
/// branch crosses as a number, the dictionary branch as its member record
/// (`R::WireUnionDictionary`).
pub(crate) fn Radius(value: &HostValue, context: &IDLContext) -> IDLResult<CanvasRoundRectRadius> {
    match value {
        HostValue::Record(_) => {
            let point = <DOMPointInit as FromIDLValue>::FromIDLValue(value, context)?;
            Ok(CanvasRoundRectRadius::DOMPointInit {
                x: point.x,
                y: point.y,
            })
        }
        other => Ok(CanvasRoundRectRadius::UnrestrictedDouble(ConvertUnrestrictedDouble(
            other, context,
        )?)),
    }
}

/// The native side of the generated Path2D for one receiver (0 for a
/// constructor). `local` resolves a Path2D argument to its wrapper id in
/// the store's namespace.
pub struct Path2DBinding<'a, S: Path2DStore> {
    pub store: &'a S,
    pub receiver: u64,
    pub local: &'a dyn Fn(&HostValue) -> Option<u64>,
}

impl<S: Path2DStore> Path2DBinding<'_, S> {
    fn Receiver(&self) -> IDLResult<Rc<Path2DObject>> {
        Path2DOf(self.store, self.receiver)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }

    /// The Path2D behind an argument value.
    fn Argument(&self, value: &HostValue) -> Option<Rc<Path2DObject>> {
        let id = (self.local)(value)?;
        Path2DOf(self.store, id)
    }

    /// Run `operation` on the receiver's CanvasPath.
    fn WithPath<R>(
        &self,
        operation: impl FnOnce(&mut canvas::canvas_path::CanvasPath) -> R,
    ) -> IDLResult<R> {
        let receiver = self.Receiver()?;
        let mut path = receiver.0.borrow_mut();
        Ok(operation(path.CanvasPath()))
    }
}

impl<S: Path2DStore> Path2DImpl for Path2DBinding<'_, S> {
    /// Path2D::Create (path_2d.h:58-73): an empty path, a copy of another
    /// Path2D's path, or the path of SVG path data.
    fn Constructor(&mut self, path: Option<HostValue>) -> IDLResult<HostObjectRef> {
        let native = match path {
            None => Path2D::new(),
            Some(value) => match self.Argument(&value) {
                Some(other) => {
                    let path = other.0.borrow().GetPath();
                    Path2D::FromPath(&path)
                }
                None => {
                    let context = Context("constructor", IDLOperation::Construct, 1, "DOMString");
                    let path_data = DOMString::FromIDLValue(&value, &context)?.ToText();
                    Path2D::FromPathData(&path_data)
                }
            },
        };
        let object: Rc<dyn ScriptNativeObject> = Rc::new(Path2DObject(RefCell::new(native)));
        Ok(HostObjectRef {
            id: self.store.EnsureObject(object),
        })
    }

    /// Path2D::addPath (path_2d.h:72-83).
    fn addPath(&mut self, path: HostObjectRef, transform: DOMMatrix2DInit) -> IDLResult<()> {
        let source = Path2DOf(self.store, path.id).ok_or_else(|| {
            IDLException::TypeError(
                "Failed to execute 'addPath' on 'Path2D': parameter 1 is not of type 'Path2D'."
                    .into(),
            )
        })?;
        let matrix = FromMatrix2D(&transform)?;
        // GetPath() before the mutation: `p.addPath(p)` appends the path as
        // it was.
        let source_path = source.0.borrow().GetPath();
        self.Receiver()?.0.borrow_mut().addPath(&source_path, matrix);
        Ok(())
    }

    fn closePath(&mut self) -> IDLResult<()> {
        self.WithPath(|path| path.closePath())
    }

    fn moveTo(&mut self, x: f64, y: f64) -> IDLResult<()> {
        self.WithPath(|path| path.moveTo(x, y))
    }

    fn lineTo(&mut self, x: f64, y: f64) -> IDLResult<()> {
        self.WithPath(|path| path.lineTo(x, y))
    }

    fn quadraticCurveTo(&mut self, cpx: f64, cpy: f64, x: f64, y: f64) -> IDLResult<()> {
        self.WithPath(|path| path.quadraticCurveTo(cpx, cpy, x, y))
    }

    fn bezierCurveTo(
        &mut self,
        cp1x: f64,
        cp1y: f64,
        cp2x: f64,
        cp2y: f64,
        x: f64,
        y: f64,
    ) -> IDLResult<()> {
        self.WithPath(|path| path.bezierCurveTo(cp1x, cp1y, cp2x, cp2y, x, y))
    }

    fn arcTo(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, radius: f64) -> IDLResult<()> {
        self.WithPath(|path| path.arcTo(x1, y1, x2, y2, radius))?
            .map_err(Exception)
    }

    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64) -> IDLResult<()> {
        self.WithPath(|path| path.rect(x, y, w, h))
    }

    /// roundRect(x, y, w, h, sequence<(unrestricted double or
    /// DOMPointInit)> radii).
    fn roundRect(&mut self, x: f64, y: f64, w: f64, h: f64, radii: Vec<HostValue>) -> IDLResult<()> {
        let context = Context("roundRect", IDLOperation::Call, 5, "DOMPointInit");
        let radii = radii
            .iter()
            .map(|radius| Radius(radius, &context))
            .collect::<IDLResult<Vec<_>>>()?;
        self.WithPath(|path| path.roundRect(x, y, w, h, &radii))?
            .map_err(Exception)
    }

    /// roundRect(x, y, w, h, optional (unrestricted double or
    /// DOMPointInit) radii = 0).
    fn roundRect_1(&mut self, x: f64, y: f64, w: f64, h: f64, radii: HostValue) -> IDLResult<()> {
        let context = Context("roundRect", IDLOperation::Call, 5, "DOMPointInit");
        let radius = Radius(&radii, &context)?;
        self.WithPath(|path| path.roundRectSingle(x, y, w, h, radius))?
            .map_err(Exception)
    }

    fn arc(
        &mut self,
        x: f64,
        y: f64,
        radius: f64,
        start_angle: f64,
        end_angle: f64,
        anticlockwise: bool,
    ) -> IDLResult<()> {
        self.WithPath(|path| path.arc(x, y, radius, start_angle, end_angle, anticlockwise))?
            .map_err(Exception)
    }

    fn ellipse(
        &mut self,
        x: f64,
        y: f64,
        radius_x: f64,
        radius_y: f64,
        rotation: f64,
        start_angle: f64,
        end_angle: f64,
        anticlockwise: bool,
    ) -> IDLResult<()> {
        self.WithPath(|path| {
            path.ellipse(x, y, radius_x, radius_y, rotation, start_angle, end_angle, anticlockwise)
        })?
        .map_err(Exception)
    }
}

/// Whether Path2D (or its CanvasPath mixin) declares `member`.
fn DeclaresMember(member: &str) -> bool {
    crate::idl::Path2D_INTERFACE.Member(member).is_some()
}

fn IllegalInvocation() -> HostResult {
    HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation")
}

/// The generated Path2D members on the Window store's wrappers and its
/// constructor, in the continuation shape of the store's other generated
/// members. A Path2D member runs no script and borrows no document, so it
/// runs here (while `local`, which resolves a receiver or a Path2D
/// argument to its wrapper id in the store's namespace, is lent) and the
/// continuation returns its result.
pub fn PreparePath2DMember<S: Path2DStore>(
    store: &S,
    call: &HostCall<'_>,
    local: &dyn Fn(&HostValue) -> Option<u64>,
) -> Option<HostContinuation> {
    let (receiver, operation, member, arguments): (u64, IDLOperation, &str, &[HostValue]) =
        match GeneratedCall::Read(call)? {
            GeneratedCall::Construct { interface, arguments } if interface == PATH_2D_INTERFACE => {
                (0, IDLOperation::Construct, "constructor", arguments)
            }
            GeneratedCall::Operation {
                receiver,
                member,
                arguments,
            } if !member.starts_with("__") && DeclaresMember(member) => {
                let id = local(receiver)?;
                Path2DOf(store, id)?;
                (id, IDLOperation::Call, member, arguments)
            }
            _ => return None,
        };
    let mut binding = Path2DBinding {
        store,
        receiver,
        local,
    };
    let result = crate::idl::DispatchPath2D(&mut binding, operation, member, arguments)
        .filter(|result| result.handled)
        .unwrap_or_else(IllegalInvocation);
    Some(Box::new(move |_runtime| result))
}
