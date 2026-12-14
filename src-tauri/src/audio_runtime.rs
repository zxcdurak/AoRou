use crate::audio_engine::AudioBlockEngine;
use crate::audio_thread::{AudioThreadError, AudioThreadWorker};
use serde::Serialize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc;

/// One explicitly selected capture-to-render stream for a prepared graph.
///
/// The initial WASAPI runtime deliberately accepts only matching 48 kHz mono/stereo
/// IEEE-float endpoint formats. It does not silently convert incompatible devices.
#[derive(Debug, Clone)]
pub struct WasapiGraphConfig {
    pub input_endpoint_id: String,
    pub output_endpoint_id: String,
    pub input_node_id: String,
    pub output_node_id: String,
    pub sample_rate_hz: u32,
    pub input_channels: u16,
    pub output_channels: u16,
    pub max_block_frames: usize,
    pub loopback_capture: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WasapiStreamState {
    Starting = 0,
    Running = 1,
    Stopped = 2,
    Failed = 3,
}

/// Fixed-size counters that the control side can sample without touching audio data.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WasapiStreamCounters {
    pub capture_packets: u64,
    pub silent_capture_packets: u64,
    pub capture_discontinuities: u64,
    pub capture_underrun_frames: u64,
    pub capture_ring_overrun_frames: u64,
    pub rendered_frames: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WasapiStreamSnapshot {
    pub state: WasapiStreamState,
    pub counters: WasapiStreamCounters,
}

struct WasapiStreamTelemetry {
    state: AtomicU8,
    capture_packets: AtomicU64,
    silent_capture_packets: AtomicU64,
    capture_discontinuities: AtomicU64,
    capture_underrun_frames: AtomicU64,
    capture_ring_overrun_frames: AtomicU64,
    rendered_frames: AtomicU64,
}

impl WasapiStreamTelemetry {
    fn new() -> Self {
        Self {
            state: AtomicU8::new(WasapiStreamState::Starting as u8),
            capture_packets: AtomicU64::new(0),
            silent_capture_packets: AtomicU64::new(0),
            capture_discontinuities: AtomicU64::new(0),
            capture_underrun_frames: AtomicU64::new(0),
            capture_ring_overrun_frames: AtomicU64::new(0),
            rendered_frames: AtomicU64::new(0),
        }
    }

    fn increment(counter: &AtomicU64, amount: u64) {
        let _ = counter.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
            Some(value.saturating_add(amount))
        });
    }

    fn snapshot(&self) -> WasapiStreamSnapshot {
        let state = match self.state.load(Ordering::Acquire) {
            1 => WasapiStreamState::Running,
            2 => WasapiStreamState::Stopped,
            3 => WasapiStreamState::Failed,
            _ => WasapiStreamState::Starting,
        };
        WasapiStreamSnapshot {
            state,
            counters: WasapiStreamCounters {
                capture_packets: self.capture_packets.load(Ordering::Relaxed),
                silent_capture_packets: self.silent_capture_packets.load(Ordering::Relaxed),
                capture_discontinuities: self.capture_discontinuities.load(Ordering::Relaxed),
                capture_underrun_frames: self.capture_underrun_frames.load(Ordering::Relaxed),
                capture_ring_overrun_frames: self
                    .capture_ring_overrun_frames
                    .load(Ordering::Relaxed),
                rendered_frames: self.rendered_frames.load(Ordering::Relaxed),
            },
        }
    }
}

/// Result of stopping the worker; endpoint/runtime errors are reported separately
/// from thread panics so device invalidation remains observable to the control side.
pub struct WasapiGraphStop {
    pub engine: AudioBlockEngine,
    pub stream_result: Result<(), String>,
}

/// Owns the WASAPI graph worker until it is explicitly stopped and joined.
pub struct WasapiGraphWorker {
    worker: Option<AudioThreadWorker>,
    result_receiver: mpsc::Receiver<Result<(), String>>,
    completed_result: Option<Result<(), String>>,
    telemetry: Arc<WasapiStreamTelemetry>,
}

