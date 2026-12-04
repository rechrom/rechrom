#![allow(non_snake_case, non_camel_case_types)]

use style_values::css_property_id::CSSPropertyID;

use crate::anchor_evaluator_impl::AnchorEvaluatorImpl;

// cpp: layoutng_out_of_flow/anchor_evaluator.h:55-67
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AnchorEvaluatorMode {
    #[default]
    kNone,
    kLeft,
    kRight,
    kTop,
    kBottom,
    kWidth,
    kHeight,
}

// cpp: layoutng_out_of_flow/anchor_evaluator.h:26-30,69-101
// The source AnchorEvaluator is a virtual base whose only layout subclass is
// AnchorEvaluatorImpl; Style holds no evaluator in this pipeline, so the
// members live on AnchorEvaluatorImpl and the scope names it directly. The
// mode stays in an interior-mutable cell so AnchorScope can restore it while
// callers keep the evaluator reference.

// cpp: layoutng_out_of_flow/anchor_evaluator.h:103-160
pub struct AnchorScope<'a> {
    target_: Option<&'a mut AnchorEvaluatorImpl>,
    original_: AnchorEvaluatorMode,
}

impl<'a> AnchorScope<'a> {
    // cpp: layoutng_out_of_flow/anchor_evaluator.h:115-121
    pub fn new(
        mode: AnchorEvaluatorMode,
        mut anchor_evaluator: Option<&'a mut AnchorEvaluatorImpl>,
    ) -> Self {
        let original_ = anchor_evaluator
            .as_ref()
            .map_or(AnchorEvaluatorMode::kNone, |evaluator| evaluator.GetMode());
        if let Some(evaluator) = anchor_evaluator.as_mut() {
            evaluator.ModeCell().set(mode);
        }
        Self {
            target_: anchor_evaluator,
            original_,
        }
    }

    // cpp: layoutng_out_of_flow/anchor_evaluator.h:122-123
    pub fn FromProperty(
        property: CSSPropertyID,
        anchor_evaluator: Option<&'a mut AnchorEvaluatorImpl>,
    ) -> Self {
        Self::new(Self::PropertyMode(property), anchor_evaluator)
    }

    // The scope owns the mutable borrow while active, and restores the mode
    // when it is dropped after the query.
    pub fn Evaluator(&mut self) -> Option<&mut AnchorEvaluatorImpl> {
        self.target_.as_deref_mut()
    }

    // cpp: layoutng_out_of_flow/anchor_evaluator.h:130-156
    fn PropertyMode(property: CSSPropertyID) -> AnchorEvaluatorMode {
        match property {
            CSSPropertyID::kTop => AnchorEvaluatorMode::kTop,
            CSSPropertyID::kRight => AnchorEvaluatorMode::kRight,
            CSSPropertyID::kBottom => AnchorEvaluatorMode::kBottom,
            CSSPropertyID::kLeft => AnchorEvaluatorMode::kLeft,
            CSSPropertyID::kWidth
            | CSSPropertyID::kMinWidth
            | CSSPropertyID::kMaxWidth
            | CSSPropertyID::kMarginLeft
            | CSSPropertyID::kMarginRight => AnchorEvaluatorMode::kWidth,
            CSSPropertyID::kHeight
            | CSSPropertyID::kMinHeight
            | CSSPropertyID::kMaxHeight
            | CSSPropertyID::kMarginTop
            | CSSPropertyID::kMarginBottom => AnchorEvaluatorMode::kHeight,
            _ => AnchorEvaluatorMode::kNone,
        }
    }
}

// cpp: layoutng_out_of_flow/anchor_evaluator.h:124-128
impl Drop for AnchorScope<'_> {
    fn drop(&mut self) {
        if let Some(evaluator) = self.target_.as_mut() {
            evaluator.ModeCell().set(self.original_);
        }
    }
}
