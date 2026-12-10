use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SampleEncoding {
    Pcm,
    IeeeFloat,
}

impl SampleEncoding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pcm => "PCM",
            Self::IeeeFloat => "IEEE float",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointAudioFormat {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    pub valid_bits_per_sample: u16,
    pub block_align: u16,
    pub encoding: SampleEncoding,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_mask: Option<u32>,
}

impl EndpointAudioFormat {
    #[cfg(windows)]
    pub fn from_wasapi(
        format: *mut windows::Win32::Media::Audio::WAVEFORMATEX,
    ) -> Result<Self, String> {
        use std::ptr;
        use windows::{
            Win32::Media::{
                Audio::WAVEFORMATEXTENSIBLE, KernelStreaming::KSDATAFORMAT_SUBTYPE_PCM,
            },
            core::GUID,
        };

        if format.is_null() {
            return Err("Windows returned an empty audio format".into());
        }
        // WAVEFORMATEX is packed; copy it without creating references to packed fields.
        // SAFETY: GetMixFormat returns at least a WAVEFORMATEX allocation.
        let base = unsafe { ptr::read_unaligned(format) };
        let sample_rate = base.nSamplesPerSec;
        let channels = base.nChannels;
        let bits_per_sample = base.wBitsPerSample;
        let block_align = base.nBlockAlign;
        let average_bytes_per_second = base.nAvgBytesPerSec;

        let (encoding, valid_bits_per_sample, channel_mask) = match base.wFormatTag {
            1 => (SampleEncoding::Pcm, bits_per_sample, None),
            3 => (SampleEncoding::IeeeFloat, bits_per_sample, None),
            0xfffe => {
                if base.cbSize < 22 {
                    return Err("Windows returned a truncated extensible audio format".into());
                }
                // SAFETY: cbSize confirms that the allocation includes WAVEFORMATEXTENSIBLE.
                let extended =
                    unsafe { ptr::read_unaligned(format.cast::<WAVEFORMATEXTENSIBLE>()) };
                // WAVEFORMATEXTENSIBLE is packed; use unaligned reads for its metadata.
                // SAFETY: all fields lie within the cbSize-validated structure.
                let valid_bits_per_sample =
                    unsafe { ptr::addr_of!(extended.Samples.wValidBitsPerSample).read_unaligned() };
                // SAFETY: all fields lie within the cbSize-validated structure.
                let raw_channel_mask =
                    unsafe { ptr::addr_of!(extended.dwChannelMask).read_unaligned() };
                // SAFETY: all fields lie within the cbSize-validated structure.
                let sub_format = unsafe { ptr::addr_of!(extended.SubFormat).read_unaligned() };
                let ieee_float = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
                let encoding = if sub_format == KSDATAFORMAT_SUBTYPE_PCM {
                    SampleEncoding::Pcm
                } else if sub_format == ieee_float {
                    SampleEncoding::IeeeFloat
                } else {
                    return Err("The endpoint uses an unsupported extensible sample format".into());
                };
                (
                    encoding,
                    valid_bits_per_sample,
                    (raw_channel_mask != 0).then_some(raw_channel_mask),
                )
            }
            tag => return Err(format!("Unsupported audio format tag: {tag}")),
        };

        Self::from_metadata(
            sample_rate,
            channels,
            bits_per_sample,
            valid_bits_per_sample,
            block_align,
            average_bytes_per_second,
            encoding,
            channel_mask,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn from_metadata(
        sample_rate: u32,
        channels: u16,
        bits_per_sample: u16,
        valid_bits_per_sample: u16,
        block_align: u16,
        average_bytes_per_second: u32,
        encoding: SampleEncoding,
        channel_mask: Option<u32>,
    ) -> Result<Self, String> {
        let bytes_per_sample = bits_per_sample.div_ceil(8);
        let expected_align = u32::from(channels)
            .checked_mul(u32::from(bytes_per_sample))
            .ok_or_else(|| "Audio format channel count or bit depth overflows".to_string())?;
        if sample_rate == 0
            || channels == 0
            || bits_per_sample == 0
            || valid_bits_per_sample == 0
            || valid_bits_per_sample > bits_per_sample
            || block_align == 0
            || u32::from(block_align) < expected_align
        {
            return Err("Windows returned inconsistent audio format metadata".into());
        }
        if u64::from(sample_rate) * u64::from(block_align) != u64::from(average_bytes_per_second) {
            return Err("Windows returned inconsistent audio byte-rate metadata".into());
        }
        if encoding == SampleEncoding::IeeeFloat && valid_bits_per_sample != bits_per_sample {
            return Err("Windows returned inconsistent floating-point precision metadata".into());
        }
        if channel_mask.is_some_and(|mask| mask.count_ones() != u32::from(channels)) {
            return Err(
                "Windows returned a channel mask inconsistent with the channel count".into(),
            );
        }

        Ok(Self {
            sample_rate,
            channels,
            bits_per_sample,
            valid_bits_per_sample,
            block_align,
            encoding,
            channel_mask,
        })
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::{EndpointAudioFormat, SampleEncoding};
    use windows::{
        Win32::Media::{
            Audio::{WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0},
            KernelStreaming::KSDATAFORMAT_SUBTYPE_PCM,
        },
        core::GUID,
    };

    fn classic_format(tag: u16, channels: u16, bits: u16) -> WAVEFORMATEX {
        let block_align = channels * bits.div_ceil(8);
        WAVEFORMATEX {
            wFormatTag: tag,
            nChannels: channels,
            nSamplesPerSec: 48_000,
            nAvgBytesPerSec: 48_000 * u32::from(block_align),
            nBlockAlign: block_align,
            wBitsPerSample: bits,
            cbSize: 0,
        }
    }

    fn extensible_format(
        encoding: SampleEncoding,
        container_bits: u16,
        valid_bits: u16,
        channel_mask: u32,
    ) -> WAVEFORMATEXTENSIBLE {
        let channels = channel_mask.count_ones() as u16;
        let block_align = channels * container_bits.div_ceil(8);
        let sub_format = match encoding {
            SampleEncoding::Pcm => KSDATAFORMAT_SUBTYPE_PCM,
            SampleEncoding::IeeeFloat => GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71),
        };
        WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: 0xfffe,
                nChannels: channels,
                nSamplesPerSec: 48_000,
                nAvgBytesPerSec: 48_000 * u32::from(block_align),
                nBlockAlign: block_align,
                wBitsPerSample: container_bits,
                cbSize: 22,
            },
            Samples: WAVEFORMATEXTENSIBLE_0 {
                wValidBitsPerSample: valid_bits,
            },
            dwChannelMask: channel_mask,
            SubFormat: sub_format,
        }
    }

