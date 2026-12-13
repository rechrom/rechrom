//! core/geometry's DOMMatrixReadOnly and DOMMatrix (idl/dom_matrix*.idl;
//! Chromium third_party/blink/renderer/core/geometry/dom_matrix_read_only.cc
//! and dom_matrix.cc at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) behind
//! their generated `<Name>Impl` traits. A matrix is a `gfx::Transform`
//! (`matrix_`) and its is2D flag (`is2d_`), as Blink's; the natives are
//! wrapper objects of the Window's store (`geometry::GeometryObject::Matrix`).
//!
//! The DOMString constructor and setMatrixValue parse a CSS <transform-list>
//! with `transform_list` (see there for its scope).

mod transform_list;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use foundation::number_conversion::double_conversion::ChromiumDoubleConversion;
use foundation::number_conversion::dtoa::DoubleConversion;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::{DOMString, IDLBufferSource, IDLException, IDLOperation, IDLResult};

use crate::dom_point::DOMPointNative;
use crate::geometry::{GeometryObject, GeometryWrappers};
use crate::idl::{DOMMatrixImpl, DOMMatrixInit, DOMMatrixReadOnlyImpl, DOMPointInit};

/// A DOMMatrixReadOnly or DOMMatrix (dom_matrix_read_only.h `matrix_`,
/// `is2d_`); `writable` selects DOMMatrix.
pub struct DOMMatrixNative {
    pub matrix: RefCell<gfx::Transform>,
    pub is2d: Cell<bool>,
    pub writable: bool,
}

/// How a DOMMatrix element setter updates is2D (dom_matrix.h setM13 ...
/// setM44: SetIs2D(!value) for the 3D-only elements, SetIs2D(value == 1)
/// for m33 / m44).
#[derive(Clone, Copy)]
enum Is2DUpdate {
    Keep,
    IfZero,
    IfOne,
}

impl DOMMatrixNative {
    /// DOMMatrixReadOnly(const gfx::Transform&, bool is2d)
    /// (dom_matrix_read_only.cc:328-329; dom_matrix.cc DOMMatrix(matrix, is2d)).
    pub fn new(matrix: gfx::Transform, is2d: bool, writable: bool) -> Self {
        Self {
            matrix: RefCell::new(matrix),
            is2d: Cell::new(is2d),
            writable,
        }
    }

    /// The identity matrix (DOMMatrixReadOnly::Create, dom_matrix_read_only.cc:105-109).
    pub fn Identity(writable: bool) -> Self {
        Self::new(gfx::Transform::default(), true, writable)
    }

    /// DOMMatrixReadOnly(base::span<T> sequence) (dom_matrix_read_only.h:48-63):
    /// six values are a 2D affine matrix, sixteen a column-major 3D one.
    /// The caller has checked the length.
    pub fn FromSequence(sequence: &[f64], writable: bool) -> Self {
        if sequence.len() == 6 {
            return Self::new(
                gfx::Transform::Affine(
                    sequence[0], sequence[1], sequence[2], sequence[3], sequence[4], sequence[5],
                ),
                true,
                writable,
            );
        }
        let mut values = [0.0; 16];
        values.copy_from_slice(&sequence[..16]);
        Self::new(gfx::Transform::ColMajor(&values), false, writable)
    }

    /// DOMMatrix::Create(DOMMatrixReadOnly*) (dom_matrix.cc:50-53): a new
    /// DOMMatrix with this matrix and is2D.
    pub fn CopyAsDOMMatrix(&self) -> Self {
        Self::new(self.matrix.borrow().clone(), self.is2d.get(), true)
    }

    /// matrix_.rc(row, column) (dom_matrix_read_only.h:73-88: mIJ is
    /// rc(J - 1, I - 1)).
    fn rc(&self, row: usize, column: usize) -> f64 {
        self.matrix.borrow().rc(row, column)
    }
    pub fn m11(&self) -> f64 {
        self.rc(0, 0)
    }
    pub fn m12(&self) -> f64 {
        self.rc(1, 0)
    }
    pub fn m13(&self) -> f64 {
        self.rc(2, 0)
    }
    pub fn m14(&self) -> f64 {
        self.rc(3, 0)
    }
    pub fn m21(&self) -> f64 {
        self.rc(0, 1)
    }
    pub fn m22(&self) -> f64 {
        self.rc(1, 1)
    }
    pub fn m23(&self) -> f64 {
        self.rc(2, 1)
    }
    pub fn m24(&self) -> f64 {
        self.rc(3, 1)
    }
    pub fn m31(&self) -> f64 {
        self.rc(0, 2)
    }
    pub fn m32(&self) -> f64 {
        self.rc(1, 2)
    }
    pub fn m33(&self) -> f64 {
        self.rc(2, 2)
    }
    pub fn m34(&self) -> f64 {
        self.rc(3, 2)
    }
    pub fn m41(&self) -> f64 {
        self.rc(0, 3)
    }
    pub fn m42(&self) -> f64 {
        self.rc(1, 3)
    }
    pub fn m43(&self) -> f64 {
        self.rc(2, 3)
    }
    pub fn m44(&self) -> f64 {
        self.rc(3, 3)
    }

