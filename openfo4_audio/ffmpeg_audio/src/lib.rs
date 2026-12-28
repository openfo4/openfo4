//! FFmpeg audio
//!
//! # Example
//!
//! ```no_run
//! let file = File::open("input.wav").unwrap();
//! let mut format = FormatReader::new(Box::new(file)).unwrap();
//!
//! // Select the audio stream from the file.
//! let stream = format.streams().next().unwrap();
//!
//! let mut packet = Packet::new();
//! let mut frame = Frame::new();
//!
//! let mut decoder = Decoder::new(&stream);
//! ```

mod decoder;
mod format;
mod frame;
mod io;
mod packet;

use core::ffi::CStr;
use core::fmt;
use core::fmt::{Debug, Display, Formatter};

use std::ffi::c_int;
use std::mem::MaybeUninit;

use ffmpeg_sys_next::{self as sys, AVERROR};

pub use crate::decoder::{CodecId, CodecParams, Decoder};
pub use crate::format::{FormatReader, Stream, Streams};
pub use crate::frame::Frame;
pub use crate::packet::Packet;

#[derive(Copy, Clone, Debug)]
pub enum SampleFormat {
    U8,
    /// Signed 16-bit integer.
    S16,
    /// Signed 32-bit integer.
    S32,
    /// Signed 64-bit integer.
    S64,
    /// 32-bit floating point.
    F32,
    /// 64-bit floating point.
    F64,
}

impl SampleFormat {
    fn from_raw(v: sys::AVSampleFormat) -> Option<Self> {
        match v {
            sys::AVSampleFormat::AV_SAMPLE_FMT_U8 => Some(Self::U8),
            sys::AVSampleFormat::AV_SAMPLE_FMT_U8P => Some(Self::U8),
            sys::AVSampleFormat::AV_SAMPLE_FMT_S16 => Some(Self::S16),
            sys::AVSampleFormat::AV_SAMPLE_FMT_S16P => Some(Self::S16),
            sys::AVSampleFormat::AV_SAMPLE_FMT_S32 => Some(Self::S32),
            sys::AVSampleFormat::AV_SAMPLE_FMT_S32P => Some(Self::S32),
            sys::AVSampleFormat::AV_SAMPLE_FMT_S64 => Some(Self::S64),
            sys::AVSampleFormat::AV_SAMPLE_FMT_S64P => Some(Self::S64),
            sys::AVSampleFormat::AV_SAMPLE_FMT_FLT => Some(Self::F32),
            sys::AVSampleFormat::AV_SAMPLE_FMT_FLTP => Some(Self::F32),
            sys::AVSampleFormat::AV_SAMPLE_FMT_DBL => Some(Self::F64),
            sys::AVSampleFormat::AV_SAMPLE_FMT_DBLP => Some(Self::F64),
            _ => None,
        }
    }

    fn to_raw(self) -> sys::AVSampleFormat {
        match self {
            Self::U8 => sys::AVSampleFormat::AV_SAMPLE_FMT_U8,
            Self::S16 => sys::AVSampleFormat::AV_SAMPLE_FMT_S16,
            Self::S32 => sys::AVSampleFormat::AV_SAMPLE_FMT_S32,
            Self::S64 => sys::AVSampleFormat::AV_SAMPLE_FMT_S64,
            Self::F32 => sys::AVSampleFormat::AV_SAMPLE_FMT_FLT,
            Self::F64 => sys::AVSampleFormat::AV_SAMPLE_FMT_DBL,
        }
    }

    pub const fn bytes_per_sample(&self) -> u8 {
        match self {
            Self::U8 => 1,
            Self::S16 => 2,
            Self::S32 | Self::F32 => 4,
            Self::S64 | Self::F64 => 8,
        }
    }

    pub const fn bits_per_sample(&self) -> u8 {
        self.bytes_per_sample() * 8
    }
}

#[derive(Copy, Clone, Debug)]
pub struct TimeBase {
    pub num: u32,
    pub denom: u32,
}

#[derive(Debug)]
pub struct Error {
    kind: ErrorKind,
    // Even though ffmpegs error strings are small and static, there is no ffmpeg
    // API to get a static error string, only to copy the error string into another
    // buffer.
    // Since some error codes are common to happen, we do not want to allocate for
    // each error, nor do we want to bloat the size of our `Error`, so we defer
    // until the `Display` implementation is actually called.
    repr: ErrorRepr,
}

impl Error {
    fn new<T>(kind: ErrorKind, msg: T) -> Self
    where
        T: Into<Box<dyn std::error::Error + Send + Sync + 'static>>,
    {
        Self {
            kind,
            repr: ErrorRepr::Custom(msg.into()),
        }
    }

    fn from_code(code: i32) -> Self {
        const EAGAIN: c_int = AVERROR(sys::EAGAIN);

        let kind = match code {
            EAGAIN => ErrorKind::Again,
            sys::AVERROR_EOF => ErrorKind::Eof,
            _ => ErrorKind::Other(code),
        };

        Self {
            kind,
            repr: ErrorRepr::FFmpeg(code),
        }
    }

    pub fn kind(&self) -> ErrorKind {
        self.kind
    }
}

impl Display for Error {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match &self.repr {
            ErrorRepr::Custom(msg) => Display::fmt(msg, f),
            ErrorRepr::FFmpeg(code) => {
                let mut buf = [MaybeUninit::<i8>::uninit(); sys::AV_ERROR_MAX_STRING_SIZE];

                unsafe {
                    sys::av_strerror(*code, buf.as_mut_ptr().cast::<i8>(), buf.len());
                }

                // SAFETY: `av_strerror` will initliaze and zero terminate the buffer.
                let msg = unsafe { CStr::from_ptr(buf.as_ptr().cast::<i8>()) };
                write!(f, "{}", msg.display())
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.repr {
            ErrorRepr::Custom(err) => err.source(),
            _ => None,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The operation should be retried.
    Again,
    /// End of file reached.
    Eof,
    InvalidType,
    UnknownCodecId,
    /// Error while reading from the IO source.
    IoError,
    #[doc(hidden)]
    Other(i32),
}

#[derive(Debug)]
enum ErrorRepr {
    FFmpeg(c_int),
    Custom(Box<dyn std::error::Error + Send + Sync + 'static>),
}
