//! Operations on URL strings borrowed from a document or parser context.
#![allow(non_snake_case)]

pub trait IURLProvider {
    fn Resolve(&self, base: Option<&str>, value: &str) -> Option<String>;
    fn StrippedReferrer(&self, value: &str) -> Option<String>;
    fn EqualIgnoringFragment(&self, a: &str, b: &str) -> bool;
}
