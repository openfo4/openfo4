use std::cell::{Cell, UnsafeCell};
use std::iter::FusedIterator;
use std::marker::PhantomData;
use std::mem::{MaybeUninit, transmute};

use allocator_api2::alloc::{Allocator, Global};
use allocator_api2::boxed::Box;
use allocator_api2::vec::Vec;

/// A fixed size heap-allocated arena that returns references on insertion.
// This type cannot be Sync insertion takes `&self` and is not thread safe.
// This type maybe can be Send if T: Send + Sync since moving the arena itself
// does not break references, but it is not implemented for now.
// This type cannot implement Clone, since clone takes `&self`, but other references
// may still exist at that time.
#[derive(Debug)]
pub struct ScratchBuffer<T, A = Global>
where
    A: Allocator,
{
    buf: Box<[UnsafeCell<MaybeUninit<T>>], A>,
    len: Cell<usize>,
    /// Explicit !Sync marker.
    ///
    /// ```compile_fail
    /// use openfo4_common::collections::scratch_buffer::ScratchBuffer;
    ///
    /// fn is_sync<T: Sync>() {}
    ///
    /// is_sync::<ScratchBuffer<()>>();
    /// ```
    _no_sync: PhantomData<*const ()>,
}

impl<T> ScratchBuffer<T> {
    pub fn new(capacity: usize) -> Self {
        Self::new_in(capacity, Global)
    }
}

impl<T, A> ScratchBuffer<T, A>
where
    T: Sized,
    A: Allocator,
{
    pub fn new_in(capacity: usize, alloc: A) -> Self {
        let mut buf = Vec::with_capacity_in(capacity, alloc);
        buf.resize_with(capacity, || UnsafeCell::new(MaybeUninit::uninit()));
        let buf = buf.into_boxed_slice();

        Self {
            buf,
            len: Cell::new(0),
            _no_sync: PhantomData,
        }
    }

    /// Returns the capacity of the buffer.
    pub fn capacity(&self) -> usize {
        self.buf.len()
    }

    /// Returns the number of elements in the buffer.
    pub fn len(&self) -> usize {
        self.len.get()
    }

    // False positive, we return a different `&mut T` value on every call,
    // similar to how allocator functions behave.
    pub fn insert(&self, value: T) -> &mut T {
        self.try_insert(value)
            .unwrap_or_else(|_| panic!("ScratchBuffer is full"))
    }

    // False positive, we return a different `&mut T` value on every call,
    // similar to how allocator functions behave.
    #[expect(clippy::mut_from_ref)]
    pub fn try_insert(&self, value: T) -> Result<&mut T, T> {
        if self.len() == self.capacity() {
            Err(value)
        } else {
            Ok(unsafe { self.insert_unchecked(value) })
        }
    }

    // False positive, we return a different `&mut T` value on every call,
    // similar to how allocator functions behave.
    #[expect(clippy::mut_from_ref)]
    pub unsafe fn insert_unchecked(&self, value: T) -> &mut T {
        debug_assert!(self.len() < self.capacity());

        // SAFETY: The caller guarantees that `len` is in bounds.
        let len = self.len();
        let elem = unsafe { self.buf.get_unchecked(len) };
        // SAFETY: Getting and returning a `&mut T` is safe because
        // we increment the index for each insert operation, meaning
        // each returned element will be from a different `UnsafeCell`.
        let elem = unsafe { elem.as_mut_unchecked() };

        unsafe {
            self.len.set(len.unchecked_add(1));
        }

        elem.write(value)
    }

    /// Returns a slice to all elements in this `ScratchBuffer`.
    ///
    /// Note that this function takes `&mut self` to ensure all references previously returned by
    /// [`insert`] are dropped.
    ///
    /// [`insert`]: Self::insert
    pub fn as_slice(&mut self) -> &[T] {
        self.as_mut_slice()
    }

    /// Returns a mutable sliec to all elements in this `ScratchBuffer`.
    pub fn as_mut_slice(&mut self) -> &mut [T] {
        let len = self.len();
        let buf = unsafe { self.buf.get_unchecked_mut(..len) };
        unsafe { transmute::<&mut [UnsafeCell<MaybeUninit<T>>], &mut [T]>(buf) }
    }

    /// Shortens the buffer to the given `new_len`, dropping all other elements.
    ///
    /// If `new_len` is greater than the current length, this function has no effect.
    pub fn truncate(&mut self, new_len: usize) {
        let len = self.len.get();
        if new_len > len {
            return;
        }

        // Set the new len before dropping the values.
        // If `T`s drop implementation panics this may leak some values,
        // but does not cause unsoundness.
        self.len.set(new_len);

        let init_slice = unsafe { self.buf.get_unchecked_mut(..len) };
        for elem in init_slice {
            // SAFETY: All elements up to `len` are initialized.
            unsafe {
                elem.get_mut().assume_init_drop();
            }
        }
    }

    /// Removes all elements.
    pub fn clear(&mut self) {
        self.truncate(0);
    }

    /// Returns an iterator visiting all elements mutably.
    pub fn iter_mut(&mut self) -> IterMut<'_, T> {
        IterMut {
            inner: self.as_mut_slice().iter_mut(),
        }
    }
}

