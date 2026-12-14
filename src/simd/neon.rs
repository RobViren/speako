//! NEON. `F8` is a pair of 4-lane vectors, so kernels written for 8 lanes keep their lane and summation order.

use std::arch::aarch64::*;

#[derive(Clone, Copy)]
pub struct F8(pub float32x4_t, pub float32x4_t);

/// NEON, FMA and half-float conversion are baseline on aarch64.
pub fn supported() -> bool {
    true
}

/// Whether the int8 kernels use `sdot`. HS_ISA=neon forces the plain NEON path; dotprod is never forced on.
pub fn has_dot() -> bool {
    std::arch::is_aarch64_feature_detected!("dotprod") && std::env::var("HS_ISA").map_or(true, |v| v != "neon")
}

#[inline(always)]
pub unsafe fn ld(p: *const f32) -> F8 {
    unsafe { F8(vld1q_f32(p), vld1q_f32(p.add(4))) }
}
#[inline(always)]
pub unsafe fn st(p: *mut f32, v: F8) {
    unsafe {
        vst1q_f32(p, v.0);
        vst1q_f32(p.add(4), v.1);
    }
}
/// Eight f16 values widened to f32. Inline asm because the f16 vector types are not stable Rust.
#[inline(always)]
pub unsafe fn ldh(p: *const u16) -> F8 {
    unsafe {
        let v = vld1q_u16(p);
        let (lo, hi): (float32x4_t, float32x4_t);
        std::arch::asm!(
            "fcvtl {lo:v}.4s, {v:v}.4h",
            "fcvtl2 {hi:v}.4s, {v:v}.8h",
            v = in(vreg) v,
            lo = out(vreg) lo,
            hi = lateout(vreg) hi,
            options(pure, nomem, nostack, preserves_flags)
        );
        F8(lo, hi)
    }
}
#[inline(always)]
pub unsafe fn set(x: f32) -> F8 {
    unsafe { F8(vdupq_n_f32(x), vdupq_n_f32(x)) }
}
#[inline(always)]
pub unsafe fn zero() -> F8 {
    unsafe { set(0.0) }
}
#[inline(always)]
pub unsafe fn add(a: F8, b: F8) -> F8 {
    unsafe { F8(vaddq_f32(a.0, b.0), vaddq_f32(a.1, b.1)) }
}
#[inline(always)]
pub unsafe fn sub(a: F8, b: F8) -> F8 {
    unsafe { F8(vsubq_f32(a.0, b.0), vsubq_f32(a.1, b.1)) }
}
#[inline(always)]
pub unsafe fn mul(a: F8, b: F8) -> F8 {
    unsafe { F8(vmulq_f32(a.0, b.0), vmulq_f32(a.1, b.1)) }
}
#[inline(always)]
pub unsafe fn div(a: F8, b: F8) -> F8 {
    unsafe { F8(vdivq_f32(a.0, b.0), vdivq_f32(a.1, b.1)) }
}
/// a > b ? a : b per lane, the x86 rule: b on NaN or equal. fmax would propagate NaN.
#[inline(always)]
pub unsafe fn max(a: F8, b: F8) -> F8 {
    unsafe { F8(vbslq_f32(vcgtq_f32(a.0, b.0), a.0, b.0), vbslq_f32(vcgtq_f32(a.1, b.1), a.1, b.1)) }
}
/// a < b ? a : b per lane, the x86 rule.
#[inline(always)]
pub unsafe fn min(a: F8, b: F8) -> F8 {
    unsafe { F8(vbslq_f32(vcltq_f32(a.0, b.0), a.0, b.0), vbslq_f32(vcltq_f32(a.1, b.1), a.1, b.1)) }
}
/// a * b + c in one rounding.
#[inline(always)]
pub unsafe fn fma(a: F8, b: F8, c: F8) -> F8 {
    unsafe { F8(vfmaq_f32(c.0, a.0, b.0), vfmaq_f32(c.1, a.1, b.1)) }
}
/// c - a * b in one rounding.
#[inline(always)]
pub unsafe fn fnma(a: F8, b: F8, c: F8) -> F8 {
    unsafe { F8(vfmsq_f32(c.0, a.0, b.0), vfmsq_f32(c.1, a.1, b.1)) }
}
/// Nearest integer, ties to even.
#[inline(always)]
pub unsafe fn round(a: F8) -> F8 {
    unsafe { F8(vrndnq_f32(a.0), vrndnq_f32(a.1)) }
}
/// 2^n for integral n in the normal exponent range.
#[inline(always)]
pub unsafe fn pow2(n: F8) -> F8 {
    unsafe {
        let e = |v| vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(v), vdupq_n_s32(127))));
        F8(e(n.0), e(n.1))
    }
}
#[inline(always)]
pub unsafe fn neg(a: F8) -> F8 {
    unsafe { F8(vnegq_f32(a.0), vnegq_f32(a.1)) }
}

/// ((t0 + t4) + (t2 + t6)) + ((t1 + t5) + (t3 + t7)).
#[inline(always)]
pub unsafe fn sum8(a: F8) -> f32 {
    unsafe {
        let s = vaddq_f32(a.0, a.1);
        let mut t = [0f32; 4];
        vst1q_f32(t.as_mut_ptr(), s);
        (t[0] + t[2]) + (t[1] + t[3])
    }
}

#[inline(always)]
pub unsafe fn peak8(a: F8) -> f32 {
    unsafe {
        let mut t = [0f32; 8];
        st(t.as_mut_ptr(), a);
        t.iter().copied().fold(f32::NEG_INFINITY, f32::max)
    }
}

/// Denormal results and inputs become zero while this lives (FPCR.FZ).
pub struct FlushDenormals(u64);
impl FlushDenormals {
    pub fn new() -> Self {
        unsafe {
            let saved: u64;
            std::arch::asm!("mrs {}, fpcr", out(reg) saved, options(nomem, nostack, preserves_flags));
            std::arch::asm!("msr fpcr, {}", in(reg) saved | 1 << 24, options(nomem, nostack, preserves_flags));
            FlushDenormals(saved)
        }
    }
}
impl Drop for FlushDenormals {
    fn drop(&mut self) {
        unsafe { std::arch::asm!("msr fpcr, {}", in(reg) self.0, options(nomem, nostack, preserves_flags)) }
    }
}