    /// DOMMatrix::SetIs2D (dom_matrix.cc:105-108): a 3D matrix stays 3D.
    fn SetIs2D(&self, value: bool) {
        if self.is2d.get() {
            self.is2d.set(value);
        }
    }

    /// dom_matrix.h:43-94 setA ... setM44: matrix_.set_rc(row, column, v),
    /// then the element's is2D update.
    fn SetElement(&self, row: usize, column: usize, value: f64, update: Is2DUpdate) {
        self.matrix.borrow_mut().set_rc(row, column, value);
        match update {
            Is2DUpdate::Keep => {}
            Is2DUpdate::IfZero => self.SetIs2D(value == 0.0),
            Is2DUpdate::IfOne => self.SetIs2D(value == 1.0),
        }
    }

    /// DOMMatrix::SetNAN (dom_matrix.cc:110-113).
    fn SetNAN(&self) {
        *self.matrix.borrow_mut() = gfx::Transform::ColMajor(&[f64::NAN; 16]);
    }

    /// DOMMatrix::multiplySelf(const DOMMatrix&) (dom_matrix.cc:125-130):
    /// `matrix_ *= other` (PreConcat).
    pub fn MultiplySelf(&self, other: &DOMMatrixNative) {
        if !other.is2d.get() {
            self.is2d.set(false);
        }
        let other = other.matrix.borrow().clone();
        self.matrix.borrow_mut().PreConcat(&other);
    }

    /// DOMMatrix::preMultiplySelf (dom_matrix.cc:132-145): `matrix_ = other *
    /// matrix_`.
    pub fn PreMultiplySelf(&self, other: &DOMMatrixNative) {
        if !other.is2d.get() {
            self.is2d.set(false);
        }
        let mut result = other.matrix.borrow().clone();
        result.PreConcat(&self.matrix.borrow());
        *self.matrix.borrow_mut() = result;
    }

    /// DOMMatrix::translateSelf (dom_matrix.cc:147-157). gfx::Transform
    /// takes float translations, as Chromium's does.
    pub fn TranslateSelf(&self, tx: f64, ty: f64, tz: f64) {
        if tx == 0.0 && ty == 0.0 && tz == 0.0 {
            return;
        }
        if tz != 0.0 {
            self.is2d.set(false);
        }
        let mut matrix = self.matrix.borrow_mut();
        if self.is2d.get() {
            matrix.Translate(tx as f32, ty as f32);
        } else {
            matrix.Translate3d(tx as f32, ty as f32, tz as f32);
        }
    }

    /// DOMMatrix::scaleSelf(sx, sy, sz, ox, oy, oz) (dom_matrix.cc:163-185).
    pub fn ScaleSelf(&self, sx: f64, sy: f64, sz: f64, ox: f64, oy: f64, oz: f64) {
        if sz != 1.0 || oz != 0.0 {
            self.is2d.set(false);
        }
        if sx == 1.0 && sy == 1.0 && sz == 1.0 {
            return;
        }
        let has_translation = ox != 0.0 || oy != 0.0 || oz != 0.0;
        if has_translation {
            self.TranslateSelf(ox, oy, oz);
        }
        if self.is2d.get() {
            self.matrix.borrow_mut().Scale(sx as f32, sy as f32);
        } else {
            self.matrix.borrow_mut().Scale3d(sx as f32, sy as f32, sz as f32);
        }
        if has_translation {
            self.TranslateSelf(-ox, -oy, -oz);
        }
    }

    /// DOMMatrix::rotateSelf(rot_x, rot_y, rot_z) (dom_matrix.cc:202-215).
    pub fn RotateSelf(&self, rot_x: f64, rot_y: f64, rot_z: f64) {
        let mut matrix = self.matrix.borrow_mut();
        if rot_z != 0.0 {
            matrix.RotateAboutZAxis(rot_z);
        }
        if rot_y != 0.0 {
            matrix.RotateAboutYAxis(rot_y);
            self.is2d.set(false);
        }
        if rot_x != 0.0 {
            matrix.RotateAboutXAxis(rot_x);
            self.is2d.set(false);
        }
    }

    /// DOMMatrix::rotateSelf overloads by argument count (dom_matrix.cc:
    /// 194-200): rotate(rotX) is rotateSelf(0, 0, rotX), rotate(rotX, rotY)
    /// is rotateSelf(rotX, rotY, 0).
    fn RotateSelfArguments(&self, rot_x: f64, rot_y: Option<f64>, rot_z: Option<f64>) {
        match (rot_y, rot_z) {
            (None, None) => self.RotateSelf(0.0, 0.0, rot_x),
            (rot_y, rot_z) => self.RotateSelf(rot_x, rot_y.unwrap_or(0.0), rot_z.unwrap_or(0.0)),
        }
    }

    /// DOMMatrix::rotateFromVectorSelf (dom_matrix.cc:217-220):
    /// Rotate(Rad2deg(atan2(y, x))).
    pub fn RotateFromVectorSelf(&self, x: f64, y: f64) {
        self.matrix.borrow_mut().Rotate(y.atan2(x).to_degrees());
    }

