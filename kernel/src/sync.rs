//! Locking for a single CPU: holding an `IrqLock` keeps interrupts off, so
//! neither an interrupt handler nor a task switch can run in between.
use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

pub struct IrqLock<T> {
    data: UnsafeCell<T>,
}

unsafe impl<T: Send> Sync for IrqLock<T> {}

impl<T> IrqLock<T> {
    pub const fn new(v: T) -> Self {
        IrqLock { data: UnsafeCell::new(v) }
    }

    pub fn lock(&self) -> IrqGuard<'_, T> {
        let flags = crate::arch::irq_save();
        IrqGuard { lock: self, flags }
    }
}

pub struct IrqGuard<'a, T> {
    lock: &'a IrqLock<T>,
    flags: u32,
}

impl<T> Deref for IrqGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe { &*self.lock.data.get() }
    }
}
impl<T> DerefMut for IrqGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.lock.data.get() }
    }
}
impl<T> Drop for IrqGuard<'_, T> {
    fn drop(&mut self) {
        crate::arch::irq_restore(self.flags);
    }
}

/// Fixed size ring buffer used for input queues.
pub struct Ring<T: Copy, const N: usize> {
    buf: [Option<T>; N],
    head: usize,
    len: usize,
}

impl<T: Copy, const N: usize> Ring<T, N> {
    pub const fn new() -> Self {
        Ring { buf: [None; N], head: 0, len: 0 }
    }
    pub fn push(&mut self, v: T) {
        if self.len == N {
            self.head = (self.head + 1) % N; // drop the oldest
            self.len -= 1;
        }
        self.buf[(self.head + self.len) % N] = Some(v);
        self.len += 1;
    }
    pub fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        let v = self.buf[self.head].take();
        self.head = (self.head + 1) % N;
        self.len -= 1;
        v
    }
}

/// A lock for long operations such as disk I/O. Waiting tasks yield the
/// CPU instead of keeping interrupts off.
pub struct Mutex<T> {
    locked: core::sync::atomic::AtomicBool,
    data: UnsafeCell<T>,
}

unsafe impl<T: Send> Sync for Mutex<T> {}

impl<T> Mutex<T> {
    pub const fn new(v: T) -> Self {
        Mutex { locked: core::sync::atomic::AtomicBool::new(false), data: UnsafeCell::new(v) }
    }

    pub fn lock(&self) -> MutexGuard<'_, T> {
        use core::sync::atomic::Ordering::Acquire;
        while self.locked.compare_exchange(false, true, Acquire, Acquire).is_err() {
            crate::task::yield_now();
        }
        crate::task::lock_held(1);
        MutexGuard { m: self }
    }
}

pub struct MutexGuard<'a, T> {
    m: &'a Mutex<T>,
}

impl<T> Deref for MutexGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe { &*self.m.data.get() }
    }
}
impl<T> DerefMut for MutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.m.data.get() }
    }
}
impl<T> Drop for MutexGuard<'_, T> {
    fn drop(&mut self) {
        self.m.locked.store(false, core::sync::atomic::Ordering::Release);
        crate::task::lock_held(-1);
    }
}
