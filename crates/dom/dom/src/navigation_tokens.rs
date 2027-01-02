//! Bind Document::Token to the same OS source as frame navigation.
//! The node arena owns invalidation, observer ordering and inherited tokens.
pub use dom_node::navigation_tokens::{DocumentTokenObserver, DocumentTokenOwner};

pub trait IDocumentToken {
    fn Token(&self) -> [u64; 2];
}

impl IDocumentToken for crate::Document {
    fn Token(&self) -> [u64; 2] {
        self.NavigationDocumentTokenOwner().Token()
    }
}

impl IDocumentToken for DocumentTokenOwner {
    fn Token(&self) -> [u64; 2] {
        self.GetOrCreate(CreateNavigationToken)
    }
}

pub fn CreateNavigationToken() -> [u64; 2] {
    loop {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).expect("OS entropy for a native navigation token");
        let token = [
            u64::from_le_bytes(bytes[..8].try_into().unwrap()),
            u64::from_le_bytes(bytes[8..].try_into().unwrap()),
        ];
        if token != [0, 0] {
            return token;
        }
    }
}