    #[test]
    fn parses_classic_pcm_format() {
        let mut raw = classic_format(1, 2, 16);
        // SAFETY: raw is a live WAVEFORMATEX for the duration of parsing.
        let format = EndpointAudioFormat::from_wasapi(std::ptr::addr_of_mut!(raw))
            .expect("valid PCM format should parse");
        assert_eq!(format.sample_rate, 48_000);
        assert_eq!(format.channels, 2);
        assert_eq!(format.bits_per_sample, 16);
        assert_eq!(format.valid_bits_per_sample, 16);
        assert_eq!(format.encoding, SampleEncoding::Pcm);
        assert_eq!(format.channel_mask, None);
    }

    #[test]
    fn parses_classic_ieee_float_format() {
        let mut raw = classic_format(3, 2, 32);
        // SAFETY: raw is a live WAVEFORMATEX for the duration of parsing.
        let format = EndpointAudioFormat::from_wasapi(std::ptr::addr_of_mut!(raw))
            .expect("valid float format should parse");
        assert_eq!(format.encoding, SampleEncoding::IeeeFloat);
        assert_eq!(format.valid_bits_per_sample, 32);
        assert_eq!(format.block_align, 8);
    }

    #[test]
    fn parses_extensible_pcm_valid_bits_and_channel_mask() {
        let mut raw = extensible_format(SampleEncoding::Pcm, 32, 24, 0x3);
        // SAFETY: raw is a live WAVEFORMATEXTENSIBLE for the duration of parsing.
        let format = EndpointAudioFormat::from_wasapi(std::ptr::addr_of_mut!(raw).cast())
            .expect("valid extensible PCM format should parse");
        assert_eq!(format.bits_per_sample, 32);
        assert_eq!(format.valid_bits_per_sample, 24);
        assert_eq!(format.channel_mask, Some(0x3));
    }