    /// DOMMatrix::rotateAxisAngleSelf (dom_matrix.cc:222-230).
    pub fn RotateAxisAngleSelf(&self, x: f64, y: f64, z: f64, angle: f64) {
        self.matrix.borrow_mut().RotateAbout(x, y, z, angle);
        if x != 0.0 || y != 0.0 {
            self.is2d.set(false);
        }
    }

    /// DOMMatrix::skewXSelf / skewYSelf (dom_matrix.cc:232-240).
    pub fn SkewXSelf(&self, sx: f64) {
        self.matrix.borrow_mut().SkewX(sx);
    }
    pub fn SkewYSelf(&self, sy: f64) {
        self.matrix.borrow_mut().SkewY(sy);
    }

    /// DOMMatrix::invertSelf (dom_matrix.cc:247-257): a non-invertible
    /// matrix becomes all NaN and 3D.
    pub fn InvertSelf(&self) {
        let mut inverse = gfx::Transform::default();
        let invertible = self.matrix.borrow().GetInverse(&mut inverse);
        if invertible {
            *self.matrix.borrow_mut() = inverse;
            return;
        }
        self.SetNAN();
        self.SetIs2D(false);
    }

    /// DOMMatrixReadOnly::SetMatrixValueFromString
    /// (dom_matrix_read_only.cc:456-506): the empty string is the 2D
    /// identity matrix; `none` is the identity; any other value must be a
    /// <transform-list> whose lengths are absolute.
    pub fn SetMatrixValueFromString(&self, input: &str) -> IDLResult<()> {
        let string = if input.is_empty() { "matrix(1, 0, 0, 1, 0, 0)" } else { input };
        match transform_list::Parse(string) {
            Err(transform_list::Failure::Parse) => Err(IDLException::DOM(
                "SyntaxError",
                format!("Failed to parse '{input}'."),
            )),
            Err(transform_list::Failure::Unresolvable) => Err(IDLException::DOM(
                "SyntaxError",
                "Values must be resolvable at parse time",
            )),
            Ok(None) => {
                self.matrix.borrow_mut().MakeIdentity();
                self.is2d.set(true);
                Ok(())
            }
            Ok(Some(operations)) => {
                let mut matrix = gfx::Transform::default();
                let has_3d = transform_list::Apply(&operations, &mut matrix);
                *self.matrix.borrow_mut() = matrix;
                self.is2d.set(!has_3d);
                Ok(())
            }
        }
    }

    /// DOMMatrixReadOnly::transformPoint (dom_matrix_read_only.cc:310-326).
    pub fn TransformPoint(&self, x: f64, y: f64, z: f64, w: f64) -> DOMPointNative {
        if self.is2d.get() && z == 0.0 && w == 1.0 {
            let tx = x * self.m11() + y * self.m21() + self.m41();
            let ty = x * self.m12() + y * self.m22() + self.m42();
            return DOMPointNative::new(tx, ty, 0.0, 1.0, true);
        }
        let tx = x * self.m11() + y * self.m21() + z * self.m31() + w * self.m41();
        let ty = x * self.m12() + y * self.m22() + z * self.m32() + w * self.m42();
        let tz = x * self.m13() + y * self.m23() + z * self.m33() + w * self.m43();
        let tw = x * self.m14() + y * self.m24() + z * self.m34() + w * self.m44();
        DOMPointNative::new(tx, ty, tz, tw, true)
    }

    /// The sixteen elements in column-major order (m11, m12, ... m44).
    fn Elements(&self) -> [f64; 16] {
        self.matrix.borrow().GetColMajor()
    }

    /// DOMMatrixReadOnly::toString (dom_matrix_read_only.cc:343-420):
    /// `matrix(a, b, c, d, e, f)` for a 2D matrix, `matrix3d(...)` otherwise,
    /// each value NumberToStringEcmaScript; a non-finite element is an
    /// InvalidStateError.
    pub fn Serialize(&self) -> IDLResult<String> {
        let elements = self.Elements();
        let values: Vec<f64> = if self.is2d.get() {
            vec![elements[0], elements[1], elements[4], elements[5], elements[12], elements[13]]
        } else {
            elements.to_vec()
        };
        if values.iter().any(|value| !value.is_finite()) {
            return Err(IDLException::DOM(
                "InvalidStateError",
                "DOMMatrix cannot be serialized with NaN or Infinity values.",
            ));
        }
        let converter = ChromiumDoubleConversion;
        let values: Vec<String> =
            values.iter().map(|value| converter.EcmaScriptToShortest(*value)).collect();
        let function = if self.is2d.get() { "matrix" } else { "matrix3d" };
        Ok(format!("{function}({})", values.join(", ")))
    }

