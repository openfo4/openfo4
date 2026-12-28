use core::slice;
use std::ffi::CStr;
use std::io::Read;
use std::marker::PhantomData;
use std::mem::transmute;
use std::ptr::{null, null_mut};

use ffmpeg_sys_next::{self as sys};

use crate::decoder::{CodecId, CodecParams};
use crate::io::IoContext;
use crate::{Error, ErrorKind, Packet, SampleFormat, TimeBase};

/// Reader for an audio container.
#[derive(Debug)]
pub struct FormatReader<T> {
    ctx: FormatContext,
    // Must be kept alive until `FormatContext` is deallocated.
    io: IoContext<T>,
}

impl<T> FormatReader<T>
where
    T: Read,
{
    pub fn new(reader: T, probesize: u64) -> Result<Self, Error> {
        let mut io = IoContext::new(4096, reader)?;

        let probesize = i32::try_from(probesize).unwrap_or(i32::MAX);
        // SAFETY: We will keep the `IoContext` alive while `ctx` exists.
        let mut ctx = unsafe { catch_io_error(FormatContext::new(&io, probesize), &mut io)? };
        catch_io_error(ctx.read_stream_info(), &mut io)?;

        Ok(Self { ctx, io })
    }

    /// Returns the name of the format.
    pub fn name(&self) -> &'static CStr {
        unsafe { CStr::from_ptr((*(*self.ctx.ctx).iformat).name) }
    }

    /// Returns the long name of the format.
    pub fn long_name(&self) -> &'static CStr {
        unsafe { CStr::from_ptr((*(*self.ctx.ctx).iformat).long_name) }
    }

    /// Returns an iterator over all streams in this format container.
    pub fn streams(&self) -> Streams<'_> {
        let ctx = unsafe { &(*self.ctx.ctx) };

        Streams {
            streams: ctx.streams,
            index: 0,
            count: ctx.nb_streams as usize,
            _marker: PhantomData,
        }
    }

    /// Reads the next frame into the given [`Packet`].
    ///
    /// If an [`Error`] is returned the contents of the [`Packet`] are unspecified.
    pub fn read_packet(&mut self, packet: &mut Packet) -> Result<(), Error> {
        // `av_read_frame` will overwrite the packet buffers without deallocating
        // existing buffers. We must manually deallocate all buffers before calling
        // `av_read_frame`.
        packet.clear();

        let res = unsafe { sys::av_read_frame(self.ctx.ctx, packet.get_mut()) };

        // In case `T::read` returns an error we will emit a non-zero code
        // that gets propagated through ffmpeg, but sometimes ffmpeg still only
        // returns zero.
        // The error itself is stored on the `IoContext`.
        if res <= 0
            && let Some(err) = self.io.take_error()
        {
            return Err(Error::new(ErrorKind::IoError, err));
        }

        // 0 if OK, otherwise < 0.
        // The packet is already unref'd on error.
        if res < 0 {
            return Err(Error::from_code(res));
        }

        Ok(())
    }

    /// Destroys this `FormatReader` and returns the underlying reader `T` used to construct this
    /// `FormatReader`.
    pub fn into_inner(self) -> T {
        self.io.into_inner()
    }
}

/// An `Iterator` over the [`Stream`]s of a [`FormatReader`].
pub struct Streams<'a> {
    streams: *mut *mut sys::AVStream,
    index: usize,
    count: usize,
    _marker: PhantomData<&'a ()>,
}

impl<'a> Iterator for Streams<'a> {
    type Item = Stream<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.index == self.count {
            return None;
        }

        unsafe {
            let stream = self.streams.add(self.index).read();
            let stream = stream.as_ref_unchecked();
            self.index += 1;

            Some(Stream { stream })
        }
    }
}

/// Metadata about a stream of a [`FormatReader`].
#[derive(Clone, Debug)]
pub struct Stream<'a> {
    pub(crate) stream: &'a sys::AVStream,
}

