use crate::{
    css_value::{CSSValueTreeScope, TreeScope, ValueRef},
};
pub use layout_style::css::css_math_function_value::*;
impl CSSValueTreeScope for CSSMathFunctionValue {
    fn PopulateWithTreeScope(&self, _: Option<&TreeScope>) -> ValueRef {
        unreachable!("basic math expressions are already scoped")
    }
}
