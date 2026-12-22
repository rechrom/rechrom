//! The embedder's platform video decoders for the media engine (Chromium's
//! platform decoders behind the renderer's InterfaceFactory: on Windows the
//! MediaFoundation renderer's and D3D11VideoDecoder's Media Foundation
//! transforms, media/gpu/windows and media/renderers/win).
//!
//! Windows: the synchronous software decoder MFTs Media Foundation lists
//! for each codec (MFTEnumEx over MFT_CATEGORY_VIDEO_DECODER: the inbox
//! H.264 decoder, and HEVC, VP9 and AV1 when their Store extensions are
//! installed), driven as IMFTransforms on the media thread that created
//! them (MFStartup and a multithreaded COM apartment there), with NV12
//! output copied out of each output sample into the frame's planes. They
//! work headless as well. Deviations from Chromium: no DXVA / D3D11
//! hardware decoding (the software MFT path of MediaFoundationVideoDecoder),
//! and the output color space comes from the MFT's output type, else BT.709
//! for HD and SMPTE 170M for SD (VideoColorSpace's guess).
//!
//! macOS and Linux (VideoToolbox, VA-API) are not translated yet: their
//! Pages keep the media engine's null service, so only the software AV1
//! decoder plays video there.

/// Install the platform's video decoders before the first Page.
pub(crate) fn initialize() {
    #[cfg(windows)]
    {
        browser::page::InitializeVideoDecoders(std::sync::Arc::new(platform::MediaFoundationVideoDecoderService::default()));
    }
}

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::{Arc, OnceLock};

    use image_resource::{
        ImageOrientation, VideoColorMatrix, VideoColorPrimaries, VideoColorRange, VideoColorSpace, VideoPixelFormat,
        VideoTransferFunction,
    };
    use media::video_decoder::{
        DecoderBuffer, VideoCodec, VideoCodecSupport, VideoDecodeError, VideoDecoder, VideoDecoderConfig,
        VideoDecoderService, VideoFrameResource,
    };

    type HRESULT = i32;

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Eq)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const fn MediaSubtype(fourcc: u32) -> Guid {
        Guid {
            data1: fourcc,
            data2: 0x0000,
            data3: 0x0010,
            data4: [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
        }
    }

    /// MFT_CATEGORY_VIDEO_DECODER {d6c02d4b-6833-45b4-971a-05a4b04bab91}.
    const MFT_CATEGORY_VIDEO_DECODER: Guid = Guid {
        data1: 0xd6c0_2d4b,
        data2: 0x6833,
        data3: 0x45b4,
        data4: [0x97, 0x1a, 0x05, 0xa4, 0xb0, 0x4b, 0xab, 0x91],
    };
    /// MFMediaType_Video ('vids').
    const MF_MEDIA_TYPE_VIDEO: Guid = MediaSubtype(0x7364_6976);
    const MF_VIDEO_FORMAT_H264: Guid = MediaSubtype(0x3436_3248);
    const MF_VIDEO_FORMAT_HEVC: Guid = MediaSubtype(0x4356_4548);
    const MF_VIDEO_FORMAT_VP80: Guid = MediaSubtype(0x3038_5056);
    const MF_VIDEO_FORMAT_VP90: Guid = MediaSubtype(0x3039_5056);
    const MF_VIDEO_FORMAT_AV1: Guid = MediaSubtype(0x3130_5641);
    const MF_VIDEO_FORMAT_NV12: Guid = MediaSubtype(0x3231_564E);
    /// MF_MT_MAJOR_TYPE {48eba18e-f8c9-4687-bf11-0a74c9f96a8f}.
    const MF_MT_MAJOR_TYPE: Guid = Guid {
        data1: 0x48eb_a18e,
        data2: 0xf8c9,
        data3: 0x4687,
        data4: [0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f],
    };
    /// MF_MT_SUBTYPE {f7e34c9a-42e8-4714-b74b-cb29d72c35e5}.
    const MF_MT_SUBTYPE: Guid = Guid {
        data1: 0xf7e3_4c9a,
        data2: 0x42e8,
        data3: 0x4714,
        data4: [0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5],
    };
    /// MF_MT_FRAME_SIZE {1652c33d-d6b2-4012-b834-72030849a37d}.
    const MF_MT_FRAME_SIZE: Guid = Guid {
        data1: 0x1652_c33d,
        data2: 0xd6b2,
        data3: 0x4012,
        data4: [0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d],
    };
    /// MF_MT_DEFAULT_STRIDE {644b4e48-1e02-4516-b0eb-c01ca9d49ac6}.
    const MF_MT_DEFAULT_STRIDE: Guid = Guid {
        data1: 0x644b_4e48,
        data2: 0x1e02,
        data3: 0x4516,
        data4: [0xb0, 0xeb, 0xc0, 0x1c, 0xa9, 0xd4, 0x9a, 0xc6],
    };
    /// MF_MT_MINIMUM_DISPLAY_APERTURE {d7388766-18fe-48c6-a177-ee894867c8c4}.
    const MF_MT_MINIMUM_DISPLAY_APERTURE: Guid = Guid {
        data1: 0xd738_8766,
        data2: 0x18fe,
        data3: 0x48c6,
        data4: [0xa1, 0x77, 0xee, 0x89, 0x48, 0x67, 0xc8, 0xc4],
    };
    /// MF_MT_YUV_MATRIX {3e23d450-2c75-4d25-a00e-b91670d12327}.
    const MF_MT_YUV_MATRIX: Guid = Guid {
        data1: 0x3e23_d450,
        data2: 0x2c75,
        data3: 0x4d25,
        data4: [0xa0, 0x0e, 0xb9, 0x16, 0x70, 0xd1, 0x23, 0x27],
    };
    /// MF_MT_VIDEO_PRIMARIES {dbfbe4d7-0740-4ee0-8192-850ab0e21935}.
    const MF_MT_VIDEO_PRIMARIES: Guid = Guid {
        data1: 0xdbfb_e4d7,
        data2: 0x0740,
        data3: 0x4ee0,
        data4: [0x81, 0x92, 0x85, 0x0a, 0xb0, 0xe2, 0x19, 0x35],
    };
    /// MF_MT_INTERLACE_MODE {e2724bb8-e676-4806-b4b2-a8d6efb44ccd}.
    const MF_MT_INTERLACE_MODE: Guid = Guid {
        data1: 0xe272_4bb8,
        data2: 0xe676,
        data3: 0x4806,
        data4: [0xb4, 0xb2, 0xa8, 0xd6, 0xef, 0xb4, 0x4c, 0xcd],
    };
    /// IID_IMFTransform {bf94c121-5b05-4e6f-8000-ba598961414d}.
    const IID_IMF_TRANSFORM: Guid = Guid {
        data1: 0xbf94_c121,
        data2: 0x5b05,
        data3: 0x4e6f,
        data4: [0x80, 0x00, 0xba, 0x59, 0x89, 0x61, 0x41, 0x4d],
    };
    /// IID_IMF2DBuffer {7dc9d5f9-9ed9-44ec-9bbf-0600bb589fbb}.
    const IID_IMF_2D_BUFFER: Guid = Guid {
        data1: 0x7dc9_d5f9,
        data2: 0x9ed9,
        data3: 0x44ec,
        data4: [0x9b, 0xbf, 0x06, 0x00, 0xbb, 0x58, 0x9f, 0xbb],
    };

    const COINIT_MULTITHREADED: u32 = 0x0;
    const RPC_E_CHANGED_MODE: HRESULT = 0x8001_0106_u32 as i32;
    const MF_VERSION: u32 = 0x0002_0070;
    const MFSTARTUP_FULL: u32 = 0;
    const MFT_ENUM_FLAG_SYNCMFT: u32 = 0x0000_0001;
    const MFT_ENUM_FLAG_SORTANDFILTER: u32 = 0x0000_0040;
    const MFT_MESSAGE_COMMAND_FLUSH: u32 = 0x0000_0000;
    const MFT_MESSAGE_COMMAND_DRAIN: u32 = 0x0000_0001;
    const MFT_MESSAGE_NOTIFY_BEGIN_STREAMING: u32 = 0x1000_0000;
    const MFT_MESSAGE_NOTIFY_END_OF_STREAM: u32 = 0x1000_0002;
    const MFT_MESSAGE_NOTIFY_START_OF_STREAM: u32 = 0x1000_0003;
    const MFT_OUTPUT_STREAM_PROVIDES_SAMPLES: u32 = 0x0000_0100;
    const MF_E_NOTACCEPTING: HRESULT = 0xC00D_36B5_u32 as i32;
    const MF_E_TRANSFORM_NEED_MORE_INPUT: HRESULT = 0xC00D_6D72_u32 as i32;
    const MF_E_TRANSFORM_STREAM_CHANGE: HRESULT = 0xC00D_6D61_u32 as i32;
    const MF_VIDEO_INTERLACE_PROGRESSIVE: u32 = 2;
    /// MFVideoTransferMatrix_BT601.
    const MF_VIDEO_TRANSFER_MATRIX_BT601: u32 = 2;
    /// MFVideoPrimaries_BT470_2_SysBG, _SMPTE170M, _SMPTE_C.
    const MF_VIDEO_PRIMARIES_SD: [u32; 3] = [4, 5, 8];
    /// The output loops' bound (a transform that neither takes input nor
    /// produces output).
    const MAX_ITERATIONS: usize = 64;

    #[repr(C)]
    struct RegisterTypeInfo {
        major_type: Guid,
        subtype: Guid,
    }
    #[repr(C)]
    #[derive(Default)]
    struct OutputStreamInfo {
        flags: u32,
        size: u32,
        alignment: u32,
    }
    #[repr(C)]
    struct OutputDataBuffer {
        stream_id: u32,
        sample: *mut c_void,
        status: u32,
        events: *mut c_void,
    }
    /// MFVideoArea: MFOffset { fract, value } x and y, then SIZE.
    #[repr(C)]
    #[derive(Default)]
    struct VideoArea {
        offset_x_fract: u16,
        offset_x: i16,
        offset_y_fract: u16,
        offset_y: i16,
        width: i32,
        height: i32,
    }

    type Unused = *const c_void;

    #[repr(C)]
    struct IUnknownVtbl {
        query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
    }
    /// IMFAttributes (mfobjects.h), the base of the media type, sample and
    /// activation object vtables.
    #[repr(C)]
    struct IMFAttributesVtbl {
        unknown: IUnknownVtbl,
        _get_item: Unused,
        _get_item_type: Unused,
        _compare_item: Unused,
        _compare: Unused,
        get_uint32: unsafe extern "system" fn(*mut c_void, *const Guid, *mut u32) -> HRESULT,
        get_uint64: unsafe extern "system" fn(*mut c_void, *const Guid, *mut u64) -> HRESULT,
        _get_double: Unused,
        get_guid: unsafe extern "system" fn(*mut c_void, *const Guid, *mut Guid) -> HRESULT,
        _get_string_length: Unused,
        _get_string: Unused,
        _get_allocated_string: Unused,
        _get_blob_size: Unused,
        get_blob: unsafe extern "system" fn(*mut c_void, *const Guid, *mut u8, u32, *mut u32) -> HRESULT,
        _get_allocated_blob: Unused,
        _get_unknown: Unused,
        _set_item: Unused,
        _delete_item: Unused,
        _delete_all_items: Unused,
        set_uint32: unsafe extern "system" fn(*mut c_void, *const Guid, u32) -> HRESULT,
        set_uint64: unsafe extern "system" fn(*mut c_void, *const Guid, u64) -> HRESULT,
        _set_double: Unused,
        set_guid: unsafe extern "system" fn(*mut c_void, *const Guid, *const Guid) -> HRESULT,
        _set_string: Unused,
        _set_blob: Unused,
        _set_unknown: Unused,
        _lock_store: Unused,
        _unlock_store: Unused,
        _get_count: Unused,
        _get_item_by_index: Unused,
        _copy_all_items: Unused,
    }
    /// IMFActivate (mfobjects.h).
    #[repr(C)]
    struct IMFActivateVtbl {
        attributes: IMFAttributesVtbl,
        activate_object: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT,
        _shutdown_object: Unused,
        _detach_object: Unused,
    }
    /// IMFSample (mfobjects.h).
    #[repr(C)]
    struct IMFSampleVtbl {
        attributes: IMFAttributesVtbl,
        _get_sample_flags: Unused,
        _set_sample_flags: Unused,
        _get_sample_time: Unused,
        set_sample_time: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
        _get_sample_duration: Unused,
        set_sample_duration: unsafe extern "system" fn(*mut c_void, i64) -> HRESULT,
        _get_buffer_count: Unused,
        _get_buffer_by_index: Unused,
        convert_to_contiguous_buffer: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
        add_buffer: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
        _remove_buffer_by_index: Unused,
        _remove_all_buffers: Unused,
        _get_total_length: Unused,
        _copy_to_buffer: Unused,
    }
    /// IMFMediaBuffer (mfobjects.h).
    #[repr(C)]
    struct IMFMediaBufferVtbl {
        unknown: IUnknownVtbl,
        lock: unsafe extern "system" fn(*mut c_void, *mut *mut u8, *mut u32, *mut u32) -> HRESULT,
        unlock: unsafe extern "system" fn(*mut c_void) -> HRESULT,
        _get_current_length: Unused,
        set_current_length: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
        _get_max_length: Unused,
    }
    /// IMF2DBuffer (mfobjects.h).
    #[repr(C)]
    struct IMF2DBufferVtbl {
        unknown: IUnknownVtbl,
        lock_2d: unsafe extern "system" fn(*mut c_void, *mut *mut u8, *mut i32) -> HRESULT,
        unlock_2d: unsafe extern "system" fn(*mut c_void) -> HRESULT,
        _get_scanline0_and_pitch: Unused,
        _is_contiguous_format: Unused,
        get_contiguous_length: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
        _contiguous_copy_to: Unused,
        _contiguous_copy_from: Unused,
    }
    /// IMFTransform (mftransform.h).
    #[repr(C)]
    struct IMFTransformVtbl {
        unknown: IUnknownVtbl,
        _get_stream_limits: Unused,
        _get_stream_count: Unused,
        _get_stream_ids: Unused,
        _get_input_stream_info: Unused,
        get_output_stream_info: unsafe extern "system" fn(*mut c_void, u32, *mut OutputStreamInfo) -> HRESULT,
        _get_attributes: Unused,
        _get_input_stream_attributes: Unused,
        _get_output_stream_attributes: Unused,
        _delete_input_stream: Unused,
        _add_input_streams: Unused,
        _get_input_available_type: Unused,
        get_output_available_type: unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> HRESULT,
        set_input_type: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, u32) -> HRESULT,
        set_output_type: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, u32) -> HRESULT,
        _get_input_current_type: Unused,
        _get_output_current_type: Unused,
        _get_input_status: Unused,
        _get_output_status: Unused,
        _set_output_bounds: Unused,
        _process_event: Unused,
        process_message: unsafe extern "system" fn(*mut c_void, u32, usize) -> HRESULT,
        process_input: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, u32) -> HRESULT,
        process_output:
            unsafe extern "system" fn(*mut c_void, u32, u32, *mut OutputDataBuffer, *mut u32) -> HRESULT,
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> HRESULT;
        fn CoUninitialize();
        fn CoTaskMemFree(memory: *mut c_void);
    }
    #[link(name = "mfplat")]
    extern "system" {
        fn MFStartup(version: u32, flags: u32) -> HRESULT;
        fn MFShutdown() -> HRESULT;
        fn MFCreateMediaType(media_type: *mut *mut c_void) -> HRESULT;
        fn MFCreateSample(sample: *mut *mut c_void) -> HRESULT;
        fn MFCreateMemoryBuffer(max_length: u32, buffer: *mut *mut c_void) -> HRESULT;
        fn MFTEnumEx(
            category: Guid,
            flags: u32,
            input_type: *const RegisterTypeInfo,
            output_type: *const RegisterTypeInfo,
            activates: *mut *mut *mut c_void,
            count: *mut u32,
        ) -> HRESULT;
    }

    /// One COM reference, released on drop.
    struct ComPtr<V>(*mut c_void, std::marker::PhantomData<V>);
    impl<V> ComPtr<V> {
        fn new(pointer: *mut c_void) -> Option<Self> {
            // Not `then_some(Self(..))`: that builds the value eagerly and, for a
            // null pointer, drops it, releasing through a null vtable.
            if pointer.is_null() {
                None
            } else {
                Some(Self(pointer, std::marker::PhantomData))
            }
        }
        unsafe fn vtbl(&self) -> &V {
            &**(self.0 as *mut *const V)
        }
        unsafe fn Query<W>(&self, iid: &Guid) -> Option<ComPtr<W>> {
            let unknown = &**(self.0 as *mut *const IUnknownVtbl);
            let mut out = ptr::null_mut();
            if (unknown.query_interface)(self.0, iid, &mut out) < 0 {
                return None;
            }
            ComPtr::new(out)
        }
    }
    impl<V> Drop for ComPtr<V> {
        fn drop(&mut self) {
            // SAFETY: the pointer holds one reference of a live COM object.
            unsafe {
                let unknown = &**(self.0 as *mut *const IUnknownVtbl);
                (unknown.release)(self.0);
            }
        }
    }

    // The attribute calls every IMFAttributes-derived pointer reaches.
    unsafe fn Attributes(object: *mut c_void) -> &'static IMFAttributesVtbl {
        &**(object as *mut *const IMFAttributesVtbl)
    }
    unsafe fn GetUint32(object: *mut c_void, key: &Guid) -> Option<u32> {
        let mut value = 0;
        ((Attributes(object).get_uint32)(object, key, &mut value) >= 0).then_some(value)
    }
    unsafe fn GetUint64(object: *mut c_void, key: &Guid) -> Option<u64> {
        let mut value = 0;
        ((Attributes(object).get_uint64)(object, key, &mut value) >= 0).then_some(value)
    }
    unsafe fn GetGuid(object: *mut c_void, key: &Guid) -> Option<Guid> {
        let mut value = Guid {
            data1: 0,
            data2: 0,
            data3: 0,
            data4: [0; 8],
        };
        ((Attributes(object).get_guid)(object, key, &mut value) >= 0).then_some(value)
    }

    /// The thread's COM apartment and Media Foundation start, undone on
    /// drop (CoInitializeEx / MFStartup are counted per thread / process).
    struct MediaFoundationScope {
        uninitialize_com: bool,
        started: bool,
    }
    impl MediaFoundationScope {
        unsafe fn Enter() -> Option<Self> {
            let initialized = CoInitializeEx(ptr::null_mut(), COINIT_MULTITHREADED);
            if initialized < 0 && initialized != RPC_E_CHANGED_MODE {
                return None;
            }
            let scope = Self {
                uninitialize_com: initialized >= 0,
                started: MFStartup(MF_VERSION, MFSTARTUP_FULL) >= 0,
            };
            scope.started.then_some(scope)
        }
    }
    impl Drop for MediaFoundationScope {
        fn drop(&mut self) {
            // SAFETY: balanced with Enter on this thread.
            unsafe {
                if self.started {
                    MFShutdown();
                }
                if self.uninitialize_com {
                    CoUninitialize();
                }
            }
        }
    }

    fn Subtype(codec: VideoCodec) -> Guid {
        match codec {
            VideoCodec::H264 => MF_VIDEO_FORMAT_H264,
            VideoCodec::Hevc => MF_VIDEO_FORMAT_HEVC,
            VideoCodec::Vp8 => MF_VIDEO_FORMAT_VP80,
            VideoCodec::Vp9 => MF_VIDEO_FORMAT_VP90,
            VideoCodec::Av1 => MF_VIDEO_FORMAT_AV1,
        }
    }

    /// The activation objects of the synchronous decoder MFTs for `codec`
    /// (MFTEnumEx, sorted by merit), released on drop.
    struct Activates(Vec<ComPtr<IMFActivateVtbl>>);
    unsafe fn EnumerateDecoders(codec: VideoCodec) -> Activates {
        let input = RegisterTypeInfo {
            major_type: MF_MEDIA_TYPE_VIDEO,
            subtype: Subtype(codec),
        };
        let mut array: *mut *mut c_void = ptr::null_mut();
        let mut count = 0u32;
        let result = MFTEnumEx(
            MFT_CATEGORY_VIDEO_DECODER,
            MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
            &input,
            ptr::null(),
            &mut array,
            &mut count,
        );
        let mut activates = Vec::new();
        if result >= 0 && !array.is_null() {
            for index in 0..count as usize {
                if let Some(activate) = ComPtr::new(*array.add(index)) {
                    activates.push(activate);
                }
            }
            CoTaskMemFree(array as *mut c_void);
        }
        Activates(activates)
    }

    /// The Media Foundation decoders of the process.
    #[derive(Default)]
    pub(crate) struct MediaFoundationVideoDecoderService {
        supported: OnceLock<VideoCodecSupport>,
    }

    impl VideoDecoderService for MediaFoundationVideoDecoderService {
        fn SupportedCodecs(&self) -> VideoCodecSupport {
            *self.supported.get_or_init(|| {
                // Enumerated once on a thread of its own, so the caller's
                // (document) thread keeps its COM apartment.
                std::thread::Builder::new()
                    .name("media-foundation-query".into())
                    .spawn(|| {
                        let mut support = VideoCodecSupport::default();
                        // SAFETY: the scope covers every Media Foundation call.
                        unsafe {
                            let Some(_scope) = MediaFoundationScope::Enter() else {
                                return support;
                            };
                            for codec in VideoCodec::ALL {
                                if !EnumerateDecoders(codec).0.is_empty() {
                                    support.Add(codec);
                                }
                            }
                        }
                        support
                    })
                    .ok()
                    .and_then(|thread| thread.join().ok())
                    .unwrap_or_default()
            })
        }

        fn CreateVideoDecoder(&self, config: &VideoDecoderConfig) -> Option<Box<dyn VideoDecoder>> {
            // SAFETY: Media Foundation runs on this (media) thread inside the
            // decoder's scope.
            unsafe { MediaFoundationVideoDecoder::Create(config) }.map(|decoder| Box::new(decoder) as Box<dyn VideoDecoder>)
        }
    }

    /// The negotiated NV12 output (the output type's frame size, stride and
    /// display aperture, and its color description).
    #[derive(Clone, Copy, Default)]
    struct OutputFormat {
        frame_width: u32,
        frame_height: u32,
        stride: u32,
        visible_x: u32,
        visible_y: u32,
        visible_width: u32,
        visible_height: u32,
        matrix_bt601: Option<bool>,
        primaries_sd: Option<bool>,
    }

    /// One configured decoder MFT (MediaFoundationVideoDecoder's role).
    struct MediaFoundationVideoDecoder {
        // Field order is drop order: the transform goes before Media
        // Foundation shuts down.
        transform: ComPtr<IMFTransformVtbl>,
        output: Option<OutputFormat>,
        coded_width: u32,
        coded_height: u32,
        streaming: bool,
        _scope: MediaFoundationScope,
    }

    // SAFETY: the decoder is created and used on one media thread
    // (VideoDecoder's sequence); it only moves with the pipeline that owns
    // it before its first use.
    unsafe impl Send for MediaFoundationVideoDecoder {}

    impl MediaFoundationVideoDecoder {
        unsafe fn Create(config: &VideoDecoderConfig) -> Option<Self> {
            let scope = MediaFoundationScope::Enter()?;
            let activates = EnumerateDecoders(config.codec);
            for activate in &activates.0 {
                let mut transform = ptr::null_mut();
                if (activate.vtbl().activate_object)(activate.0, &IID_IMF_TRANSFORM, &mut transform) < 0 {
                    continue;
                }
                let Some(transform) = ComPtr::<IMFTransformVtbl>::new(transform) else {
                    continue;
                };
                let mut decoder = Self {
                    transform,
                    output: None,
                    coded_width: config.coded_width,
                    coded_height: config.coded_height,
                    streaming: false,
                    _scope: MediaFoundationScope {
                        uninitialize_com: false,
                        started: false,
                    },
                };
                if decoder.SetInputType(config) {
                    // Some decoders know their output only after the first
                    // input (MF_E_TRANSFORM_STREAM_CHANGE renegotiates).
                    decoder.NegotiateOutput();
                    decoder.Message(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING);
                    decoder.Message(MFT_MESSAGE_NOTIFY_START_OF_STREAM);
                    decoder.streaming = true;
                    decoder._scope = scope;
                    return Some(decoder);
                }
            }
            None
        }

        unsafe fn Message(&self, message: u32) -> HRESULT {
            (self.transform.vtbl().process_message)(self.transform.0, message, 0)
        }

        // SetInputType: the compressed format, its coded size if known.
        unsafe fn SetInputType(&self, config: &VideoDecoderConfig) -> bool {
            let mut media_type = ptr::null_mut();
            if MFCreateMediaType(&mut media_type) < 0 {
                return false;
            }
            let Some(media_type) = ComPtr::<IMFAttributesVtbl>::new(media_type) else {
                return false;
            };
            let attributes = media_type.vtbl();
            let subtype = Subtype(config.codec);
            (attributes.set_guid)(media_type.0, &MF_MT_MAJOR_TYPE, &MF_MEDIA_TYPE_VIDEO);
            (attributes.set_guid)(media_type.0, &MF_MT_SUBTYPE, &subtype);
            (attributes.set_uint32)(media_type.0, &MF_MT_INTERLACE_MODE, MF_VIDEO_INTERLACE_PROGRESSIVE);
            if config.coded_width > 0 && config.coded_height > 0 {
                (attributes.set_uint64)(
                    media_type.0,
                    &MF_MT_FRAME_SIZE,
                    (u64::from(config.coded_width) << 32) | u64::from(config.coded_height),
                );
            }
            (self.transform.vtbl().set_input_type)(self.transform.0, 0, media_type.0, 0) >= 0
        }

        // The first NV12 output type the transform offers, set and read.
        unsafe fn NegotiateOutput(&mut self) -> bool {
            for index in 0..MAX_ITERATIONS as u32 {
                let mut media_type = ptr::null_mut();
                if (self.transform.vtbl().get_output_available_type)(self.transform.0, 0, index, &mut media_type) < 0 {
                    return false;
                }
                let Some(media_type) = ComPtr::<IMFAttributesVtbl>::new(media_type) else {
                    return false;
                };
                if GetGuid(media_type.0, &MF_MT_SUBTYPE) != Some(MF_VIDEO_FORMAT_NV12) {
                    continue;
                }
                if (self.transform.vtbl().set_output_type)(self.transform.0, 0, media_type.0, 0) < 0 {
                    return false;
                }
                self.output = Self::ReadOutputFormat(media_type.0, self.coded_width, self.coded_height);
                return self.output.is_some();
            }
            false
        }

        unsafe fn ReadOutputFormat(media_type: *mut c_void, coded_width: u32, coded_height: u32) -> Option<OutputFormat> {
            let size = GetUint64(media_type, &MF_MT_FRAME_SIZE)?;
            let frame_width = (size >> 32) as u32;
            let frame_height = (size & 0xffff_ffff) as u32;
            if frame_width == 0 || frame_height == 0 {
                return None;
            }
            // The stride attribute is a signed UINT32; NV12 is top-down.
            let stride = GetUint32(media_type, &MF_MT_DEFAULT_STRIDE)
                .map(|stride| stride as i32)
                .filter(|stride| *stride > 0)
                .map_or(frame_width, |stride| stride as u32);
            let mut area = VideoArea::default();
            let mut area_size = 0u32;
            let has_area = (Attributes(media_type).get_blob)(
                media_type,
                &MF_MT_MINIMUM_DISPLAY_APERTURE,
                &mut area as *mut VideoArea as *mut u8,
                std::mem::size_of::<VideoArea>() as u32,
                &mut area_size,
            ) >= 0
                && area.width > 0
                && area.height > 0;
            let (visible_x, visible_y, visible_width, visible_height) = if has_area {
                (
                    area.offset_x.max(0) as u32,
                    area.offset_y.max(0) as u32,
                    area.width as u32,
                    area.height as u32,
                )
            } else if coded_width > 0 && coded_height > 0 {
                (0, 0, coded_width.min(frame_width), coded_height.min(frame_height))
            } else {
                (0, 0, frame_width, frame_height)
            };
            Some(OutputFormat {
                frame_width,
                frame_height,
                stride,
                visible_x: visible_x & !1,
                visible_y: visible_y & !1,
                visible_width: visible_width.min(frame_width.saturating_sub(visible_x & !1)),
                visible_height: visible_height.min(frame_height.saturating_sub(visible_y & !1)),
                matrix_bt601: GetUint32(media_type, &MF_MT_YUV_MATRIX)
                    .filter(|matrix| *matrix != 0)
                    .map(|matrix| matrix == MF_VIDEO_TRANSFER_MATRIX_BT601),
                primaries_sd: GetUint32(media_type, &MF_MT_VIDEO_PRIMARIES)
                    .filter(|primaries| *primaries > 1)
                    .map(|primaries| MF_VIDEO_PRIMARIES_SD.contains(&primaries)),
            })
        }

        unsafe fn InputSample(buffer: &DecoderBuffer<'_>) -> Option<ComPtr<IMFSampleVtbl>> {
            let length = u32::try_from(buffer.data.len()).ok()?;
            let mut sample = ptr::null_mut();
            if MFCreateSample(&mut sample) < 0 {
                return None;
            }
            let sample = ComPtr::<IMFSampleVtbl>::new(sample)?;
            let mut media_buffer = ptr::null_mut();
            if MFCreateMemoryBuffer(length.max(1), &mut media_buffer) < 0 {
                return None;
            }
            let media_buffer = ComPtr::<IMFMediaBufferVtbl>::new(media_buffer)?;
            let mut data: *mut u8 = ptr::null_mut();
            if (media_buffer.vtbl().lock)(media_buffer.0, &mut data, ptr::null_mut(), ptr::null_mut()) < 0 || data.is_null() {
                return None;
            }
            ptr::copy_nonoverlapping(buffer.data.as_ptr(), data, buffer.data.len());
            (media_buffer.vtbl().unlock)(media_buffer.0);
            (media_buffer.vtbl().set_current_length)(media_buffer.0, length);
            if (sample.vtbl().add_buffer)(sample.0, media_buffer.0) < 0 {
                return None;
            }
            // Media Foundation time: 100 ns units.
            (sample.vtbl().set_sample_time)(sample.0, (buffer.timestamp * 10_000_000.0).round() as i64);
            (sample.vtbl().set_sample_duration)(sample.0, (buffer.duration * 10_000_000.0).round() as i64);
            Some(sample)
        }

        // ProcessOutput until the transform needs input: the frames it had.
        unsafe fn Drain(&mut self, frames: &mut Vec<VideoFrameResource>) -> Result<(), VideoDecodeError> {
            for _ in 0..MAX_ITERATIONS {
                let mut info = OutputStreamInfo::default();
                if (self.transform.vtbl().get_output_stream_info)(self.transform.0, 0, &mut info) < 0 {
                    return Err(VideoDecodeError::Failed("GetOutputStreamInfo failed".into()));
                }
                let provides = info.flags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES != 0;
                let allocated = if provides {
                    None
                } else {
                    let Some(sample) = Self::OutputSample(info.size.max(self.OutputBytes())) else {
                        return Err(VideoDecodeError::Failed("output sample allocation failed".into()));
                    };
                    Some(sample)
                };
                let mut output = OutputDataBuffer {
                    stream_id: 0,
                    sample: allocated.as_ref().map_or(ptr::null_mut(), |sample| sample.0),
                    status: 0,
                    events: ptr::null_mut(),
                };
                let mut status = 0u32;
                let result = (self.transform.vtbl().process_output)(self.transform.0, 0, 1, &mut output, &mut status);
                drop(ComPtr::<IUnknownVtbl>::new(output.events));
                let produced = if provides {
                    ComPtr::<IMFSampleVtbl>::new(output.sample)
                } else {
                    allocated
                };
                if result == MF_E_TRANSFORM_NEED_MORE_INPUT {
                    return Ok(());
                }
                if result == MF_E_TRANSFORM_STREAM_CHANGE {
                    if !self.NegotiateOutput() {
                        return Err(VideoDecodeError::Failed("output renegotiation failed".into()));
                    }
                    continue;
                }
                if result < 0 {
                    return Err(VideoDecodeError::Failed(format!("ProcessOutput failed ({result:#x})")));
                }
                if let Some(sample) = produced {
                    if let Some(frame) = self.Extract(&sample) {
                        frames.push(frame);
                    }
                }
            }
            Ok(())
        }

        fn OutputBytes(&self) -> u32 {
            self.output.map_or(0, |output| {
                output
                    .stride
                    .saturating_mul(output.frame_height)
                    .saturating_mul(3)
                    / 2
            })
        }

        unsafe fn OutputSample(size: u32) -> Option<ComPtr<IMFSampleVtbl>> {
            let mut sample = ptr::null_mut();
            if MFCreateSample(&mut sample) < 0 {
                return None;
            }
            let sample = ComPtr::<IMFSampleVtbl>::new(sample)?;
            let mut media_buffer = ptr::null_mut();
            if MFCreateMemoryBuffer(size.max(1), &mut media_buffer) < 0 {
                return None;
            }
            let media_buffer = ComPtr::<IMFMediaBufferVtbl>::new(media_buffer)?;
            if (sample.vtbl().add_buffer)(sample.0, media_buffer.0) < 0 {
                return None;
            }
            Some(sample)
        }

        // The output sample's NV12 picture, copied into the frame's planes
        // (the visible aperture only).
        unsafe fn Extract(&self, sample: &ComPtr<IMFSampleVtbl>) -> Option<VideoFrameResource> {
            let output = self.output?;
            let mut contiguous = ptr::null_mut();
            if (sample.vtbl().convert_to_contiguous_buffer)(sample.0, &mut contiguous) < 0 {
                return None;
            }
            let media_buffer = ComPtr::<IMFMediaBufferVtbl>::new(contiguous)?;
            let plane_rows = output.frame_height as usize;
            let chroma_rows = plane_rows.div_ceil(2);
            // IMF2DBuffer gives the real pitch; a plain buffer uses the
            // output type's stride.
            let two_d = media_buffer.Query::<IMF2DBufferVtbl>(&IID_IMF_2D_BUFFER);
            let (data, pitch, length, locked_2d) = match &two_d {
                Some(buffer) => {
                    let mut scanline: *mut u8 = ptr::null_mut();
                    let mut pitch = 0i32;
                    if (buffer.vtbl().lock_2d)(buffer.0, &mut scanline, &mut pitch) < 0 || scanline.is_null() || pitch <= 0 {
                        return None;
                    }
                    let mut length = 0u32;
                    if (buffer.vtbl().get_contiguous_length)(buffer.0, &mut length) < 0 {
                        length = 0;
                    }
                    (scanline, pitch as usize, length as usize, true)
                }
                None => {
                    let mut data: *mut u8 = ptr::null_mut();
                    let mut current = 0u32;
                    if (media_buffer.vtbl().lock)(media_buffer.0, &mut data, ptr::null_mut(), &mut current) < 0 || data.is_null() {
                        return None;
                    }
                    (data, output.stride as usize, current as usize, false)
                }
            };
            let required = pitch * (plane_rows + chroma_rows);
            // Every read stays inside the locked planes: a picture that does
            // not fit its buffer is dropped, never read past.
            let copy = || -> Option<(Vec<u8>, Vec<u8>, usize, usize, usize)> {
                if !(length >= required || (length == 0 && locked_2d)) || pitch == 0 {
                    return None;
                }
                let width = output.visible_width as usize;
                let height = output.visible_height as usize;
                let x = output.visible_x as usize;
                let y = output.visible_y as usize;
                if width == 0 || height == 0 || x + width > pitch || y + height > plane_rows {
                    return None;
                }
                let y_plane = std::slice::from_raw_parts(data, pitch * plane_rows);
                let uv_plane = std::slice::from_raw_parts(data.add(pitch * plane_rows), pitch * chroma_rows);
                let mut y_out = vec![0u8; width * height];
                for row in 0..height {
                    let start = (y + row) * pitch + x;
                    y_out[row * width..(row + 1) * width].copy_from_slice(y_plane.get(start..start + width)?);
                }
                let chroma_width = width.div_ceil(2) * 2;
                let chroma_height = height.div_ceil(2);
                let mut uv_out = vec![128u8; chroma_width * chroma_height];
                let available = chroma_width.min(pitch - x);
                for row in 0..chroma_height {
                    let start = (y / 2 + row) * pitch + x;
                    let Some(source) = uv_plane.get(start..start + available) else {
                        break;
                    };
                    uv_out[row * chroma_width..row * chroma_width + available].copy_from_slice(source);
                }
                Some((y_out, uv_out, width, height, chroma_width))
            };
            let frame = copy();
            match &two_d {
                Some(buffer) if locked_2d => {
                    (buffer.vtbl().unlock_2d)(buffer.0);
                }
                _ => {
                    (media_buffer.vtbl().unlock)(media_buffer.0);
                }
            }
            let (y_out, uv_out, width, height, chroma_width) = frame?;
            if width == 0 || height == 0 {
                return None;
            }
            // VideoColorSpace's guess for an unspecified stream: BT.709
            // for HD, SMPTE 170M (BT.601) for SD.
            let sd = output.matrix_bt601.unwrap_or(height < 720);
            let primaries_sd = output.primaries_sd.unwrap_or(sd);
            let resource = VideoFrameResource {
                width: width as u32,
                height: height as u32,
                orientation: ImageOrientation::kDefault,
                format: VideoPixelFormat::Nv12,
                color_space: VideoColorSpace {
                    primaries: if primaries_sd {
                        VideoColorPrimaries::Smpte170M
                    } else {
                        VideoColorPrimaries::Bt709
                    },
                    transfer: VideoTransferFunction::Bt709,
                    matrix: if sd { VideoColorMatrix::Smpte170M } else { VideoColorMatrix::Bt709 },
                    range: VideoColorRange::Limited,
                },
                y_stride: width,
                uv_stride: chroma_width,
                y_plane: Arc::new(y_out),
                uv_plane: Arc::new(uv_out),
            };
            resource.Validate().then_some(resource)
        }
    }

    impl VideoDecoder for MediaFoundationVideoDecoder {
        fn Decode(&mut self, buffer: &DecoderBuffer<'_>) -> Result<Vec<VideoFrameResource>, VideoDecodeError> {
            let mut frames = Vec::new();
            // SAFETY: the transform lives on this thread inside its scope.
            unsafe {
                let Some(sample) = Self::InputSample(buffer) else {
                    return Err(VideoDecodeError::Failed("input sample allocation failed".into()));
                };
                for _ in 0..MAX_ITERATIONS {
                    let result = (self.transform.vtbl().process_input)(self.transform.0, 0, sample.0, 0);
                    if result == MF_E_NOTACCEPTING {
                        // The transform holds output first (ProcessInput's
                        // contract): take it, then offer the input again.
                        self.Drain(&mut frames)?;
                        continue;
                    }
                    if result < 0 {
                        return Err(VideoDecodeError::Failed(format!("ProcessInput failed ({result:#x})")));
                    }
                    break;
                }
                self.Drain(&mut frames)?;
            }
            Ok(frames)
        }

        fn Flush(&mut self) -> Result<Vec<VideoFrameResource>, VideoDecodeError> {
            let mut frames = Vec::new();
            // SAFETY: as Decode.
            unsafe {
                self.Message(MFT_MESSAGE_NOTIFY_END_OF_STREAM);
                self.Message(MFT_MESSAGE_COMMAND_DRAIN);
                self.Drain(&mut frames)?;
                self.Message(MFT_MESSAGE_NOTIFY_START_OF_STREAM);
            }
            Ok(frames)
        }

        fn Reset(&mut self) {
            // SAFETY: as Decode.
            unsafe {
                self.Message(MFT_MESSAGE_COMMAND_FLUSH);
                if self.streaming {
                    self.Message(MFT_MESSAGE_NOTIFY_START_OF_STREAM);
                }
            }
        }
    }
}
