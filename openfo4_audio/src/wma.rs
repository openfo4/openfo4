use core::slice;
use std::io::{self, Read, Seek, SeekFrom};

use bytes::Buf;
use ffmpeg_audio as ff;
use ffmpeg_audio::CodecId;
use symphonia::core::audio::sample::SampleFormat;
use symphonia::core::audio::{
    AsGenericAudioBufferRef, Audio, AudioSpec, Channels, GenericAudioBuffer, GenericAudioBufferRef,
    Position,
};
use symphonia::core::codecs::audio::{
    AudioCodecId, AudioCodecParameters, AudioDecoder, AudioDecoderOptions, FinalizeResult,
};
use symphonia::core::codecs::registry::{RegisterableAudioDecoder, SupportedAudioCodec};
use symphonia::core::codecs::{CodecInfo, CodecParameters};
use symphonia::core::common::FourCc;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::{
    ProbeDataMatchSpec, ProbeFormatData, ProbeableFormat, Score, Scoreable,
};
use symphonia::core::formats::{
    FormatId, FormatInfo, FormatOptions, FormatReader, MediaInfo, SeekMode, SeekTo, SeekedTo,
    Track, TrackFlags,
};
use symphonia::core::io::{MediaSourceStream, ReadBytes, ScopedStream};
use symphonia::core::meta::{Metadata, MetadataLog};
use symphonia::core::packet::{Packet, PacketRef};
use symphonia::core::units::{Duration, TimeBase, Timestamp};

const FORMAT: FormatInfo = FormatInfo {
    format: FormatId::new(FourCc::new(*b"xWMA")),
    short_name: "xWMA",
    long_name: "xWMA",
};

const CODEC: AudioCodecId = AudioCodecId::new(FourCc::new(*b"WMA2"));

/// Reader for xWMA files.
pub struct WmaReader<'s> {
    reader: ff::FormatReader<Box<MediaSourceStream<'s>>>,
    info: MediaInfo,
    metadata: MetadataLog,
    track: Track,
    packet: ff::Packet,
}

impl<'a> FormatReader for WmaReader<'a> {
    fn format_info(&self) -> &FormatInfo {
        &FORMAT
    }

    fn media_info(&self) -> &MediaInfo {
        &self.info
    }

    fn metadata(&mut self) -> Metadata<'_> {
        self.metadata.metadata()
    }

    fn seek(&mut self, _mode: SeekMode, _to: SeekTo) -> Result<SeekedTo, Error> {
        Err(Error::Unsupported(
            "seeking is not yet supported for xWMA sources",
        ))
    }

    fn tracks(&self) -> &[Track] {
        slice::from_ref(&self.track)
    }

    fn next_packet(&mut self) -> Result<Option<Packet>, Error> {
        loop {
            match self.reader.read_packet(&mut self.packet) {
                Ok(()) => break,
                Err(err) if err.kind() == ff::ErrorKind::Again => {}
                Err(err) if err.kind() == ff::ErrorKind::Eof => return Ok(None),
                Err(err) => return Err(Error::IoError(io::Error::other(err))),
            }
        }

        let pts = Timestamp::new(self.packet.pts());
        let dts = Timestamp::new(self.packet.dts());
        let dur = Duration::new(self.packet.duration());
        let data = self.packet.data();

        let mut packet = Packet::new(0, pts, dur, data);
        packet.dts = dts;

        Ok(Some(packet))
    }

    fn into_inner<'s>(self: Box<Self>) -> MediaSourceStream<'s>
    where
        Self: 's,
    {
        *self.reader.into_inner()
    }
}