    #[test]
    fn treats_zero_extensible_channel_mask_as_unknown() {
        let mut raw = extensible_format(SampleEncoding::IeeeFloat, 32, 32, 0x3);
        // SAFETY: raw is a live WAVEFORMATEXTENSIBLE for the duration of parsing.
        unsafe { std::ptr::addr_of_mut!(raw.dwChannelMask).write_unaligned(0) };
        // SAFETY: raw is a live WAVEFORMATEXTENSIBLE for the duration of parsing.
        let format = EndpointAudioFormat::from_wasapi(std::ptr::addr_of_mut!(raw).cast())
            .expect("zero channel mask means unknown layout");
        assert_eq!(format.channels, 2);
        assert_eq!(format.channel_mask, None);
    }

    #[test]
    fn rejects_channel_mask_that_disagrees_with_channel_count() {
        let mut raw = extensible_format(SampleEncoding::Pcm, 32, 24, 0x3);
        // SAFETY: raw is a live WAVEFORMATEXTENSIBLE for the duration of parsing.
        unsafe { std::ptr::addr_of_mut!(raw.dwChannelMask).write_unaligned(0x7) };
        // SAFETY: raw is a live WAVEFORMATEXTENSIBLE for the duration of parsing.
        let error = EndpointAudioFormat::from_wasapi(std::ptr::addr_of_mut!(raw).cast())
            .expect_err("mismatched channel mask should fail");
        assert!(error.contains("channel mask"));
    }

    #[test]
    fn rejects_unsupported_extensible_subformat() {
        let mut raw = extensible_format(SampleEncoding::Pcm, 16, 16, 0x3);
        // SAFETY: raw is a live WAVEFORMATEXTENSIBLE for the duration of parsing.
        unsafe {
            std::ptr::addr_of_mut!(raw.SubFormat)
                .write_unaligned(GUID::from_u128(0x11223344_5566_7788_99aa_bbccddeeff00))
        };
        // SAFETY: raw is a live WAVEFORMATEXTENSIBLE for the duration of parsing.
        let error = EndpointAudioFormat::from_wasapi(std::ptr::addr_of_mut!(raw).cast())
            .expect_err("unsupported subtype should fail");
        assert!(error.contains("unsupported extensible sample format"));
    }

    #[test]
    fn serializes_flattened_format_metadata_with_camel_case_fields() {
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct TestResult {
            #[serde(flatten)]
            format: EndpointAudioFormat,
            elapsed_ms: u64,
        }

        let result = TestResult {
            format: EndpointAudioFormat {
                sample_rate: 48_000,
                channels: 2,
                bits_per_sample: 32,
                valid_bits_per_sample: 24,
                block_align: 8,
                encoding: SampleEncoding::Pcm,
                channel_mask: Some(0x3),
            },
            elapsed_ms: 3_000,
        };
        let value = serde_json::to_value(result).expect("format result should serialize");
        assert_eq!(value["sampleRate"], 48_000);
        assert_eq!(value["validBitsPerSample"], 24);
        assert_eq!(value["channelMask"], 0x3);
        assert_eq!(value["encoding"], "pcm");
        assert_eq!(
            serde_json::to_value(SampleEncoding::IeeeFloat)
                .expect("float encoding should serialize"),
            "ieeeFloat"
        );
        assert_eq!(value["elapsedMs"], 3_000);
        assert!(value.get("format").is_none());
    }

    #[test]
    fn rejects_inconsistent_byte_rate() {
        let mut raw = classic_format(1, 2, 16);
        raw.nAvgBytesPerSec = 1;
        // SAFETY: raw is a live WAVEFORMATEX for the duration of parsing.
        let error = EndpointAudioFormat::from_wasapi(std::ptr::addr_of_mut!(raw))
            .expect_err("inconsistent byte rate should fail");
        assert!(error.contains("byte-rate"));
    }
}
