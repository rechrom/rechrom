//! AVFoundation-backed first-frame extraction. Native buffers are validated
//! before constructing slices and never escape the decode task.
use image_resource::{
    VideoColorMatrix, VideoColorPrimaries, VideoColorRange, VideoColorSpace, VideoFramePixels,
    VideoFrameResource, VideoPixelFormat, VideoTransferFunction,
};
use std::io;

const MAX_DIMENSION: u32 = 16_384;
const MAX_DECODED_BYTES: usize = 512 * 1024 * 1024;

#[repr(C)]
#[derive(Default)]
struct PlatformVideoFrame {
    width: u32,
    height: u32,
    orientation: u8,
    matrix: u8,
    primaries: u8,
    transfer: u8,
    range: u8,
    y_stride: usize,
    uv_stride: usize,
    rgba: *mut u8,
    rgba_length: usize,
    nv12: *mut u8,
    nv12_length: usize,
}

unsafe extern "C" {
    fn RechromDecodeVideoFirstFrameFile(
        path: *const std::ffi::c_char,
        frame: *mut PlatformVideoFrame,
    ) -> i32;
    fn RechromFreeVideoFrame(rgba: *mut u8, nv12: *mut u8);
}

pub fn decode(bytes: &[u8], mime_type: &str) -> io::Result<VideoFramePixels> {
    use std::io::Write as _;
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMPORARY_VIDEO: AtomicU64 = AtomicU64::new(1);
    struct TemporaryVideoFile(std::path::PathBuf);
    impl Drop for TemporaryVideoFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let extension = if mime_type == "video/quicktime" {
        "mov"
    } else {
        "mp4"
    };
    let sequence = NEXT_TEMPORARY_VIDEO.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "rechrom-video-frame-{}-{sequence}.{extension}",
        std::process::id()
    ));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    let temporary = TemporaryVideoFile(path);
    file.write_all(bytes)?;
    drop(file);
    let path = std::ffi::CString::new(temporary.0.as_os_str().as_bytes())
        .map_err(|_| io::Error::other("temporary video path contains NUL"))?;
    let mut platform = PlatformVideoFrame::default();
    let status = unsafe { RechromDecodeVideoFirstFrameFile(path.as_ptr(), &mut platform) };
    if status != 0 {
        return Err(io::Error::other(format!(
            "platform video first-frame decode failed ({status})"
        )));
    }
    struct PlatformAllocations(*mut u8, *mut u8);
    impl Drop for PlatformAllocations {
        fn drop(&mut self) {
            unsafe { RechromFreeVideoFrame(self.0, self.1) };
        }
    }
    let allocations = PlatformAllocations(platform.rgba, platform.nv12);
    let expected_rgba = (platform.width as usize)
        .checked_mul(platform.height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .filter(|length| *length <= MAX_DECODED_BYTES);
    let y_length = platform.y_stride.checked_mul(platform.height as usize);
    let uv_length = platform
        .uv_stride
        .checked_mul((platform.height as usize).div_ceil(2));
    let expected_nv12 = y_length.and_then(|y| uv_length.and_then(|uv| y.checked_add(uv)));
    if platform.width == 0
        || platform.height == 0
        || platform.width > MAX_DIMENSION
        || platform.height > MAX_DIMENSION
        || expected_rgba != Some(platform.rgba_length)
        || expected_nv12 != Some(platform.nv12_length)
        || platform.nv12_length > MAX_DECODED_BYTES
        || platform.y_stride < platform.width as usize
        || platform.uv_stride < (platform.width as usize).div_ceil(2) * 2
        || platform.rgba.is_null()
        || platform.nv12.is_null()
    {
        return Err(io::Error::other(
            "platform video frame violates the decoded pixel budget",
        ));
    }
    let color_space = VideoColorSpace {
        matrix: match platform.matrix {
            1 => VideoColorMatrix::Bt709,
            2 => VideoColorMatrix::Smpte170M,
            _ => return Err(io::Error::other("unsupported video YUV matrix")),
        },
        primaries: match platform.primaries {
            1 => VideoColorPrimaries::Bt709,
            2 => VideoColorPrimaries::Smpte170M,
            3 => VideoColorPrimaries::Ebu3213E,
            _ => return Err(io::Error::other("unsupported video color primaries")),
        },
        transfer: match platform.transfer {
            1 => VideoTransferFunction::Bt709Apple,
            _ => return Err(io::Error::other("unsupported video transfer function")),
        },
        range: match platform.range {
            1 => VideoColorRange::Limited,
            _ => return Err(io::Error::other("unsupported video color range")),
        },
    };
    let orientation = image_resource::ImageOrientation::from_exif(platform.orientation);
    let rgba8 = unsafe { std::slice::from_raw_parts(platform.rgba, platform.rgba_length).to_vec() };
    let nv12 = unsafe { std::slice::from_raw_parts(platform.nv12, platform.nv12_length) };
    let y_length = y_length.expect("validated NV12 Y length");
    let resource = VideoFrameResource {
        width: platform.width,
        height: platform.height,
        orientation,
        format: VideoPixelFormat::Nv12,
        color_space,
        y_stride: platform.y_stride,
        uv_stride: platform.uv_stride,
        y_plane: std::sync::Arc::new(nv12[..y_length].to_vec()),
        uv_plane: std::sync::Arc::new(nv12[y_length..].to_vec()),
    };
    debug_assert!(resource.Validate());
    drop(allocations);
    Ok(VideoFramePixels { rgba8, resource })
}