impl<'a, 's> ProbeableFormat<'s> for WmaReader<'a> {
    fn try_probe_new(
        mss: MediaSourceStream<'s>,
        _opts: FormatOptions,
    ) -> Result<Box<dyn FormatReader + 's>, Error>
    where
        Self: Sized,
    {
        let reader = ff::FormatReader::new(Box::new(mss), 2048).map_err(io::Error::other)?;
        let stream = reader.streams().next().unwrap();

        let raw_sample_format = stream.sample_format().unwrap();
        let sample_format = match raw_sample_format {
            ff::SampleFormat::U8 => SampleFormat::U8,
            ff::SampleFormat::S16 => SampleFormat::S16,
            ff::SampleFormat::S32 => SampleFormat::S32,
            ff::SampleFormat::F32 => SampleFormat::F32,
            ff::SampleFormat::F64 => SampleFormat::F64,
            _ => todo!(),
        };

        let mut info = MediaInfo::default();

        let tb = stream.time_base();
        info.time_base = TimeBase::try_new(tb.num, tb.denom);
        info.duration = Some(Duration::new(stream.duration()));
        info.start_ts = Timestamp::new(stream.start_time());

        let channels =
            Channels::Positioned(Position::from_count(stream.channels()).unwrap_or_default());

        if stream.codec() != CodecId::AV_CODEC_ID_WMAV2 {
            return Err(Error::Unsupported("unsupported codec"));
        }

        let extra_data = ExtraData {
            bit_rate: stream.bit_rate(),
            block_align: stream.block_align(),
            extra_data: stream.extra_data(),
        }
        .as_bytes();

        let track = Track {
            id: 0,
            codec_params: Some(CodecParameters::Audio(AudioCodecParameters {
                codec: CODEC,
                profile: None,
                sample_rate: Some(stream.sample_rate()),
                bits_per_sample: Some(stream.bits_per_sample()),
                bits_per_coded_sample: Some(stream.bits_per_codec_sample()),
                channels: Some(channels),
                extra_data: Some(extra_data),
                frames_per_block: None,
                verification_check: None,
                max_frames_per_packet: None,
                sample_format: Some(sample_format),
            })),
            language: None,
            time_base: info.time_base,
            num_frames: Some(stream.num_frames()),
            duration: info.duration,
            start_ts: info.start_ts,
            delay: None,
            padding: None,
            flags: TrackFlags::DEFAULT,
        };

        Ok(Box::new(WmaReader {
            reader,
            info,
            metadata: MetadataLog::default(),
            track,
            packet: ff::Packet::new(),
        }))
    }

    fn probe_data() -> &'static [ProbeFormatData] {
        const DATA: &[ProbeFormatData] = &[ProbeFormatData {
            spec: ProbeDataMatchSpec {
                extensions: &["xwm"],
                mime_types: &[],
                markers: &[b"RIFF", b"XWMA"],
            },
            info: FORMAT,
        }];

        DATA
    }
}

impl<'a> Scoreable for WmaReader<'a> {
    fn score(mut src: ScopedStream<&mut MediaSourceStream<'_>>) -> Result<Score, Error> {
        let magic1 = src.read_quad_bytes()?;
        src.read_quad_bytes()?;
        let magic2 = src.read_quad_bytes()?;
        if magic1 != *b"RIFF" || magic2 != *b"XWMA" {
            Ok(Score::Unsupported)
        } else {
            Ok(Score::Supported(255))
        }
    }
}

/// Decoder for the WMAv2 audio codec.
pub struct Wma2Decoder {
    decoder: ff::Decoder,
    params: AudioCodecParameters,
    packet: ff::Packet,
    frame: ff::Frame,
    buffer: GenericAudioBuffer,
}

impl AudioDecoder for Wma2Decoder {
    fn reset(&mut self) {
        self.decoder.flush().ok();
    }

    fn codec_info(&self) -> &CodecInfo {
        &CodecInfo {
            short_name: "WMAv2",
            long_name: "WMAv2",
            profiles: &[],
        }
    }

    fn codec_params(&self) -> &AudioCodecParameters {
        &self.params
    }