impl<T, A> Drop for ScratchBuffer<T, A>
where
    A: Allocator,
{
    fn drop(&mut self) {
        self.clear();
    }
}

// We have similar to an `Vec<Cell<T>>`, which is Send.
// There are no restrictions on moving between threads, as
// long as we cannot be shared between two threads.
unsafe impl<T, A> Send for ScratchBuffer<T, A>
where
    T: Send,
    A: Allocator + Send,
{
}

impl<T> FromIterator<T> for ScratchBuffer<T, Global>
where
    T: 'static,
{
    fn from_iter<I>(iter: I) -> Self
    where
        I: IntoIterator<Item = T>,
    {
        // TODO: Instead of letting `Vec` do the buffer growing
        // we can instead do a similar growth scheme with `ScratchBuffer`.
        // This would safe the final allocation and copy from `Vec`
        // into `ScratchBuffer`.
        let vec = Vec::from_iter(iter);

        let buf = Self::new(vec.len());
        for elem in vec {
            // SAFETY: The iterator will yield exactly as many elements
            // as are in the Vec. We have preallocated exactly as much
            // space as necessary.
            unsafe {
                buf.insert_unchecked(elem);
            }
        }

        buf
    }
}

impl<'a, T, A> IntoIterator for &'a mut ScratchBuffer<T, A>
where
    A: Allocator,
{
    type Item = &'a mut T;
    type IntoIter = IterMut<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl<T, A> IntoIterator for ScratchBuffer<T, A>
where
    A: Allocator,
{
    type Item = T;
    type IntoIter = IntoIter<T, A>;

    fn into_iter(self) -> Self::IntoIter {
        let len = self.len.get();

        // We set the length to 0 because `IntoIter` needs different
        // logic for dropping the elements, but still needs to free
        // the allocation.
        // By setting the length the drop for `self` will only deallocate
        // but not drop any elements.
        self.len.set(0);

        IntoIter {
            inner: self,
            len,
            index: 0,
        }
    }
}

/// An iterator visiting all elements of a [`ScratchBuffer`] mutably.
///
/// Returned by [`iter_mut`].
///
/// [`iter_mut`]: ScratchBuffer::iter_mut
#[derive(Debug)]
pub struct IterMut<'a, T> {
    inner: std::slice::IterMut<'a, T>,
}

impl<'a, T> Iterator for IterMut<'a, T> {
    type Item = &'a mut T;

    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len(), Some(self.len()))
    }
}

impl<'a, T> ExactSizeIterator for IterMut<'a, T> {
    fn len(&self) -> usize {
        self.inner.len()
    }
}

impl<'a, T> FusedIterator for IterMut<'a, T> {}

