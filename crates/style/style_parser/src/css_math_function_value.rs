use crate::{
    css_value::CSSValueTreeScope,
    production_css_value::Value,
};
pub use layout_style::css::css_math_function_value::*;
impl CSSValueTreeScope for CSSMathFunctionValue {
    fn PopulateWithTreeScope<'a>(&'a self, _: Option<&'a ()>) -> &'a Value {
        unreachable!("basic math expressions are already scoped")
    }
}
