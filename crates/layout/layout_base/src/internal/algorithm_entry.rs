#![allow(non_snake_case)]

use crate::layout_result::LayoutResult;

use super::layout_algorithm::LayoutAlgorithmParams;
use super::layout_input_node::MinMaxSizesFloatInput;
use super::min_max_sizes::MinMaxSizesResult;

// C++ templates construct a fresh algorithm for each entry call. Implementing
// this trait supplies the three operations that the templates require.
// cpp: layoutng/internal/algorithm_entry.h:5-7
// Kept: C++ template parameter of RunAlgorithm/MeasureAlgorithm
// (algorithm_entry.h); one impl per algorithm in the Layout algorithm packages.
pub trait LayoutAlgorithmImplementation: Sized {
    /// Stable package-qualified trace names keep profiles attributable after
    /// monomorphization and make layout and intrinsic measurement separable.
    const LAYOUT_TRACE_NAME: &'static str;
    const MEASURE_TRACE_NAME: &'static str;
    const ROOT_TRACE_NAME: Option<&'static str> = None;

    fn new(params: &LayoutAlgorithmParams) -> Self;
    fn layout(&mut self) -> *const LayoutResult;
    fn compute_min_max_sizes(&mut self, input: &MinMaxSizesFloatInput) -> MinMaxSizesResult;
}

// cpp: layoutng/internal/algorithm_entry.h:8-20
#[inline(never)]
pub fn RunAlgorithm<A: LayoutAlgorithmImplementation>(
    params: &LayoutAlgorithmParams,
) -> *const LayoutResult {
    let _trace = browser_tracing::span("layout", A::LAYOUT_TRACE_NAME);
    A::new(params).layout()
}

#[inline(never)]
pub fn MeasureAlgorithm<A: LayoutAlgorithmImplementation>(
    params: &LayoutAlgorithmParams,
    input: &MinMaxSizesFloatInput,
) -> MinMaxSizesResult {
    let _trace = browser_tracing::span("layout", A::MEASURE_TRACE_NAME);
    A::new(params).compute_min_max_sizes(input)
}

// Both layout algorithms and object services report their owning package.
pub(super) fn IsLayoutPerformanceOwner(package: &str) -> bool {
    package.starts_with("layout_algo_")
        || matches!(package, "fieldset_layout" | "form_controls" | "list_markers" | "float_placement" | "shape_outside" | "out_of_flow" | "simplified_oof" | "inline_layout" | "inline_formatting" | "line_layout" | "block_layout" | "block_flow" | "multicol_layout" | "column_content" | "paged_layout" | "page_container" | "page_area" | "fragment_repeater" | "flex_layout" | "grid_layout" | "grid_lanes_layout" | "mathml_layout" | "replaced_layout" | "table_layout" | "table_row" | "table_section")
}

// cpp: layoutng/internal/algorithm_entry.h:22-27
pub(super) fn AssertPackageTraceName(package: &str, name: &str) {
    assert!(
        IsLayoutPerformanceOwner(package)
            && name
                .strip_prefix(package)
                .is_some_and(|suffix| suffix.starts_with('.')),
        "source layout trace name {name:?} must be owned by package {package:?}"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    struct RootedAlgorithm;

    impl LayoutAlgorithmImplementation for RootedAlgorithm {
        const LAYOUT_TRACE_NAME: &'static str = "layout_algo_test.Layout";
        const MEASURE_TRACE_NAME: &'static str = "layout_algo_test.Measure";
        const ROOT_TRACE_NAME: Option<&'static str> = Some("layout_algo_test.RootLayout");

        fn new(_: &LayoutAlgorithmParams) -> Self {
            Self
        }

        fn layout(&mut self) -> *const LayoutResult {
            std::ptr::null()
        }

        fn compute_min_max_sizes(&mut self, _: &MinMaxSizesFloatInput) -> MinMaxSizesResult {
            unreachable!()
        }
    }

    #[test]
    fn package_qualified_trace_name_is_accepted() {
        AssertPackageTraceName("layout_algo_test", RootedAlgorithm::LAYOUT_TRACE_NAME);
        AssertPackageTraceName("layout_algo_test", RootedAlgorithm::MEASURE_TRACE_NAME);
    }

    #[test]
    fn optional_root_trace_is_registered_by_the_algorithm_package() {
        let root = RootedAlgorithm::ROOT_TRACE_NAME;
        super::super::layout_algorithm_set::validate_performance_owner(
            "test", "layout_algo_test", root,
        );
        let recording = browser_tracing::start(Default::default()).unwrap();
        drop(browser_tracing::span(
            "layout",
            root.expect("root trace"),
        ));
        browser_tracing::stop().unwrap();
        let snapshot = browser_tracing::snapshot(Some(recording)).unwrap();
        assert!(snapshot
            .spans
            .iter()
            .any(|trace| trace.name == "layout_algo_test.RootLayout"));
    }

    #[test]
    #[should_panic(expected = "must be owned by package")]
    fn generic_trace_name_is_rejected() {
        AssertPackageTraceName("grid_layout", "LayoutEngine.Layout");
    }

    #[test]
    #[should_panic(expected = "must be owned by package")]
    fn wrong_algorithm_package_is_rejected() {
        AssertPackageTraceName("layout_algo_test", "layout_algo_other_test.Layout");
    }
}