/// An iterator over the elements of a [`ScratchBuffer`].
///
/// Returned by [`into_iter`].
///
/// [`into_iter`]: ScratchBuffer::into_iter
#[derive(Debug)]
pub struct IntoIter<T, A>
where
    A: Allocator,
{
    inner: ScratchBuffer<T, A>,
    len: usize,
    index: usize,
}

impl<T, A> Iterator for IntoIter<T, A>
where
    A: Allocator,
{
    type Item = T;

    fn next(&mut self) -> Option<Self::Item> {
        if self.index >= self.len {
            return None;
        }

        let elem = unsafe { self.inner.buf.get_unchecked(self.index) };
        let elem = unsafe { elem.as_ref_unchecked().assume_init_read() };

        self.index += 1;
        Some(elem)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len(), Some(self.len()))
    }
}

impl<T, A> ExactSizeIterator for IntoIter<T, A>
where
    A: Allocator,
{
    fn len(&self) -> usize {
        self.len - self.index
    }
}

impl<T, A> FusedIterator for IntoIter<T, A> where A: Allocator {}

impl<T, A> Drop for IntoIter<T, A>
where
    A: Allocator,
{
    fn drop(&mut self) {
        // We have consumed the region ..index (exclusive) and must
        // not drop these elements again.
        // The region index..len (both exclusive) is still initialized
        // and needs to be dropped.
        let init_slice = unsafe { self.inner.buf.get_unchecked_mut(self.index..self.len) };
        for elem in init_slice {
            // SAFETY: The elements index..len are still initialized.
            unsafe {
                elem.get_mut().assume_init_drop();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ScratchBuffer;

    // Miri test
    #[test]
    fn scratch_buffer_new_empty() {
        let arena = ScratchBuffer::<String>::new(0);
        drop(arena);
    }

    // Miri test
    #[test]
    fn scratch_buffer_insert() {
        let arena = ScratchBuffer::new(16);

        let vals: Vec<_> = (0..16).map(|index| arena.insert(index)).collect();

        for (index, val) in vals.into_iter().enumerate() {
            *val += 1;
            assert_eq!(*val, index + 1);
        }

        drop(arena);
    }

    #[test]
    fn scratch_buffer_drop() {
        let arena = ScratchBuffer::new(1);
        let str_ref = arena.insert("Hello World".to_owned());
        assert_eq!(*str_ref, "Hello World");
        drop(arena);
    }

    #[test]
    fn scratch_buffer_insert_at_capacity() {
        let arena = ScratchBuffer::new(1);
        arena.try_insert(0).unwrap();
        arena.try_insert(0).unwrap_err();
    }

    #[test]
    fn scratch_buffer_zst() {
        let arena = ScratchBuffer::new(1);
        arena.insert(());
        drop(arena);
    }

    #[test]
    fn scratch_buffer_into_iter() {
        let buffer = (0..4).map(|x| x.to_string()).collect::<ScratchBuffer<_>>();

        let mut iter = buffer.into_iter();
        assert_eq!(iter.next().as_deref(), Some("0"));
        assert_eq!(iter.next().as_deref(), Some("1"));
        assert_eq!(iter.next().as_deref(), Some("2"));
        assert_eq!(iter.next().as_deref(), Some("3"));
        assert_eq!(iter.next().as_deref(), None);
        drop(iter);
    }

    #[test]
    fn scratch_buffer_into_iter_drop() {
        let buffer = (0..4).map(|x| x.to_string()).collect::<ScratchBuffer<_>>();

        let mut iter = buffer.into_iter();
        assert_eq!(iter.next().as_deref(), Some("0"));
        assert_eq!(iter.next().as_deref(), Some("1"));
        drop(iter);
    }

    #[test]
    fn scratch_buffer_insert_and_use() {
        let arena = ScratchBuffer::new(3);
        let a = arena.insert("Hello");
        let b = arena.insert("World");
        let c = arena.insert("!");

        assert_eq!(*a, "Hello");
        assert_eq!(*b, "World");
        assert_eq!(*c, "!");
    }
}