    /// DOMMatrixReadOnly::toJSONForBinding (dom_matrix_read_only.cc:422-450).
    pub fn ToJSON(&self) -> HostValue {
        let e = self.Elements();
        let numbers = [
            ("a", e[0]),
            ("b", e[1]),
            ("c", e[4]),
            ("d", e[5]),
            ("e", e[12]),
            ("f", e[13]),
            ("m11", e[0]),
            ("m12", e[1]),
            ("m13", e[2]),
            ("m14", e[3]),
            ("m21", e[4]),
            ("m22", e[5]),
            ("m23", e[6]),
            ("m24", e[7]),
            ("m31", e[8]),
            ("m32", e[9]),
            ("m33", e[10]),
            ("m34", e[11]),
            ("m41", e[12]),
            ("m42", e[13]),
            ("m43", e[14]),
            ("m44", e[15]),
        ];
        let mut fields: Vec<(String, HostValue)> = numbers
            .into_iter()
            .map(|(name, value)| (name.to_owned(), HostValue::Number(value)))
            .collect();
        fields.push(("is2D".into(), HostValue::Boolean(self.is2d.get())));
        fields.push(("isIdentity".into(), HostValue::Boolean(self.matrix.borrow().IsIdentity())));
        HostValue::Record(fields)
    }
}

/// DOMMatrixReadOnly::ValidateAndFixup2D (dom_matrix_read_only.cc:26-76):
/// an alias (a..f) and its element (m11..m42) must agree (NaN agrees with
/// NaN); a missing element takes its alias, else the identity's value.
fn ValidateAndFixup2D(other: &mut DOMMatrixInit) -> bool {
    fn Conflicts(alias: Option<f64>, element: Option<f64>) -> bool {
        matches!((alias, element), (Some(a), Some(m)) if a != m && !(a.is_nan() && m.is_nan()))
    }
    if Conflicts(other.a, other.m11)
        || Conflicts(other.b, other.m12)
        || Conflicts(other.c, other.m21)
        || Conflicts(other.d, other.m22)
        || Conflicts(other.e, other.m41)
        || Conflicts(other.f, other.m42)
    {
        return false;
    }
    // SetDictionaryMembers (dom_matrix_read_only.cc:26-44).
    other.m11 = other.m11.or(other.a).or(Some(1.0));
    other.m12 = other.m12.or(other.b).or(Some(0.0));
    other.m21 = other.m21.or(other.c).or(Some(0.0));
    other.m22 = other.m22.or(other.d).or(Some(1.0));
    other.m41 = other.m41.or(other.e).or(Some(0.0));
    other.m42 = other.m42.or(other.f).or(Some(0.0));
    true
}

/// DOMMatrixReadOnly::ValidateAndFixup (dom_matrix_read_only.cc:78-103).
fn ValidateAndFixup(other: &mut DOMMatrixInit) -> IDLResult<()> {
    if !ValidateAndFixup2D(other) {
        return Err(IDLException::TypeError(
            "Property mismatch on matrix initialization.".into(),
        ));
    }
    let is3d = other.m31 != 0.0
        || other.m32 != 0.0
        || other.m13 != 0.0
        || other.m23 != 0.0
        || other.m43 != 0.0
        || other.m14 != 0.0
        || other.m24 != 0.0
        || other.m34 != 0.0
        || other.m33 != 1.0
        || other.m44 != 1.0;
    if other.is2D == Some(true) && is3d {
        return Err(IDLException::TypeError(
            "The is2D member is set to true but the input matrix is a 3d matrix.".into(),
        ));
    }
    if other.is2D.is_none() {
        other.is2D = Some(!is3d);
    }
    Ok(())
}

/// DOMMatrixReadOnly::fromMatrix / DOMMatrix::fromMatrix
/// (dom_matrix_read_only.cc:192-212, dom_matrix.cc:77-100): the validated
/// dictionary as a 2D affine or a column-major 3D matrix.
pub fn FromMatrixInit(mut other: DOMMatrixInit, writable: bool) -> IDLResult<DOMMatrixNative> {
    ValidateAndFixup(&mut other)?;
    let m11 = other.m11.unwrap_or(1.0);
    let m12 = other.m12.unwrap_or(0.0);
    let m21 = other.m21.unwrap_or(0.0);
    let m22 = other.m22.unwrap_or(1.0);
    let m41 = other.m41.unwrap_or(0.0);
    let m42 = other.m42.unwrap_or(0.0);
    if other.is2D == Some(true) {
        return Ok(DOMMatrixNative::FromSequence(&[m11, m12, m21, m22, m41, m42], writable));
    }
    Ok(DOMMatrixNative::FromSequence(
        &[
            m11, m12, other.m13, other.m14, m21, m22, other.m23, other.m24, other.m31, other.m32,
            other.m33, other.m34, m41, m42, other.m43, other.m44,
        ],
        writable,
    ))
}

/// The six-or-sixteen check of the sequence and typed-array constructors
/// (dom_matrix_read_only.cc:134-140, 156-161, 169-174).
fn CheckSequenceLength(length: usize) -> IDLResult<()> {
    if length != 6 && length != 16 {
        return Err(IDLException::TypeError(
            "The sequence must contain 6 elements for a 2D matrix or 16 elements for a 3D matrix."
                .into(),
        ));
    }
    Ok(())
}

/// The receiver of one generated DOMMatrixReadOnly / DOMMatrix member: the
/// native (`None` for a constructor or static operation) and the store.
pub struct DOMMatrixBinding<'a> {
    pub matrix: Option<Rc<DOMMatrixNative>>,
    pub wrappers: &'a dyn GeometryWrappers,
}