impl<'a> Stream<'a> {
    pub fn params(&self) -> Result<CodecParams<'_>, Error> {
        Ok(CodecParams {
            codec: self.codec(),
            sample_rate: self.sample_rate(),
            sample_format: self.sample_format()?,
            bits_per_sample: self.bits_per_sample(),
            bits_per_coded_sample: self.bits_per_codec_sample(),
            num_channels: self.channels(),
            extra_data: self.extra_data(),
            block_align: self.block_align(),
            frame_size: self.frame_size(),
            bit_rate: self.bit_rate(),
        })
    }

    /// Returns the codec of this stream.
    pub fn codec(&self) -> CodecId {
        self.codecpar().codec_id
    }

    /// Returns the number of channels used in the stream.
    pub fn channels(&self) -> u32 {
        self.codecpar().ch_layout.nb_channels as u32
    }

    /// Returns the sample rate of the stream.
    pub fn sample_rate(&self) -> u32 {
        self.codecpar().sample_rate.cast_unsigned()
    }

    pub fn bits_per_sample(&self) -> u32 {
        self.codecpar().bits_per_raw_sample.cast_unsigned()
    }

    pub fn bits_per_codec_sample(&self) -> u32 {
        self.codecpar().bits_per_coded_sample.cast_unsigned()
    }

    pub fn extra_data(&self) -> &[u8] {
        let data = self.codecpar().extradata;
        let size = usize::try_from(self.codecpar().extradata_size).unwrap_or(usize::MAX);

        if data.is_null() {
            &[]
        } else {
            unsafe { slice::from_raw_parts(data, size) }
        }
    }

    /// Returns the [`SampleFormat`] used for the audio stream.
    pub fn sample_format(&self) -> Result<SampleFormat, Error> {
        if self.codecpar().codec_type != sys::AVMediaType::AVMEDIA_TYPE_AUDIO {
            let expect = unsafe {
                CStr::from_ptr(sys::av_get_media_type_string(
                    sys::AVMediaType::AVMEDIA_TYPE_AUDIO,
                ))
            };
            let was = unsafe {
                CStr::from_ptr(sys::av_get_media_type_string(self.codecpar().codec_type))
            };

            return Err(Error::new(
                ErrorKind::InvalidType,
                format!(
                    "invalid media type: expected {}, was {}",
                    expect.to_string_lossy(),
                    was.to_string_lossy()
                ),
            ));
        }

        let format =
            unsafe { transmute::<i32, sys::AVSampleFormat>((*self.stream.codecpar).format) };

        match SampleFormat::from_raw(format) {
            Some(v) => Ok(v),
            None => {
                let fmt = unsafe { CStr::from_ptr(sys::av_get_sample_fmt_name(format)) };
                Err(Error::new(
                    ErrorKind::InvalidType,
                    format!("invalid sample format: {}", fmt.to_string_lossy()),
                ))
            }
        }
    }

    /// Returns the duration of the stream.
    pub fn duration(&self) -> u64 {
        self.stream.duration as u64
    }

    pub fn time_base(&self) -> TimeBase {
        TimeBase {
            num: self.stream.time_base.num as u32,
            denom: self.stream.time_base.den as u32,
        }
    }

    pub fn num_frames(&self) -> u64 {
        self.stream.nb_frames as u64
    }

    pub fn start_time(&self) -> i64 {
        self.stream.start_time
    }

    pub fn block_align(&self) -> u32 {
        self.codecpar().block_align.cast_unsigned()
    }

    pub fn frame_size(&self) -> u32 {
        self.codecpar().frame_size.cast_unsigned()
    }

    pub fn bit_rate(&self) -> u64 {
        self.codecpar().bit_rate.cast_unsigned()
    }

    fn codecpar(&self) -> &sys::AVCodecParameters {
        unsafe { &*self.stream.codecpar }
    }
}

/// Wrapper around FFmpeg's `AVFormatContext`.
#[derive(Debug)]
struct FormatContext {
    ctx: *mut sys::AVFormatContext,
}

impl FormatContext {
    /// Creates a new `FormatContext`.
    ///
    /// Equivalent to `avformat_alloc_context` and `avformat_open_input`.
    ///
    /// # Safety
    ///
    /// The [`IoContext`] must not be dropped until this `FormatContext` is dropped.
    unsafe fn new<T>(io: &IoContext<T>, probesize: i32) -> Result<Self, Error>
    where
        T: Read,
    {
        let mut ctx = unsafe { sys::avformat_alloc_context() };
        assert!(!ctx.is_null());

        unsafe {
            (*ctx).pb = io.ptr;
            (*ctx).flags |= sys::AVFMT_FLAG_CUSTOM_IO;
            (*ctx).format_probesize = probesize;
        }

        let res = unsafe { sys::avformat_open_input(&mut ctx, null(), null(), null_mut()) };
        // On error `ctx` is freeed by FFmpeg.
        if res < 0 {
            return Err(Error::from_code(res));
        }

        Ok(Self { ctx })
    }

    fn read_stream_info(&mut self) -> Result<(), Error> {
        let res = unsafe { sys::avformat_find_stream_info(self.ctx, null_mut()) };
        if res < 0 {
            Err(Error::from_code(res))
        } else {
            Ok(())
        }
    }
}

impl Drop for FormatContext {
    fn drop(&mut self) {
        unsafe {
            sys::avformat_close_input(&mut self.ctx);
        }
    }
}

unsafe impl Send for FormatContext {}
unsafe impl Sync for FormatContext {}

fn catch_io_error<T, U>(res: Result<T, Error>, io: &mut IoContext<U>) -> Result<T, Error> {
    match res {
        Ok(res) => Ok(res),
        Err(_) if let Some(err) = io.take_error() => Err(Error::new(ErrorKind::IoError, err)),
        Err(err) => Err(err),
    }
}
