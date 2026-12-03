#![allow(non_snake_case)]

use std::cell::Cell;
use std::marker::PhantomData;
use std::rc::Rc;

use crate::internal::layout_input::PaintImage;

// cpp: layoutng/internal/shapes/shape_image_services.h:16-20
// cpp: layoutng/internal/boundary/layout_boundary.cc:113-134
// The only ShapeImageResolver is the Layout environment's, so the class is
// concrete. It validates bitmap inputs at the algorithm boundary, keeping
// shape-image failures and lookup samples under `layout_algo_float`.
pub struct ShapeImageResolver {
    images_: Vec<PaintImage>,
}

impl ShapeImageResolver {
    pub(crate) fn new(images: &[PaintImage]) -> Self {
        // The C++ environment borrows ConstraintSpace::images. Owning the
        // immutable snapshot gives the Rust TLS resolver a stable allocation.
        Self {
            images_: images.to_vec(),
        }
    }

    pub fn Resolve(&self, resource_id: u64) -> *const PaintImage {
        let Some(image) = self.images_.iter().find(|image| image.id == resource_id) else {
            return std::ptr::null();
        };
        let expected_pixels = (image.width as usize)
            .checked_mul(image.height as usize)
            .and_then(|pixels| pixels.checked_mul(4));
        if image.width == 0
            || image.height == 0
            || !image.resolution_scale.is_finite()
            || image.resolution_scale <= 0.0
            || image
                .BitmapPixels()
                .is_some_and(|pixels| expected_pixels != Some(pixels.len()))
        {
            panic!("shape image requires dimensions, scale and RGBA pixels");
        }
        image as *const PaintImage
    }
}

pub type ResolverPtr = *const ShapeImageResolver;

// cpp: layoutng/internal/boundary/shape_image_resolver_scope.cc:7-9
thread_local! {
    static CURRENT_SHAPE_IMAGE_RESOLVER: Cell<Option<ResolverPtr>> = const { Cell::new(None) };
}

// cpp: layoutng/internal/shapes/shape_image_services.h:22-32
pub struct ShapeImageResolverScope<'a> {
    previous_: Option<ResolverPtr>,
    _resolver: PhantomData<&'a ShapeImageResolver>,
    _thread_bound: PhantomData<Rc<()>>,
}

impl<'a> ShapeImageResolverScope<'a> {
    // cpp: layoutng/internal/shapes/shape_image_services.h:24-24
    // cpp: layoutng/internal/boundary/shape_image_resolver_scope.cc:11-15
    pub fn new(resolver: &'a ShapeImageResolver) -> Self {
        // The TLS slot stores a raw pointer while this scope is alive; no
        // safe dereference escapes it.
        let pointer: ResolverPtr = resolver;
        let previous_ = CURRENT_SHAPE_IMAGE_RESOLVER.with(|current| {
            let previous = current.get();
            current.set(Some(pointer));
            previous
        });
        Self {
            previous_,
            _resolver: PhantomData,
            _thread_bound: PhantomData,
        }
    }

    // Rust-only boundary helper for a resolver owned by a stable box in the
    // layout environment. The caller must drop this scope before the box.
    pub(crate) unsafe fn new_from_raw(
        resolver: *const ShapeImageResolver,
    ) -> ShapeImageResolverScope<'static> {
        assert!(!resolver.is_null(), "source shape image resolver");
        let previous_ = CURRENT_SHAPE_IMAGE_RESOLVER.with(|current| {
            let previous = current.get();
            current.set(Some(resolver));
            previous
        });
        ShapeImageResolverScope {
            previous_,
            _resolver: PhantomData,
            _thread_bound: PhantomData,
        }
    }
}

// cpp: layoutng/internal/shapes/shape_image_services.h:25-25
// cpp: layoutng/internal/boundary/shape_image_resolver_scope.cc:17-19
impl Drop for ShapeImageResolverScope<'_> {
    fn drop(&mut self) {
        CURRENT_SHAPE_IMAGE_RESOLVER.with(|current| current.set(self.previous_));
    }
}

// cpp: layoutng/internal/shapes/shape_image_services.h:34-34
// cpp: layoutng/internal/boundary/shape_image_resolver_scope.cc:21-23
pub fn CurrentShapeImageResolver() -> Option<ResolverPtr> {
    CURRENT_SHAPE_IMAGE_RESOLVER.with(Cell::get)
}

// cpp: layoutng/internal/shapes/shape_image_services.h:35-35
// CurrentShapeImage() is defined in layoutng_float/shape_image_services.cc and
// only the float package calls it: `layout_algo_float::shape_image_services`.
