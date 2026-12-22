//! The embedder's audio output for Web Audio (Blink's
//! Platform::CreateAudioDevice -> RendererWebAudioDeviceImpl over the audio
//! service's output stream).
//!
//! Windows: media/audio/win/audio_low_latency_output_win.cc's
//! WASAPIAudioOutputStream in shared, event-driven mode on its own render
//! thread (COM multithreaded apartment), the default render endpoint
//! (eRender / eConsole), 32-bit float at the context's rate with
//! AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM so the shared-mode engine converts to
//! the mix format. A device that fails to open falls back to the null
//! device. macOS (AudioUnit, audio_auhal_mac.cc) and Linux (PulseAudio /
//! ALSA) are not translated yet: their contexts use the null device, which
//! renders on a timer and discards the samples. A headless run keeps the
//! null device, as headless Chrome uses a fake audio output.

#[cfg(windows)]
pub(crate) use platform::WasapiAudioDeviceFactory;

/// Install the platform's audio output before the first Page (headless runs
/// and platforms without a translated output keep the null device).
pub(crate) fn initialize(options: &crate::options::Options) {
    if options.headless {
        return;
    }
    #[cfg(windows)]
    {
        browser::page::InitializeAudioOutput(std::sync::Arc::new(WasapiAudioDeviceFactory));
    }
}

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::mpsc;
    use std::time::Duration;

    use webaudio::platform::{
        AudioDevice, AudioDeviceCallback, AudioDeviceFactory, AudioDeviceInfo, AudioDeviceParams, NullAudioDevice,
        NULL_DEVICE_SAMPLE_RATE,
    };

    type HRESULT = i32;
    type HANDLE = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }
    /// CLSID_MMDeviceEnumerator {BCDE0395-E52F-467C-8E3D-C4579291692E}.
    const CLSID_MM_DEVICE_ENUMERATOR: Guid = Guid {
        data1: 0xBCDE_0395,
        data2: 0xE52F,
        data3: 0x467C,
        data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
    };
    /// IID_IMMDeviceEnumerator {A95664D2-9614-4F35-A746-DE8DB63617E6}.
    const IID_IMM_DEVICE_ENUMERATOR: Guid = Guid {
        data1: 0xA956_64D2,
        data2: 0x9614,
        data3: 0x4F35,
        data4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
    };
    /// IID_IAudioClient {1CB9AD4C-DBFA-4C32-B178-C2F568A703B2}.
    const IID_IAUDIO_CLIENT: Guid = Guid {
        data1: 0x1CB9_AD4C,
        data2: 0xDBFA,
        data3: 0x4C32,
        data4: [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2],
    };
    /// IID_IAudioRenderClient {F294ACFC-3146-4483-A7BF-ADDCA7C260E2}.
    const IID_IAUDIO_RENDER_CLIENT: Guid = Guid {
        data1: 0xF294_ACFC,
        data2: 0x3146,
        data3: 0x4483,
        data4: [0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2],
    };
    /// KSDATAFORMAT_SUBTYPE_IEEE_FLOAT {00000003-0000-0010-8000-00AA00389B71}.
    const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: Guid = Guid {
        data1: 0x0000_0003,
        data2: 0x0000,
        data3: 0x0010,
        data4: [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
    };
    const COINIT_MULTITHREADED: u32 = 0x0;
    const CLSCTX_ALL: u32 = 0x17;
    const E_RENDER: u32 = 0;
    const E_CONSOLE: u32 = 0;
    const AUDCLNT_SHAREMODE_SHARED: u32 = 0;
    const AUDCLNT_STREAMFLAGS_EVENTCALLBACK: u32 = 0x0004_0000;
    const AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM: u32 = 0x8000_0000;
    const AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY: u32 = 0x0800_0000;
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
    const WAIT_OBJECT_0: u32 = 0;
    /// 20 ms in REFERENCE_TIME (100 ns) units.
    const BUFFER_DURATION: i64 = 200_000;

    /// WAVEFORMATEX (mmreg.h, packed).
    #[repr(C, packed)]
    #[derive(Clone, Copy)]
    struct WaveFormatEx {
        format_tag: u16,
        channels: u16,
        samples_per_sec: u32,
        avg_bytes_per_sec: u32,
        block_align: u16,
        bits_per_sample: u16,
        size: u16,
    }
    /// WAVEFORMATEXTENSIBLE (mmreg.h, packed).
    #[repr(C, packed)]
    #[derive(Clone, Copy)]
    struct WaveFormatExtensible {
        format: WaveFormatEx,
        valid_bits_per_sample: u16,
        channel_mask: u32,
        sub_format: Guid,
    }

    #[repr(C)]
    struct IUnknownVtbl {
        query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
    }
    type Unused = *const c_void;
    /// IMMDeviceEnumerator (mmdeviceapi.h).
    #[repr(C)]
    struct IMMDeviceEnumeratorVtbl {
        unknown: IUnknownVtbl,
        _enum_audio_endpoints: Unused,
        get_default_audio_endpoint: unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> HRESULT,
        _get_device: Unused,
        _register_endpoint_notification_callback: Unused,
        _unregister_endpoint_notification_callback: Unused,
    }
    /// IMMDevice (mmdeviceapi.h).
    #[repr(C)]
    struct IMMDeviceVtbl {
        unknown: IUnknownVtbl,
        activate: unsafe extern "system" fn(*mut c_void, *const Guid, u32, *mut c_void, *mut *mut c_void) -> HRESULT,
        _open_property_store: Unused,
        _get_id: Unused,
        _get_state: Unused,
    }
    /// IAudioClient (audioclient.h).
    #[repr(C)]
    struct IAudioClientVtbl {
        unknown: IUnknownVtbl,
        initialize: unsafe extern "system" fn(*mut c_void, u32, u32, i64, i64, *const c_void, *const Guid) -> HRESULT,
        get_buffer_size: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
        _get_stream_latency: Unused,
        get_current_padding: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
        _is_format_supported: Unused,
        get_mix_format: unsafe extern "system" fn(*mut c_void, *mut *mut WaveFormatEx) -> HRESULT,
        get_device_period: unsafe extern "system" fn(*mut c_void, *mut i64, *mut i64) -> HRESULT,
        start: unsafe extern "system" fn(*mut c_void) -> HRESULT,
        stop: unsafe extern "system" fn(*mut c_void) -> HRESULT,
        reset: unsafe extern "system" fn(*mut c_void) -> HRESULT,
        set_event_handle: unsafe extern "system" fn(*mut c_void, HANDLE) -> HRESULT,
        get_service: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT,
    }
    /// IAudioRenderClient (audioclient.h).
    #[repr(C)]
    struct IAudioRenderClientVtbl {
        unknown: IUnknownVtbl,
        get_buffer: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u8) -> HRESULT,
        release_buffer: unsafe extern "system" fn(*mut c_void, u32, u32) -> HRESULT,
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> HRESULT;
        fn CoUninitialize();
        fn CoCreateInstance(
            clsid: *const Guid,
            outer: *mut c_void,
            context: u32,
            iid: *const Guid,
            object: *mut *mut c_void,
        ) -> HRESULT;
        fn CoTaskMemFree(memory: *mut c_void);
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateEventW(attributes: *mut c_void, manual_reset: i32, initial_state: i32, name: *const u16) -> HANDLE;
        fn WaitForSingleObject(handle: HANDLE, milliseconds: u32) -> u32;
        fn CloseHandle(handle: HANDLE) -> i32;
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
    }
    impl<V> Drop for ComPtr<V> {
        fn drop(&mut self) {
            unsafe {
                let unknown = &**(self.0 as *mut *const IUnknownVtbl);
                (unknown.release)(self.0);
            }
        }
    }

    /// An opened shared-mode render stream.
    struct Stream {
        client: ComPtr<IAudioClientVtbl>,
        render: ComPtr<IAudioRenderClientVtbl>,
        event: HANDLE,
        buffer_frames: u32,
        info: AudioDeviceInfo,
    }

    impl Drop for Stream {
        fn drop(&mut self) {
            unsafe {
                (self.client.vtbl().stop)(self.client.0);
                CloseHandle(self.event);
            }
        }
    }

    // WASAPIAudioOutputStream::Open on the default render endpoint.
    unsafe fn OpenStream(params: &AudioDeviceParams) -> Option<Stream> {
        let mut enumerator = ptr::null_mut();
        if CoCreateInstance(
            &CLSID_MM_DEVICE_ENUMERATOR,
            ptr::null_mut(),
            CLSCTX_ALL,
            &IID_IMM_DEVICE_ENUMERATOR,
            &mut enumerator,
        ) < 0
        {
            return None;
        }
        let enumerator = ComPtr::<IMMDeviceEnumeratorVtbl>::new(enumerator)?;
        let mut device = ptr::null_mut();
        if (enumerator.vtbl().get_default_audio_endpoint)(enumerator.0, E_RENDER, E_CONSOLE, &mut device) < 0 {
            return None;
        }
        let device = ComPtr::<IMMDeviceVtbl>::new(device)?;
        let mut client = ptr::null_mut();
        if (device.vtbl().activate)(device.0, &IID_IAUDIO_CLIENT, CLSCTX_ALL, ptr::null_mut(), &mut client) < 0 {
            return None;
        }
        let client = ComPtr::<IAudioClientVtbl>::new(client)?;
        let mut mix: *mut WaveFormatEx = ptr::null_mut();
        if (client.vtbl().get_mix_format)(client.0, &mut mix) < 0 || mix.is_null() {
            return None;
        }
        let mix_format = ptr::read_unaligned(mix);
        let channel_mask = if mix_format.format_tag == WAVE_FORMAT_EXTENSIBLE {
            ptr::read_unaligned(mix as *const WaveFormatExtensible).channel_mask
        } else {
            0
        };
        CoTaskMemFree(mix as *mut c_void);
        let channels = mix_format.channels.max(1);
        let rate = params.sample_rate.map_or(mix_format.samples_per_sec, |rate| rate.round() as u32);
        let block_align = channels * 4;
        let format = WaveFormatExtensible {
            format: WaveFormatEx {
                format_tag: WAVE_FORMAT_EXTENSIBLE,
                channels,
                samples_per_sec: rate,
                avg_bytes_per_sec: rate * block_align as u32,
                block_align,
                bits_per_sample: 32,
                size: 22,
            },
            valid_bits_per_sample: 32,
            channel_mask: if channel_mask != 0 {
                channel_mask
            } else if channels == 2 {
                0x3
            } else {
                0
            },
            sub_format: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
        };
        let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if (client.vtbl().initialize)(
            client.0,
            AUDCLNT_SHAREMODE_SHARED,
            flags,
            BUFFER_DURATION,
            0,
            &format as *const WaveFormatExtensible as *const c_void,
            ptr::null(),
        ) < 0
        {
            return None;
        }
        let event = CreateEventW(ptr::null_mut(), 0, 0, ptr::null());
        if event.is_null() {
            return None;
        }
        if (client.vtbl().set_event_handle)(client.0, event) < 0 {
            CloseHandle(event);
            return None;
        }
        let mut buffer_frames = 0u32;
        if (client.vtbl().get_buffer_size)(client.0, &mut buffer_frames) < 0 || buffer_frames == 0 {
            CloseHandle(event);
            return None;
        }
        let mut default_period = 0i64;
        let mut minimum_period = 0i64;
        let period_frames = if (client.vtbl().get_device_period)(client.0, &mut default_period, &mut minimum_period) >= 0
            && default_period > 0
        {
            ((default_period as f64 / 10_000_000.0) * rate as f64).round() as u32
        } else {
            buffer_frames / 2
        };
        let mut render = ptr::null_mut();
        if (client.vtbl().get_service)(client.0, &IID_IAUDIO_RENDER_CLIENT, &mut render) < 0 {
            CloseHandle(event);
            return None;
        }
        let render = ComPtr::<IAudioRenderClientVtbl>::new(render)?;
        Some(Stream {
            client,
            render,
            event,
            buffer_frames,
            info: AudioDeviceInfo {
                sample_rate: rate as f32,
                channels: channels as u32,
                frames_per_buffer: period_frames.max(1),
            },
        })
    }

    impl Stream {
        // WASAPIAudioOutputStream::RenderAudioFromSource: fill what the
        // endpoint buffer has room for.
        unsafe fn Fill(&self, callback: &mut dyn AudioDeviceCallback) {
            let mut padding = 0u32;
            if (self.client.vtbl().get_current_padding)(self.client.0, &mut padding) < 0 {
                return;
            }
            let available = self.buffer_frames.saturating_sub(padding);
            if available == 0 {
                return;
            }
            let mut data: *mut u8 = ptr::null_mut();
            if (self.render.vtbl().get_buffer)(self.render.0, available, &mut data) < 0 || data.is_null() {
                return;
            }
            let channels = self.info.channels as usize;
            let samples = std::slice::from_raw_parts_mut(data as *mut f32, available as usize * channels);
            callback.Render(samples, channels, available as usize);
            (self.render.vtbl().release_buffer)(self.render.0, available, 0);
        }
    }

    enum Command {
        Start,
        Stop(mpsc::Sender<()>),
        Quit,
    }

    /// A WASAPI output stream on its render thread.
    struct WasapiAudioDevice {
        info: AudioDeviceInfo,
        commands: mpsc::Sender<Command>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl AudioDevice for WasapiAudioDevice {
        fn Info(&self) -> AudioDeviceInfo {
            self.info
        }
        fn Start(&mut self) {
            let _ = self.commands.send(Command::Start);
        }
        fn Stop(&mut self) {
            let (done, wait) = mpsc::channel();
            if self.commands.send(Command::Stop(done)).is_ok() {
                let _ = wait.recv_timeout(Duration::from_secs(2));
            }
        }
    }

    impl Drop for WasapiAudioDevice {
        fn drop(&mut self) {
            let _ = self.commands.send(Command::Quit);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    /// AudioDeviceFactory over WASAPI shared mode.
    pub(crate) struct WasapiAudioDeviceFactory;

    type Opened = Result<AudioDeviceInfo, Box<dyn AudioDeviceCallback>>;

    impl AudioDeviceFactory for WasapiAudioDeviceFactory {
        fn CreateAudioDevice(
            &self,
            params: &AudioDeviceParams,
            callback: Box<dyn AudioDeviceCallback>,
        ) -> Box<dyn AudioDevice> {
            let (opened_sender, opened) = mpsc::channel::<Opened>();
            let (commands, command_receiver) = mpsc::channel::<Command>();
            let thread_params = params.clone();
            let spawned = std::thread::Builder::new()
                .name("webaudio-wasapi-output".into())
                .spawn(move || RenderThread(thread_params, callback, opened_sender, command_receiver));
            let Ok(thread) = spawned else {
                // The callback went with the failed closure; a silent null
                // device keeps the context consistent.
                return Box::new(NullAudioDevice::new(
                    params.sample_rate.unwrap_or(NULL_DEVICE_SAMPLE_RATE),
                    Box::new(SilentCallback),
                ));
            };
            match opened.recv_timeout(Duration::from_secs(3)) {
                Ok(Ok(info)) => Box::new(WasapiAudioDevice {
                    info,
                    commands,
                    thread: Some(thread),
                }),
                Ok(Err(callback)) => {
                    let _ = thread.join();
                    Box::new(NullAudioDevice::new(params.sample_rate.unwrap_or(NULL_DEVICE_SAMPLE_RATE), callback))
                }
                Err(_) => {
                    let _ = commands.send(Command::Quit);
                    Box::new(NullAudioDevice::new(
                        params.sample_rate.unwrap_or(NULL_DEVICE_SAMPLE_RATE),
                        Box::new(SilentCallback),
                    ))
                }
            }
        }
    }

    struct SilentCallback;
    impl AudioDeviceCallback for SilentCallback {
        fn Render(&mut self, destination: &mut [f32], _channels: usize, _frames: usize) {
            destination.iter_mut().for_each(|sample| *sample = 0.0);
        }
    }

    // The stream's render thread: opens the stream in a multithreaded
    // apartment, reports it, then renders whenever the endpoint signals
    // while started.
    fn RenderThread(
        params: AudioDeviceParams,
        mut callback: Box<dyn AudioDeviceCallback>,
        opened: mpsc::Sender<Opened>,
        commands: mpsc::Receiver<Command>,
    ) {
        let initialized = unsafe { CoInitializeEx(ptr::null_mut(), COINIT_MULTITHREADED) };
        let stream = unsafe { OpenStream(&params) };
        let Some(stream) = stream else {
            let _ = opened.send(Err(callback));
            if initialized >= 0 {
                unsafe { CoUninitialize() };
            }
            return;
        };
        let _ = opened.send(Ok(stream.info));
        let mut running = false;
        loop {
            let command = if running {
                match commands.try_recv() {
                    Ok(command) => Some(command),
                    Err(mpsc::TryRecvError::Empty) => None,
                    Err(mpsc::TryRecvError::Disconnected) => Some(Command::Quit),
                }
            } else {
                Some(commands.recv().unwrap_or(Command::Quit))
            };
            match command {
                Some(Command::Start) => {
                    if !running {
                        unsafe {
                            // Prime the endpoint buffer before starting.
                            stream.Fill(&mut *callback);
                            running = (stream.client.vtbl().start)(stream.client.0) >= 0;
                        }
                    }
                }
                Some(Command::Stop(done)) => {
                    if running {
                        unsafe {
                            (stream.client.vtbl().stop)(stream.client.0);
                            (stream.client.vtbl().reset)(stream.client.0);
                        }
                        running = false;
                    }
                    let _ = done.send(());
                }
                Some(Command::Quit) => break,
                None => {}
            }
            if running {
                let waited = unsafe { WaitForSingleObject(stream.event, 100) };
                if waited == WAIT_OBJECT_0 {
                    unsafe { stream.Fill(&mut *callback) };
                }
            }
        }
        drop(stream);
        if initialized >= 0 {
            unsafe { CoUninitialize() };
        }
    }
}