impl DOMMatrixBinding<'_> {
    fn Matrix(&self) -> IDLResult<&Rc<DOMMatrixNative>> {
        self.matrix
            .as_ref()
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
    fn Wrap(&self, matrix: Rc<DOMMatrixNative>) -> HostObjectRef {
        self.wrappers.GeometryWrapper(GeometryObject::Matrix(matrix))
    }
    fn Create(&self, matrix: DOMMatrixNative) -> HostObjectRef {
        self.Wrap(Rc::new(matrix))
    }
    fn Get(&self, element: fn(&DOMMatrixNative) -> f64) -> IDLResult<f64> {
        Ok(element(self.Matrix()?))
    }
    fn Set(&self, row: usize, column: usize, value: f64, update: Is2DUpdate) -> IDLResult<()> {
        self.Matrix()?.SetElement(row, column, value, update);
        Ok(())
    }

    /// DOMMatrixReadOnly::Create(ExecutionContext*, init) / DOMMatrix::Create
    /// (dom_matrix_read_only.cc:105-146, dom_matrix.cc:20-48): no argument
    /// is the identity, a string a <transform-list>, a sequence six or
    /// sixteen numbers.
    fn Construct(&self, init: Option<HostValue>, writable: bool) -> IDLResult<HostObjectRef> {
        let matrix = match init {
            None | Some(HostValue::Undefined(_)) => DOMMatrixNative::Identity(writable),
            Some(HostValue::String(text)) => {
                let matrix = DOMMatrixNative::Identity(writable);
                matrix.SetMatrixValueFromString(&text)?;
                matrix
            }
            Some(HostValue::String16(units)) => {
                let matrix = DOMMatrixNative::Identity(writable);
                matrix.SetMatrixValueFromString(&String::from_utf16_lossy(&units[..]))?;
                matrix
            }
            Some(HostValue::Array(items)) => {
                let sequence = items
                    .iter()
                    .map(|item| match item {
                        HostValue::Number(value) => Ok(*value),
                        _ => Err(IDLException::TypeError(
                            "The provided value cannot be converted to a sequence.".into(),
                        )),
                    })
                    .collect::<IDLResult<Vec<f64>>>()?;
                CheckSequenceLength(sequence.len())?;
                DOMMatrixNative::FromSequence(&sequence, writable)
            }
            Some(_) => {
                return Err(IDLException::TypeError(
                    "The provided value is not of type '(DOMString or sequence<unrestricted double>)'."
                        .into(),
                ))
            }
        };
        Ok(self.Create(matrix))
    }

    /// fromFloat32Array / fromFloat64Array (dom_matrix_read_only.cc:153-177,
    /// dom_matrix.cc:59-75): the typed array's elements.
    fn FromFloatArray(&self, values: Option<Vec<f64>>, writable: bool) -> IDLResult<HostObjectRef> {
        let values = values.ok_or_else(|| IDLException::TypeError("Invalid typed array.".into()))?;
        CheckSequenceLength(values.len())?;
        Ok(self.Create(DOMMatrixNative::FromSequence(&values, writable)))
    }

    /// A readonly operation: DOMMatrix::Create(this)->XSelf(...)
    /// (dom_matrix_read_only.cc:224-308), a new DOMMatrix.
    fn Derived(&self, apply: impl FnOnce(&DOMMatrixNative)) -> IDLResult<HostObjectRef> {
        let copy = self.Matrix()?.CopyAsDOMMatrix();
        apply(&copy);
        Ok(self.Create(copy))
    }

    /// A DOMMatrix *Self operation: `this` after the update.
    fn InPlace(&self, apply: impl FnOnce(&DOMMatrixNative)) -> IDLResult<HostObjectRef> {
        let matrix = self.Matrix()?.clone();
        apply(&matrix);
        Ok(self.Wrap(matrix))
    }
}

/// The elements of a Float32Array / Float64Array the bootstrap copied
/// (native-endian bytes).
fn Float32Values(bytes: &[u8]) -> Option<Vec<f64>> {
    webapi_bindings::typed_array::TypedArrayValues::<f32>(bytes)
        .map(|values| values.into_iter().map(f64::from).collect())
}
fn Float64Values(bytes: &[u8]) -> Option<Vec<f64>> {
    webapi_bindings::typed_array::TypedArrayValues::<f64>(bytes)
}

macro_rules! matrix_getters {
    ($($name:ident),* $(,)?) => {
        $(fn $name(&self) -> IDLResult<f64> {
            self.Get(DOMMatrixNative::$name)
        })*
    };
}

