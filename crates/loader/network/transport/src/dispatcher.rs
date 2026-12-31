//! Route a URL to the selected service for its scheme.
#![allow(non_snake_case)]
use crate::http_transport::{HTTPRequestTransport, HTTPTransportOptions};
use crate::{http::HTTPURLLoad, memory::MemoryURLs, metadata::invalid, ready::ReadyURLLoad};
use crate::{URLLoadOperation, URLLoader, URLRequest};
use data_url::DecodeDataURL;
use std::io;

// cpp: resource_loader/default_resource_loader.h:9
pub type DefaultURLLoaderOptions = HTTPTransportOptions;

// cpp: resource_loader/default_resource_loader.h:14-31
pub struct DefaultURLLoader {
    options: DefaultURLLoaderOptions,
    http: HTTPRequestTransport,
    files: Box<dyn URLLoader + Send + Sync>,
    memory_urls: MemoryURLs,
    accept: crate::accept::AcceptHeaders,
}

impl DefaultURLLoader {
    // cpp: resource_loader/default_resource_loader.cc:294-314
    pub fn new(options: DefaultURLLoaderOptions) -> io::Result<Self> {
        let files = Box::new(file_url::FileURLLoader::new(options.max_response_bytes));
        Self::with_files(options, files)
    }

    /// Use the same file service for whole responses and incremental reads.
    /// The selected service owns file access and its response size limit.
    pub fn with_files(
        options: DefaultURLLoaderOptions,
        files: Box<dyn URLLoader + Send + Sync>,
    ) -> io::Result<Self> {
        let http = HTTPRequestTransport::new(options.clone())?;
        if options.connect_timeout_ms <= 0
            || options.timeout_ms < 0
            || options.stall_timeout_ms < 0
            || options.max_response_bytes == 0
            || options.max_parallel_requests == 0
        {
            return Err(invalid("URL loader limits must be positive"));
        }
        Ok(Self {
            options,
            http,
            files,
            memory_urls: MemoryURLs::default(),
            accept: crate::accept::AcceptHeaders::new(&["image/avif", "image/webp", "image/apng"]),
        })
    }

    /// Restrict the profile's advertised image formats to its injected decoder.
    pub fn with_image_types(mut self, types: &[&str]) -> Self {
        self.accept = crate::accept::AcceptHeaders::new(types);
        self
    }

    /// Register an explicit memory: URL, independent of fetched-resource caching.
    pub fn RegisterMemoryURL(
        &mut self,
        url: String,
        mime_type: String,
        body: Vec<u8>,
        text_encoding: String,
    ) -> io::Result<()> {
        self.memory_urls
            .RegisterMemoryURL(url, mime_type, body, text_encoding)
    }
}

impl URLLoader for DefaultURLLoader {
    fn LoadKeepalive(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        if request.url.starts_with("http://") || request.url.starts_with("https://") {
            return Ok(Box::new(crate::http::HTTPURLLoad::new(
                request,
                &mut self.http,
                &self.accept,
            )?));
        }
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "native keepalive transport requires HTTP(S)",
        ))
    }

    fn LoadStream(
        &mut self,
        request: &URLRequest,
    ) -> io::Result<Box<dyn crate::URLStreamOperation>> {
        if request.url.starts_with("http://") || request.url.starts_with("https://") {
            return Ok(Box::new(crate::http::HTTPURLStream::new(
                request,
                &mut self.http,
                &self.accept,
            )?));
        }
        if request.url.starts_with("file://") {
            return self.files.LoadStream(request);
        }
        Ok(Box::new(url_loader::BufferedURLStream::new(
            self.Load(request)?,
        )))
    }
    // cpp: resource_loader/default_resource_loader.cc:334-351
    fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        if self.options.trace_requests {
            eprintln!("URL {} {}", request.method, request.url);
        }
        if request.url.starts_with("memory:") {
            return self.memory_urls.Load(&request.url);
        }
        if request.url.starts_with("data:") {
            return Ok(Box::new(ReadyURLLoad {
                response: Some(DecodeDataURL(request, self.options.max_response_bytes)?),
            }));
        }
        if request.url.starts_with("file://") {
            return self.files.Load(request);
        }
        if request.url.starts_with("http://") || request.url.starts_with("https://") {
            return Ok(Box::new(HTTPURLLoad::new(
                request,
                &mut self.http,
                &self.accept,
            )?));
        }
        Err(invalid(format!("unsupported URL: {}", request.url)))
    }
}
