#[cfg(windows)]
mod windows_capture {
    use serde::Serialize;
    use std::{
        ptr, thread,
        time::{Duration, Instant},
    };
    use windows::{
        Win32::{
            Media::Audio::{
                AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, EDataFlow,
                IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator, IMMEndpoint,
                MMDeviceEnumerator, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, eCapture, eRender,
            },
            System::Com::{
                CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
                CoUninitialize,
            },
        },
        core::{GUID, Interface, PCWSTR},
    };

    const TEST_DURATION: Duration = Duration::from_secs(3);
    const PACKET_POLL_INTERVAL: Duration = Duration::from_millis(5);
    const AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY: u32 = 0x1;
    const AUDCLNT_BUFFERFLAGS_SILENT: u32 = 0x2;

    #[derive(Debug, Clone, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct MicrophoneTestResult {
        pub sample_rate: u32,
        pub channels: u16,
        pub bits_per_sample: u16,
        pub encoding: String,
        pub block_align: u16,
        pub packets: u64,
        pub frames: u64,
        pub silent_packets: u64,
        pub discontinuities: u64,
        pub elapsed_ms: u64,
    }

    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    struct CaptureSummary {
        packets: u64,
        frames: u64,
        silent_packets: u64,
        discontinuities: u64,
    }

    impl CaptureSummary {
        fn record(&mut self, frames: u32, flags: u32) {
            self.packets += 1;
            self.frames += u64::from(frames);
            self.silent_packets += u64::from(flags & AUDCLNT_BUFFERFLAGS_SILENT != 0);
            self.discontinuities += u64::from(flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY != 0);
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
            // SAFETY: the client was started on this worker and remains alive for this guard.
            let _ = unsafe { self.0.Stop() };
        }
    }

    struct CapturePacket<'a> {
        client: &'a IAudioCaptureClient,
        frames: u32,
    }

    impl Drop for CapturePacket<'_> {
        fn drop(&mut self) {
            // SAFETY: GetBuffer succeeded for this packet; release it exactly once.
            let _ = unsafe { self.client.ReleaseBuffer(self.frames) };
        }
    }

    fn endpoint_format(format: *mut WAVEFORMATEX) -> Result<(u32, u16, u16, u16, String), String> {
        if format.is_null() {
            return Err("Windows returned an empty audio capture format".into());
        }
        // WAVEFORMATEX is packed, so copy it without forming references to packed fields.
        // SAFETY: GetMixFormat returns a valid pointer to at least WAVEFORMATEX storage.
        let base = unsafe { ptr::read_unaligned(format) };
        let sample_rate = base.nSamplesPerSec;
        let channels = base.nChannels;
        let bits_per_sample = base.wBitsPerSample;
        let block_align = base.nBlockAlign;
        let bytes_per_sample = bits_per_sample.div_ceil(8);
        let expected_align = u32::from(channels)
            .checked_mul(u32::from(bytes_per_sample))
            .ok_or_else(|| {
                "Microphone format has an invalid channel count or bit depth".to_string()
            })?;
        if sample_rate == 0
            || channels == 0
            || bits_per_sample == 0
            || block_align == 0
            || u32::from(block_align) < expected_align
        {
            return Err("Windows returned an inconsistent audio capture format".into());
        }
        if u64::from(sample_rate) * u64::from(block_align) != u64::from(base.nAvgBytesPerSec) {
            return Err("Windows returned inconsistent microphone byte-rate metadata".into());
        }
        let encoding = match base.wFormatTag {
            1 => "PCM",
            3 => "IEEE float",
            0xfffe => {
                if base.cbSize < 22 {
                    return Err(
                        "Windows returned a truncated extensible audio capture format".into(),
                    );
                }
                // SAFETY: cbSize confirms the allocated mix format includes WAVEFORMATEXTENSIBLE.
                let extended =
                    unsafe { ptr::read_unaligned(format.cast::<WAVEFORMATEXTENSIBLE>()) };
                let valid_bits = unsafe { extended.Samples.wValidBitsPerSample };
                if valid_bits == 0 || valid_bits > bits_per_sample {
                    return Err("Windows returned invalid extensible sample precision".into());
                }
                let pcm = windows::Win32::Media::KernelStreaming::KSDATAFORMAT_SUBTYPE_PCM;
                let ieee_float = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
                let subformat = extended.SubFormat;
                if subformat == pcm {
                    "PCM"
                } else if subformat == ieee_float {
                    "IEEE float"
                } else {
                    return Err(
                        "The microphone uses an unsupported extensible sample format".into(),
                    );
                }
            }
            tag => return Err(format!("Unsupported audio capture format tag: {tag}")),
        };
        Ok((
            sample_rate,
            channels,
            bits_per_sample,
            block_align,
            encoding.into(),
        ))
    }

    pub fn test_microphone(endpoint_id: String) -> Result<MicrophoneTestResult, String> {
        test_capture(endpoint_id, eCapture, 0, "microphone input")
    }

    pub fn test_loopback(endpoint_id: String) -> Result<LoopbackTestResult, String> {
        test_capture(
            endpoint_id,
            eRender,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            "system audio loopback",
        )
    }

    pub type LoopbackTestResult = MicrophoneTestResult;

    fn test_capture(
        endpoint_id: String,
        expected_flow: EDataFlow,
        stream_flags: u32,
        source_name: &str,
    ) -> Result<MicrophoneTestResult, String> {
        if endpoint_id.trim().is_empty() || endpoint_id.contains('\0') {
            return Err("A valid Windows audio endpoint ID is required".into());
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
            .map_err(|error| format!("Could not open the selected audio endpoint: {error}"))?;
        // SAFETY: the endpoint exposes IMMEndpoint through its COM interface.
        let endpoint: IMMEndpoint = device
            .cast()
            .map_err(|error| format!("Could not validate audio endpoint direction: {error}"))?;
        // SAFETY: endpoint is a live IMMEndpoint returned by QueryInterface.
        let direction = unsafe { endpoint.GetDataFlow() }
            .map_err(|error| format!("Could not read audio endpoint direction: {error}"))?;
        if direction != expected_flow {
            return Err(format!(
                "The selected endpoint is not a {source_name} endpoint"
            ));
        }
        // SAFETY: device is a valid endpoint returned by GetDevice.
        let state = unsafe { device.GetState() }
            .map_err(|error| format!("Could not read audio endpoint state: {error}"))?;
        if state.0 != 1 {
            return Err("The selected audio endpoint is not currently available".into());
        }
        // SAFETY: the endpoint is a capture device, and IAudioClient is used only on this worker.
        let audio_client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
            .map_err(|error| format!("Could not activate the selected audio endpoint: {error}"))?;
        // SAFETY: GetMixFormat returns a CoTaskMem-allocated format valid until freed below.
        let mix_format = MixFormat(
            unsafe { audio_client.GetMixFormat() }
                .map_err(|error| format!("Could not query microphone mix format: {error}"))?,
        );
        let (sample_rate, channels, bits_per_sample, block_align, encoding) =
            endpoint_format(mix_format.0)?;
        // Shared mode uses the endpoint's returned mix format directly. This diagnostic probe
        // polls from a blocking worker and does not create an audio-engine callback.
        // SAFETY: the format is the live endpoint mix format and all durations/flags are valid
        // for shared-mode polling.
        unsafe {
            audio_client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    stream_flags,
                    0,
                    0,
                    mix_format.0,
                    None,
                )
                .map_err(|error| format!("Could not initialize shared-mode capture: {error}"))?;
        }
        // SAFETY: the client was initialized successfully above.
        let capture_client: IAudioCaptureClient = unsafe { audio_client.GetService() }
            .map_err(|error| format!("Could not create audio capture client: {error}"))?;
        // SAFETY: the client is initialized and Start is called on its owning worker.
        unsafe { audio_client.Start() }
            .map_err(|error| format!("Could not start audio capture: {error}"))?;
        let _started = StartedClient(&audio_client);
        let started_at = Instant::now();
        let deadline = started_at + TEST_DURATION;
        let mut summary = CaptureSummary::default();
        while Instant::now() < deadline {
            // SAFETY: the capture client is active on this worker and returns the pending packet size.
            let next_packet = unsafe { capture_client.GetNextPacketSize() }
                .map_err(|error| format!("Could not query audio capture packets: {error}"))?;
            if next_packet == 0 {
                thread::sleep(PACKET_POLL_INTERVAL);
                continue;
            }
            let mut data = ptr::null_mut();
            let mut frames = 0;
            let mut flags = 0;
            // SAFETY: all output pointers are writable and the active client owns the returned buffer.
            unsafe {
                capture_client
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                    .map_err(|error| format!("Could not read a audio capture packet: {error}"))?;
            }
            let _packet = CapturePacket {
                client: &capture_client,
                frames,
            };
            if frames > 0 && flags & AUDCLNT_BUFFERFLAGS_SILENT == 0 && data.is_null() {
                return Err("Windows returned an empty audio capture packet".into());
            }
            summary.record(frames, flags);
            // Audio samples are intentionally never read, copied, logged, or sent over IPC.
        }
        if summary.packets == 0 || summary.frames == 0 {
            return Err("No microphone audio packets arrived during the three-second test".into());
        }
        Ok(MicrophoneTestResult {
            sample_rate,
            channels,
            bits_per_sample,
            encoding,
            block_align,
            packets: summary.packets,
            frames: summary.frames,
            silent_packets: summary.silent_packets,
            discontinuities: summary.discontinuities,
            elapsed_ms: started_at.elapsed().as_millis() as u64,
        })
    }

    #[cfg(test)]
    mod tests {
        use super::{
            AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_SILENT, CaptureSummary,
            endpoint_format,
        };
        use windows::Win32::Media::Audio::WAVEFORMATEX;

        #[test]
        fn accepts_consistent_pcm_endpoint_format() {
            let mut format = WAVEFORMATEX {
                wFormatTag: 1,
                nChannels: 2,
                nSamplesPerSec: 48_000,
                nAvgBytesPerSec: 192_000,
                nBlockAlign: 4,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            // SAFETY: format is a live WAVEFORMATEX value for the duration of this call.
            let parsed = endpoint_format(std::ptr::addr_of_mut!(format))
                .expect("consistent PCM format should parse");
            assert_eq!(parsed, (48_000, 2, 16, 4, "PCM".into()));
        }

        #[test]
        fn capture_summary_counts_frames_and_packet_flags() {
            let mut summary = CaptureSummary::default();
            summary.record(480, 0);
            summary.record(
                240,
                AUDCLNT_BUFFERFLAGS_SILENT | AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY,
            );
            assert_eq!(summary.packets, 2);
            assert_eq!(summary.frames, 720);
            assert_eq!(summary.silent_packets, 1);
            assert_eq!(summary.discontinuities, 1);
        }
    }
}

#[cfg(windows)]
pub use windows_capture::{
    LoopbackTestResult, MicrophoneTestResult, test_loopback, test_microphone,
};

#[cfg(not(windows))]
pub type LoopbackTestResult = MicrophoneTestResult;

#[cfg(not(windows))]
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicrophoneTestResult {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    pub encoding: String,
    pub block_align: u16,
    pub packets: u64,
    pub frames: u64,
    pub silent_packets: u64,
    pub discontinuities: u64,
    pub elapsed_ms: u64,
}
