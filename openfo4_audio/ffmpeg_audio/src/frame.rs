use ffmpeg_sys_next as sys;

pub struct Frame {
    pub(crate) frame: *mut sys::AVFrame,
}

impl Frame {
    pub fn new() -> Self {
        let frame = unsafe { sys::av_frame_alloc() };
        assert!(!frame.is_null());

        Self { frame }
    }

    /// Returns the Presentation Timestamp of the frame.
    pub fn pts(&self) -> i64 {
        unsafe { (*self.frame).pts }
    }

    /// Returns the Decode Timestamp of the frame.
    pub fn dts(&self) -> i64 {
        unsafe { (*self.frame).pkt_dts }
    }

    pub fn sample_rate(&self) -> i32 {
        unsafe { (*self.frame).sample_rate }
    }

    pub fn num_channels(&self) -> i32 {
        unsafe { (*self.frame).ch_layout.nb_channels }
    }

    /// Returns the number of samples in this `Frame`.
    pub fn num_samples(&self) -> i32 {
        unsafe { (*self.frame).nb_samples }
    }

    pub fn channel(&self, index: i32) -> &[u8] {
        assert!(index < self.num_channels());
        let index = index as usize;

        let frame = unsafe { &*self.frame };
        let buf = match frame.buf.get(index) {
            Some(buf) => buf,
            None => {
                let index = index - sys::AV_NUM_DATA_POINTERS as usize;
                debug_assert!(index < frame.nb_extended_buf as usize);

                unsafe { frame.extended_buf.add(index).as_ref_unchecked() }
            }
        };

        debug_assert!(!buf.is_null());

        unsafe {
            let buf = buf.as_ref_unchecked();
            core::slice::from_raw_parts(buf.data, buf.size)
        }
    }

    /// Clear all data from the frame and reset all fields to their default value.
    ///
    /// Any allocated buffers will be deallocated.
    pub fn clear(&mut self) {
        unsafe {
            sys::av_frame_unref(self.frame);
        }
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        unsafe {
            sys::av_frame_free(&mut self.frame);
        }
    }
}

unsafe impl Send for Frame {}
unsafe impl Sync for Frame {}

impl Default for Frame {
    fn default() -> Self {
        Self::new()
    }
}