    fn decode_ref(&mut self, packet: &PacketRef<'_>) -> Result<GenericAudioBufferRef<'_>, Error> {
        self.packet.set_stream_id(packet.track_id);
        self.packet.set_pts(packet.pts.get());
        self.packet.set_dts(packet.dts.get());
        self.packet.set_duration(packet.dur.get());
        self.packet.set_data(packet.data);

        self.buffer.clear();
        if let Err(err) = self.decoder.send_packet(&self.packet) {
            self.reset();
            return Err(Error::IoError(io::Error::other(err)));
        }

        loop {
            match self.decoder.read_frame(&mut self.frame) {
                Ok(()) => {}
                // Need more data.
                Err(err) if err.kind() == ff::ErrorKind::Again => break,
                Err(err) if err.kind() == ff::ErrorKind::Eof => break,
                Err(err) => {
                    self.reset();
                    return Err(Error::IoError(io::Error::other(err)));
                }
            }

            generic_buffer_extend(&mut self.buffer, &self.frame);
        }

        Ok(self.buffer.as_generic_audio_buffer_ref())
    }

    fn finalize(&mut self) -> FinalizeResult {
        FinalizeResult { verify_ok: None }
    }

    fn last_decoded(&self) -> GenericAudioBufferRef<'_> {
        self.buffer.as_generic_audio_buffer_ref()
    }
}

impl RegisterableAudioDecoder for Wma2Decoder {
    fn try_registry_new(
        params: &AudioCodecParameters,
        _opts: &AudioDecoderOptions,
    ) -> Result<Box<dyn AudioDecoder>, Error>
    where
        Self: Sized,
    {
        let sample_format = params
            .sample_format
            .ok_or_else(|| io::Error::other("no sample format"))?;
        let sample_rate = params
            .sample_rate
            .ok_or_else(|| io::Error::other("no sample rate"))?;
        let channels = params
            .channels
            .as_ref()
            .ok_or_else(|| io::Error::other("no channel config"))?;
        let extra_data = params
            .extra_data
            .as_ref()
            .ok_or_else(|| io::Error::other("no extradata present"))?;

        let buffer = GenericAudioBuffer::new(
            sample_format,
            AudioSpec::new(sample_rate, channels.clone()),
            2048,
        );

        let extra_data = ExtraData::from_bytes(extra_data);

        let par = ff::CodecParams {
            codec: CodecId::AV_CODEC_ID_WMAV2,
            bits_per_sample: params.bits_per_sample.unwrap_or_default(),
            bits_per_coded_sample: params.bits_per_coded_sample.unwrap_or_default(),
            num_channels: channels.count() as u32,
            sample_rate,
            sample_format: sample_format_to_ff(sample_format),
            block_align: extra_data.block_align,
            bit_rate: extra_data.bit_rate,
            frame_size: 0,
            extra_data: extra_data.extra_data,
        };

        let decoder = ff::Decoder::new(&par).map_err(io::Error::other)?;

        Ok(Box::new(Self {
            decoder,
            params: params.clone(),
            frame: ff::Frame::new(),
            buffer,
            packet: ff::Packet::new(),
        }))
    }

    fn supported_codecs() -> &'static [SupportedAudioCodec] {
        &[SupportedAudioCodec {
            id: CODEC,
            info: CodecInfo {
                short_name: "WMAv2",
                long_name: "WMAv2",
                profiles: &[],
            },
        }]
    }
}

fn sample_format_to_ff(format: SampleFormat) -> ff::SampleFormat {
    match format {
        SampleFormat::U8 => ff::SampleFormat::U8,
        SampleFormat::S16 => ff::SampleFormat::S16,
        SampleFormat::S32 => ff::SampleFormat::S32,
        SampleFormat::F32 => ff::SampleFormat::F32,
        SampleFormat::F64 => ff::SampleFormat::F64,
        _ => todo!(),
    }
}

fn generic_buffer_extend(buf: &mut GenericAudioBuffer, frame: &ff::Frame) {
    let num_frames = frame.num_samples() as usize;

    macro_rules! impl_foreach {
        ($($variant:tt => $t:ty),*,) => {
            match buf {
                $(
                GenericAudioBuffer::$variant(buf) => {
                    buf.grow_capacity(buf.frames() + num_frames);
                    let start = buf.frames();

                    buf.render_with(Some(num_frames), |index, channels| {
                        // Only render new frames without overwriting previous frames.
                        let index = index - start;

                        for channel in 0..frame.num_channels() {
                            let data = &frame.channel(channel)
                                [index * size_of::<$t>()..(index + 1) * size_of::<$t>()];
                            channels[channel as usize][index] =
                                <$t>::from_ne_bytes(data.try_into().unwrap());
                        }

                        Ok(())
                    }).unwrap();
                }
                )*
                _ => unreachable!("u24/s24 format is not supported"),
            }
        };
    }

    impl_foreach! {
        U8 => u8,
        U16 => u16,
        U32 => u32,
        S8 => i8,
        S16 => i16,
        S32 => i32,
        F32 => f32,
        F64 => f64,
    }
}