impl WasapiGraphWorker {
    /// Starts capture and rendering only after the caller explicitly invokes this method.
    pub fn start(
        engine: AudioBlockEngine,
        config: WasapiGraphConfig,
    ) -> Result<Self, AudioThreadError> {
        let (result_sender, result_receiver) = mpsc::sync_channel(1);
        let telemetry = Arc::new(WasapiStreamTelemetry::new());
        let worker_telemetry = Arc::clone(&telemetry);
        let worker = AudioThreadWorker::spawn(engine, move |engine, shutdown| {
            let result = run_wasapi_graph(engine, &config, shutdown, &worker_telemetry);
            worker_telemetry.state.store(
                if result.is_ok() {
                    WasapiStreamState::Stopped as u8
                } else {
                    WasapiStreamState::Failed as u8
                },
                Ordering::Release,
            );
            let _ = result_sender.send(result);
        })?;
        Ok(Self {
            worker: Some(worker),
            result_receiver,
            completed_result: None,
            telemetry,
        })
    }

    pub fn request_stop(&self) {
        if let Some(worker) = &self.worker {
            worker.request_stop();
        }
    }

    /// Reads the current lifecycle state and bounded counters without blocking.
    pub fn snapshot(&self) -> WasapiStreamSnapshot {
        self.telemetry.snapshot()
    }

    /// Returns a completed stream error as soon as the worker exits, without joining it.
    pub fn try_result(&mut self) -> Option<&Result<(), String>> {
        if self.completed_result.is_none()
            && let Ok(result) = self.result_receiver.try_recv()
        {
            self.completed_result = Some(result);
        }
        self.completed_result.as_ref()
    }

    /// Requests shutdown, joins the worker, and returns the stopped graph runtime.
    pub fn join(mut self) -> Result<WasapiGraphStop, AudioThreadError> {
        let worker = self.worker.take().ok_or(AudioThreadError::Panicked)?;
        let engine = worker.join()?;
        let stream_result = self.completed_result.take().unwrap_or_else(|| {
            self.result_receiver
                .recv()
                .unwrap_or_else(|_| Err("WASAPI worker exited without a stream result".into()))
        });
        Ok(WasapiGraphStop {
            engine,
            stream_result,
        })
    }
}

#[cfg(windows)]
fn run_wasapi_graph(
    engine: &mut AudioBlockEngine,
    config: &WasapiGraphConfig,
    shutdown: &AtomicBool,
    telemetry: &WasapiStreamTelemetry,
) -> Result<(), String> {
    windows_runtime::run(engine, config, shutdown, telemetry)
}

#[cfg(not(windows))]
fn run_wasapi_graph(
    _engine: &mut AudioBlockEngine,
    _config: &WasapiGraphConfig,
    _shutdown: &AtomicBool,
    _telemetry: &WasapiStreamTelemetry,
) -> Result<(), String> {
    Err("WASAPI graph streaming is supported on Windows only".into())
}

#[cfg(windows)]
mod windows_runtime {
    use super::{WasapiGraphConfig, WasapiStreamState, WasapiStreamTelemetry};
    use crate::audio_engine::AudioBlockEngine;
    use crate::audio_format::{EndpointAudioFormat, SampleEncoding};
    use crate::graph_executor::GraphInput;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::Duration;
    use windows::Win32::Media::Audio::{
        AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, IAudioCaptureClient, IAudioClient,
        IAudioRenderClient, IMMDevice, IMMDeviceEnumerator, IMMEndpoint, MMDeviceEnumerator,
        WAVEFORMATEX, eCapture, eRender,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize,
    };
    use windows::core::{Interface, PCWSTR};

    const POLL_INTERVAL: Duration = Duration::from_millis(1);
    const BUFFER_BLOCKS: usize = 32;
    const AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY: u32 = 0x1;
    const AUDCLNT_BUFFERFLAGS_SILENT: u32 = 0x2;
    const AUDCLNT_E_DEVICE_INVALIDATED: i32 = 0x8889_0004_u32 as i32;

