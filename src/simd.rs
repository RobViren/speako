//! SIMD helpers: AVX2 + FMA + F16C on x86-64, NEON on aarch64. `F8` is eight f32 lanes on both, so kernels keep one
//! lane order and one summation order. Hot x86 kernels are `#[target_feature]` functions; these inline into them.
#![allow(clippy::missing_safety_doc)]

use std::alloc::{Layout, alloc_zeroed, dealloc};
use std::ops::{Deref, DerefMut};
use std::ptr::NonNull;

#[cfg(target_arch = "aarch64")]
mod neon;
#[cfg(target_arch = "aarch64")]
pub use neon::*;
#[cfg(target_arch = "x86_64")]
mod x86;
#[cfg(target_arch = "x86_64")]
pub use x86::*;

/// Zeroed, 64-byte aligned, fixed length.
pub struct Buf<T: Copy> {
    ptr: NonNull<T>,
    len: usize,
}
unsafe impl<T: Copy + Send> Send for Buf<T> {}
unsafe impl<T: Copy + Sync> Sync for Buf<T> {}

impl<T: Copy> Buf<T> {
    pub fn new(len: usize) -> Self {
        if len == 0 {
            return Buf { ptr: NonNull::dangling(), len };
        }
        let layout = Layout::from_size_align(len * size_of::<T>(), 64).unwrap();
        let p = unsafe { alloc_zeroed(layout) } as *mut T;
        Buf { ptr: NonNull::new(p).expect("out of memory"), len }
    }
}

impl<T: Copy> Drop for Buf<T> {
    fn drop(&mut self) {
        if self.len > 0 {
            unsafe {
                dealloc(self.ptr.as_ptr() as *mut u8, Layout::from_size_align(self.len * size_of::<T>(), 64).unwrap())
            }
        }
    }
}

impl<T: Copy> Deref for Buf<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}
impl<T: Copy> DerefMut for Buf<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}

impl<T: Copy> Default for Buf<T> {
    fn default() -> Self {
        Self::new(0)
    }
}

/// Grow-only storage reused across calls.
#[derive(Default)]
pub struct Scratch(Buf<f32>);
impl Scratch {
    pub fn get(&mut self, n: usize) -> *mut f32 {
        if n > self.0.len() {
            self.0 = Buf::new(n);
        }
        self.0.as_mut_ptr()
    }
}

pub fn f16(h: u16) -> f32 {
    let (e, m) = ((h >> 10) & 31, (h & 1023) as u32);
    let v = match e {
        0 => m as f32 * f32::from_bits(103 << 23),
        31 => {
            if m != 0 {
                f32::NAN
            } else {
                f32::INFINITY
            }
        }
        _ => f32::from_bits((e as u32 + 112) << 23 | m << 13),
    };
    if h & 0x8000 != 0 { -v } else { v }
}
