//! Borrowed RFC 8941 input shared by DocumentPolicy and PermissionsPolicy.
//! Keep Chromium's sfv parser and leniency. No policy is applied until it
//! accepts the entire field, including ignored parameters and unknown keys.
use sfv::{
    visitor::{DictionaryVisitor, EntryVisitor, InnerListVisitor, ItemVisitor, ParameterVisitor},
    BareItemFromInput as Value, KeyRef,
};
use std::{collections::HashMap, convert::Infallible};

pub(super) fn parse(bytes: &[u8]) -> Result<Vec<(&KeyRef, Member<'_>)>, sfv::Error> {
    sfv::Parser::new(bytes)
        .with_version(sfv::Version::Rfc8941)
        .with_lenient_mode(true)
        .parse_dictionary_with_visitor(Fields::new())
}

// RFC 8941 sections 4.2.2 and 4.2.3.2. A repeated key replaces the
// entire value at its first position. Diagnostic order is observable.
struct Fields<'a, T> {
    positions: HashMap<&'a KeyRef, usize>,
    entries: Vec<(&'a KeyRef, T)>,
}

impl<'a, T> Fields<'a, T> {
    fn new() -> Self {
        Self {
            positions: HashMap::new(),
            entries: Vec::new(),
        }
    }

    fn put(&mut self, key: &'a KeyRef, value: T) -> &mut T {
        let index = *self.positions.entry(key).or_insert(self.entries.len());
        if index == self.entries.len() {
            self.entries.push((key, value));
        } else {
            self.entries[index].1 = value;
        }
        &mut self.entries[index].1
    }
}

pub(super) struct Member<'a> {
    pub value: MemberValue<'a>,
    params: Fields<'a, Value<'a>>,
}

impl<'a> Member<'a> {
    pub fn params(self) -> impl Iterator<Item = (&'a KeyRef, Value<'a>)> {
        self.params.entries.into_iter()
    }
}

pub(super) enum MemberValue<'a> {
    Item(Value<'a>),
    List(Vec<ListItem<'a>>),
}

pub(super) struct ListItem<'a> {
    pub value: Value<'a>,
    pub has_params: bool,
}

impl<'a> DictionaryVisitor<'a> for Fields<'a, Member<'a>> {
    type Out = Vec<(&'a KeyRef, Member<'a>)>;
    type Error = Infallible;

    fn entry(&mut self, key: &'a KeyRef) -> Result<impl EntryVisitor<'a>, Infallible> {
        Ok(self.put(
            key,
            Member {
                value: MemberValue::List(Vec::new()),
                params: Fields::new(),
            },
        ))
    }
    fn finish(self) -> Result<Self::Out, Infallible> {
        Ok(self.entries)
    }
}

impl<'a> EntryVisitor<'a> for &mut Member<'a> {
    type Error = Infallible;

    fn item(self) -> Result<impl ItemVisitor<'a>, Infallible> {
        Ok(self)
    }
    fn inner_list(self) -> Result<impl InnerListVisitor<'a>, Infallible> {
        Ok(self)
    }
}

impl<'a> ItemVisitor<'a> for &mut Member<'a> {
    type Out = ();
    type Error = Infallible;

    fn bare_item(
        self,
        value: Value<'a>,
    ) -> Result<impl ParameterVisitor<'a, Out = ()>, Infallible> {
        self.value = MemberValue::Item(value);
        Ok(&mut self.params)
    }
}

impl<'a> InnerListVisitor<'a> for &mut Member<'a> {
    type Error = Infallible;

    fn item(&mut self) -> Result<impl ItemVisitor<'a>, Infallible> {
        let MemberValue::List(items) = &mut self.value else {
            unreachable!()
        };
        Ok(NextItem(items))
    }
    fn finish(self) -> Result<impl ParameterVisitor<'a>, Infallible> {
        Ok(&mut self.params)
    }
}

impl<'a> ParameterVisitor<'a> for &mut Fields<'a, Value<'a>> {
    type Out = ();
    type Error = Infallible;

    fn parameter(&mut self, key: &'a KeyRef, value: Value<'a>) -> Result<(), Infallible> {
        self.put(key, value);
        Ok(())
    }
    fn finish(self) -> Result<(), Infallible> {
        Ok(())
    }
}

// Inner-item parameters only cause a warning. Validate all of them but
// retain one bit, without building a dictionary for each origin.
struct NextItem<'v, 'a>(&'v mut Vec<ListItem<'a>>);
impl<'a> ItemVisitor<'a> for NextItem<'_, 'a> {
    type Out = ();
    type Error = Infallible;

    fn bare_item(
        self,
        value: Value<'a>,
    ) -> Result<impl ParameterVisitor<'a, Out = ()>, Infallible> {
        self.0.push(ListItem {
            value,
            has_params: false,
        });
        Ok(self.0.last_mut().unwrap())
    }
}
impl<'a> ParameterVisitor<'a> for &mut ListItem<'a> {
    type Out = ();
    type Error = Infallible;

    fn parameter(&mut self, _: &'a KeyRef, _: Value<'a>) -> Result<(), Infallible> {
        self.has_params = true;
        Ok(())
    }
    fn finish(self) -> Result<(), Infallible> {
        Ok(())
    }
}
