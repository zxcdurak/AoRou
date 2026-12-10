#[cfg(windows)]
mod windows_output {
    use crate::audio_format::{EndpointAudioFormat, SampleEncoding};
    use serde::Serialize;
    use std::{
        ptr, thread,
        time::{Duration, Instant},
    };
    use windows::{
        Win32::{
            Media::Audio::{
                AUDCLNT_SHAREMODE_SHARED, IAudioClient, IAudioRenderClient, IMMDevice,
                IMMDeviceEnumerator, IMMEndpoint, MMDeviceEnumerator, WAVEFORMATEX, eRender,
            },
            System::Com::{
                CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
                CoUninitialize,
            },
        },
        core::{Interface, PCWSTR},
    };

    const TEST_DURATION: Duration = Duration::from_secs(3);
    const POLL_INTERVAL: Duration = Duration::from_millis(2);
    const TEST_TONE_HZ: f64 = 440.0;
    const TEST_TONE_PEAK: f64 = 0.015_848_931_924_611_134; // -36 dBFS

    #[derive(Debug, Clone, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct OutputTestResult {
        #[serde(flatten)]
        pub format: EndpointAudioFormat,
        pub frames_submitted: u64,
        pub tone_hz: u16,
        pub peak_dbfs: i8,
        pub elapsed_ms: u64,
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
            // SAFETY: the client was started on this worker and remains alive for this guard.
            let _ = unsafe { self.0.Stop() };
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
            // SAFETY: GetBuffer succeeded for this frame count; release it exactly once.
            unsafe { self.client.ReleaseBuffer(self.frames, 0) }
                .map_err(|error| format!("Could not submit audio output frames: {error}"))
        }
    }

    impl Drop for RenderBuffer<'_> {
        fn drop(&mut self) {
            if !self.released {
                // SAFETY: GetBuffer succeeded; release the outstanding buffer on error paths.
                let _ = unsafe { self.client.ReleaseBuffer(self.frames, 0) };
            }
        }
    }

    fn ensure_renderable_format(format: EndpointAudioFormat) -> Result<(), String> {
        match (format.encoding, format.bits_per_sample) {
            (SampleEncoding::Pcm, 8) if format.valid_bits_per_sample == 8 => {}
            (SampleEncoding::Pcm, 16 | 24 | 32) | (SampleEncoding::IeeeFloat, 32 | 64) => {}
            _ => {
                return Err(format!(
                    "Unsupported output sample representation: {}-bit {}",
                    format.bits_per_sample,
                    format.encoding.label()
                ));
            }
        }
        Ok(())
    }

    fn write_sample(
        destination: *mut u8,
        format: EndpointAudioFormat,
        sample: f64,
    ) -> Result<(), String> {
        let sample = sample.clamp(-1.0, 1.0);
        let shift = format.bits_per_sample - format.valid_bits_per_sample;
        match (format.encoding, format.bits_per_sample) {
            (SampleEncoding::IeeeFloat, 32) => {
                // SAFETY: the caller passes a frame slot with at least four writable bytes.
                unsafe { ptr::write_unaligned(destination.cast::<f32>(), sample as f32) };
            }
            (SampleEncoding::IeeeFloat, 64) => {
                // SAFETY: the caller passes a frame slot with at least eight writable bytes.
                unsafe { ptr::write_unaligned(destination.cast::<f64>(), sample) };
            }
            (SampleEncoding::Pcm, 8) if format.valid_bits_per_sample == 8 => {
                let midpoint = 1_i64 << 7;
                let value = (sample * (midpoint - 1) as f64).round() as i64 + midpoint;
                // SAFETY: 8-bit PCM occupies one writable byte.
                unsafe { destination.write((value.clamp(0, 255)) as u8) };
            }
            (SampleEncoding::Pcm, 16 | 24 | 32) => {
                let midpoint = 1_i64 << (format.valid_bits_per_sample - 1);
                let signed = (sample * (midpoint - 1) as f64).round() as i64;
                let aligned = (signed << shift) as i32;
                match format.bits_per_sample {
                    16 => {
                        // SAFETY: the caller passes a frame slot with at least two writable bytes.
                        unsafe { ptr::write_unaligned(destination.cast::<i16>(), aligned as i16) };
                    }
                    24 => {
                        let bytes = aligned.to_le_bytes();
                        // SAFETY: packed 24-bit PCM occupies the first three writable bytes.
                        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), destination, 3) };
                    }
                    32 => {
                        // SAFETY: the caller passes a frame slot with at least four writable bytes.
                        unsafe { ptr::write_unaligned(destination.cast::<i32>(), aligned) };
                    }
                    _ => unreachable!("sample bit depth was validated"),
                }
            }
            _ => return Err("Unsupported output sample representation".into()),
        }
        Ok(())
    }

    fn submit_tone_buffer(
        render_client: &IAudioRenderClient,
        frames: u32,
        first_frame: u64,
        format: EndpointAudioFormat,
    ) -> Result<(), String> {
        // SAFETY: the render client is initialized and grants exactly `frames` writable frames.
        let data = unsafe { render_client.GetBuffer(frames) }
            .map_err(|error| format!("Could not acquire an output buffer: {error}"))?;
        let buffer = RenderBuffer {
            client: render_client,
            frames,
            released: false,
        };
        if data.is_null() {
            return Err("Windows returned an empty output buffer".into());
        }
        let byte_count = usize::try_from(frames)
            .ok()
            .and_then(|count| count.checked_mul(usize::from(format.block_align)))
            .ok_or_else(|| "Output buffer size overflow".to_string())?;
        // SAFETY: GetBuffer grants `frames * block_align` writable bytes.
        unsafe { ptr::write_bytes(data, 0, byte_count) };
        for frame in 0..frames {
            let absolute_frame = first_frame + u64::from(frame);
            let phase = std::f64::consts::TAU * TEST_TONE_HZ * absolute_frame as f64
                / f64::from(format.sample_rate);
            let sample = phase.sin() * TEST_TONE_PEAK;
            let frame_offset = usize::try_from(frame)
                .ok()
                .and_then(|count| count.checked_mul(usize::from(format.block_align)))
                .ok_or_else(|| "Output frame offset overflow".to_string())?;
            for channel in 0..format.channels {
                let channel_offset = usize::from(channel)
                    .checked_mul(usize::from(format.bits_per_sample.div_ceil(8)))
                    .ok_or_else(|| "Output channel offset overflow".to_string())?;
                let byte_offset = frame_offset
                    .checked_add(channel_offset)
                    .ok_or_else(|| "Output sample offset overflow".to_string())?;
                // SAFETY: format validation ensures all channel sample slots fit in block_align.
                let sample_destination = unsafe { data.add(byte_offset) };
                write_sample(sample_destination, format, sample)?;
            }
        }
        buffer.release()
    }

    pub fn test_audio_output(endpoint_id: String) -> Result<OutputTestResult, String> {
        if endpoint_id.trim().is_empty() || endpoint_id.contains('\0') {
            return Err("A valid output endpoint ID is required".into());
        }
        let _apartment = ComApartment::initialize()?;
        // SAFETY: COM is initialized on this blocking worker; the enumerator remains local.
        let enumerator: IMMDeviceEnumerator = unsafe {
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|error| format!("Could not create Windows audio enumerator: {error}"))?
        };
        let endpoint_id_wide: Vec<u16> = endpoint_id.encode_utf16().chain(Some(0)).collect();
        // SAFETY: endpoint_id_wide is NUL-terminated and remains alive for the call.
        let device: IMMDevice = unsafe { enumerator.GetDevice(PCWSTR(endpoint_id_wide.as_ptr())) }
            .map_err(|error| format!("Could not open the selected output endpoint: {error}"))?;
        // SAFETY: the endpoint exposes IMMEndpoint through its COM interface.
        let endpoint: IMMEndpoint = device
            .cast()
            .map_err(|error| format!("Could not validate output endpoint direction: {error}"))?;
        // SAFETY: endpoint is a live IMMEndpoint returned by QueryInterface.
        let direction = unsafe { endpoint.GetDataFlow() }
            .map_err(|error| format!("Could not read output endpoint direction: {error}"))?;
        if direction != eRender {
            return Err("The selected endpoint is not an audio output".into());
        }
        // SAFETY: device is a valid endpoint returned by GetDevice.
        let state = unsafe { device.GetState() }
            .map_err(|error| format!("Could not read output endpoint state: {error}"))?;
        if state.0 != 1 {
            return Err("The selected output endpoint is not currently available".into());
        }
        // SAFETY: the endpoint is a render device, and IAudioClient stays on this worker.
        let audio_client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
            .map_err(|error| format!("Could not activate the selected output: {error}"))?;
        // SAFETY: GetMixFormat returns a CoTaskMem-allocated format valid until freed below.
        let mix_format = MixFormat(
            unsafe { audio_client.GetMixFormat() }
                .map_err(|error| format!("Could not query output mix format: {error}"))?,
        );
        let format = EndpointAudioFormat::from_wasapi(mix_format.0)?;
        ensure_renderable_format(format)?;
        // SAFETY: initialize with the endpoint's live mix format for shared-mode rendering.
        unsafe {
            audio_client
                .Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 0, 0, mix_format.0, None)
                .map_err(|error| format!("Could not initialize output shared mode: {error}"))?;
        }
        // SAFETY: the audio client was initialized successfully above.
        let render_client: IAudioRenderClient = unsafe { audio_client.GetService() }
            .map_err(|error| format!("Could not create audio render client: {error}"))?;
        // SAFETY: the client is initialized and its shared-mode buffer size is available.
        let buffer_frames = unsafe { audio_client.GetBufferSize() }
            .map_err(|error| format!("Could not query output buffer size: {error}"))?;
        if buffer_frames == 0 {
            return Err("Windows returned an empty output buffer size".into());
        }
        let total_frames = u64::from(format.sample_rate)
            .checked_mul(TEST_DURATION.as_secs())
            .ok_or_else(|| "Output test duration overflow".to_string())?;
        let first_frames = buffer_frames.min(total_frames as u32);
        submit_tone_buffer(&render_client, first_frames, 0, format)?;
        // SAFETY: the client is initialized and Start is called on its owning worker.
        unsafe { audio_client.Start() }
            .map_err(|error| format!("Could not start audio output: {error}"))?;
        let _started = StartedClient(&audio_client);
        let started_at = Instant::now();
        let deadline = started_at + TEST_DURATION + Duration::from_secs(2);
        let mut submitted_frames = u64::from(first_frames);
        while submitted_frames < total_frames {
            // SAFETY: the active shared-mode client reports padding on this worker.
            let padding = unsafe { audio_client.GetCurrentPadding() }
                .map_err(|error| format!("Could not query output buffer padding: {error}"))?;
            let available = buffer_frames.checked_sub(padding).ok_or_else(|| {
                "Windows reported output padding larger than its buffer".to_string()
            })?;
            if available == 0 {
                if Instant::now() >= deadline {
                    return Err("Timed out while waiting to render output audio".into());
                }
                thread::sleep(POLL_INTERVAL);
                continue;
            }
            let frames = u64::from(available).min(total_frames - submitted_frames) as u32;
            submit_tone_buffer(&render_client, frames, submitted_frames, format)?;
            submitted_frames += u64::from(frames);
        }
        let drain_deadline = Instant::now() + Duration::from_secs(1);
        loop {
            // SAFETY: the active shared-mode client reports padding on this worker.
            let padding = unsafe { audio_client.GetCurrentPadding() }
                .map_err(|error| format!("Could not query output drain state: {error}"))?;
            if padding == 0 {
                break;
            }
            if Instant::now() >= drain_deadline {
                return Err("Timed out while the output test tone was draining".into());
            }
            thread::sleep(POLL_INTERVAL);
        }
        Ok(OutputTestResult {
            format,
            frames_submitted: submitted_frames,
            tone_hz: TEST_TONE_HZ as u16,
            peak_dbfs: -36,
            elapsed_ms: started_at.elapsed().as_millis() as u64,
        })
    }

    #[cfg(test)]
    mod tests {
        use super::{EndpointAudioFormat, SampleEncoding, write_sample};

        #[test]
        fn encodes_a_pcm16_test_sample() {
            let format = EndpointAudioFormat {
                sample_rate: 48_000,
                channels: 1,
                bits_per_sample: 16,
                valid_bits_per_sample: 16,
                block_align: 2,
                encoding: SampleEncoding::Pcm,
                channel_mask: None,
            };
            let mut destination = [0_u8; 2];
            write_sample(destination.as_mut_ptr(), format, 0.5)
                .expect("PCM16 sample should encode");
            assert_eq!(destination, 16_384_i16.to_le_bytes());
        }

        #[test]
        fn encodes_a_float32_test_sample() {
            let format = EndpointAudioFormat {
                sample_rate: 48_000,
                channels: 1,
                bits_per_sample: 32,
                valid_bits_per_sample: 32,
                block_align: 4,
                encoding: SampleEncoding::IeeeFloat,
                channel_mask: None,
            };
            let mut destination = [0_u8; 4];
            write_sample(destination.as_mut_ptr(), format, 0.25)
                .expect("float32 sample should encode");
            let decoded = f32::from_le_bytes(destination);
            assert_eq!(decoded, 0.25);
        }
    }
}

#[cfg(windows)]
pub use windows_output::{OutputTestResult, test_audio_output};

#[cfg(not(windows))]
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputTestResult {
    #[serde(flatten)]
    pub format: crate::audio_format::EndpointAudioFormat,
    pub frames_submitted: u64,
    pub tone_hz: u16,
    pub peak_dbfs: i8,
    pub elapsed_ms: u64,
}
