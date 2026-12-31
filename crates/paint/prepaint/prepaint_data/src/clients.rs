use std::sync::{Arc, Weak};

/// The most DisplayItemClients one occurrence carries: its LayoutObject, its
/// LayoutText selection client, its PaintLayer, its scrolling background and
/// its horizontal scrollbar, vertical scrollbar and scroll corner.
pub const MAX_CARRIED_CLIENTS: usize = 7;

/// The client ids one occurrence carried at its last visit and the liveness
/// token its directory entries hold weakly. Lives on the occurrence's
/// PrePaint FragmentData, so the token is dropped with that FragmentData.
#[derive(Default)]
pub struct CarriedClients {
    token: Option<Arc<()>>,
    ids: [u64; MAX_CARRIED_CLIENTS],
    len: u8,
}

impl CarriedClients {
    pub fn CurrentToken(&self) -> Option<&Arc<()>> {
        self.token.as_ref()
    }

    pub fn Token(&mut self) -> Weak<()> {
        Arc::downgrade(self.token.get_or_insert_with(|| Arc::new(())))
    }

    pub fn Ids(&self) -> &[u64] {
        &self.ids[..self.len as usize]
    }

    pub fn SetIds(&mut self, ids: &[u64]) {
        self.ids[..ids.len()].copy_from_slice(ids);
        self.len = ids.len() as u8;
    }
}
