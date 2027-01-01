//! Contiguous bytes retaining their allocator for the entire storage lifetime.
use crate::MemoryAllocator;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ByteBuffer(Vec<u8, MemoryAllocator>);

impl ByteBuffer {
    pub fn new_in(bytes: Vec<u8>, owner: &MemoryAllocator) -> Self {
        Self(owner.adopt_vec(bytes))
    }

    /// Allocate the final storage directly on the selected backend.
    pub fn try_zeroed_in(len: usize, owner: &MemoryAllocator) -> std::io::Result<Self> {
        let mut bytes = Vec::new_in(owner.clone());
        bytes
            .try_reserve_exact(len)
            .map_err(|_| std::io::ErrorKind::OutOfMemory)?;
        bytes.resize(len, 0);
        Ok(Self(bytes))
    }

    pub fn allocator(&self) -> &MemoryAllocator {
        self.0.allocator()
    }

    /// A derived buffer keeps the source's owner and backend.
    pub fn derived(&self, bytes: Vec<u8>) -> Self {
        Self::new_in(bytes, self.0.allocator())
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }

    pub fn capacity(&self) -> usize {
        self.0.capacity()
    }
}

impl From<Vec<u8>> for ByteBuffer {
    fn from(bytes: Vec<u8>) -> Self {
        Self::new_in(bytes, &Default::default())
    }
}

impl Default for ByteBuffer {
    fn default() -> Self {
        Vec::new().into()
    }
}

impl std::ops::Deref for ByteBuffer {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl std::ops::DerefMut for ByteBuffer {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}