    fn audio_error(context: &str, error: windows::core::Error) -> String {
        if error.code().0 == AUDCLNT_E_DEVICE_INVALIDATED {
            format!(
                "{context}: selected audio endpoint was disconnected or invalidated; refresh devices and explicitly start the stream again"
            )
        } else {
            format!("{context}: {error}")
        }
    }

    struct ComApartment(bool);

    impl ComApartment {
        fn initialize() -> Result<Self, String> {
            // SAFETY: this worker owns COM initialization and all interfaces stay on this thread.
            match unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
                Ok(()) => Ok(Self(true)),
                Err(error) if error.code().0 == 0x80010106u32 as i32 => Ok(Self(false)),
                Err(error) => Err(format!("Could not initialize Windows audio COM: {error}")),
            }
        }
    }

    impl Drop for ComApartment {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: balances the successful CoInitializeEx call on this thread.
                unsafe { CoUninitialize() };
            }
        }
    }

    struct MixFormat(*mut WAVEFORMATEX);

    impl Drop for MixFormat {
        fn drop(&mut self) {
            // SAFETY: GetMixFormat allocates this pointer with CoTaskMemAlloc.
            unsafe { CoTaskMemFree(Some(self.0.cast())) };
        }
    }

    struct StartedClient<'a>(&'a IAudioClient);

    impl Drop for StartedClient<'_> {
        fn drop(&mut self) {
            // SAFETY: the initialized client remains alive on its owning worker thread.
            let _ = unsafe { self.0.Stop() };
        }
    }

    struct CapturePacket<'a> {
        client: &'a IAudioCaptureClient,
        frames: u32,
    }

    impl Drop for CapturePacket<'_> {
        fn drop(&mut self) {
            // SAFETY: GetBuffer succeeded and this packet is released exactly once.
            let _ = unsafe { self.client.ReleaseBuffer(self.frames) };
        }
    }

    struct RenderBuffer<'a> {
        client: &'a IAudioRenderClient,
        frames: u32,
        released: bool,
    }

    impl RenderBuffer<'_> {
        fn release(mut self) -> Result<(), String> {
            self.released = true;
            // SAFETY: GetBuffer succeeded for this exact frame count.
            unsafe { self.client.ReleaseBuffer(self.frames, 0) }
                .map_err(|error| audio_error("Could not submit graph output", error))
        }
    }

    impl Drop for RenderBuffer<'_> {
        fn drop(&mut self) {
            if !self.released {
                // SAFETY: releases an outstanding render buffer on an error path.
                let _ = unsafe { self.client.ReleaseBuffer(self.frames, 0) };
            }
        }
    }

    struct FrameRing<'a> {
        telemetry: &'a WasapiStreamTelemetry,
        samples: Vec<f32>,
        channels: usize,
        capacity_frames: usize,
        read_frame: usize,
        write_frame: usize,
        queued_frames: usize,
        target_frames: usize,
        phase: f32,
    }

    impl<'a> FrameRing<'a> {
        fn new(
            capacity_frames: usize,
            channels: usize,
            telemetry: &'a WasapiStreamTelemetry,
        ) -> Result<Self, String> {
            let sample_count = capacity_frames
                .checked_mul(channels)
                .ok_or_else(|| "Capture buffer capacity overflow".to_string())?;
            Ok(Self {
                telemetry,
                samples: vec![0.0; sample_count],
                channels,
                capacity_frames,
                read_frame: 0,
                write_frame: 0,
                queued_frames: 0,
                target_frames: capacity_frames / BUFFER_BLOCKS * 2,
                phase: 0.0,
            })
        }

        fn push_packet(&mut self, data: *const u8, frames: u32, flags: u32) -> Result<(), String> {
            WasapiStreamTelemetry::increment(&self.telemetry.capture_packets, 1);
            if flags & AUDCLNT_BUFFERFLAGS_SILENT != 0 {
                WasapiStreamTelemetry::increment(&self.telemetry.silent_capture_packets, 1);
            }
            if flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY != 0 {
                WasapiStreamTelemetry::increment(&self.telemetry.capture_discontinuities, 1);
            }
            if frames as usize > self.capacity_frames.saturating_sub(self.queued_frames) {
                WasapiStreamTelemetry::increment(
                    &self.telemetry.capture_ring_overrun_frames,
                    u64::from(frames),
                );
                return Err("Capture ring overrun; stopping the audio stream".into());
            }
            for frame in 0..frames as usize {
                let destination = self.write_frame * self.channels;
                for channel in 0..self.channels {
                    let value = if flags & AUDCLNT_BUFFERFLAGS_SILENT != 0 {
                        0.0
                    } else {
                        let offset = (frame * self.channels + channel) * size_of::<f32>();
                        // SAFETY: shared-mode float32 packets contain frames * channels samples.
                        unsafe { ptr::read_unaligned(data.add(offset).cast::<f32>()) }
                    };
                    self.samples[destination + channel] =
                        if value.is_finite() { value } else { 0.0 };
                }
                self.write_frame = (self.write_frame + 1) % self.capacity_frames;
                self.queued_frames += 1;
            }
            Ok(())
        }

        fn sample(&self, frame_offset: usize, channel: usize) -> f32 {
            if frame_offset >= self.queued_frames {
                return 0.0;
            }
            let frame = (self.read_frame + frame_offset) % self.capacity_frames;
            self.samples[frame * self.channels + channel]
        }

        fn resample_into(&mut self, output: &mut [f32], frames: usize) -> usize {
            let fill_error = self.queued_frames as f32 - self.target_frames as f32;
            // Small bounded occupancy feedback compensates for independent endpoint clocks.
            let correction = if self.target_frames == 0 {
                0.0
            } else {
                (fill_error / self.target_frames as f32 * 0.001).clamp(-0.005, 0.005)
            };
            let ratio = 1.0 + correction;
            let mut valid_frames = 0;
            for frame in 0..frames {
                let base = self.phase.floor() as usize;
                let fraction = self.phase - base as f32;
                if base < self.queued_frames {
                    valid_frames += 1;
                }
                for channel in 0..self.channels {
                    let first = self.sample(base, channel);
                    let second = if base.saturating_add(1) < self.queued_frames {
                        self.sample(base + 1, channel)
                    } else {
                        first
                    };
                    output[frame * self.channels + channel] = first + (second - first) * fraction;
                }
                self.phase += ratio;
            }
            let consumed = (self.phase.floor() as usize).min(self.queued_frames);
            self.read_frame = (self.read_frame + consumed) % self.capacity_frames;
            self.queued_frames -= consumed;
            self.phase -= consumed as f32;
            if self.queued_frames == 0 {
                self.phase = 0.0;
            }
            WasapiStreamTelemetry::increment(
                &self.telemetry.capture_underrun_frames,
                (frames - valid_frames) as u64,
            );
            valid_frames
        }
    }

    fn open_endpoint(
        enumerator: &IMMDeviceEnumerator,
        endpoint_id: &str,
        expected_flow: windows::Win32::Media::Audio::EDataFlow,
        description: &str,
    ) -> Result<IMMDevice, String> {
        if endpoint_id.trim().is_empty() || endpoint_id.contains('\0') {
            return Err(format!("A valid {description} endpoint ID is required"));
        }
        let wide_id: Vec<u16> = endpoint_id.encode_utf16().chain(Some(0)).collect();
        // SAFETY: wide_id is NUL-terminated and remains alive for GetDevice.
        let device = unsafe { enumerator.GetDevice(PCWSTR(wide_id.as_ptr())) }
            .map_err(|error| format!("Could not open the selected {description}: {error}"))?;
        // SAFETY: a live IMMDevice exposes IMMEndpoint through QueryInterface.
        let endpoint: IMMEndpoint = device
            .cast()
            .map_err(|error| format!("Could not validate {description} direction: {error}"))?;
        // SAFETY: endpoint is a valid IMMEndpoint.
        let flow = unsafe { endpoint.GetDataFlow() }
            .map_err(|error| format!("Could not read {description} direction: {error}"))?;
        if flow != expected_flow {
            return Err(format!("The selected endpoint is not a {description}"));
        }
        // SAFETY: device is a valid IMMDevice returned by GetDevice.
        let state = unsafe { device.GetState() }
            .map_err(|error| format!("Could not read {description} state: {error}"))?;
        if state.0 != 1 {
            return Err(format!("The selected {description} is not available"));
        }
        Ok(device)
    }

    fn get_format(client: &IAudioClient) -> Result<(MixFormat, EndpointAudioFormat), String> {
        // SAFETY: GetMixFormat returns CoTaskMem memory, freed by MixFormat.
        let raw = unsafe { client.GetMixFormat() }
            .map_err(|error| format!("Could not query endpoint mix format: {error}"))?;
        let allocation = MixFormat(raw);
        let parsed = EndpointAudioFormat::from_wasapi(allocation.0)?;
        Ok((allocation, parsed))
    }

    fn validate_format(
        format: EndpointAudioFormat,
        config: &WasapiGraphConfig,
        endpoint_name: &str,
    ) -> Result<(), String> {
        if format.sample_rate != config.sample_rate_hz
            || !matches!(format.channels, 1 | 2)
            || format.encoding != SampleEncoding::IeeeFloat
            || format.bits_per_sample != 32
            || format.valid_bits_per_sample != 32
        {
            return Err(format!(
                "Unsupported {endpoint_name} format: {} Hz, {} channels, {}-bit {}; this runtime requires 48 kHz, mono/stereo, 32-bit IEEE float",
                format.sample_rate,
                format.channels,
                format.bits_per_sample,
                format.encoding.label()
            ));
        }
        Ok(())
    }

    fn remap_channels(
        source: &[f32],
        destination: &mut [f32],
        frames: usize,
        source_channels: usize,
        destination_channels: usize,
    ) {
        for frame in 0..frames {
            match (source_channels, destination_channels) {
                (1, 1) | (2, 2) => {
                    let offset = frame * source_channels;
                    destination[offset..offset + destination_channels]
                        .copy_from_slice(&source[offset..offset + source_channels]);
                }
                (1, 2) => {
                    let sample = source[frame];
                    destination[frame * 2] = sample;
                    destination[frame * 2 + 1] = sample;
                }
                (2, 1) => {
                    destination[frame] = (source[frame * 2] + source[frame * 2 + 1]) * 0.5;
                }
                _ => unreachable!("endpoint formats were restricted to mono and stereo"),
            }
        }
    }

    pub(super) fn run(
        engine: &mut AudioBlockEngine,
        config: &WasapiGraphConfig,
        shutdown: &AtomicBool,
        telemetry: &WasapiStreamTelemetry,
    ) -> Result<(), String> {
        if config.sample_rate_hz != 48_000 {
            return Err("The initial WASAPI graph runtime requires a 48 kHz graph".into());
        }
        if !matches!(config.input_channels, 1 | 2)
            || !matches!(config.output_channels, 1 | 2)
            || config.max_block_frames == 0
        {
            return Err(
                "The WASAPI graph runtime requires mono/stereo graph ports and a nonzero block size"
                    .into(),
            );
        }
        let capacity_frames = config
            .max_block_frames
            .checked_mul(BUFFER_BLOCKS)
            .ok_or_else(|| "Capture ring capacity overflow".to_string())?;
        let _apartment = ComApartment::initialize()?;
        // SAFETY: COM is initialized on the owning audio worker thread.
        let enumerator: IMMDeviceEnumerator = unsafe {
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|error| format!("Could not create Windows audio enumerator: {error}"))?
        };
        if config.loopback_capture && config.input_endpoint_id == config.output_endpoint_id {
            return Err("Loopback capture and graph output cannot use the same endpoint".into());
        }
        let input_flow = if config.loopback_capture {
            eRender
        } else {
            eCapture
        };
        let source_label = if config.loopback_capture {
            "loopback input"
        } else {
            "capture input"
        };
        let input_device = open_endpoint(
            &enumerator,
            &config.input_endpoint_id,
            input_flow,
            source_label,
        )?;
        let output_device = open_endpoint(
            &enumerator,
            &config.output_endpoint_id,
            eRender,
            "audio output",
        )?;
        // SAFETY: each endpoint is activated and used only on this COM worker thread.
        let input_client: IAudioClient = unsafe { input_device.Activate(CLSCTX_ALL, None) }
            .map_err(|error| format!("Could not activate the selected input: {error}"))?;
        // SAFETY: each endpoint is activated and used only on this COM worker thread.
        let output_client: IAudioClient = unsafe { output_device.Activate(CLSCTX_ALL, None) }
            .map_err(|error| format!("Could not activate the selected output: {error}"))?;
        let (input_mix, input_format) = get_format(&input_client)?;
        let (output_mix, output_format) = get_format(&output_client)?;
        validate_format(input_format, config, "capture")?;
        validate_format(output_format, config, "render")?;
        let input_flags = if config.loopback_capture {
            AUDCLNT_STREAMFLAGS_LOOPBACK
        } else {
            0
        };
        // SAFETY: shared mode uses each endpoint's reported mix format.
        unsafe {
            input_client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    input_flags,
                    0,
                    0,
                    input_mix.0,
                    None,
                )
                .map_err(|error| format!("Could not initialize shared-mode capture: {error}"))?;
            output_client
                .Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 0, 0, output_mix.0, None)
                .map_err(|error| format!("Could not initialize shared-mode rendering: {error}"))?;
        }
        // SAFETY: both clients were initialized successfully above.
        let capture_client: IAudioCaptureClient = unsafe { input_client.GetService() }
            .map_err(|error| format!("Could not create audio capture client: {error}"))?;
        // SAFETY: both clients were initialized successfully above.
        let render_client: IAudioRenderClient = unsafe { output_client.GetService() }
            .map_err(|error| format!("Could not create audio render client: {error}"))?;
        // SAFETY: the clients are initialized and belong to this worker.
        unsafe {
            input_client
                .Start()
                .map_err(|error| audio_error("Could not start audio capture", error))?;
        }
        let _input_started = StartedClient(&input_client);
        // SAFETY: the client is initialized and Start is called on its owning worker.
        unsafe { output_client.Start() }
            .map_err(|error| audio_error("Could not start audio output", error))?;
        let _output_started = StartedClient(&output_client);
        telemetry
            .state
            .store(WasapiStreamState::Running as u8, Ordering::Release);

        let endpoint_input_channels = usize::from(input_format.channels);
        let endpoint_output_channels = usize::from(output_format.channels);
        let graph_input_channels = usize::from(config.input_channels);
        let graph_output_channels = usize::from(config.output_channels);
        let mut ring = FrameRing::new(capacity_frames, endpoint_input_channels, telemetry)?;
        let mut capture_block = vec![0.0_f32; config.max_block_frames * endpoint_input_channels];
        let mut input_block = vec![0.0_f32; config.max_block_frames * graph_input_channels];
        let mut output_block = vec![0.0_f32; config.max_block_frames * graph_output_channels];
        let mut render_block = vec![0.0_f32; config.max_block_frames * endpoint_output_channels];
        let input_node_id = config.input_node_id.as_str();
        let output_node_id = config.output_node_id.as_str();

        while !shutdown.load(Ordering::Acquire) {
            loop {
                // SAFETY: the active capture client is queried by its owning worker.
                let packet_frames = unsafe { capture_client.GetNextPacketSize() }
                    .map_err(|error| audio_error("Could not query capture packets", error))?;
                if packet_frames == 0 {
                    break;
                }
                let mut data = ptr::null_mut();
                let mut frames = 0;
                let mut flags = 0;
                // SAFETY: output pointers are writable and the active client owns the packet.
                unsafe {
                    capture_client
                        .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                        .map_err(|error| audio_error("Could not read a capture packet", error))?;
                }
                let _packet = CapturePacket {
                    client: &capture_client,
                    frames,
                };
                if frames > 0 && flags & AUDCLNT_BUFFERFLAGS_SILENT == 0 && data.is_null() {
                    return Err("Windows returned an empty capture packet".into());
                }
                ring.push_packet(data.cast(), frames, flags)?;
            }

            // SAFETY: the active shared-mode render client reports current padding.
            let padding = unsafe { output_client.GetCurrentPadding() }
                .map_err(|error| audio_error("Could not query output buffer padding", error))?;
            // SAFETY: the initialized render client's buffer size is available on this worker.
            let buffer_frames = unsafe { output_client.GetBufferSize() }
                .map_err(|error| audio_error("Could not query output buffer size", error))?;
            let available = buffer_frames.checked_sub(padding).ok_or_else(|| {
                "Windows reported output padding above buffer capacity".to_string()
            })?;
            if available == 0 {
                thread::sleep(POLL_INTERVAL);
                continue;
            }
            let render_byte_count = usize::try_from(available)
                .ok()
                .and_then(|frames| frames.checked_mul(usize::from(output_format.block_align)))
                .ok_or_else(|| "Output buffer size overflow".to_string())?;
            // SAFETY: the render client grants exactly `available` writable frames.
            let destination = unsafe { render_client.GetBuffer(available) }
                .map_err(|error| audio_error("Could not acquire an output buffer", error))?;
            let buffer = RenderBuffer {
                client: &render_client,
                frames: available,
                released: false,
            };
            if destination.is_null() {
                return Err("Windows returned an empty output buffer".into());
            }
            // Silence the whole endpoint buffer first so any later graph error releases
            // initialized samples rather than uninitialized memory.
            // SAFETY: GetBuffer grants `render_byte_count` writable bytes.
            unsafe { ptr::write_bytes(destination, 0, render_byte_count) };
            let mut offset_frames = 0_usize;
            while offset_frames < available as usize {
                let frames = (available as usize - offset_frames).min(config.max_block_frames);
                let endpoint_input_samples = frames * endpoint_input_channels;
                let graph_output_samples = frames * graph_output_channels;
                let endpoint_output_samples = frames * endpoint_output_channels;
                let valid_frames =
                    ring.resample_into(&mut capture_block[..endpoint_input_samples], frames);
                remap_channels(
                    &capture_block,
                    &mut input_block,
                    valid_frames,
                    endpoint_input_channels,
                    graph_input_channels,
                );
                let inputs = [GraphInput {
                    node_id: input_node_id,
                    samples: &input_block[..valid_frames * graph_input_channels],
                }];
                engine
                    .process_realtime_block(
                        &inputs,
                        output_node_id,
                        frames,
                        &mut output_block[..graph_output_samples],
                    )
                    .map_err(|error| {
                        format!("Could not process the active audio graph: {error}")
                    })?;
                remap_channels(
                    &output_block,
                    &mut render_block,
                    frames,
                    graph_output_channels,
                    endpoint_output_channels,
                );
                let byte_offset = offset_frames
                    .checked_mul(usize::from(output_format.block_align))
                    .ok_or_else(|| "Output buffer offset overflow".to_string())?;
                let byte_count = endpoint_output_samples
                    .checked_mul(size_of::<f32>())
                    .ok_or_else(|| "Output buffer length overflow".to_string())?;
                // SAFETY: GetBuffer grants available * block_align writable bytes; both graph
                // and endpoint formats have one or two interleaved 32-bit float channels.
                unsafe {
                    ptr::copy_nonoverlapping(
                        render_block.as_ptr().cast::<u8>(),
                        destination.add(byte_offset),
                        byte_count,
                    );
                }
                offset_frames += frames;
            }
            buffer.release()?;
            WasapiStreamTelemetry::increment(&telemetry.rendered_frames, u64::from(available));
        }
        Ok(())
    }
}
