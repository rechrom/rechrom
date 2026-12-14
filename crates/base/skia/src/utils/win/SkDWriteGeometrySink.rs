//! Translation of src/utils/win/SkDWriteGeometrySink.h and
//! SkDWriteGeometrySink.cpp (Skia cacf77bdba7b): the IDWriteGeometrySink
//! (d2d1.h ID2D1SimplifiedGeometrySink) that converts DirectWrite glyph
//! outlines into an SkPathBuilder.
#![cfg(windows)]

use super::SkDWrite::{
    D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END,
    D2D1_FILL_MODE, D2D1_FILL_MODE_ALTERNATE, D2D1_FILL_MODE_WINDING, D2D1_PATH_SEGMENT,
    D2D1_PATH_SEGMENT_FORCE_ROUND_LINE_JOIN, D2D1_PATH_SEGMENT_NONE, D2D1_POINT_2F,
    IDWriteGeometrySink,
};
use super::SkTScopedComPtr::{
    ComInterface, SkTScopedComPtr, E_INVALIDARG, E_NOINTERFACE, GUID, HRESULT, IID_IUnknown, S_OK,
};
use crate::include::core::SkPathTypes::SkPathFillType;
use crate::src::core::SkPathBuilder::SkPathBuilder;
use core::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};

#[repr(C)]
struct Vtbl {
    QueryInterface:
        unsafe extern "system" fn(*mut SkDWriteGeometrySink, *const GUID, *mut *mut c_void) -> HRESULT,
    AddRef: unsafe extern "system" fn(*mut SkDWriteGeometrySink) -> u32,
    Release: unsafe extern "system" fn(*mut SkDWriteGeometrySink) -> u32,
    SetFillMode: unsafe extern "system" fn(*mut SkDWriteGeometrySink, D2D1_FILL_MODE),
    SetSegmentFlags: unsafe extern "system" fn(*mut SkDWriteGeometrySink, D2D1_PATH_SEGMENT),
    BeginFigure:
        unsafe extern "system" fn(*mut SkDWriteGeometrySink, D2D1_POINT_2F, D2D1_FIGURE_BEGIN),
    AddLines: unsafe extern "system" fn(*mut SkDWriteGeometrySink, *const D2D1_POINT_2F, u32),
    AddBeziers:
        unsafe extern "system" fn(*mut SkDWriteGeometrySink, *const D2D1_BEZIER_SEGMENT, u32),
    EndFigure: unsafe extern "system" fn(*mut SkDWriteGeometrySink, D2D1_FIGURE_END),
    Close: unsafe extern "system" fn(*mut SkDWriteGeometrySink) -> HRESULT,
}

static VTBL: Vtbl = Vtbl {
    QueryInterface: SkDWriteGeometrySink::QueryInterface,
    AddRef: SkDWriteGeometrySink::AddRef,
    Release: SkDWriteGeometrySink::Release,
    SetFillMode: SkDWriteGeometrySink::SetFillMode,
    SetSegmentFlags: SkDWriteGeometrySink::SetSegmentFlags,
    BeginFigure: SkDWriteGeometrySink::BeginFigure,
    AddLines: SkDWriteGeometrySink::AddLines,
    AddBeziers: SkDWriteGeometrySink::AddBeziers,
    EndFigure: SkDWriteGeometrySink::EndFigure,
    Close: SkDWriteGeometrySink::Close,
};

// Source: src/utils/win/SkDWriteGeometrySink.h:19-44
#[repr(C)]
pub struct SkDWriteGeometrySink {
    vtbl: *const Vtbl,
    fRefCount: AtomicU32,
    // The borrowed builder outlives the sink's use (the caller keeps it on
    // its stack across GetGlyphRunOutline, as the source does).
    fBuilder: *mut SkPathBuilder,
    fStarted: bool,
    fCurrent: D2D1_POINT_2F,
}

