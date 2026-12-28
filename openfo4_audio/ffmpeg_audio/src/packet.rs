use core::slice;

use ffmpeg_sys_next as sys;

use crate::TimeBase;

/// A container for demuxed data.
#[derive(Debug)]
pub struct Packet {
    packet: *mut sys::AVPacket,
}

impl Packet {
    pub fn new() -> Self {
        let packet = unsafe { sys::av_packet_alloc() };
        assert!(!packet.is_null());

        Self { packet }
    }

    /// Returns the ID of the stream that this `Packet` is a part of.
    pub fn stream_id(&self) -> u32 {
        self.get_ref().stream_index.cast_unsigned()
    }

    /// Returns the current Presentation Timestamp set on the packet.
    pub fn pts(&self) -> i64 {
        self.get_ref().pts
    }

    /// Returns the current Decode Timestamp set on the packet.
    pub fn dts(&self) -> i64 {
        self.get_ref().dts
    }

    pub fn duration(&self) -> u64 {
        self.get_ref().duration.cast_unsigned()
    }

    pub fn time_base(&self) -> TimeBase {
        let packet = self.get_ref();
        TimeBase {
            num: packet.time_base.num.cast_unsigned(),
            denom: packet.time_base.den.cast_unsigned(),
        }
    }

    /// Returns the demuxed data.
    pub fn data(&mut self) -> &[u8] {
        let packet = self.get_ref();
        let ptr = packet.data;
        let len = packet.size;
        let len = usize::try_from(len).unwrap_or(usize::MAX);

        if ptr.is_null() {
            &[]
        } else {
            unsafe { slice::from_raw_parts(ptr, len) }
        }
    }

    pub fn set_stream_id(&mut self, id: u32) {
        self.get_mut().stream_index = id.cast_signed();
    }

    pub fn set_pts(&mut self, pts: i64) {
        self.get_mut().pts = pts;
    }

    pub fn set_dts(&mut self, dts: i64) {
        self.get_mut().dts = dts;
    }

    pub fn set_duration(&mut self, duration: u64) {
        self.get_mut().duration = duration.cast_signed();
    }

    pub fn set_time_base(&mut self, time_base: TimeBase) {
        self.get_mut().time_base.num = time_base.num.cast_signed();
        self.get_mut().time_base.den = time_base.denom.cast_signed();
    }

    /// Set the data of the packet.
    pub fn set_data(&mut self, data: &[u8]) {
        let packet = self.get_mut();

        // Delete current ref counted data buffer.
        // We do not want to call `av_packet_unref` here because that will
        // also reset all `AVPacket` fields to their default value.
        // `av_buffer_unref` already checks if `packet.buf` is null.
        unsafe {
            sys::av_buffer_unref(&mut packet.buf);
        }

        debug_assert!(packet.buf.is_null());

        unsafe {
            let buf = sys::av_buffer_alloc(data.len());
            (*buf)
                .data
                .copy_from_nonoverlapping(data.as_ptr(), data.len());

            packet.data = (*buf).data;
            packet.size = data.len() as i32;
            packet.buf = buf;
        }
    }

    pub(crate) fn get_ref(&self) -> &sys::AVPacket {
        unsafe { &*self.packet }
    }

    pub(crate) fn get_mut(&mut self) -> &mut sys::AVPacket {
        unsafe { &mut *self.packet }
    }

    /// Clear all initialized data in the packet and reset all fields to the default.
    pub fn clear(&mut self) {
        // `av_packet_unref` will already check whether we are carrying a ref-counted
        // buffer and do nothing if we have none.
        unsafe {
            sys::av_packet_unref(self.packet);
        }
    }
}

impl Drop for Packet {
    fn drop(&mut self) {
        unsafe {
            sys::av_packet_free(&mut self.packet);
        }
    }
}

unsafe impl Send for Packet {}
unsafe impl Sync for Packet {}

impl Default for Packet {
    fn default() -> Self {
        Self::new()
    }
}
