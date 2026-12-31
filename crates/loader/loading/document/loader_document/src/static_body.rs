use std::sync::Arc;

/// StaticDataNavigationBodyLoader.cc:34-85. Data is already resident; dropping
/// this original body loader cancels delivery without touching a URL loader.
pub(crate) struct StaticDataNavigationBodyLoader {
    bytes: Arc<[u8]>,
    offset: usize,
    finished: bool,
}
impl StaticDataNavigationBodyLoader {
    pub(crate) fn new(bytes: Arc<[u8]>) -> Self {
        Self {
            bytes,
            offset: 0,
            finished: false,
        }
    }
}
impl loader_network_base::URLStreamOperation for StaticDataNavigationBodyLoader {
    fn Poll(&mut self, max_bytes: usize) -> std::io::Result<Option<loader_network_base::URLLoadEvent>> {
        if max_bytes == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "static body budget must be positive",
            ));
        }
        if self.offset < self.bytes.len() {
            let end = self.offset.saturating_add(max_bytes).min(self.bytes.len());
            let data = self.bytes[self.offset..end].to_vec();
            self.offset = end;
            return Ok(Some(loader_network_base::URLLoadEvent::Data(data)));
        }
        if !self.finished {
            self.finished = true;
            return Ok(Some(loader_network_base::URLLoadEvent::Finished));
        }
        Ok(None)
    }
}