pub struct FuzReader<'s> {
    xwm: Box<dyn FormatReader + 's>,
}

impl FormatReader for FuzReader<'_> {
    fn format_info(&self) -> &FormatInfo {
        self.xwm.format_info()
    }

    fn media_info(&self) -> &MediaInfo {
        self.xwm.media_info()
    }

    fn metadata(&mut self) -> Metadata<'_> {
        self.xwm.metadata()
    }

    fn seek(&mut self, mode: SeekMode, to: SeekTo) -> Result<SeekedTo, Error> {
        self.xwm.seek(mode, to)
    }

    fn tracks(&self) -> &[Track] {
        self.xwm.tracks()
    }

    fn next_packet(&mut self) -> Result<Option<Packet>, Error> {
        self.xwm.next_packet()
    }

    fn into_inner<'s>(self: Box<Self>) -> MediaSourceStream<'s>
    where
        Self: 's,
    {
        self.xwm.into_inner()
    }
}

impl ProbeableFormat<'_> for FuzReader<'_> {
    fn try_probe_new(
        mut mss: MediaSourceStream<'_>,
        opts: FormatOptions,
    ) -> Result<Box<dyn FormatReader + '_>, Error>
    where
        Self: Sized,
    {
        // Header:
        // - 4b Magic ("FUZE")
        // - 4b Version
        // - 4b Lip data bytes
        let mut buf = [0; 12];
        mss.read_exact(&mut buf)?;

        if buf[0..4] != *b"FUZE" {
            return Err(Error::IoError(io::Error::other("bad magic for fuz file")));
        }

        let offset = 12
            + u64::from(u32::from_le_bytes(
                <[u8; 4]>::try_from(&buf[8..12]).unwrap(),
            ));
        mss.seek(SeekFrom::Start(offset))?;

        let xwm = WmaReader::try_probe_new(mss, opts)?;
        Ok(Box::new(FuzReader { xwm }))
    }

    fn probe_data() -> &'static [ProbeFormatData] {
        const DATA: ProbeFormatData = ProbeFormatData {
            spec: ProbeDataMatchSpec {
                extensions: &["fuz"],
                mime_types: &[],
                markers: &[b"FUZE"],
            },
            info: FormatInfo {
                format: FormatId::new(FourCc::new(*b"FUZE")),
                short_name: "fuz",
                long_name: "fuz",
            },
        };

        &[DATA]
    }
}

impl<'s> Scoreable for FuzReader<'s> {
    fn score(mut src: ScopedStream<&mut MediaSourceStream<'_>>) -> Result<Score, Error> {
        let magic = src.read_quad_bytes()?;
        if magic != *b"FUZE" {
            Ok(Score::Unsupported)
        } else {
            Ok(Score::Supported(255))
        }
    }
}

/// Extra data that is passed to the FFmpeg decoder.
// FIXME: Ideally we would make this `Pod` and then cast into bytes directly,
// but bytemuck requires `Sized` for all traits currently..
#[derive(Clone, Debug)]
struct ExtraData<'a> {
    bit_rate: u64,
    block_align: u32,
    extra_data: &'a [u8],
}

impl<'a> ExtraData<'a> {
    fn as_bytes(&self) -> Box<[u8]> {
        let mut data = Vec::new();
        data.extend(&self.bit_rate.to_ne_bytes());
        data.extend(&self.block_align.to_ne_bytes());
        data.extend(self.extra_data);
        data.into()
    }

    fn from_bytes(mut buf: &'a [u8]) -> Self {
        let bit_rate = buf.get_u64_ne();
        let block_align = buf.get_u32_ne();
        Self {
            bit_rate,
            block_align,
            extra_data: buf,
        }
    }
}