// cpp: third_party/blink/renderer/core/geometry/dom_matrix_read_only.cc
impl DOMMatrixReadOnlyImpl for DOMMatrixBinding<'_> {
    fn Constructor(&mut self, init: Option<HostValue>) -> IDLResult<HostObjectRef> {
        self.Construct(init, false)
    }
    fn fromMatrix(&mut self, other: DOMMatrixInit) -> IDLResult<HostObjectRef> {
        Ok(self.Create(FromMatrixInit(other, false)?))
    }
    fn fromFloat32Array(&mut self, array32: IDLBufferSource) -> IDLResult<HostObjectRef> {
        self.FromFloatArray(Float32Values(&array32), false)
    }
    fn fromFloat64Array(&mut self, array64: IDLBufferSource) -> IDLResult<HostObjectRef> {
        self.FromFloatArray(Float64Values(&array64), false)
    }
    // dom_matrix_read_only.h:67-72: a..f alias m11, m12, m21, m22, m41, m42.
    fn a(&self) -> IDLResult<f64> {
        self.Get(DOMMatrixNative::m11)
    }
    fn b(&self) -> IDLResult<f64> {
        self.Get(DOMMatrixNative::m12)
    }
    fn c(&self) -> IDLResult<f64> {
        self.Get(DOMMatrixNative::m21)
    }
    fn d(&self) -> IDLResult<f64> {
        self.Get(DOMMatrixNative::m22)
    }
    fn e(&self) -> IDLResult<f64> {
        self.Get(DOMMatrixNative::m41)
    }
    fn f(&self) -> IDLResult<f64> {
        self.Get(DOMMatrixNative::m42)
    }
    matrix_getters!(m11, m12, m13, m14, m21, m22, m23, m24, m31, m32, m33, m34, m41, m42, m43, m44);
    /// dom_matrix_read_only.cc:216-218.
    fn is2D(&self) -> IDLResult<bool> {
        Ok(self.Matrix()?.is2d.get())
    }
    /// dom_matrix_read_only.cc:220-222.
    fn isIdentity(&self) -> IDLResult<bool> {
        Ok(self.Matrix()?.matrix.borrow().IsIdentity())
    }
    fn translate(&mut self, tx: f64, ty: f64, tz: f64) -> IDLResult<HostObjectRef> {
        self.Derived(|m| m.TranslateSelf(tx, ty, tz))
    }
    /// dom_matrix_read_only.cc:233-244: a missing scaleY is scaleX.
    fn scale(
        &mut self,
        scale_x: f64,
        scale_y: Option<f64>,
        scale_z: f64,
        origin_x: f64,
        origin_y: f64,
        origin_z: f64,
    ) -> IDLResult<HostObjectRef> {
        let scale_y = scale_y.unwrap_or(scale_x);
        self.Derived(|m| m.ScaleSelf(scale_x, scale_y, scale_z, origin_x, origin_y, origin_z))
    }
    /// dom_matrix_read_only.cc:253-255.
    fn scaleNonUniform(&mut self, scale_x: f64, scale_y: f64) -> IDLResult<HostObjectRef> {
        self.Derived(|m| m.ScaleSelf(scale_x, scale_y, 1.0, 0.0, 0.0, 0.0))
    }
    /// dom_matrix_read_only.cc:246-251.
    fn scale3d(&mut self, scale: f64, origin_x: f64, origin_y: f64, origin_z: f64) -> IDLResult<HostObjectRef> {
        self.Derived(|m| m.ScaleSelf(scale, scale, scale, origin_x, origin_y, origin_z))
    }
    /// dom_matrix_read_only.cc:257-267.
    fn rotate(&mut self, rot_x: f64, rot_y: Option<f64>, rot_z: Option<f64>) -> IDLResult<HostObjectRef> {
        self.Derived(|m| m.RotateSelfArguments(rot_x, rot_y, rot_z))
    }
    fn rotateFromVector(&mut self, x: f64, y: f64) -> IDLResult<HostObjectRef> {
        self.Derived(|m| m.RotateFromVectorSelf(x, y))
    }
    fn rotateAxisAngle(&mut self, x: f64, y: f64, z: f64, angle: f64) -> IDLResult<HostObjectRef> {
        self.Derived(|m| m.RotateAxisAngleSelf(x, y, z, angle))
    }
    fn skewX(&mut self, sx: f64) -> IDLResult<HostObjectRef> {
        self.Derived(|m| m.SkewXSelf(sx))
    }
    fn skewY(&mut self, sy: f64) -> IDLResult<HostObjectRef> {
        self.Derived(|m| m.SkewYSelf(sy))
    }
    /// dom_matrix_read_only.cc:224-227.
    fn multiply(&mut self, other: DOMMatrixInit) -> IDLResult<HostObjectRef> {
        let other = FromMatrixInit(other, true)?;
        self.Derived(|m| m.MultiplySelf(&other))
    }
    /// dom_matrix_read_only.cc:288-295.
    fn flipX(&mut self) -> IDLResult<HostObjectRef> {
        self.Derived(|m| {
            m.SetElement(0, 0, -m.m11(), Is2DUpdate::Keep);
            m.SetElement(1, 0, -m.m12(), Is2DUpdate::Keep);
            m.SetElement(2, 0, -m.m13(), Is2DUpdate::IfZero);
            m.SetElement(3, 0, -m.m14(), Is2DUpdate::IfZero);
        })
    }
    /// dom_matrix_read_only.cc:297-304.
    fn flipY(&mut self) -> IDLResult<HostObjectRef> {
        self.Derived(|m| {
            m.SetElement(0, 1, -m.m21(), Is2DUpdate::Keep);
            m.SetElement(1, 1, -m.m22(), Is2DUpdate::Keep);
            m.SetElement(2, 1, -m.m23(), Is2DUpdate::IfZero);
            m.SetElement(3, 1, -m.m24(), Is2DUpdate::IfZero);
        })
    }
    /// dom_matrix_read_only.cc:306-308.
    fn inverse(&mut self) -> IDLResult<HostObjectRef> {
        self.Derived(|m| m.InvertSelf())
    }
    fn transformPoint(&mut self, point: DOMPointInit) -> IDLResult<HostObjectRef> {
        let transformed = self.Matrix()?.TransformPoint(point.x, point.y, point.z, point.w);
        Ok(self
            .wrappers
            .GeometryWrapper(GeometryObject::Point(Rc::new(transformed))))
    }
    /// dom_matrix_read_only.cc:331-335: GetColMajorF.
    fn toFloat32Array(&mut self) -> IDLResult<IDLBufferSource> {
        let elements = self.Matrix()?.Elements();
        let bytes: Vec<u8> = elements
            .iter()
            .flat_map(|value| (*value as f32).to_ne_bytes())
            .collect();
        Ok(Arc::from(bytes))
    }
    /// dom_matrix_read_only.cc:337-341: GetColMajor.
    fn toFloat64Array(&mut self) -> IDLResult<IDLBufferSource> {
        let elements = self.Matrix()?.Elements();
        let bytes: Vec<u8> = elements.iter().flat_map(|value| value.to_ne_bytes()).collect();
        Ok(Arc::from(bytes))
    }
    fn stringifier(&mut self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Matrix()?.Serialize()?))
    }
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        Ok(self.Matrix()?.ToJSON())
    }
}

