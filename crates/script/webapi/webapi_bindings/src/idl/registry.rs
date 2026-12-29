//! The interface registration table (Blink WrapperTypeInfo +
//! IDLMemberInstaller tables, platform/bindings/wrapper_type_info.h and
//! idl_member_installer.h). `webidl_codegen` emits one static
//! `IDLInterfaceEntry` per interface; the facade registers each area's
//! entries and looks members up along the inheritance chain.

// Consulted by name on every generated host call (Declaring, Interface):
// WTF-style string hashing (foundation::identity_hash), as Blink's
// AtomicString-keyed tables, not a keyed SipHash.
use foundation::TrustedIdentityHashMap as HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IDLConstantValue {
    Integer(i64),
    Float(f64),
    Boolean(bool),
    Null,
}

/// Special operation keywords on a named operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IDLSpecial {
    IndexedGetter,
    NamedGetter,
    IndexedSetter,
    NamedSetter,
    NamedDeleter,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IDLMemberKind {
    Attribute {
        readonly: bool,
        /// [LegacyLenientThis]
        lenient_this: bool,
        /// [Replaceable]
        replaceable: bool,
        /// [PutForwards=member]
        put_forwards: Option<&'static str>,
    },
    /// `length` is the number of required arguments of the shortest
    /// overload (Web IDL "length" of the function object).
    Operation { length: u32 },
    Constructor { length: u32 },
    Constant(IDLConstantValue),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IDLMemberEntry {
    pub name: &'static str,
    /// The member's key in its interface's generated `Dispatch<Name>`: its
    /// name, or `static <name>` for a static operation sharing its
    /// identifier with a regular one (Response.json and Body's json()).
    pub dispatch_name: &'static str,
    pub kind: IDLMemberKind,
    pub is_static: bool,
    /// [CEReactions]
    pub ce_reactions: bool,
    /// [RaisesException]
    pub raises_exception: bool,
    /// [LegacyUnforgeable]
    pub unforgeable: bool,
    pub special: Option<IDLSpecial>,
    /// `stringifier` on this attribute or operation.
    pub stringifier: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IDLIterable {
    Value,
    Pair,
}

#[derive(Debug)]
pub struct IDLInterfaceEntry {
    pub name: &'static str,
    pub inherits: Option<&'static str>,
    /// Mixins named by `includes` statements. Mixins whose IDL is in the
    /// same idl/ directory are already merged into `members`; the others
    /// are still bound by bootstrap script.
    pub includes: &'static [&'static str],
    /// Mixins of `includes` that were not merged (their IDL is elsewhere).
    pub unresolved_includes: &'static [&'static str],
    /// [Exposed=...] global names.
    pub exposed: &'static [&'static str],
    pub is_callback_interface: bool,
    /// [LegacyNoInterfaceObject]
    pub no_interface_object: bool,
    pub stringifier: bool,
    pub iterable: Option<IDLIterable>,
    /// [LegacyFactoryFunction=Name] (`Image` of HTMLImageElement).
    pub legacy_factory_function: Option<&'static str>,
    pub members: &'static [IDLMemberEntry],
}

impl IDLInterfaceEntry {
    /// Resolve a named facade call to the same local member index used by
    /// __idlMember. Only native members participate. The sorted permutation
    /// leaves declaration order, overload grouping and JS indices intact.
    #[inline(never)]
    pub fn DispatchIndex(&self, name: &str, indices: &[u16]) -> Option<u16> {
        let position = indices.binary_search_by(|&index| {
            let key = self.members[usize::from(index)].dispatch_name;
            key.len().cmp(&name.len()).then_with(|| key.cmp(name))
        }).ok()?;
        Some(indices[position])
    }

    pub fn Member(&self, name: &str) -> Option<&'static IDLMemberEntry> {
        self.members.iter().find(|member| member.name == name)
    }
}

/// All registered interfaces of one realm's bindings.
#[derive(Default)]
pub struct IDLRegistry {
    interfaces: HashMap<&'static str, &'static IDLInterfaceEntry>,
    /// Member name -> the registered interfaces declaring it.
    declaring: HashMap<&'static str, Vec<&'static IDLInterfaceEntry>>,
}

