use std::mem::DropGuard;
use std::ptr::{null, null_mut};

use crate::{Error, ErrorKind, Frame, Packet, SampleFormat, Stream};

use ffmpeg_sys_next as sys;

pub type CodecId = sys::AVCodecID;

/// Parameters to create a new [`Decoder`].
#[derive(Clone, Debug)]
pub struct CodecParams<'a> {
    pub codec: CodecId,
    pub sample_rate: u32,
    pub sample_format: SampleFormat,
    pub bits_per_sample: u32,
    pub bits_per_coded_sample: u32,
    pub num_channels: u32,
    pub extra_data: &'a [u8],
    pub block_align: u32,
    pub frame_size: u32,
    pub bit_rate: u64,
}

/// A decoder for an FFmpeg codec.
#[derive(Debug)]
pub struct Decoder {
    ctx: *mut sys::AVCodecContext,
}

impl Decoder {
    /// Creates a new `Decoder` from the given [`CodecParams`].
    ///
    /// If you still have access to the original [`Stream`] from the [`FormatReader`], consider
    /// using [`from_stream`] instead.
    ///
    /// [`FormatReader`]: crate::FormatReader
    /// [`from_stream`]: Self::from_stream
    pub fn new(params: &CodecParams) -> Result<Self, Error> {
        let par = unsafe { sys::avcodec_parameters_alloc() };
        assert!(!par.is_null());
        let mut par = DropGuard::new(par, |mut ptr| unsafe {
            sys::avcodec_parameters_free(&mut ptr);
        });
        let par = unsafe { &mut **par };

        par.codec_type = sys::AVMediaType::AVMEDIA_TYPE_AUDIO;
        par.codec_id = params.codec;
        par.bits_per_raw_sample = params.bits_per_sample.cast_signed();
        par.bits_per_coded_sample = params.bits_per_coded_sample.cast_signed();
        par.sample_rate = params.sample_rate.cast_signed();
        par.format = params.sample_format.to_raw() as i32;
        par.block_align = params.block_align.cast_signed();
        par.frame_size = params.frame_size.cast_signed();
        par.bit_rate = params.bit_rate.cast_signed();

        let mut ch_layout = unsafe { core::mem::zeroed() };
        unsafe {
            sys::av_channel_layout_default(&mut ch_layout, params.num_channels.cast_signed());
        }
        par.ch_layout = ch_layout;

        unsafe {
            // Extradata is freed by `av_parameters_free`.
            par.extradata = sys::av_malloc(params.extra_data.len()).cast::<u8>();
            par.extradata
                .copy_from_nonoverlapping(params.extra_data.as_ptr(), params.extra_data.len());
            par.extradata_size = params.extra_data.len() as i32;
        }

        Self::new_in(params.codec, par)
    }

    /// Creates a new `Decoder` with the parameters of a format [`Stream`].
    pub fn from_stream(stream: &Stream) -> Result<Self, Error> {
        let params = unsafe { &*stream.stream.codecpar };
        Self::new_in(params.codec_id, params)
    }

    fn new_in(id: CodecId, params: *const sys::AVCodecParameters) -> Result<Self, Error> {
        let codec = unsafe { sys::avcodec_find_decoder(id) };
        if codec.is_null() {
            return Err(Error::new(ErrorKind::UnknownCodecId, "unknown codec id"));
        }

        let ctx = unsafe { sys::avcodec_alloc_context3(codec) };
        assert!(!ctx.is_null());
        let mut ctx = DropGuard::new(ctx, |mut ptr| unsafe {
            sys::avcodec_free_context(&mut ptr);
        });

        let res = unsafe { sys::avcodec_parameters_to_context(&mut **ctx, params) };
        if res < 0 {
            return Err(Error::from_code(res));
        }

        let res = unsafe { sys::avcodec_open2(&mut **ctx, codec, null_mut()) };
        if res != 0 {
            return Err(Error::from_code(res));
        }

        Ok(Self {
            ctx: DropGuard::dismiss(ctx),
        })
    }

    /// Sends a new [`Packet`] to the `Decoder`.
    ///
    /// The given [`Packet`] is not modified.
    ///
    /// # Errors
    ///
    /// - If [`Again`] is returned you must consume all produced frames using [`read_frame`] before
    ///   resubmitting the [`Packet`].
    ///
    /// [`Again`]: ErrorKind::Again
    /// [`read_frame`]: Self::read_frame
    pub fn send_packet(&mut self, packet: &Packet) -> Result<(), Error> {
        let res = unsafe { sys::avcodec_send_packet(self.ctx, packet.get_ref()) };
        if res < 0 {
            return Err(Error::from_code(res));
        }

        Ok(())
    }

    /// Flush existing buffers.
    ///
    /// # Errors
    ///
    /// - If [`Again`] is returned you must consume all produced frames using [`read_frame`] before
    ///   resubmitting the [`Packet`].
    ///
    /// [`Again`]: ErrorKind::Again
    /// [`read_frame`]: Self::read_frame
    pub fn flush(&mut self) -> Result<(), Error> {
        let res = unsafe { sys::avcodec_send_packet(self.ctx, null()) };
        if res < 0 {
            return Err(Error::from_code(res));
        }

        Ok(())
    }

    /// Read the next decoded frame.
    ///
    /// # Errors
    ///
    /// - If [`Again`] is returned no frame is available and you must provide additional packets
    ///   using [`send_packet`].
    /// - If [`Eof`] is returned the decoder has reached the end of the input and no more frames
    ///   will be returned.
    ///
    /// [`Again`]: ErrorKind::Again
    /// [`Eof`]: ErrorKind::Eof
    /// [`send_packet`]: Self::send_packet
    pub fn read_frame(&mut self, frame: &mut Frame) -> Result<(), Error> {
        // We don't need to deallocate buffers manually, `avcodec_receive_frame`
        // always does it when called.
        let res = unsafe { sys::avcodec_receive_frame(self.ctx, frame.frame) };
        if res < 0 {
            return Err(Error::from_code(res));
        }

        Ok(())
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe {
            sys::avcodec_free_context(&mut self.ctx);
        }
    }
}

unsafe impl Send for Decoder {}

// All `Decoder` functions take `&mut self`, therefore no sharing is possible.
unsafe impl Sync for Decoder {}