// cpp: third_party/blink/renderer/core/geometry/dom_matrix.cc and dom_matrix.h
impl DOMMatrixImpl for DOMMatrixBinding<'_> {
    fn Constructor(&mut self, init: Option<HostValue>) -> IDLResult<HostObjectRef> {
        self.Construct(init, true)
    }
    fn fromMatrix(&mut self, other: DOMMatrixInit) -> IDLResult<HostObjectRef> {
        Ok(self.Create(FromMatrixInit(other, true)?))
    }
    fn fromFloat32Array(&mut self, array32: IDLBufferSource) -> IDLResult<HostObjectRef> {
        self.FromFloatArray(Float32Values(&array32), true)
    }
    fn fromFloat64Array(&mut self, array64: IDLBufferSource) -> IDLResult<HostObjectRef> {
        self.FromFloatArray(Float64Values(&array64), true)
    }
    fn a(&self) -> IDLResult<f64> {
        self.Get(DOMMatrixNative::m11)
    }
    fn b(&self) -> IDLResult<f64> {
        self.Get(DOMMatrixNative::m12)
    }
    fn c(&self) -> IDLResult<f64> {
        self.Get(DOMMatrixNative::m21)
    }
    fn d(&self) -> IDLResult<f64> {
        self.Get(DOMMatrixNative::m22)
    }
    fn e(&self) -> IDLResult<f64> {
        self.Get(DOMMatrixNative::m41)
    }
    fn f(&self) -> IDLResult<f64> {
        self.Get(DOMMatrixNative::m42)
    }
    matrix_getters!(m11, m12, m13, m14, m21, m22, m23, m24, m31, m32, m33, m34, m41, m42, m43, m44);
    // dom_matrix.h:43-94.
    fn setA(&mut self, value: f64) -> IDLResult<()> {
        self.Set(0, 0, value, Is2DUpdate::Keep)
    }
    fn setB(&mut self, value: f64) -> IDLResult<()> {
        self.Set(1, 0, value, Is2DUpdate::Keep)
    }
    fn setC(&mut self, value: f64) -> IDLResult<()> {
        self.Set(0, 1, value, Is2DUpdate::Keep)
    }
    fn setD(&mut self, value: f64) -> IDLResult<()> {
        self.Set(1, 1, value, Is2DUpdate::Keep)
    }
    fn setE(&mut self, value: f64) -> IDLResult<()> {
        self.Set(0, 3, value, Is2DUpdate::Keep)
    }
    fn setF(&mut self, value: f64) -> IDLResult<()> {
        self.Set(1, 3, value, Is2DUpdate::Keep)
    }
    fn setM11(&mut self, value: f64) -> IDLResult<()> {
        self.Set(0, 0, value, Is2DUpdate::Keep)
    }
    fn setM12(&mut self, value: f64) -> IDLResult<()> {
        self.Set(1, 0, value, Is2DUpdate::Keep)
    }
    fn setM13(&mut self, value: f64) -> IDLResult<()> {
        self.Set(2, 0, value, Is2DUpdate::IfZero)
    }
    fn setM14(&mut self, value: f64) -> IDLResult<()> {
        self.Set(3, 0, value, Is2DUpdate::IfZero)
    }
    fn setM21(&mut self, value: f64) -> IDLResult<()> {
        self.Set(0, 1, value, Is2DUpdate::Keep)
    }
    fn setM22(&mut self, value: f64) -> IDLResult<()> {
        self.Set(1, 1, value, Is2DUpdate::Keep)
    }
    fn setM23(&mut self, value: f64) -> IDLResult<()> {
        self.Set(2, 1, value, Is2DUpdate::IfZero)
    }
    fn setM24(&mut self, value: f64) -> IDLResult<()> {
        self.Set(3, 1, value, Is2DUpdate::IfZero)
    }
    fn setM31(&mut self, value: f64) -> IDLResult<()> {
        self.Set(0, 2, value, Is2DUpdate::IfZero)
    }
    fn setM32(&mut self, value: f64) -> IDLResult<()> {
        self.Set(1, 2, value, Is2DUpdate::IfZero)
    }
    fn setM33(&mut self, value: f64) -> IDLResult<()> {
        self.Set(2, 2, value, Is2DUpdate::IfOne)
    }
    fn setM34(&mut self, value: f64) -> IDLResult<()> {
        self.Set(3, 2, value, Is2DUpdate::IfZero)
    }
    fn setM41(&mut self, value: f64) -> IDLResult<()> {
        self.Set(0, 3, value, Is2DUpdate::Keep)
    }
    fn setM42(&mut self, value: f64) -> IDLResult<()> {
        self.Set(1, 3, value, Is2DUpdate::Keep)
    }
    fn setM43(&mut self, value: f64) -> IDLResult<()> {
        self.Set(2, 3, value, Is2DUpdate::IfZero)
    }
    fn setM44(&mut self, value: f64) -> IDLResult<()> {
        self.Set(3, 3, value, Is2DUpdate::IfOne)
    }
    /// dom_matrix.cc:115-123.
    fn multiplySelf(&mut self, other: DOMMatrixInit) -> IDLResult<HostObjectRef> {
        let other = FromMatrixInit(other, true)?;
        self.InPlace(|m| m.MultiplySelf(&other))
    }
    /// dom_matrix.cc:132-145.
    fn preMultiplySelf(&mut self, other: DOMMatrixInit) -> IDLResult<HostObjectRef> {
        let other = FromMatrixInit(other, true)?;
        self.InPlace(|m| m.PreMultiplySelf(&other))
    }
    fn translateSelf(&mut self, tx: f64, ty: f64, tz: f64) -> IDLResult<HostObjectRef> {
        self.InPlace(|m| m.TranslateSelf(tx, ty, tz))
    }
    /// dom_matrix.cc:159-185: a missing scaleY is scaleX.
    fn scaleSelf(
        &mut self,
        scale_x: f64,
        scale_y: Option<f64>,
        scale_z: f64,
        origin_x: f64,
        origin_y: f64,
        origin_z: f64,
    ) -> IDLResult<HostObjectRef> {
        let scale_y = scale_y.unwrap_or(scale_x);
        self.InPlace(|m| m.ScaleSelf(scale_x, scale_y, scale_z, origin_x, origin_y, origin_z))
    }
    /// dom_matrix.cc:187-192.
    fn scale3dSelf(&mut self, scale: f64, origin_x: f64, origin_y: f64, origin_z: f64) -> IDLResult<HostObjectRef> {
        self.InPlace(|m| m.ScaleSelf(scale, scale, scale, origin_x, origin_y, origin_z))
    }
    fn rotateSelf(&mut self, rot_x: f64, rot_y: Option<f64>, rot_z: Option<f64>) -> IDLResult<HostObjectRef> {
        self.InPlace(|m| m.RotateSelfArguments(rot_x, rot_y, rot_z))
    }
    fn rotateFromVectorSelf(&mut self, x: f64, y: f64) -> IDLResult<HostObjectRef> {
        self.InPlace(|m| m.RotateFromVectorSelf(x, y))
    }
    fn rotateAxisAngleSelf(&mut self, x: f64, y: f64, z: f64, angle: f64) -> IDLResult<HostObjectRef> {
        self.InPlace(|m| m.RotateAxisAngleSelf(x, y, z, angle))
    }
    fn skewXSelf(&mut self, sx: f64) -> IDLResult<HostObjectRef> {
        self.InPlace(|m| m.SkewXSelf(sx))
    }
    fn skewYSelf(&mut self, sy: f64) -> IDLResult<HostObjectRef> {
        self.InPlace(|m| m.SkewYSelf(sy))
    }
    fn invertSelf(&mut self) -> IDLResult<HostObjectRef> {
        self.InPlace(|m| m.InvertSelf())
    }
    /// dom_matrix.cc:259-264.
    fn setMatrixValue(&mut self, transform_list: DOMString) -> IDLResult<HostObjectRef> {
        let matrix = self.Matrix()?.clone();
        matrix.SetMatrixValueFromString(&transform_list.ToText())?;
        Ok(self.Wrap(matrix))
    }
}

/// Dispatch `member` of DOMMatrixReadOnly or DOMMatrix (`interface`) on
/// `matrix` (`None` for a constructor or static operation).
pub fn DispatchDOMMatrixFamily(
    interface: &str,
    matrix: Option<Rc<DOMMatrixNative>>,
    wrappers: &dyn GeometryWrappers,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    use crate::idl::{DispatchDOMMatrix, DispatchDOMMatrixReadOnly};
    let mut binding = DOMMatrixBinding { matrix, wrappers };
    if interface == "DOMMatrix" {
        DispatchDOMMatrix(&mut binding, operation, member, arguments)
    } else {
        DispatchDOMMatrixReadOnly(&mut binding, operation, member, arguments)
    }
}
