//! The Unix font catalog owns its OS mapping, including final unmap.
use font_engine::embedder::SharedFontBytes;
#[cfg(test)]
use std::sync::Arc;

/// Map the entire regular file with PROT_READ | MAP_PRIVATE. No pages are
/// prefaulted: their first access is paid for by the actual font consumer.
///
/// # Safety
/// The caller must ensure the file's content and length cannot change for
/// the lifetime of this owner and every clone, including retained platform
/// font/blob handles. A read-only mapping does not protect against another
/// process modifying or truncating the underlying file. Closing the file
/// or unlinking it does not invalidate the mapping.
pub(super) unsafe fn map_readonly(file: &std::fs::File) -> std::io::Result<SharedFontBytes> {
    unsafe {
        map_impl(
            file,
            #[cfg(test)]
            None,
        )
    }
}

unsafe fn map_impl(
    file: &std::fs::File,
    #[cfg(test)] drop_observer: Option<Arc<std::sync::atomic::AtomicUsize>>,
) -> std::io::Result<SharedFontBytes> {
    use std::{io, os::fd::AsRawFd, ptr::NonNull};
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "font mapping requires a regular file",
        ));
    }
    let length = usize::try_from(metadata.len())
        .ok()
        .filter(|&n| n <= isize::MAX as usize)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "font size exceeds address space",
            )
        })?;
    if length == 0 {
        return Ok(SharedFontBytes::default());
    }
    // SAFETY: The descriptor is live and length was checked. The caller's
    // contract guarantees immutable file storage for all returned owners.
    let raw = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            length,
            libc::PROT_READ,
            libc::MAP_PRIVATE,
            file.as_raw_fd(),
            0,
        )
    };
    if raw == libc::MAP_FAILED {
        return Err(io::Error::last_os_error());
    }
    // Rust slices require a non-null pointer even if the OS could map zero.
    let Some(pointer) = NonNull::new(raw.cast::<u8>()) else {
        unsafe { libc::munmap(raw, length) };
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "font mapping returned a null address",
        ));
    };
    let owner = ReadOnlyMapping {
        pointer,
        length,
        #[cfg(test)]
        drop_observer,
    };
    // SAFETY: the mapping stays valid until its last owner's Drop.
    Ok(unsafe { SharedFontBytes::from_mapping(owner) })
}

struct ReadOnlyMapping {
    pointer: std::ptr::NonNull<u8>,
    length: usize,
    #[cfg(test)]
    drop_observer: Option<Arc<std::sync::atomic::AtomicUsize>>,
}
// SAFETY: Only immutable slices are exposed. The unsafe mapping constructor
// requires immutable file storage throughout all owners, across all threads.
// Arc keeps the mapping alive until every reader has released its owner.
unsafe impl Send for ReadOnlyMapping {}
unsafe impl Sync for ReadOnlyMapping {}

impl Drop for ReadOnlyMapping {
    fn drop(&mut self) {
        // SAFETY: This is the unique mapping owner, dropped once by the last
        // Arc. No slice or platform font pointer can outlive its retained owner.
        unsafe { libc::munmap(self.pointer.as_ptr().cast(), self.length) };
        #[cfg(test)]
        if let Some(observer) = &self.drop_observer {
            observer.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

impl AsRef<[u8]> for ReadOnlyMapping {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: map_readonly checked this range and self retains the mapping.
        unsafe { std::slice::from_raw_parts(self.pointer.as_ptr(), self.length) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mapping_survives_file_and_owner_drop_until_last_cross_thread_clone() {
        use std::{
            io::Write,
            sync::atomic::{AtomicUsize, Ordering},
        };
        let path =
            std::env::temp_dir().join(format!("font-mapped-owner-{}.bin", std::process::id()));
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        file.write_all(b"mapped immutable font bytes").unwrap();
        // SAFETY: The only writable descriptor is dropped immediately below;
        // the unlinked file cannot be accessed or mutated by other handles.
        let observer = Arc::new(AtomicUsize::new(0));
        let bytes = unsafe { map_impl(&file, Some(observer.clone())) }.unwrap();
        drop(file);
        let clone = bytes.clone();
        assert!(SharedFontBytes::ptr_eq(&bytes, &clone));
        assert!(bytes.is_mapped());
        let pointer = bytes.as_ptr() as usize;
        drop(bytes);
        assert_eq!(observer.load(Ordering::SeqCst), 0);
        std::thread::spawn(move || {
            assert_eq!(clone.as_ptr() as usize, pointer);
            assert_eq!(clone.as_ref(), b"mapped immutable font bytes");
        })
        .join()
        .unwrap();
        assert_eq!(observer.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn mapping_empty_and_invalid_files_preserves_errors() {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("font-empty-map-{}.bin", std::process::id()));
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        std::fs::remove_file(path).unwrap();
        // SAFETY: This unlinked file remains empty and is never written.
        let empty = unsafe { map_readonly(&file) }.unwrap();
        assert!(empty.is_empty());
        assert!(!empty.is_mapped());
        let device = std::fs::File::open("/dev/null").unwrap();
        assert_eq!(
            unsafe { map_readonly(&device) }.unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
        let write_only = std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/null")
            .unwrap();
        assert!(unsafe { map_readonly(&write_only) }.is_err());
        let path =
            std::env::temp_dir().join(format!("font-write-only-map-{}.bin", std::process::id()));
        let mut write_only = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        std::fs::remove_file(path).unwrap();
        write_only.write_all(b"font").unwrap();
        // SAFETY: The unlinked regular file is never written after this call.
        // mmap must report the unreadable descriptor rather than expose bytes.
        assert!(unsafe { map_readonly(&write_only) }.is_err());
    }
}
