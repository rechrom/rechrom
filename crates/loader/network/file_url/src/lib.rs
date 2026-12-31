//! Cancellable local reads over the same operations used by the dispatcher.
#![allow(non_snake_case)]

mod file;
mod stream;

use std::io;
use url_loader::{URLLoadOperation, URLLoader, URLRequest, URLStreamOperation};

pub struct FileURLLoader {
    limit: usize,
}

impl FileURLLoader {
    pub fn new(limit: usize) -> Self {
        Self { limit }
    }
}

impl URLLoader for FileURLLoader {
    fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        Ok(Box::new(file::FileURLLoad::new(
            request.clone(),
            self.limit,
        )?))
    }

    fn LoadStream(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLStreamOperation>> {
        Ok(Box::new(stream::FileURLStream::new(
            request.clone(),
            self.limit,
        )?))
    }
}