impl SkDWriteGeometrySink {
    // Source: SkDWriteGeometrySink.h:28-31 goingTo / currentIsNot.
    fn goingTo(&mut self, pt: D2D1_POINT_2F) {
        if !self.fStarted {
            self.fStarted = true;
            unsafe { (*self.fBuilder).moveToXY(self.fCurrent.x, self.fCurrent.y) };
        }
        self.fCurrent = pt;
    }
    fn currentIsNot(&self, pt: &D2D1_POINT_2F) -> bool {
        self.fCurrent.x != pt.x || self.fCurrent.y != pt.y
    }

    // Source: SkDWriteGeometrySink.cpp:150-153 Create. The returned owner
    // holds the initial reference.
    pub fn Create(builder: &mut SkPathBuilder) -> SkTScopedComPtr<IDWriteGeometrySink> {
        let sink = Box::new(Self {
            vtbl: &VTBL,
            fRefCount: AtomicU32::new(1),
            fBuilder: builder,
            fStarted: false,
            fCurrent: D2D1_POINT_2F { x: 0.0, y: 0.0 },
        });
        unsafe { SkTScopedComPtr::from_raw(Box::into_raw(sink).cast()) }
    }

    // Source: SkDWriteGeometrySink.cpp:24-36
    unsafe extern "system" fn QueryInterface(
        this: *mut Self,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> HRESULT {
        unsafe {
            if object.is_null() {
                return E_INVALIDARG;
            }
            if *iid == IID_IUnknown || *iid == IDWriteGeometrySink::IID {
                *object = this.cast();
                Self::AddRef(this);
                S_OK
            } else {
                *object = core::ptr::null_mut();
                E_NOINTERFACE
            }
        }
    }
    // Source: SkDWriteGeometrySink.cpp:38-48
    unsafe extern "system" fn AddRef(this: *mut Self) -> u32 {
        unsafe { (*this).fRefCount.fetch_add(1, Ordering::AcqRel) + 1 }
    }
    unsafe extern "system" fn Release(this: *mut Self) -> u32 {
        unsafe {
            let res = (*this).fRefCount.fetch_sub(1, Ordering::AcqRel) - 1;
            if res == 0 {
                drop(Box::from_raw(this));
            }
            res
        }
    }
    // Source: SkDWriteGeometrySink.cpp:50-62
    unsafe extern "system" fn SetFillMode(this: *mut Self, fill_mode: D2D1_FILL_MODE) {
        unsafe {
            match fill_mode {
                D2D1_FILL_MODE_ALTERNATE => {
                    (*(*this).fBuilder).setFillType(SkPathFillType::kEvenOdd);
                }
                D2D1_FILL_MODE_WINDING => {
                    (*(*this).fBuilder).setFillType(SkPathFillType::kWinding);
                }
                _ => debug_assert!(false, "Unknown D2D1_FILL_MODE."),
            }
        }
    }
    // Source: SkDWriteGeometrySink.cpp:64-68
    unsafe extern "system" fn SetSegmentFlags(_this: *mut Self, vertex_flags: D2D1_PATH_SEGMENT) {
        if vertex_flags == D2D1_PATH_SEGMENT_NONE
            || vertex_flags == D2D1_PATH_SEGMENT_FORCE_ROUND_LINE_JOIN
        {
            debug_assert!(false, "Invalid D2D1_PATH_SEGMENT value.");
        }
    }
    // Source: SkDWriteGeometrySink.cpp:70-76
    unsafe extern "system" fn BeginFigure(
        this: *mut Self,
        start_point: D2D1_POINT_2F,
        figure_begin: D2D1_FIGURE_BEGIN,
    ) {
        if figure_begin == D2D1_FIGURE_BEGIN_HOLLOW {
            debug_assert!(false, "Invalid D2D1_FIGURE_BEGIN value.");
        }
        unsafe {
            (*this).fStarted = false;
            (*this).fCurrent = start_point;
        }
    }
    // Source: SkDWriteGeometrySink.cpp:78-85
    unsafe extern "system" fn AddLines(this: *mut Self, points: *const D2D1_POINT_2F, count: u32) {
        if points.is_null() || count == 0 {
            return;
        }
        unsafe {
            let this = &mut *this;
            for point in core::slice::from_raw_parts(points, count as usize) {
                if this.currentIsNot(point) {
                    this.goingTo(*point);
                    (*this.fBuilder).lineToXY(point.x, point.y);
                }
            }
        }
    }
    // Source: SkDWriteGeometrySink.cpp:116-138
    unsafe extern "system" fn AddBeziers(
        this: *mut Self,
        beziers: *const D2D1_BEZIER_SEGMENT,
        count: u32,
    ) {
        if beziers.is_null() || count == 0 {
            return;
        }
        unsafe {
            let this = &mut *this;
            for bezier in core::slice::from_raw_parts(beziers, count as usize) {
                if this.currentIsNot(&bezier.point1)
                    || this.currentIsNot(&bezier.point2)
                    || this.currentIsNot(&bezier.point3)
                {
                    let cubic: Cubic = [
                        this.fCurrent,
                        bezier.point1,
                        bezier.point2,
                        bezier.point3,
                    ];
                    this.goingTo(bezier.point3);
                    if let Some(quadratic_p1) = check_quadratic(&cubic) {
                        (*this.fBuilder).quadToXY(
                            quadratic_p1.x,
                            quadratic_p1.y,
                            bezier.point3.x,
                            bezier.point3.y,
                        );
                    } else {
                        (*this.fBuilder).cubicToXY(
                            bezier.point1.x,
                            bezier.point1.y,
                            bezier.point2.x,
                            bezier.point2.y,
                            bezier.point3.x,
                            bezier.point3.y,
                        );
                    }
                }
            }
        }
    }
    // Source: SkDWriteGeometrySink.cpp:140-144
    unsafe extern "system" fn EndFigure(this: *mut Self, _figure_end: D2D1_FIGURE_END) {
        unsafe {
            if (*this).fStarted {
                (*(*this).fBuilder).close();
            }
        }
    }
    // Source: SkDWriteGeometrySink.cpp:146-148
    unsafe extern "system" fn Close(_this: *mut Self) -> HRESULT {
        S_OK
    }
}

// Source: SkDWriteGeometrySink.cpp:87-90
fn approximately_equal(a: f32, b: f32) -> bool {
    use crate::src::utils::SkFloatUtils::SkFloatingPointF32;
    SkFloatingPointF32::<10>::new(a).AlmostEquals(&SkFloatingPointF32::<10>::new(b))
}

// Source: SkDWriteGeometrySink.cpp:92-95
type Cubic = [D2D1_POINT_2F; 4];

// Source: SkDWriteGeometrySink.cpp:97-114
fn check_quadratic(cubic: &Cubic) -> Option<D2D1_POINT_2F> {
    let dx10 = cubic[1].x - cubic[0].x;
    let dx23 = cubic[2].x - cubic[3].x;
    let mid_x = cubic[0].x + dx10 * 3.0 / 2.0;
    //NOTE: !approximately_equal(midX - cubic[3].x, dx23 * 3 / 2)
    //does not work as subnormals get in between the left side and 0.
    if !approximately_equal(mid_x, (dx23 * 3.0 / 2.0) + cubic[3].x) {
        return None;
    }
    let dy10 = cubic[1].y - cubic[0].y;
    let dy23 = cubic[2].y - cubic[3].y;
    let mid_y = cubic[0].y + dy10 * 3.0 / 2.0;
    if !approximately_equal(mid_y, (dy23 * 3.0 / 2.0) + cubic[3].y) {
        return None;
    }
    Some(D2D1_POINT_2F { x: mid_x, y: mid_y })
}