impl IDLRegistry {
    pub fn Register(&mut self, entries: &[&'static IDLInterfaceEntry]) {
        for entry in entries {
            let previous = self.interfaces.insert(entry.name, entry);
            assert!(
                previous.is_none(),
                "WebIDL interface {} is registered twice",
                entry.name
            );
            // A stringifier (Web IDL 3.7.11: `stringifier attribute` or a
            // bare `stringifier`) declares the toString operation.
            let stringifier = entry.stringifier.then_some("toString");
            for name in entry.members.iter().map(|member| member.name).chain(stringifier) {
                let declaring = self.declaring.entry(name).or_default();
                if !declaring.iter().any(|d| d.name == entry.name) {
                    declaring.push(entry);
                }
            }
        }
    }

    /// The registered interfaces that declare `member`.
    pub fn Declaring(&self, member: &str) -> &[&'static IDLInterfaceEntry] {
        self.declaring.get(member).map_or(&[], Vec::as_slice)
    }

    pub fn Interface(&self, name: &str) -> Option<&'static IDLInterfaceEntry> {
        self.interfaces.get(name).copied()
    }

    /// The interface along `name`'s registered inheritance chain that
    /// declares `member` (Blink installs each member on its declaring
    /// interface's prototype).
    pub fn FindMember(
        &self,
        name: &str,
        member: &str,
    ) -> Option<(&'static IDLInterfaceEntry, &'static IDLMemberEntry)> {
        let mut current = self.Interface(name);
        while let Some(entry) = current {
            if let Some(found) = entry.Member(member) {
                return Some((entry, found));
            }
            current = entry.inherits.and_then(|parent| self.Interface(parent));
        }
        None
    }

    /// The operation along `name`'s registered inheritance chain that
    /// carries the special keyword `special`: the member the interface's
    /// indexed / named property interceptor calls (Blink bind_gen
    /// interface.py installs the V8 indexed / named property handler
    /// configuration from that operation, e.g. HTMLCollection's
    /// IndexedPropertyGetterCallback -> item()).
    pub fn SpecialOperation(&self, name: &str, special: IDLSpecial) -> Option<&'static str> {
        let mut current = self.Interface(name);
        while let Some(entry) = current {
            if let Some(member) =
                entry.members.iter().find(|member| member.special == Some(special))
            {
                return Some(member.name);
            }
            current = entry.inherits.and_then(|parent| self.Interface(parent));
        }
        None
    }

    /// Whether `member` of `name` (along its registered inheritance chain)
    /// is [CEReactions]: its generated callback runs inside a
    /// CEReactionsScope (custom_element_reaction_stack.cc).
    pub fn CEReactions(&self, name: &str, member: &str) -> bool {
        self.FindMember(name, member)
            .is_some_and(|(_, entry)| entry.ce_reactions)
    }

    /// True when `name` is `ancestor` or inherits from it through
    /// registered interfaces.
    pub fn Inherits(&self, name: &str, ancestor: &str) -> bool {
        let mut current = Some(name);
        while let Some(interface) = current {
            if interface == ancestor {
                return true;
            }
            current = self.Interface(interface).and_then(|entry| entry.inherits);
        }
        false
    }

    /// The most derived of the interfaces declaring `member` that `accept`
    /// selects (an area's interfaces its receiver implements): Blink
    /// installs a member once, on its declaring interface.
    pub fn MostDerivedDeclaring(
        &self,
        member: &str,
        accept: impl Fn(&'static IDLInterfaceEntry) -> bool,
    ) -> Option<&'static IDLInterfaceEntry> {
        let mut selected: Option<&'static IDLInterfaceEntry> = None;
        for &entry in self.Declaring(member) {
            if !accept(entry) {
                continue;
            }
            if selected.map_or(true, |current| self.Inherits(entry.name, current.name)) {
                selected = Some(entry);
            }
        }
        selected
    }
}
