//! The interface registration table (Blink WrapperTypeInfo +
//! IDLMemberInstaller tables, platform/bindings/wrapper_type_info.h and
//! idl_member_installer.h). `webidl_codegen` emits one static
//! `IDLInterfaceEntry` per interface; the facade registers each area's
//! entries and looks members up along the inheritance chain.

// Consulted by name on every generated host call (Declaring, Interface):
// WTF-style string hashing (foundation::identity_hash), as Blink's
// AtomicString-keyed tables, not a keyed SipHash.
use memory_allocator::MemoryAllocator;
type NameMap<T> = std::collections::HashMap<
    &'static str, T, foundation::TrustedIdentityBuildHasher, MemoryAllocator,
>;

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
    pub metadata: &'static IDLMemberMetadata,
}

impl IDLMemberEntry {
    /// Only a static operation sharing a regular name (e.g. Response.json)
    /// has a separate key. The common case stores the name just once.
    pub fn DispatchName(&self) -> &'static str {
        self.metadata.dispatch_override.unwrap_or(self.name)
    }
}

/// Shared immutable descriptors. The generator emits references to promoted
/// constants, so members with identical IDL rules share one record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IDLMemberMetadata {
    pub dispatch_override: Option<&'static str>,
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
    /// __idlMember. Synthetic keys like `static json` are handled before
    /// this lookup. Only ordinary native names participate. The permutation
    /// leaves declaration order, overload grouping and JS indices intact.
    #[inline(never)]
    pub fn DispatchIndex(&self, name: &str, indices: &[u16]) -> Option<u16> {
        let position = indices.binary_search_by(|&index| {
            let key = self.members[usize::from(index)].name;
            key.len().cmp(&name.len()).then_with(|| key.cmp(name))
        }).ok()?;
        Some(indices[position])
    }

    pub fn Member(&self, name: &str) -> Option<&'static IDLMemberEntry> {
        self.members.iter().find(|member| member.name == name)
    }
}

/// The declaring interface and its local member index travel together.
/// Constructors, stringifiers and other protocol entries may only have
/// a name. The index of a different (e.g. inherited) interface is invalid.
#[derive(Clone, Copy)]
pub struct IDLDeclaration {
    pub interface: &'static IDLInterfaceEntry,
    pub member: IDLDispatchKey<'static>,
}

#[derive(Clone, Copy)]
pub struct IDLDispatchKey<'a> {
    pub name: &'a str,
    index: Option<u16>,
}

impl<'a> IDLDispatchKey<'a> {
    pub fn Named(name: &'a str) -> Self {
        Self { name, index: None }
    }

    pub fn Resolve(self, interface: &IDLInterfaceEntry, indices: &[u16]) -> Option<u16> {
        if let Some(index) = self.index {
            debug_assert_eq!(interface.members[usize::from(index)].DispatchName(), self.name);
            return Some(index);
        }
        interface.DispatchIndex(self.name, indices)
    }
}

/// All registered interfaces of one realm's bindings.
pub struct IDLRegistry {
    owner: MemoryAllocator,
    interfaces: NameMap<&'static IDLInterfaceEntry>,
    /// Member name -> the registered interfaces declaring it.
    declaring: NameMap<Vec<IDLDeclaration, MemoryAllocator>>,
}

impl Default for IDLRegistry {
    fn default() -> Self {
        Self::new_in(Default::default())
    }
}

impl IDLRegistry {
    pub fn new_in(owner: MemoryAllocator) -> Self {
        Self {
            interfaces: NameMap::with_hasher_in(Default::default(), owner.clone()),
            declaring: NameMap::with_hasher_in(Default::default(), owner.clone()),
            owner,
        }
    }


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
            let members = entry.members.iter().enumerate().map(|(i, member)| {
                // A static operation sharing a name uses "static <name>".
                // Only the regular operation is addressed by the bare name.
                let index = member.metadata.dispatch_override.is_none()
                    .then(|| u16::try_from(i).expect("WebIDL member index overflow"));
                IDLDispatchKey { name: member.name, index }
            });
            let stringifier = entry.stringifier.then(|| IDLDispatchKey::Named("toString"));
            for member in members.chain(stringifier) {
                // Most names have a single declaring interface.
                let declaring = self.declaring.entry(member.name)
                    .or_insert_with(|| Vec::with_capacity_in(1, self.owner.clone()));
                if let Some(existing) = declaring.iter_mut().find(|d| d.interface.name == entry.name) {
                    if existing.member.index.is_none() {
                        existing.member = member;
                    }
                } else {
                    declaring.push(IDLDeclaration { interface: entry, member });
                }
            }
        }
    }

    /// The registered interfaces that declare `member`.
    pub fn Declaring(&self, member: &str) -> &[IDLDeclaration] {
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
                entry.members.iter().find(|member| member.metadata.special == Some(special))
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
            .is_some_and(|(_, entry)| entry.metadata.ce_reactions)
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
        for declaration in self.Declaring(member) {
            let entry = declaration.interface;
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
