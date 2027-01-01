use std::sync::Arc;
use std::task::{RawWaker, RawWakerVTable, Wake, Waker};

/// Creates a new waker.
///
/// # Safety
///
/// Since `T` is not `'static`, it must not be used after it was invalidated.
pub(crate) unsafe fn create_waker_non_static<T>(waker: Arc<T>) -> Waker
where
    // We cannot use the std Waker::from implementation as it requires
    // T: 'static.
    T: Wake + Send + Sync,
{
    let data = Arc::into_raw(waker).cast::<()>();

    unsafe { Waker::new(data, arc_waker_vtable::<T>()) }
}

fn arc_waker_vtable<T: Wake>() -> &'static RawWakerVTable {
    &RawWakerVTable::new(
        arc_waker_clone::<T>,
        arc_waker_wake::<T>,
        arc_waker_wake_by_ref::<T>,
        arc_waker_drop::<T>,
    )
}

unsafe fn arc_waker_clone<T: Wake>(data: *const ()) -> RawWaker {
    unsafe {
        Arc::increment_strong_count(data.cast::<T>());
        RawWaker::new(data, arc_waker_vtable::<T>())
    }
}

unsafe fn arc_waker_wake<T: Wake>(data: *const ()) {
    let waker = unsafe { Arc::from_raw(data.cast::<T>()) };
    waker.wake();
}

unsafe fn arc_waker_wake_by_ref<T: Wake>(data: *const ()) {
    let waker = unsafe { Arc::from_raw(data.cast::<T>()) };
    waker.wake_by_ref();

    // The refcount is unaffected here.
    core::mem::forget(waker);
}

unsafe fn arc_waker_drop<T: Wake>(data: *const ()) {
    let waker = unsafe { Arc::from_raw(data.cast::<T>()) };
    drop(waker);
}
