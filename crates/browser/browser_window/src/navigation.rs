use std::{io, path::Path};

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

pub fn normalize_address(input: &str) -> io::Result<String> {
    let input = input.trim();
    if input.is_empty() {
        return Err(invalid("address is empty"));
    }
    if input == "about:home" || input == "about:blank" {
        return Ok(input.into());
    }
    if Path::new(input).exists() {
        let path = std::fs::canonicalize(input)?;
        return url::Url::from_file_path(path)
            .map(String::from)
            .map_err(|_| invalid("invalid file path"));
    }
    let address = if input.contains("://") || input.starts_with("data:") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let url = url::Url::parse(&address).map_err(|error| invalid(error.to_string()))?;
    if !matches!(url.scheme(), "http" | "https" | "file" | "data") {
        return Err(invalid("unsupported URL scheme"));
    }
    Ok(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses_keep_queries_and_default_to_https() {
        assert_eq!(
            normalize_address(" baidu.com/s?wd=rust ").unwrap(),
            "https://baidu.com/s?wd=rust"
        );
        assert_eq!(normalize_address("about:blank").unwrap(), "about:blank");
        assert!(normalize_address("javascript://anything").is_err());
    }
}
