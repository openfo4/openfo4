use std::ffi::{c_int, c_void};
use std::io::{self, Read};
use std::mem::ManuallyDrop;

use ffmpeg_sys_next::{self as sys, AVERROR_INVALIDDATA};

use crate::Error;

/// Wrapper around FFmpeg's `AVIOContext`.
#[derive(Debug)]
pub(crate) struct IoContext<T> {
    pub(crate) ptr: *mut sys::AVIOContext,
    reader: *mut Reader<T>,
}

impl<T> IoContext<T> {
    pub fn new(buf_size: usize, reader: T) -> Result<Self, Error>
    where
        T: Read,
    {
        let buffer = unsafe { sys::av_malloc(buf_size) };

        let reader = Reader {
            reader: Box::new(reader),
            error: None,
        };
        let reader = Box::into_raw(Box::new(reader));

        let buf_size = c_int::try_from(buf_size).unwrap_or(c_int::MAX);

        let ptr = unsafe {
            sys::avio_alloc_context(
                buffer.cast::<u8>(),
                buf_size,
                0, // 0 = read, 1 = write
                reader.cast::<c_void>(),
                Some(read_packet::<T>),
                None,
                None,
            )
        };
        assert!(!ptr.is_null());

        Ok(Self { ptr, reader })
    }

    /// Destroys this `IoContext` and returns the underlying reader.
    pub fn into_inner(self) -> T {
        let mut this = ManuallyDrop::new(self);

        unsafe {
            sys::av_free((*this.ptr).buffer.cast());
            sys::avio_context_free(&mut this.ptr);

            *Box::from_raw(this.reader).reader
        }
    }

    pub fn take_error(&mut self) -> Option<io::Error> {
        unsafe { self.reader.as_mut_unchecked().error.take() }
    }
}

impl<T> Drop for IoContext<T> {
    fn drop(&mut self) {
        unsafe {
            sys::av_free((*self.ptr).buffer.cast());
            sys::avio_context_free(&mut self.ptr);
            drop(Box::from_raw(self.reader));
        }
    }
}

unsafe impl<T: Send> Send for IoContext<T> {}
unsafe impl<T: Sync> Sync for IoContext<T> {}

struct Reader<T> {
    reader: Box<T>,
    error: Option<io::Error>,
}

unsafe extern "C" fn read_packet<T>(data: *mut c_void, buf: *mut u8, count: c_int) -> c_int
where
    T: Read,
{
    let reader = unsafe { data.cast::<Reader<T>>().as_mut_unchecked() };

    let mut bytes = vec![0; count as usize];
    let mut bytes_read = 0;

    let mut remaining = &mut bytes[..count as usize];
    while !remaining.is_empty() {
        match reader.reader.read(remaining) {
            Ok(0) => break,
            Ok(n) => {
                remaining = &mut remaining[n..];
                bytes_read += n;
            }
            Err(err) => {
                reader.error = Some(err);
                return AVERROR_INVALIDDATA;
            }
        }
    }

    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, bytes_read);
    }

    bytes_read as c_int
}
