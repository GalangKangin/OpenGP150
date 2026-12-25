// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — ARMv7E-M SIMD / VFPv5-SP assembly DSP kernels with portable Rust fallbacks.

/// Hardware single-rounding fused multiply-add (`a * b + c`) using VFPv5 `vfma.f32` on Cortex-M7F.
#[allow(unused_mut)]
#[inline(always)]
pub(crate) fn fma_f32(a: f32, b: f32, mut c: f32) -> f32 {
    #[cfg(target_arch = "arm")]
    // Safety: VFPv5 `vfma.f32` updates scalar register `c += a * b` with no memory or flag side effects.
    unsafe {
        core::arch::asm!(
            "vfma.f32 {c}, {a}, {b}",
            a = in(sreg) a,
            b = in(sreg) b,
            c = inout(sreg) c,
            options(pure, nomem, nostack, preserves_flags),
        );
        c
    }
    #[cfg(not(target_arch = "arm"))]
    {
        a * b + c
    }
}

/// Hardware single-rounding fused multiply-subtract (`c - a * b`) using VFPv5 `vfms.f32` on Cortex-M7F.
#[allow(unused_mut)]
#[inline(always)]
pub(crate) fn fms_f32(a: f32, b: f32, mut c: f32) -> f32 {
    #[cfg(target_arch = "arm")]
    // Safety: VFPv5 `vfms.f32` computes `c += (-a) * b = c - a * b` in FPU scalar registers.
    unsafe {
        core::arch::asm!(
            "vfms.f32 {c}, {a}, {b}",
            a = in(sreg) a,
            b = in(sreg) b,
            c = inout(sreg) c,
            options(pure, nomem, nostack, preserves_flags),
        );
        c
    }
    #[cfg(not(target_arch = "arm"))]
    {
        c - a * b
    }
}

/// 4-byte-aligned 8-element `i16` vector for single-instruction ARM `SMLAD` paired MACs.
#[repr(C, align(4))]
#[derive(Clone, Copy)]
pub struct AlignedI16x8(pub [i16; 8]);

impl AlignedI16x8 {
    pub const fn zeroed() -> Self {
        Self([0; 8])
    }
}

/// Computes an 8-tap `i16 x i16 -> i32` dot product.
///
/// On ARM Cortex-M7F (`target_arch = "arm"`), executes in 4 `SMLAD` SIMD dual-MAC instructions
/// placed in zero-wait-state `.text.itcm_dsp`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(always)]
pub fn dot_q10_8(x: &AlignedI16x8, w: &AlignedI16x8) -> i32 {
    #[cfg(target_arch = "arm")]
    {
        let mut acc: i32 = 0;
        // Safety: `AlignedI16x8` is 4-byte aligned, 16 bytes long; four word loads are in bounds.
        unsafe {
            core::arch::asm!(
                "ldr {a}, [{xp}, #0]",
                "ldr {b}, [{wp}, #0]",
                "smlad {acc}, {a}, {b}, {acc}",
                "ldr {a}, [{xp}, #4]",
                "ldr {b}, [{wp}, #4]",
                "smlad {acc}, {a}, {b}, {acc}",
                "ldr {a}, [{xp}, #8]",
                "ldr {b}, [{wp}, #8]",
                "smlad {acc}, {a}, {b}, {acc}",
                "ldr {a}, [{xp}, #12]",
                "ldr {b}, [{wp}, #12]",
                "smlad {acc}, {a}, {b}, {acc}",
                xp = in(reg) x.0.as_ptr(),
                wp = in(reg) w.0.as_ptr(),
                a = out(reg) _,
                b = out(reg) _,
                acc = inout(reg) acc,
                options(readonly, nostack, preserves_flags),
            );
        }
        acc
    }

    #[cfg(not(target_arch = "arm"))]
    {
        let mut acc: i32 = 0;
        let mut i = 0usize;
        while i < 8 {
            acc += (x.0[i] as i32) * (w.0[i] as i32);
            i += 1;
        }
        acc
    }
}

/// Computes a contiguous FIR tap dot product (`coeffs.len()` multiple of 4).
///
/// On ARM Cortex-M7F (`target_arch = "arm"`), runs 4-way unrolled `vldmia` + `vfma.f32`
/// accumulators from `.text.itcm_dsp` to keep the dual-issue FPU pipeline saturated.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline]
pub fn fir_dot_f32(hist: &[f32], coeffs: &[f32]) -> f32 {
    let n = hist.len().min(coeffs.len());
    let quads = n / 4;
    if quads == 0 {
        return 0.0;
    }

    #[cfg(target_arch = "arm")]
    {
        let mut a0 = 0.0f32;
        let mut a1 = 0.0f32;
        let mut a2 = 0.0f32;
        let mut a3 = 0.0f32;
        let mut hp = hist.as_ptr();
        let mut cp = coeffs.as_ptr();
        let mut cnt = quads;
        // Safety: `quads * 4 <= hist.len().min(coeffs.len())`, both pointers 4-byte aligned `f32`.
        unsafe {
            core::arch::asm!(
                "2:",
                "vldmia {hp}!, {{s4, s5, s6, s7}}",
                "vldmia {cp}!, {{s8, s9, s10, s11}}",
                "vfma.f32 s0, s4, s8",
                "vfma.f32 s1, s5, s9",
                "vfma.f32 s2, s6, s10",
                "vfma.f32 s3, s7, s11",
                "subs {cnt}, {cnt}, #1",
                "bne 2b",
                "vadd.f32 s0, s0, s1",
                "vadd.f32 s2, s2, s3",
                "vadd.f32 s0, s0, s2",
                hp = inout(reg) hp,
                cp = inout(reg) cp,
                cnt = inout(reg) cnt,
                inout("s0") a0,
                inout("s1") a1,
                inout("s2") a2,
                inout("s3") a3,
                out("s4") _,
                out("s5") _,
                out("s6") _,
                out("s7") _,
                out("s8") _,
                out("s9") _,
                out("s10") _,
                out("s11") _,
                options(readonly, nostack),
            );
        }
        let _ = (hp, cp, cnt, a1, a2, a3);
        let mut sum = a0;
        for i in (quads * 4)..n {
            sum += hist[i] * coeffs[i];
        }
        sum
    }

    #[cfg(not(target_arch = "arm"))]
    {
        let (mut a0, mut a1, mut a2, mut a3) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let h = &hist[..quads * 4];
        let c = &coeffs[..quads * 4];
        let mut i = 0usize;
        while i < quads * 4 {
            a0 += h[i] * c[i];
            a1 += h[i + 1] * c[i + 1];
            a2 += h[i + 2] * c[i + 2];
            a3 += h[i + 3] * c[i + 3];
            i += 4;
        }
        let mut sum = (a0 + a1) + (a2 + a3);
        for i in (quads * 4)..n {
            sum += hist[i] * coeffs[i];
        }
        sum
    }
}

/// Evaluates an 8-channel causal conv1d (`k = 3`: `p0`, `p1`, `p2`) across `dst.len()` frames,
/// accumulating into pre-seeded `dst` (`conv_b + mixin * x_in`) in 4-way FMA lanes on Cortex-M7F.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn nam_conv1d_ch8_block(
    p0: &[[f32; 8]],
    p1: &[[f32; 8]],
    p2: &[[f32; 8]],
    w0: &[f32; 8],
    w1: &[f32; 8],
    w2: &[f32; 8],
    dst: &mut [f32],
) {
    let n = dst.len().min(p0.len()).min(p1.len()).min(p2.len());
    if n == 0 {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        let mut p0_ptr = p0.as_ptr();
        let mut p1_ptr = p1.as_ptr();
        let mut p2_ptr = p2.as_ptr();
        let mut dst_ptr = dst.as_mut_ptr();
        let mut cnt = n;
        // Safety: `n <= min(p0.len(), p1.len(), p2.len(), dst.len())`; every `[f32; 8]` is 4-byte aligned.
        unsafe {
            core::arch::asm!(
                "vldmia {w0}, {{s8, s9, s10, s11, s12, s13, s14, s15}}",
                "vldmia {w1}, {{s16, s17, s18, s19, s20, s21, s22, s23}}",
                "vldmia {w2}, {{s24, s25, s26, s27, s28, s29, s30, s31}}",
                "2:",
                "vldr s0, [{dst}]",
                "vldmia {p0}!, {{s4, s5, s6, s7}}",
                "vfma.f32 s0, s4, s8",
                "vmul.f32 s1, s5, s9",
                "vmul.f32 s2, s6, s10",
                "vmul.f32 s3, s7, s11",
                "vldmia {p0}!, {{s4, s5, s6, s7}}",
                "vfma.f32 s0, s4, s12",
                "vfma.f32 s1, s5, s13",
                "vfma.f32 s2, s6, s14",
                "vfma.f32 s3, s7, s15",
                "vldmia {p1}!, {{s4, s5, s6, s7}}",
                "vfma.f32 s0, s4, s16",
                "vfma.f32 s1, s5, s17",
                "vfma.f32 s2, s6, s18",
                "vfma.f32 s3, s7, s19",
                "vldmia {p1}!, {{s4, s5, s6, s7}}",
                "vfma.f32 s0, s4, s20",
                "vfma.f32 s1, s5, s21",
                "vfma.f32 s2, s6, s22",
                "vfma.f32 s3, s7, s23",
                "vldmia {p2}!, {{s4, s5, s6, s7}}",
                "vfma.f32 s0, s4, s24",
                "vfma.f32 s1, s5, s25",
                "vfma.f32 s2, s6, s26",
                "vfma.f32 s3, s7, s27",
                "vldmia {p2}!, {{s4, s5, s6, s7}}",
                "vfma.f32 s0, s4, s28",
                "vfma.f32 s1, s5, s29",
                "vfma.f32 s2, s6, s30",
                "vfma.f32 s3, s7, s31",
                "vadd.f32 s0, s0, s1",
                "vadd.f32 s2, s2, s3",
                "vadd.f32 s0, s0, s2",
                "vstmia {dst}!, {{s0}}",
                "subs {cnt}, {cnt}, #1",
                "bne 2b",
                p0 = inout(reg) p0_ptr,
                p1 = inout(reg) p1_ptr,
                p2 = inout(reg) p2_ptr,
                w0 = in(reg) w0.as_ptr(),
                w1 = in(reg) w1.as_ptr(),
                w2 = in(reg) w2.as_ptr(),
                dst = inout(reg) dst_ptr,
                cnt = inout(reg) cnt,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                out("s24") _, out("s25") _, out("s26") _, out("s27") _,
                out("s28") _, out("s29") _, out("s30") _, out("s31") _,
                options(nostack),
            );
        }
        let _ = (p0_ptr, p1_ptr, p2_ptr, dst_ptr, cnt);
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for s in 0..n {
            let mut sum = dst[s];
            for ic in 0..8 {
                sum += p0[s][ic] * w0[ic] + p1[s][ic] * w1[ic] + p2[s][ic] * w2[ic];
            }
            dst[s] = sum;
        }
    }
}

/// Evaluates up to 4 active channels of causal conv1d (`k = 3`) over `[f32; 8]` frame storage.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn nam_conv1d_ch4_block(
    p0: &[[f32; 8]],
    p1: &[[f32; 8]],
    p2: &[[f32; 8]],
    w0: &[f32; 8],
    w1: &[f32; 8],
    w2: &[f32; 8],
    dst: &mut [f32],
) {
    let n = dst.len().min(p0.len()).min(p1.len()).min(p2.len());
    if n == 0 {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        let mut p0_ptr = p0.as_ptr();
        let mut p1_ptr = p1.as_ptr();
        let mut p2_ptr = p2.as_ptr();
        let mut dst_ptr = dst.as_mut_ptr();
        let mut cnt = n;
        // Safety: `n <= min(p0.len(), p1.len(), p2.len(), dst.len())`; advancing pointers by 32 B matches `[f32; 8]`.
        unsafe {
            core::arch::asm!(
                "vldmia {w0}, {{s8, s9, s10, s11}}",
                "vldmia {w1}, {{s12, s13, s14, s15}}",
                "vldmia {w2}, {{s16, s17, s18, s19}}",
                "2:",
                "vldr s0, [{dst}]",
                "vldmia {p0}, {{s4, s5, s6, s7}}",
                "add {p0}, {p0}, #32",
                "vfma.f32 s0, s4, s8",
                "vmul.f32 s1, s5, s9",
                "vmul.f32 s2, s6, s10",
                "vmul.f32 s3, s7, s11",
                "vldmia {p1}, {{s4, s5, s6, s7}}",
                "add {p1}, {p1}, #32",
                "vfma.f32 s0, s4, s12",
                "vfma.f32 s1, s5, s13",
                "vfma.f32 s2, s6, s14",
                "vfma.f32 s3, s7, s15",
                "vldmia {p2}, {{s4, s5, s6, s7}}",
                "add {p2}, {p2}, #32",
                "vfma.f32 s0, s4, s16",
                "vfma.f32 s1, s5, s17",
                "vfma.f32 s2, s6, s18",
                "vfma.f32 s3, s7, s19",
                "vadd.f32 s0, s0, s1",
                "vadd.f32 s2, s2, s3",
                "vadd.f32 s0, s0, s2",
                "vstmia {dst}!, {{s0}}",
                "subs {cnt}, {cnt}, #1",
                "bne 2b",
                p0 = inout(reg) p0_ptr,
                p1 = inout(reg) p1_ptr,
                p2 = inout(reg) p2_ptr,
                w0 = in(reg) w0.as_ptr(),
                w1 = in(reg) w1.as_ptr(),
                w2 = in(reg) w2.as_ptr(),
                dst = inout(reg) dst_ptr,
                cnt = inout(reg) cnt,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                options(nostack),
            );
        }
        let _ = (p0_ptr, p1_ptr, p2_ptr, dst_ptr, cnt);
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for s in 0..n {
            let mut sum = dst[s];
            for ic in 0..4 {
                sum += p0[s][ic] * w0[ic] + p1[s][ic] * w1[ic] + p2[s][ic] * w2[ic];
            }
            dst[s] = sum;
        }
    }
}

/// Evaluates an 8-channel 1x1 residual projection across `dst.len()` frames, accumulating into
/// pre-seeded `dst` (`cur + res_b`) using caller-saved VFP registers only.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn nam_res1x1_ch8_block(act: &[[f32; 8]], rw: &[f32; 8], dst: &mut [f32]) {
    let n = dst.len().min(act.len());
    if n == 0 {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        let mut act_ptr = act.as_ptr();
        let mut dst_ptr = dst.as_mut_ptr();
        let mut cnt = n;
        // Safety: `n <= min(act.len(), dst.len())`; every `[f32; 8]` is 4-byte aligned.
        unsafe {
            core::arch::asm!(
                "vldmia {rw}, {{s8, s9, s10, s11, s12, s13, s14, s15}}",
                "2:",
                "vldr s0, [{dst}]",
                "vldmia {act}!, {{s4, s5, s6, s7}}",
                "vfma.f32 s0, s4, s8",
                "vmul.f32 s1, s5, s9",
                "vmul.f32 s2, s6, s10",
                "vmul.f32 s3, s7, s11",
                "vldmia {act}!, {{s4, s5, s6, s7}}",
                "vfma.f32 s0, s4, s12",
                "vfma.f32 s1, s5, s13",
                "vfma.f32 s2, s6, s14",
                "vfma.f32 s3, s7, s15",
                "vadd.f32 s0, s0, s1",
                "vadd.f32 s2, s2, s3",
                "vadd.f32 s0, s0, s2",
                "vstmia {dst}!, {{s0}}",
                "subs {cnt}, {cnt}, #1",
                "bne 2b",
                act = inout(reg) act_ptr,
                rw = in(reg) rw.as_ptr(),
                dst = inout(reg) dst_ptr,
                cnt = inout(reg) cnt,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                options(nostack),
            );
        }
        let _ = (act_ptr, dst_ptr, cnt);
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for s in 0..n {
            let mut sum = dst[s];
            for ic in 0..8 {
                sum += act[s][ic] * rw[ic];
            }
            dst[s] = sum;
        }
    }
}

/// Evaluates up to 4 active channels of a 1x1 residual projection over `[f32; 8]` frames.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn nam_res1x1_ch4_block(act: &[[f32; 8]], rw: &[f32; 8], dst: &mut [f32]) {
    let n = dst.len().min(act.len());
    if n == 0 {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        let mut act_ptr = act.as_ptr();
        let mut dst_ptr = dst.as_mut_ptr();
        let mut cnt = n;
        // Safety: `n <= min(act.len(), dst.len())`; advancing `act` by 32 B matches `[f32; 8]`.
        unsafe {
            core::arch::asm!(
                "vldmia {rw}, {{s8, s9, s10, s11}}",
                "2:",
                "vldr s0, [{dst}]",
                "vldmia {act}, {{s4, s5, s6, s7}}",
                "add {act}, {act}, #32",
                "vfma.f32 s0, s4, s8",
                "vmul.f32 s1, s5, s9",
                "vmul.f32 s2, s6, s10",
                "vmul.f32 s3, s7, s11",
                "vadd.f32 s0, s0, s1",
                "vadd.f32 s2, s2, s3",
                "vadd.f32 s0, s0, s2",
                "vstmia {dst}!, {{s0}}",
                "subs {cnt}, {cnt}, #1",
                "bne 2b",
                act = inout(reg) act_ptr,
                rw = in(reg) rw.as_ptr(),
                dst = inout(reg) dst_ptr,
                cnt = inout(reg) cnt,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                options(nostack),
            );
        }
        let _ = (act_ptr, dst_ptr, cnt);
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for s in 0..n {
            let mut sum = dst[s];
            for ic in 0..4 {
                sum += act[s][ic] * rw[ic];
            }
            dst[s] = sum;
        }
    }
}

/// Evaluates 2 output channels of a packed 4-channel causal conv1d (`k = 3`: `p0`, `p1`, `p2`)
/// across `n` frames, accumulating into pre-seeded `dst0` and `dst1` (`conv_b + mixin * x_in`).
///
/// On Cortex-M7F (`target_arch = "arm"`), keeps all 24 filter weights in `s8..s31` and processes
/// 2 output channels per single load of `(p0[s], p1[s], p2[s])`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn nam_conv1d_ch4_2out_block(
    p0: &[[f32; 4]],
    p1: &[[f32; 4]],
    p2: &[[f32; 4]],
    w_pair: &[[[f32; 4]; 3]; 2],
    dst0: &mut [f32],
    dst1: &mut [f32],
) {
    let n = dst0.len().min(dst1.len()).min(p0.len()).min(p1.len()).min(p2.len());
    if n == 0 {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        let mut p0_ptr = p0.as_ptr();
        let mut p1_ptr = p1.as_ptr();
        let mut p2_ptr = p2.as_ptr();
        let mut w_ptr = w_pair.as_ptr() as *const f32;
        let mut dst0_ptr = dst0.as_mut_ptr();
        let mut dst1_ptr = dst1.as_mut_ptr();
        let mut cnt = n;
        // Safety: `n <= min(p0.len(), p1.len(), p2.len(), dst0.len(), dst1.len())`; `w_pair` holds 24 `f32`s.
        unsafe {
            core::arch::asm!(
                "vldmia {wp}!, {{s8, s9, s10, s11, s12, s13, s14, s15}}",
                "vldmia {wp}!, {{s16, s17, s18, s19, s20, s21, s22, s23}}",
                "vldmia {wp}, {{s24, s25, s26, s27, s28, s29, s30, s31}}",
                "2:",
                "vldr s0, [{dst0}]",
                "vldr s2, [{dst1}]",
                "vldmia {p0}!, {{s4, s5, s6, s7}}",
                "vfma.f32 s0, s4, s8",
                "vmul.f32 s1, s5, s9",
                "vfma.f32 s0, s6, s10",
                "vfma.f32 s1, s7, s11",
                "vfma.f32 s2, s4, s20",
                "vmul.f32 s3, s5, s21",
                "vfma.f32 s2, s6, s22",
                "vfma.f32 s3, s7, s23",
                "vldmia {p1}!, {{s4, s5, s6, s7}}",
                "vfma.f32 s0, s4, s12",
                "vfma.f32 s1, s5, s13",
                "vfma.f32 s0, s6, s14",
                "vfma.f32 s1, s7, s15",
                "vfma.f32 s2, s4, s24",
                "vfma.f32 s3, s5, s25",
                "vfma.f32 s2, s6, s26",
                "vfma.f32 s3, s7, s27",
                "vldmia {p2}!, {{s4, s5, s6, s7}}",
                "vfma.f32 s0, s4, s16",
                "vfma.f32 s1, s5, s17",
                "vfma.f32 s0, s6, s18",
                "vfma.f32 s1, s7, s19",
                "vfma.f32 s2, s4, s28",
                "vfma.f32 s3, s5, s29",
                "vfma.f32 s2, s6, s30",
                "vfma.f32 s3, s7, s31",
                "vadd.f32 s0, s0, s1",
                "vadd.f32 s2, s2, s3",
                "vstmia {dst0}!, {{s0}}",
                "vstmia {dst1}!, {{s2}}",
                "subs {cnt}, {cnt}, #1",
                "bne 2b",
                p0 = inout(reg) p0_ptr,
                p1 = inout(reg) p1_ptr,
                p2 = inout(reg) p2_ptr,
                wp = inout(reg) w_ptr,
                dst0 = inout(reg) dst0_ptr,
                dst1 = inout(reg) dst1_ptr,
                cnt = inout(reg) cnt,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                out("s24") _, out("s25") _, out("s26") _, out("s27") _,
                out("s28") _, out("s29") _, out("s30") _, out("s31") _,
                options(nostack),
            );
        }
        let _ = (p0_ptr, p1_ptr, p2_ptr, w_ptr, dst0_ptr, dst1_ptr, cnt);
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for s in 0..n {
            let mut sum0 = dst0[s];
            let mut sum1 = dst1[s];
            for ic in 0..4 {
                let x0 = p0[s][ic];
                let x1 = p1[s][ic];
                let x2 = p2[s][ic];
                sum0 += x0 * w_pair[0][0][ic] + x1 * w_pair[0][1][ic] + x2 * w_pair[0][2][ic];
                sum1 += x0 * w_pair[1][0][ic] + x1 * w_pair[1][1][ic] + x2 * w_pair[1][2][ic];
            }
            dst0[s] = sum0;
            dst1[s] = sum1;
        }
    }
}

/// Evaluates 4 consecutive FIR output samples `[y0, y1, y2, y3]` across `taps = coeffs.len() & !3`,
/// loading each coefficient quad once across 4 independent accumulators (`hist.len() >= taps + 3`).
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn fir_dot4_f32(hist: &[f32], coeffs: &[f32]) -> [f32; 4] {
    let taps = coeffs.len() & !3;
    if taps == 0 || hist.len() < taps + 3 {
        return [0.0; 4];
    }

    #[cfg(target_arch = "arm")]
    {
        let mut a0 = 0.0f32;
        let mut a1 = 0.0f32;
        let mut a2 = 0.0f32;
        let mut a3 = 0.0f32;
        let mut hp = hist.as_ptr();
        let mut cp = coeffs.as_ptr();
        let mut cnt = taps / 4;
        // Safety: `taps >= 4` is a multiple of 4, `hist.len() >= taps + 3`, `coeffs.len() >= taps`,
        // and all reads stay strictly within `[0..taps + 3]` / `[0..taps]`.
        unsafe {
            core::arch::asm!(
                "vldmia {hp}!, {{s4, s5, s6}}",
                "2:",
                "vldmia {hp}!, {{s7, s8, s9, s10}}",
                "vldmia {cp}!, {{s12, s13, s14, s15}}",
                "vfma.f32 s0, s4, s12",
                "vfma.f32 s1, s5, s12",
                "vfma.f32 s2, s6, s12",
                "vfma.f32 s3, s7, s12",
                "vfma.f32 s0, s5, s13",
                "vfma.f32 s1, s6, s13",
                "vfma.f32 s2, s7, s13",
                "vfma.f32 s3, s8, s13",
                "vfma.f32 s0, s6, s14",
                "vfma.f32 s1, s7, s14",
                "vfma.f32 s2, s8, s14",
                "vfma.f32 s3, s9, s14",
                "vfma.f32 s0, s7, s15",
                "vfma.f32 s1, s8, s15",
                "vfma.f32 s2, s9, s15",
                "vfma.f32 s3, s10, s15",
                "vmov.f32 s4, s8",
                "vmov.f32 s5, s9",
                "vmov.f32 s6, s10",
                "subs {cnt}, {cnt}, #1",
                "bne 2b",
                hp = inout(reg) hp,
                cp = inout(reg) cp,
                cnt = inout(reg) cnt,
                inout("s0") a0,
                inout("s1") a1,
                inout("s2") a2,
                inout("s3") a3,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                options(readonly, nostack),
            );
        }
        let _ = (hp, cp, cnt);
        [a0, a1, a2, a3]
    }

    #[cfg(not(target_arch = "arm"))]
    {
        let (mut a0, mut a1, mut a2, mut a3) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let h = &hist[..taps + 3];
        let c = &coeffs[..taps];
        let mut j = 0usize;
        while j < taps {
            let (c0, c1, c2, c3) = (c[j], c[j + 1], c[j + 2], c[j + 3]);
            a0 += h[j] * c0 + h[j + 1] * c1 + h[j + 2] * c2 + h[j + 3] * c3;
            a1 += h[j + 1] * c0 + h[j + 2] * c1 + h[j + 3] * c2 + h[j + 4] * c3;
            a2 += h[j + 2] * c0 + h[j + 3] * c1 + h[j + 4] * c2 + h[j + 5] * c3;
            a3 += h[j + 3] * c0 + h[j + 4] * c1 + h[j + 5] * c2 + h[j + 6] * c3;
            j += 4;
        }
        [a0, a1, a2, a3]
    }
}

/// Evaluates 8 consecutive FIR output samples `[y0..y7]` across `taps = coeffs.len() & !3`,
/// amortizing every quad coefficient load across 8 output accumulators (`hist.len() >= taps + 7`).
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn fir_dot8_f32(hist: &[f32], coeffs: &[f32]) -> [f32; 8] {
    let taps = coeffs.len() & !3;
    if taps == 0 || hist.len() < taps + 7 {
        return [0.0; 8];
    }

    #[cfg(target_arch = "arm")]
    {
        let mut a0 = 0.0f32;
        let mut a1 = 0.0f32;
        let mut a2 = 0.0f32;
        let mut a3 = 0.0f32;
        let mut a4 = 0.0f32;
        let mut a5 = 0.0f32;
        let mut a6 = 0.0f32;
        let mut a7 = 0.0f32;
        let mut hp = hist.as_ptr();
        let mut cp = coeffs.as_ptr();
        let mut cnt = taps / 4;
        // Safety: `taps >= 4` is a multiple of 4, `hist.len() >= taps + 7`, `coeffs.len() >= taps`.
        unsafe {
            core::arch::asm!(
                "vldmia {hp}!, {{s8, s9, s10, s11, s12, s13, s14}}",
                "2:",
                "vldmia {hp}!, {{s15, s16, s17, s18}}",
                "vldmia {cp}!, {{s20, s21, s22, s23}}",
                "vfma.f32 s0, s8, s20",
                "vfma.f32 s1, s9, s20",
                "vfma.f32 s2, s10, s20",
                "vfma.f32 s3, s11, s20",
                "vfma.f32 s4, s12, s20",
                "vfma.f32 s5, s13, s20",
                "vfma.f32 s6, s14, s20",
                "vfma.f32 s7, s15, s20",
                "vfma.f32 s0, s9, s21",
                "vfma.f32 s1, s10, s21",
                "vfma.f32 s2, s11, s21",
                "vfma.f32 s3, s12, s21",
                "vfma.f32 s4, s13, s21",
                "vfma.f32 s5, s14, s21",
                "vfma.f32 s6, s15, s21",
                "vfma.f32 s7, s16, s21",
                "vfma.f32 s0, s10, s22",
                "vfma.f32 s1, s11, s22",
                "vfma.f32 s2, s12, s22",
                "vfma.f32 s3, s13, s22",
                "vfma.f32 s4, s14, s22",
                "vfma.f32 s5, s15, s22",
                "vfma.f32 s6, s16, s22",
                "vfma.f32 s7, s17, s22",
                "vfma.f32 s0, s11, s23",
                "vfma.f32 s1, s12, s23",
                "vfma.f32 s2, s13, s23",
                "vfma.f32 s3, s14, s23",
                "vfma.f32 s4, s15, s23",
                "vfma.f32 s5, s16, s23",
                "vfma.f32 s6, s17, s23",
                "vfma.f32 s7, s18, s23",
                "vmov.f32 s8, s12",
                "vmov.f32 s9, s13",
                "vmov.f32 s10, s14",
                "vmov.f32 s11, s15",
                "vmov.f32 s12, s16",
                "vmov.f32 s13, s17",
                "vmov.f32 s14, s18",
                "subs {cnt}, {cnt}, #1",
                "bne 2b",
                hp = inout(reg) hp,
                cp = inout(reg) cp,
                cnt = inout(reg) cnt,
                inout("s0") a0,
                inout("s1") a1,
                inout("s2") a2,
                inout("s3") a3,
                inout("s4") a4,
                inout("s5") a5,
                inout("s6") a6,
                inout("s7") a7,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                out("s16") _, out("s17") _, out("s18") _,
                out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                options(readonly, nostack),
            );
        }
        let _ = (hp, cp, cnt);
        [a0, a1, a2, a3, a4, a5, a6, a7]
    }

    #[cfg(not(target_arch = "arm"))]
    {
        let (mut a0, mut a1, mut a2, mut a3) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let (mut a4, mut a5, mut a6, mut a7) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let h = &hist[..taps + 7];
        let c = &coeffs[..taps];
        let mut j = 0usize;
        while j < taps {
            let (c0, c1, c2, c3) = (c[j], c[j + 1], c[j + 2], c[j + 3]);
            a0 += h[j] * c0 + h[j + 1] * c1 + h[j + 2] * c2 + h[j + 3] * c3;
            a1 += h[j + 1] * c0 + h[j + 2] * c1 + h[j + 3] * c2 + h[j + 4] * c3;
            a2 += h[j + 2] * c0 + h[j + 3] * c1 + h[j + 4] * c2 + h[j + 5] * c3;
            a3 += h[j + 3] * c0 + h[j + 4] * c1 + h[j + 5] * c2 + h[j + 6] * c3;
            a4 += h[j + 4] * c0 + h[j + 5] * c1 + h[j + 6] * c2 + h[j + 7] * c3;
            a5 += h[j + 5] * c0 + h[j + 6] * c1 + h[j + 7] * c2 + h[j + 8] * c3;
            a6 += h[j + 6] * c0 + h[j + 7] * c1 + h[j + 8] * c2 + h[j + 9] * c3;
            a7 += h[j + 7] * c0 + h[j + 8] * c1 + h[j + 9] * c2 + h[j + 10] * c3;
            j += 4;
        }
        [a0, a1, a2, a3, a4, a5, a6, a7]
    }
}

/// Evaluates all 4 channels of a 1x1 residual projection in one pass over `act` and `cur` frames:
/// `cur[s][oc] = (cur[s][oc] + rb[oc] + sum_ic rw[oc][ic] * act[s][ic]).clamp(-16.0, 16.0)`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn nam_res1x1_ch4_4out_block(
    act: &[[f32; 4]],
    rw: &[[f32; 4]; 4],
    rb: &[f32; 4],
    cur: &mut [[f32; 4]],
) {
    let n = act.len().min(cur.len());
    if n == 0 {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        let mut act_ptr = act.as_ptr();
        let mut cur_ptr = cur.as_mut_ptr();
        let mut rw_ptr = rw.as_ptr() as *const f32;
        let mut cnt = n;
        let neg_lim = -16.0f32;
        let pos_lim = 16.0f32;
        // Safety: `n <= min(act.len(), cur.len())`; `rw` holds 16 `f32`s and `rb` holds 4 `f32`s.
        unsafe {
            core::arch::asm!(
                "vldmia {rb}, {{s12, s13, s14, s15}}",
                "vldmia {rw}!, {{s16, s17, s18, s19, s20, s21, s22, s23}}",
                "vldmia {rw}, {{s24, s25, s26, s27, s28, s29, s30, s31}}",
                "2:",
                "vldmia {cur}, {{s0, s1, s2, s3}}",
                "vldmia {act}!, {{s8, s9, s10, s11}}",
                "vadd.f32 s0, s0, s12",
                "vadd.f32 s1, s1, s13",
                "vadd.f32 s2, s2, s14",
                "vadd.f32 s3, s3, s15",
                "vfma.f32 s0, s8, s16",
                "vfma.f32 s1, s8, s20",
                "vfma.f32 s2, s8, s24",
                "vfma.f32 s3, s8, s28",
                "vfma.f32 s0, s9, s17",
                "vfma.f32 s1, s9, s21",
                "vfma.f32 s2, s9, s25",
                "vfma.f32 s3, s9, s29",
                "vfma.f32 s0, s10, s18",
                "vfma.f32 s1, s10, s22",
                "vfma.f32 s2, s10, s26",
                "vfma.f32 s3, s10, s30",
                "vfma.f32 s0, s11, s19",
                "vfma.f32 s1, s11, s23",
                "vfma.f32 s2, s11, s27",
                "vfma.f32 s3, s11, s31",
                "vmaxnm.f32 s0, s0, s4",
                "vmaxnm.f32 s1, s1, s4",
                "vmaxnm.f32 s2, s2, s4",
                "vmaxnm.f32 s3, s3, s4",
                "vminnm.f32 s0, s0, s5",
                "vminnm.f32 s1, s1, s5",
                "vminnm.f32 s2, s2, s5",
                "vminnm.f32 s3, s3, s5",
                "vstmia {cur}!, {{s0, s1, s2, s3}}",
                "subs {cnt}, {cnt}, #1",
                "bne 2b",
                act = inout(reg) act_ptr,
                cur = inout(reg) cur_ptr,
                rw = inout(reg) rw_ptr,
                rb = in(reg) rb.as_ptr(),
                cnt = inout(reg) cnt,
                in("s4") neg_lim,
                in("s5") pos_lim,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                out("s24") _, out("s25") _, out("s26") _, out("s27") _,
                out("s28") _, out("s29") _, out("s30") _, out("s31") _,
                options(nostack),
            );
        }
        let _ = (act_ptr, cur_ptr, rw_ptr, cnt);
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for s in 0..n {
            let a = &act[s];
            for oc in 0..4 {
                let sum = cur[s][oc]
                    + rb[oc]
                    + a[0] * rw[oc][0]
                    + a[1] * rw[oc][1]
                    + a[2] * rw[oc][2]
                    + a[3] * rw[oc][3];
                cur[s][oc] = sum.clamp(-16.0, 16.0);
            }
        }
    }
}

#[cfg_attr(target_os = "none", unsafe(link_section = ".rodata.itcm"))]
static TANH_PADE_CONSTS: [f32; 9] = [
    -4.97,
    4.97,
    1.0,
    17_325.0 / 135_135.0,
    378.0 / 135_135.0,
    1.0 / 135_135.0,
    62_370.0 / 135_135.0,
    3_150.0 / 135_135.0,
    28.0 / 135_135.0,
];

/// Evaluates Padé `[7/6]` `tanh` via 2-sample Montgomery batch reciprocal (`1 vdiv` per 2 samples),
/// writing into strided channel `act` and accumulating `skip_acc[s] += hw * a`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
unsafe fn nam_tanh_skip_strided(
    mut src_ptr: *const f32,
    mut act_addr: usize,
    stride_bytes: usize,
    mut skip_ptr: *mut f32,
    n: usize,
    hw: f32,
) {
    #[cfg(target_arch = "arm")]
    {
        let mut cnt = n / 2;
        if cnt > 0 {
            let cp = TANH_PADE_CONSTS.as_ptr();
            // Safety: Caller guarantees `src_ptr` holds `n` floats, `skip_ptr` holds `n` floats,
            // and `act_addr + k * stride_bytes` is a valid 4-byte-aligned `*mut f32` for `0 <= k < n`.
            unsafe {
                core::arch::asm!(
                    "vldmia {cp}, {{s20, s21, s22, s23, s24, s25, s26, s27, s28}}",
                    "2:",
                    "vldmia {src}!, {{s0, s1}}",
                    "vmov.f32 s4, s1",
                    "vmaxnm.f32 s0, s0, s20",
                    "vmaxnm.f32 s4, s4, s20",
                    "vminnm.f32 s0, s0, s21",
                    "vminnm.f32 s4, s4, s21",
                    "vmul.f32 s1, s0, s0",
                    "vmul.f32 s5, s4, s4",
                    "vmov.f32 s2, s24",
                    "vmov.f32 s3, s27",
                    "vmov.f32 s6, s24",
                    "vmov.f32 s7, s27",
                    "vfma.f32 s2, s1, s25",
                    "vfma.f32 s3, s1, s28",
                    "vfma.f32 s6, s5, s25",
                    "vfma.f32 s7, s5, s28",
                    "vmov.f32 s10, s23",
                    "vmov.f32 s11, s26",
                    "vmov.f32 s12, s23",
                    "vmov.f32 s13, s26",
                    "vfma.f32 s10, s1, s2",
                    "vfma.f32 s11, s1, s3",
                    "vfma.f32 s12, s5, s6",
                    "vfma.f32 s13, s5, s7",
                    "vmov.f32 s2, s22",
                    "vmov.f32 s3, s22",
                    "vmov.f32 s6, s22",
                    "vmov.f32 s7, s22",
                    "vfma.f32 s2, s1, s10",
                    "vfma.f32 s3, s1, s11",
                    "vfma.f32 s6, s5, s12",
                    "vfma.f32 s7, s5, s13",
                    "vmul.f32 s2, s0, s2",
                    "vmul.f32 s6, s4, s6",
                    "vmul.f32 s8, s3, s7",
                    "vdiv.f32 s9, s22, s8",
                    "vmul.f32 s2, s2, s7",
                    "vmul.f32 s6, s6, s3",
                    "vldmia {skip}, {{s14, s15}}",
                    "vmul.f32 s2, s2, s9",
                    "vmul.f32 s6, s6, s9",
                    "vstr s2, [{act}]",
                    "add {act}, {act}, {stride}",
                    "vfma.f32 s14, s2, s29",
                    "vstr s6, [{act}]",
                    "add {act}, {act}, {stride}",
                    "vfma.f32 s15, s6, s29",
                    "vstmia {skip}!, {{s14, s15}}",
                    "subs {cnt}, {cnt}, #1",
                    "bne 2b",
                    src = inout(reg) src_ptr,
                    act = inout(reg) act_addr,
                    stride = in(reg) stride_bytes,
                    skip = inout(reg) skip_ptr,
                    cnt = inout(reg) cnt,
                    cp = in(reg) cp,
                    in("s29") hw,
                    out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                    out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                    out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                    out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                    out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                    out("s24") _, out("s25") _, out("s26") _, out("s27") _,
                    out("s28") _,
                    options(nostack),
                );
            }
        }
        if (n & 1) != 0 {
            unsafe {
                let a = crate::nam::lut_tanh(*src_ptr);
                *(act_addr as *mut f32) = a;
                *skip_ptr += hw * a;
            }
        }
        let _ = cnt;
    }

    #[cfg(not(target_arch = "arm"))]
    {
        let [lo, hi, one, n1, n2, n3, d1, d2, d3] = TANH_PADE_CONSTS;
        let pairs = n / 2;
        for _ in 0..pairs {
            unsafe {
                let x0 = (*src_ptr).clamp(lo, hi);
                let x1 = (*src_ptr.add(1)).clamp(lo, hi);
                let x2_0 = x0 * x0;
                let x2_1 = x1 * x1;
                let num0 = x0 * (one + x2_0 * (n1 + x2_0 * (n2 + x2_0 * n3)));
                let den0 = one + x2_0 * (d1 + x2_0 * (d2 + x2_0 * d3));
                let num1 = x1 * (one + x2_1 * (n1 + x2_1 * (n2 + x2_1 * n3)));
                let den1 = one + x2_1 * (d1 + x2_1 * (d2 + x2_1 * d3));
                let inv01 = one / (den0 * den1);
                let a0 = (num0 * den1) * inv01;
                let a1 = (num1 * den0) * inv01;
                *(act_addr as *mut f32) = a0;
                act_addr += stride_bytes;
                *(act_addr as *mut f32) = a1;
                act_addr += stride_bytes;
                *skip_ptr += hw * a0;
                *skip_ptr.add(1) += hw * a1;
                src_ptr = src_ptr.add(2);
                skip_ptr = skip_ptr.add(2);
            }
        }
        if (n & 1) != 0 {
            unsafe {
                let a = crate::nam::lut_tanh(*src_ptr);
                *(act_addr as *mut f32) = a;
                *skip_ptr += hw * a;
            }
        }
    }
}

/// Applies Padé `[7/6]` `tanh` to `src`, writes channel `oc` of `act`, and accumulates `skip_acc[s] += hw * a`.
pub fn nam_tanh_skip_ch4_block(
    src: &[f32],
    act: &mut [[f32; 4]],
    oc: usize,
    skip_acc: &mut [f32],
    hw: f32,
) {
    let n = src.len().min(act.len()).min(skip_acc.len());
    if n == 0 || oc >= 4 {
        return;
    }
    // Safety: `n <= min(src.len(), act.len(), skip_acc.len())` and `oc < 4`.
    unsafe {
        let act_addr = act.as_mut_ptr().cast::<f32>().add(oc) as usize;
        nam_tanh_skip_strided(
            src.as_ptr(),
            act_addr,
            core::mem::size_of::<[f32; 4]>(),
            skip_acc.as_mut_ptr(),
            n,
            hw,
        );
    }
}

/// Applies Padé `[7/6]` `tanh` to `src`, writes channel `oc` of `act`, and accumulates `skip_acc[s] += hw * a`.
pub fn nam_tanh_skip_ch8_block(
    src: &[f32],
    act: &mut [[f32; 8]],
    oc: usize,
    skip_acc: &mut [f32],
    hw: f32,
) {
    let n = src.len().min(act.len()).min(skip_acc.len());
    if n == 0 || oc >= 8 {
        return;
    }
    // Safety: `n <= min(src.len(), act.len(), skip_acc.len())` and `oc < 8`.
    unsafe {
        let act_addr = act.as_mut_ptr().cast::<f32>().add(oc) as usize;
        nam_tanh_skip_strided(
            src.as_ptr(),
            act_addr,
            core::mem::size_of::<[f32; 8]>(),
            skip_acc.as_mut_ptr(),
            n,
            hw,
        );
    }
}

/// Evaluates 4 output channels (`oc_base..oc_base+4`) of an 8-channel causal conv1d tap 0 (`p0`),
/// initializing `dst[s][0..4] = b4 + mx4 * x_in[s] + sum_{ic=0..4} p0[s][ic] * conv_w[oc][0][ic]`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn nam_conv1d_ch8_4out_init_block(
    p0: &[[f32; 8]],
    x_in: &[f32],
    b4: &[f32; 4],
    mx4: &[f32; 4],
    conv_w: &[[[f32; 8]; 3]; 8],
    oc_base: usize,
    dst: &mut [[f32; 4]],
) {
    let n = dst.len().min(p0.len()).min(x_in.len());
    if n == 0 || oc_base > 4 {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        let mut p_ptr = p0.as_ptr();
        let mut x_ptr = x_in.as_ptr();
        let mut w_ptr = conv_w[oc_base][0].as_ptr();
        let mut dst_ptr = dst.as_mut_ptr();
        let mut cnt = n;
        // Safety: `n <= min(p0.len(), x_in.len(), dst.len())`; `oc_base <= 4` keeps 4 rows of `[[f32; 8]; 3]` (`96 B`) in bounds.
        unsafe {
            core::arch::asm!(
                "vldmia {wp}, {{s16, s17, s18, s19}}",
                "add {wp}, {wp}, #96",
                "vldmia {wp}, {{s20, s21, s22, s23}}",
                "add {wp}, {wp}, #96",
                "vldmia {wp}, {{s24, s25, s26, s27}}",
                "add {wp}, {wp}, #96",
                "vldmia {wp}, {{s28, s29, s30, s31}}",
                "vldmia {b4}, {{s8, s9, s10, s11}}",
                "vldmia {mx4}, {{s12, s13, s14, s15}}",
                "2:",
                "vldmia {xin}!, {{s4}}",
                "vmov.f32 s0, s8",
                "vmov.f32 s1, s9",
                "vmov.f32 s2, s10",
                "vmov.f32 s3, s11",
                "vfma.f32 s0, s4, s12",
                "vfma.f32 s1, s4, s13",
                "vfma.f32 s2, s4, s14",
                "vfma.f32 s3, s4, s15",
                "vldmia {p}, {{s4, s5, s6, s7}}",
                "add {p}, {p}, #32",
                "vfma.f32 s0, s4, s16",
                "vfma.f32 s1, s4, s20",
                "vfma.f32 s2, s4, s24",
                "vfma.f32 s3, s4, s28",
                "vfma.f32 s0, s5, s17",
                "vfma.f32 s1, s5, s21",
                "vfma.f32 s2, s5, s25",
                "vfma.f32 s3, s5, s29",
                "vfma.f32 s0, s6, s18",
                "vfma.f32 s1, s6, s22",
                "vfma.f32 s2, s6, s26",
                "vfma.f32 s3, s6, s30",
                "vfma.f32 s0, s7, s19",
                "vfma.f32 s1, s7, s23",
                "vfma.f32 s2, s7, s27",
                "vfma.f32 s3, s7, s31",
                "vstmia {dst}!, {{s0, s1, s2, s3}}",
                "subs {cnt}, {cnt}, #1",
                "bne 2b",
                p = inout(reg) p_ptr,
                xin = inout(reg) x_ptr,
                wp = inout(reg) w_ptr,
                b4 = in(reg) b4.as_ptr(),
                mx4 = in(reg) mx4.as_ptr(),
                dst = inout(reg) dst_ptr,
                cnt = inout(reg) cnt,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                out("s24") _, out("s25") _, out("s26") _, out("s27") _,
                out("s28") _, out("s29") _, out("s30") _, out("s31") _,
                options(nostack),
            );
        }
        let _ = (p_ptr, x_ptr, w_ptr, dst_ptr, cnt);
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for s in 0..n {
            let x = x_in[s];
            let ps = &p0[s];
            for k in 0..4 {
                let w = &conv_w[oc_base + k][0];
                dst[s][k] = b4[k]
                    + mx4[k] * x
                    + ps[0] * w[0]
                    + ps[1] * w[1]
                    + ps[2] * w[2]
                    + ps[3] * w[3];
            }
        }
    }
}

/// Accumulates one 4-channel slice (`ch_half = 0 | 4`) of tap `tap` (`0..3`) for 4 output channels
/// (`oc_base..oc_base+4`) into `dst[s][0..4]`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn nam_conv1d_ch8_4out_acc_block(
    p: &[[f32; 8]],
    ch_half: usize,
    conv_w: &[[[f32; 8]; 3]; 8],
    oc_base: usize,
    tap: usize,
    dst: &mut [[f32; 4]],
) {
    let n = dst.len().min(p.len());
    if n == 0 || oc_base > 4 || tap >= 3 || (ch_half != 0 && ch_half != 4) {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        let pairs = n / 2;
        if pairs > 0 {
            let mut p_ptr = unsafe { p.as_ptr().cast::<f32>().add(ch_half) };
            let mut w_ptr = conv_w[oc_base][tap][ch_half..].as_ptr();
            let mut dst_ptr = dst.as_mut_ptr().cast::<f32>();
            let mut cnt = pairs;
            // Safety: `pairs * 2 <= n <= min(p.len(), dst.len())`; `+32` advances 1 `[f32; 8]` frame; `+96` advances 1 `[[f32; 8]; 3]` output row.
            unsafe {
                core::arch::asm!(
                    "vldmia {wp}, {{s16, s17, s18, s19}}",
                    "add {wp}, {wp}, #96",
                    "vldmia {wp}, {{s20, s21, s22, s23}}",
                    "add {wp}, {wp}, #96",
                    "vldmia {wp}, {{s24, s25, s26, s27}}",
                    "add {wp}, {wp}, #96",
                    "vldmia {wp}, {{s28, s29, s30, s31}}",
                    "2:",
                    "vldmia {dst}, {{s0, s1, s2, s3, s4, s5, s6, s7}}",
                    "vldmia {p}, {{s8, s9, s10, s11}}",
                    "add {p}, {p}, #32",
                    "vldmia {p}, {{s12, s13, s14, s15}}",
                    "add {p}, {p}, #32",
                    "vfma.f32 s0, s8, s16",
                    "vfma.f32 s1, s8, s20",
                    "vfma.f32 s2, s8, s24",
                    "vfma.f32 s3, s8, s28",
                    "vfma.f32 s0, s9, s17",
                    "vfma.f32 s1, s9, s21",
                    "vfma.f32 s2, s9, s25",
                    "vfma.f32 s3, s9, s29",
                    "vfma.f32 s0, s10, s18",
                    "vfma.f32 s1, s10, s22",
                    "vfma.f32 s2, s10, s26",
                    "vfma.f32 s3, s10, s30",
                    "vfma.f32 s0, s11, s19",
                    "vfma.f32 s1, s11, s23",
                    "vfma.f32 s2, s11, s27",
                    "vfma.f32 s3, s11, s31",
                    "vfma.f32 s4, s12, s16",
                    "vfma.f32 s5, s12, s20",
                    "vfma.f32 s6, s12, s24",
                    "vfma.f32 s7, s12, s28",
                    "vfma.f32 s4, s13, s17",
                    "vfma.f32 s5, s13, s21",
                    "vfma.f32 s6, s13, s25",
                    "vfma.f32 s7, s13, s29",
                    "vfma.f32 s4, s14, s18",
                    "vfma.f32 s5, s14, s22",
                    "vfma.f32 s6, s14, s26",
                    "vfma.f32 s7, s14, s30",
                    "vfma.f32 s4, s15, s19",
                    "vfma.f32 s5, s15, s23",
                    "vfma.f32 s6, s15, s27",
                    "vfma.f32 s7, s15, s31",
                    "vstmia {dst}!, {{s0, s1, s2, s3, s4, s5, s6, s7}}",
                    "subs {cnt}, {cnt}, #1",
                    "bne 2b",
                    p = inout(reg) p_ptr,
                    wp = inout(reg) w_ptr,
                    dst = inout(reg) dst_ptr,
                    cnt = inout(reg) cnt,
                    out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                    out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                    out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                    out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                    out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                    out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                    out("s24") _, out("s25") _, out("s26") _, out("s27") _,
                    out("s28") _, out("s29") _, out("s30") _, out("s31") _,
                    options(nostack),
                );
            }
            let _ = (p_ptr, w_ptr, dst_ptr, cnt);
        }
        if (n & 1) != 0 {
            let s = n - 1;
            let ps = &p[s];
            for k in 0..4 {
                let w = &conv_w[oc_base + k][tap];
                dst[s][k] += ps[ch_half] * w[ch_half]
                    + ps[ch_half + 1] * w[ch_half + 1]
                    + ps[ch_half + 2] * w[ch_half + 2]
                    + ps[ch_half + 3] * w[ch_half + 3];
            }
        }
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for s in 0..n {
            let ps = &p[s];
            for k in 0..4 {
                let w = &conv_w[oc_base + k][tap];
                dst[s][k] += ps[ch_half] * w[ch_half]
                    + ps[ch_half + 1] * w[ch_half + 1]
                    + ps[ch_half + 2] * w[ch_half + 2]
                    + ps[ch_half + 3] * w[ch_half + 3];
            }
        }
    }
}

/// Evaluates Padé `[7/6]` `tanh` for 4 channels per frame (`oc_base..oc_base+4`) using one
/// `vdiv.f32` via 4-way Montgomery batch reciprocal, stores `act[s][oc_base..+4]`, and sums
/// `skip_acc[s] += sum_{k=0..4} hw4[k] * a_k`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn nam_tanh_skip_ch8_4ch_block(
    src: &[[f32; 4]],
    act: &mut [[f32; 8]],
    oc_base: usize,
    skip_acc: &mut [f32],
    hw4: &[f32; 4],
) {
    let n = src.len().min(act.len()).min(skip_acc.len());
    if n == 0 || oc_base > 4 {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        let mut src_ptr = src.as_ptr();
        let mut act_ptr = unsafe { act.as_mut_ptr().cast::<f32>().add(oc_base) };
        let mut skip_ptr = skip_acc.as_mut_ptr();
        let mut cnt = n;
        let cp = TANH_PADE_CONSTS.as_ptr();
        let hp = hw4.as_ptr();
        // Safety: `n <= min(src.len(), act.len(), skip_acc.len())` and `oc_base <= 4`.
        unsafe {
            core::arch::asm!(
                "vldmia {cp}, {{s20, s21, s22, s23, s24, s25, s26, s27, s28}}",
                "vldmia {hp}, {{s16, s17, s18, s19}}",
                "2:",
                "vldmia {src}!, {{s0, s1, s2, s3}}",
                "vmaxnm.f32 s0, s0, s20",
                "vmaxnm.f32 s1, s1, s20",
                "vmaxnm.f32 s2, s2, s20",
                "vmaxnm.f32 s3, s3, s20",
                "vminnm.f32 s0, s0, s21",
                "vminnm.f32 s1, s1, s21",
                "vminnm.f32 s2, s2, s21",
                "vminnm.f32 s3, s3, s21",
                // Channels 0 & 1 -> num in s0,s1, den in s4,s5
                "vmul.f32 s8, s0, s0",
                "vmul.f32 s9, s1, s1",
                "vmov.f32 s10, s24",
                "vmov.f32 s11, s27",
                "vmov.f32 s12, s24",
                "vmov.f32 s13, s27",
                "vfma.f32 s10, s8, s25",
                "vfma.f32 s11, s8, s28",
                "vfma.f32 s12, s9, s25",
                "vfma.f32 s13, s9, s28",
                "vmov.f32 s14, s23",
                "vmov.f32 s15, s26",
                "vmov.f32 s29, s23",
                "vmov.f32 s30, s26",
                "vfma.f32 s14, s8, s10",
                "vfma.f32 s15, s8, s11",
                "vfma.f32 s29, s9, s12",
                "vfma.f32 s30, s9, s13",
                "vmov.f32 s10, s22",
                "vmov.f32 s4, s22",
                "vmov.f32 s12, s22",
                "vmov.f32 s5, s22",
                "vfma.f32 s10, s8, s14",
                "vfma.f32 s4, s8, s15",
                "vfma.f32 s12, s9, s29",
                "vfma.f32 s5, s9, s30",
                "vmul.f32 s0, s0, s10",
                "vmul.f32 s1, s1, s12",
                // Channels 2 & 3 -> num in s2,s3, den in s6,s7
                "vmul.f32 s8, s2, s2",
                "vmul.f32 s9, s3, s3",
                "vmov.f32 s10, s24",
                "vmov.f32 s11, s27",
                "vmov.f32 s12, s24",
                "vmov.f32 s13, s27",
                "vfma.f32 s10, s8, s25",
                "vfma.f32 s11, s8, s28",
                "vfma.f32 s12, s9, s25",
                "vfma.f32 s13, s9, s28",
                "vmov.f32 s14, s23",
                "vmov.f32 s15, s26",
                "vmov.f32 s29, s23",
                "vmov.f32 s30, s26",
                "vfma.f32 s14, s8, s10",
                "vfma.f32 s15, s8, s11",
                "vfma.f32 s29, s9, s12",
                "vfma.f32 s30, s9, s13",
                "vmov.f32 s10, s22",
                "vmov.f32 s6, s22",
                "vmov.f32 s12, s22",
                "vmov.f32 s7, s22",
                "vfma.f32 s10, s8, s14",
                "vfma.f32 s6, s8, s15",
                "vfma.f32 s12, s9, s29",
                "vfma.f32 s7, s9, s30",
                "vmul.f32 s2, s2, s10",
                "vmul.f32 s3, s3, s12",
                // 4-way Montgomery batch reciprocal: 1 vdiv for all 4 channels
                "vmul.f32 s8, s4, s5",
                "vmul.f32 s9, s6, s7",
                "vmul.f32 s10, s8, s9",
                "vdiv.f32 s11, s22, s10",
                "vmul.f32 s12, s11, s9",
                "vmul.f32 s13, s11, s8",
                "vmul.f32 s14, s5, s12",
                "vmul.f32 s15, s4, s12",
                "vmul.f32 s29, s7, s13",
                "vmul.f32 s30, s6, s13",
                "vmul.f32 s0, s0, s14",
                "vmul.f32 s1, s1, s15",
                "vmul.f32 s2, s2, s29",
                "vmul.f32 s3, s3, s30",
                // Store 4 activation channels & accumulate weighted skip sum
                "vstmia {act}, {{s0, s1, s2, s3}}",
                "add {act}, {act}, #32",
                "vldr s8, [{skip}]",
                "vfma.f32 s8, s0, s16",
                "vmul.f32 s9, s1, s17",
                "vfma.f32 s8, s2, s18",
                "vfma.f32 s9, s3, s19",
                "vadd.f32 s8, s8, s9",
                "vstmia {skip}!, {{s8}}",
                "subs {cnt}, {cnt}, #1",
                "bne 2b",
                src = inout(reg) src_ptr,
                act = inout(reg) act_ptr,
                skip = inout(reg) skip_ptr,
                cnt = inout(reg) cnt,
                cp = in(reg) cp,
                hp = in(reg) hp,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                out("s24") _, out("s25") _, out("s26") _, out("s27") _,
                out("s28") _, out("s29") _, out("s30") _,
                options(nostack),
            );
        }
        let _ = (src_ptr, act_ptr, skip_ptr, cnt);
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for s in 0..n {
            let mut sk = skip_acc[s];
            for k in 0..4 {
                let a = crate::nam::lut_tanh(src[s][k]);
                act[s][oc_base + k] = a;
                sk += hw4[k] * a;
            }
            skip_acc[s] = sk;
        }
    }
}

/// Evaluates 4 output channels (`oc_base..oc_base+4`) of an 8-channel 1x1 residual projection
/// in two tight 4-channel FMA passes over DTCM, clamping output to `[-16.0, 16.0]`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn nam_res1x1_ch8_4out_block(
    act: &[[f32; 8]],
    rw: &[[f32; 8]; 8],
    rb: &[f32; 8],
    oc_base: usize,
    cur: &mut [[f32; 8]],
) {
    let n = act.len().min(cur.len());
    if n == 0 || oc_base > 4 {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        // Pass 1: add `rb` + `ic = 0..4`
        {
            let mut act_ptr = act.as_ptr() as *const f32;
            let mut cur_ptr = unsafe { cur.as_mut_ptr().cast::<f32>().add(oc_base) };
            let mut rw_ptr = rw[oc_base].as_ptr();
            let rb_ptr = unsafe { rb.as_ptr().add(oc_base) };
            let mut cnt = n;
            // Safety: `n <= min(act.len(), cur.len())`; `oc_base <= 4`; row stride `32 B`.
            unsafe {
                core::arch::asm!(
                    "vldmia {rb}, {{s12, s13, s14, s15}}",
                    "vldmia {rw}, {{s16, s17, s18, s19}}",
                    "add {rw}, {rw}, #32",
                    "vldmia {rw}, {{s20, s21, s22, s23}}",
                    "add {rw}, {rw}, #32",
                    "vldmia {rw}, {{s24, s25, s26, s27}}",
                    "add {rw}, {rw}, #32",
                    "vldmia {rw}, {{s28, s29, s30, s31}}",
                    "2:",
                    "vldmia {cur}, {{s0, s1, s2, s3}}",
                    "vldmia {act}, {{s4, s5, s6, s7}}",
                    "add {act}, {act}, #32",
                    "vadd.f32 s0, s0, s12",
                    "vadd.f32 s1, s1, s13",
                    "vadd.f32 s2, s2, s14",
                    "vadd.f32 s3, s3, s15",
                    "vfma.f32 s0, s4, s16",
                    "vfma.f32 s1, s4, s20",
                    "vfma.f32 s2, s4, s24",
                    "vfma.f32 s3, s4, s28",
                    "vfma.f32 s0, s5, s17",
                    "vfma.f32 s1, s5, s21",
                    "vfma.f32 s2, s5, s25",
                    "vfma.f32 s3, s5, s29",
                    "vfma.f32 s0, s6, s18",
                    "vfma.f32 s1, s6, s22",
                    "vfma.f32 s2, s6, s26",
                    "vfma.f32 s3, s6, s30",
                    "vfma.f32 s0, s7, s19",
                    "vfma.f32 s1, s7, s23",
                    "vfma.f32 s2, s7, s27",
                    "vfma.f32 s3, s7, s31",
                    "vstmia {cur}, {{s0, s1, s2, s3}}",
                    "add {cur}, {cur}, #32",
                    "subs {cnt}, {cnt}, #1",
                    "bne 2b",
                    act = inout(reg) act_ptr,
                    cur = inout(reg) cur_ptr,
                    rw = inout(reg) rw_ptr,
                    rb = in(reg) rb_ptr,
                    cnt = inout(reg) cnt,
                    out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                    out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                    out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                    out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                    out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                    out("s24") _, out("s25") _, out("s26") _, out("s27") _,
                    out("s28") _, out("s29") _, out("s30") _, out("s31") _,
                    options(nostack),
                );
            }
            let _ = (act_ptr, cur_ptr, rw_ptr, cnt);
        }

        // Pass 2: `ic = 4..8` + clamp `[-16.0, 16.0]`
        {
            let mut act_ptr = unsafe { act.as_ptr().cast::<f32>().add(4) };
            let mut cur_ptr = unsafe { cur.as_mut_ptr().cast::<f32>().add(oc_base) };
            let mut rw_ptr = rw[oc_base][4..].as_ptr();
            let mut cnt = n;
            let neg_lim = -16.0f32;
            let pos_lim = 16.0f32;
            // Safety: `n <= min(act.len(), cur.len())`; `oc_base <= 4`; row stride `32 B`.
            unsafe {
                core::arch::asm!(
                    "vldmia {rw}, {{s16, s17, s18, s19}}",
                    "add {rw}, {rw}, #32",
                    "vldmia {rw}, {{s20, s21, s22, s23}}",
                    "add {rw}, {rw}, #32",
                    "vldmia {rw}, {{s24, s25, s26, s27}}",
                    "add {rw}, {rw}, #32",
                    "vldmia {rw}, {{s28, s29, s30, s31}}",
                    "2:",
                    "vldmia {cur}, {{s0, s1, s2, s3}}",
                    "vldmia {act}, {{s4, s5, s6, s7}}",
                    "add {act}, {act}, #32",
                    "vfma.f32 s0, s4, s16",
                    "vfma.f32 s1, s4, s20",
                    "vfma.f32 s2, s4, s24",
                    "vfma.f32 s3, s4, s28",
                    "vfma.f32 s0, s5, s17",
                    "vfma.f32 s1, s5, s21",
                    "vfma.f32 s2, s5, s25",
                    "vfma.f32 s3, s5, s29",
                    "vfma.f32 s0, s6, s18",
                    "vfma.f32 s1, s6, s22",
                    "vfma.f32 s2, s6, s26",
                    "vfma.f32 s3, s6, s30",
                    "vfma.f32 s0, s7, s19",
                    "vfma.f32 s1, s7, s23",
                    "vfma.f32 s2, s7, s27",
                    "vfma.f32 s3, s7, s31",
                    "vmaxnm.f32 s0, s0, s12",
                    "vmaxnm.f32 s1, s1, s12",
                    "vmaxnm.f32 s2, s2, s12",
                    "vmaxnm.f32 s3, s3, s12",
                    "vminnm.f32 s0, s0, s13",
                    "vminnm.f32 s1, s1, s13",
                    "vminnm.f32 s2, s2, s13",
                    "vminnm.f32 s3, s3, s13",
                    "vstmia {cur}, {{s0, s1, s2, s3}}",
                    "add {cur}, {cur}, #32",
                    "subs {cnt}, {cnt}, #1",
                    "bne 2b",
                    act = inout(reg) act_ptr,
                    cur = inout(reg) cur_ptr,
                    rw = inout(reg) rw_ptr,
                    cnt = inout(reg) cnt,
                    in("s12") neg_lim,
                    in("s13") pos_lim,
                    out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                    out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                    out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                    out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                    out("s24") _, out("s25") _, out("s26") _, out("s27") _,
                    out("s28") _, out("s29") _, out("s30") _, out("s31") _,
                    options(nostack),
                );
            }
            let _ = (act_ptr, cur_ptr, rw_ptr, cnt);
        }
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for s in 0..n {
            let a = &act[s];
            for k in 0..4 {
                let oc = oc_base + k;
                let mut sum = cur[s][oc] + rb[oc];
                for ic in 0..8 {
                    sum += a[ic] * rw[oc][ic];
                }
                cur[s][oc] = sum.clamp(-16.0, 16.0);
            }
        }
    }
}

/// Evaluates an entire A2-Lite WaveNet layer (`K` dilated conv taps + bias + input mixin +
/// branchless LeakyReLU + skip head accumulation) across `n_quads` 4-frame tiles (`nf >= n_quads * 4`).
///
/// Evaluates one 6-frame tile (`f_offset..f_offset+6`) of an A2-Lite Conv1d + Mixin +
/// LeakyReLU(0.01) + Head-Sum stage using register-tiled `[frame][ch]` layout (`tone-3000/nam-a2-engine`).
/// On Cortex-M7F (`target_arch = "arm"`), keeps all 18 frame/channel accumulators in `s0..s17`
/// with zero register transpose moves and issues `pld` prefetch per tap.
#[allow(clippy::too_many_arguments)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn a2lite_conv_lrelu_head_tile6(
    w_conv: &[f32],
    cb: &[f32; 3],
    mx: &[f32; 3],
    rb: &[f32],
    tap_byte_offs: &[u32],
    cond: &[f32],
    head: &mut [f32],
    act_out: &mut [f32; 18],
    f_offset: usize,
) {
    let n_taps = tap_byte_offs.len();
    if n_taps == 0
        || w_conv.len() < n_taps * 9
        || cond.len() < f_offset + 6
        || head.len() < (f_offset + 6) * 3
    {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        #[repr(C)]
        struct ConvTile6Args {
            tap: *const u32,
            foff_rb: u32,
            n_taps: u32,
            w: *const f32,
            cb: *const f32,
            cond: *const f32,
            mx: *const f32,
            act: *mut f32,
            head: *mut f32,
            slope: f32,
        }
        let args = ConvTile6Args {
            tap: tap_byte_offs.as_ptr(),
            foff_rb: (rb.as_ptr() as u32).wrapping_add((f_offset * 12) as u32),
            n_taps: n_taps as u32,
            w: w_conv.as_ptr(),
            cb: cb.as_ptr(),
            cond: unsafe { cond.as_ptr().add(f_offset) },
            mx: mx.as_ptr(),
            act: act_out.as_mut_ptr(),
            head: unsafe { head.as_mut_ptr().add(f_offset * 3) },
            slope: 0.01f32,
        };
        // Safety: sizes verified above; `tap_byte_offs` keeps `[foff_rb + tap_off .. +72)` inside `rb`.
        unsafe {
            core::arch::asm!(
                "ldr {rt}, [{a}, #0]",
                "ldr {rw}, [{a}, #12]",
                "ldr {rk}, [{a}, #16]",
                "vldr d0, [{rk}, #0]",
                "vldr s2, [{rk}, #8]",
                "vldr s3, [{rk}, #0]",
                "vldr d2, [{rk}, #4]",
                "vldr d3, [{rk}, #0]",
                "vldr s8, [{rk}, #8]",
                "vldr s9, [{rk}, #0]",
                "vldr d5, [{rk}, #4]",
                "vldr d6, [{rk}, #0]",
                "vldr s14, [{rk}, #8]",
                "vldr s15, [{rk}, #0]",
                "vldr d8, [{rk}, #4]",
                "ldr {rk}, [{a}, #8]",
                "ldr {rtmp}, [{a}, #4]",
                "1:",
                "ldr {rx}, [{rt}], #4",
                "add {rx}, {rx}, {rtmp}",
                "pld [{rx}, #72]",
                "vldr s18, [{rx}, #0]",
                "vldr s19, [{rx}, #12]",
                "vldr s20, [{rx}, #24]",
                "vldr s21, [{rx}, #36]",
                "vldr s22, [{rx}, #48]",
                "vldr s23, [{rx}, #60]",
                "vldr d12, [{rw}, #0]",
                "vldr s26, [{rw}, #8]",
                "vfma.f32 s0, s24, s18",
                "vfma.f32 s3, s24, s19",
                "vfma.f32 s6, s24, s20",
                "vfma.f32 s9, s24, s21",
                "vfma.f32 s12, s24, s22",
                "vfma.f32 s15, s24, s23",
                "vfma.f32 s1, s25, s18",
                "vfma.f32 s4, s25, s19",
                "vfma.f32 s7, s25, s20",
                "vfma.f32 s10, s25, s21",
                "vfma.f32 s13, s25, s22",
                "vfma.f32 s16, s25, s23",
                "vfma.f32 s2, s26, s18",
                "vfma.f32 s5, s26, s19",
                "vfma.f32 s8, s26, s20",
                "vfma.f32 s11, s26, s21",
                "vfma.f32 s14, s26, s22",
                "vfma.f32 s17, s26, s23",
                "vldr s18, [{rx}, #4]",
                "vldr s19, [{rx}, #16]",
                "vldr s20, [{rx}, #28]",
                "vldr s21, [{rx}, #40]",
                "vldr s22, [{rx}, #52]",
                "vldr s23, [{rx}, #64]",
                "vldr d12, [{rw}, #12]",
                "vldr s26, [{rw}, #20]",
                "vfma.f32 s0, s24, s18",
                "vfma.f32 s3, s24, s19",
                "vfma.f32 s6, s24, s20",
                "vfma.f32 s9, s24, s21",
                "vfma.f32 s12, s24, s22",
                "vfma.f32 s15, s24, s23",
                "vfma.f32 s1, s25, s18",
                "vfma.f32 s4, s25, s19",
                "vfma.f32 s7, s25, s20",
                "vfma.f32 s10, s25, s21",
                "vfma.f32 s13, s25, s22",
                "vfma.f32 s16, s25, s23",
                "vfma.f32 s2, s26, s18",
                "vfma.f32 s5, s26, s19",
                "vfma.f32 s8, s26, s20",
                "vfma.f32 s11, s26, s21",
                "vfma.f32 s14, s26, s22",
                "vfma.f32 s17, s26, s23",
                "vldr s18, [{rx}, #8]",
                "vldr s19, [{rx}, #20]",
                "vldr s20, [{rx}, #32]",
                "vldr s21, [{rx}, #44]",
                "vldr s22, [{rx}, #56]",
                "vldr s23, [{rx}, #68]",
                "vldr d12, [{rw}, #24]",
                "vldr s26, [{rw}, #32]",
                "vfma.f32 s0, s24, s18",
                "vfma.f32 s3, s24, s19",
                "vfma.f32 s6, s24, s20",
                "vfma.f32 s9, s24, s21",
                "vfma.f32 s12, s24, s22",
                "vfma.f32 s15, s24, s23",
                "vfma.f32 s1, s25, s18",
                "vfma.f32 s4, s25, s19",
                "vfma.f32 s7, s25, s20",
                "vfma.f32 s10, s25, s21",
                "vfma.f32 s13, s25, s22",
                "vfma.f32 s16, s25, s23",
                "vfma.f32 s2, s26, s18",
                "vfma.f32 s5, s26, s19",
                "vfma.f32 s8, s26, s20",
                "vfma.f32 s11, s26, s21",
                "vfma.f32 s14, s26, s22",
                "vfma.f32 s17, s26, s23",
                "add {rw}, {rw}, #36",
                "subs {rk}, {rk}, #1",
                "bne 1b",
                // Mixin across 6 frames
                "ldr {rx}, [{a}, #20]",
                "ldr {rw}, [{a}, #24]",
                "vldr s21, [{rx}, #0]",
                "vldr d11, [{rx}, #4]",
                "vldr d12, [{rx}, #12]",
                "vldr s26, [{rx}, #20]",
                "vldr d9, [{rw}, #0]",
                "vldr s20, [{rw}, #8]",
                "vfma.f32 s0, s18, s21",
                "vfma.f32 s3, s18, s22",
                "vfma.f32 s6, s18, s23",
                "vfma.f32 s9, s18, s24",
                "vfma.f32 s12, s18, s25",
                "vfma.f32 s15, s18, s26",
                "vfma.f32 s1, s19, s21",
                "vfma.f32 s4, s19, s22",
                "vfma.f32 s7, s19, s23",
                "vfma.f32 s10, s19, s24",
                "vfma.f32 s13, s19, s25",
                "vfma.f32 s16, s19, s26",
                "vfma.f32 s2, s20, s21",
                "vfma.f32 s5, s20, s22",
                "vfma.f32 s8, s20, s23",
                "vfma.f32 s11, s20, s24",
                "vfma.f32 s14, s20, s25",
                "vfma.f32 s17, s20, s26",
                // Branchless LeakyReLU (slope = 0.01f32)
                "vldr s18, [{a}, #36]",
                "vmul.f32 s19, s0, s18",
                "vmul.f32 s20, s1, s18",
                "vmul.f32 s21, s2, s18",
                "vmul.f32 s22, s3, s18",
                "vmul.f32 s23, s4, s18",
                "vmul.f32 s24, s5, s18",
                "vmul.f32 s25, s6, s18",
                "vmul.f32 s26, s7, s18",
                "vmul.f32 s27, s8, s18",
                "vmul.f32 s28, s9, s18",
                "vmul.f32 s29, s10, s18",
                "vmul.f32 s30, s11, s18",
                "vmul.f32 s31, s12, s18",
                "vmaxnm.f32 s0, s0, s19",
                "vmaxnm.f32 s1, s1, s20",
                "vmaxnm.f32 s2, s2, s21",
                "vmaxnm.f32 s3, s3, s22",
                "vmaxnm.f32 s4, s4, s23",
                "vmaxnm.f32 s5, s5, s24",
                "vmaxnm.f32 s6, s6, s25",
                "vmaxnm.f32 s7, s7, s26",
                "vmaxnm.f32 s8, s8, s27",
                "vmaxnm.f32 s9, s9, s28",
                "vmaxnm.f32 s10, s10, s29",
                "vmaxnm.f32 s11, s11, s30",
                "vmaxnm.f32 s12, s12, s31",
                "vmul.f32 s19, s13, s18",
                "vmul.f32 s20, s14, s18",
                "vmul.f32 s21, s15, s18",
                "vmul.f32 s22, s16, s18",
                "vmul.f32 s23, s17, s18",
                "vmaxnm.f32 s13, s13, s19",
                "vmaxnm.f32 s14, s14, s20",
                "vmaxnm.f32 s15, s15, s21",
                "vmaxnm.f32 s16, s16, s22",
                "vmaxnm.f32 s17, s17, s23",
                // Store 18 activations + accumulate into head[0..18]
                "ldr {rx}, [{a}, #28]",
                "vstr d0, [{rx}, #0]",
                "vstr d1, [{rx}, #8]",
                "vstr d2, [{rx}, #16]",
                "vstr d3, [{rx}, #24]",
                "vstr d4, [{rx}, #32]",
                "vstr d5, [{rx}, #40]",
                "vstr d6, [{rx}, #48]",
                "vstr d7, [{rx}, #56]",
                "vstr d8, [{rx}, #64]",
                "ldr {rw}, [{a}, #32]",
                "vldr d9, [{rw}, #0]",
                "vldr d10, [{rw}, #8]",
                "vldr d11, [{rw}, #16]",
                "vldr d12, [{rw}, #24]",
                "vldr d13, [{rw}, #32]",
                "vldr d14, [{rw}, #40]",
                "vldr d15, [{rw}, #48]",
                "vadd.f32 s18, s18, s0",
                "vadd.f32 s19, s19, s1",
                "vadd.f32 s20, s20, s2",
                "vadd.f32 s21, s21, s3",
                "vadd.f32 s22, s22, s4",
                "vadd.f32 s23, s23, s5",
                "vadd.f32 s24, s24, s6",
                "vadd.f32 s25, s25, s7",
                "vadd.f32 s26, s26, s8",
                "vadd.f32 s27, s27, s9",
                "vadd.f32 s28, s28, s10",
                "vadd.f32 s29, s29, s11",
                "vadd.f32 s30, s30, s12",
                "vadd.f32 s31, s31, s13",
                "vstr d9, [{rw}, #0]",
                "vstr d10, [{rw}, #8]",
                "vstr d11, [{rw}, #16]",
                "vstr d12, [{rw}, #24]",
                "vstr d13, [{rw}, #32]",
                "vstr d14, [{rw}, #40]",
                "vstr d15, [{rw}, #48]",
                "vldr d9, [{rw}, #56]",
                "vldr d10, [{rw}, #64]",
                "vadd.f32 s18, s18, s14",
                "vadd.f32 s19, s19, s15",
                "vadd.f32 s20, s20, s16",
                "vadd.f32 s21, s21, s17",
                "vstr d9, [{rw}, #56]",
                "vstr d10, [{rw}, #64]",
                a = in(reg) &args,
                rt = out(reg) _,
                rx = out(reg) _,
                rw = out(reg) _,
                rk = out(reg) _,
                rtmp = out(reg) _,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                out("s24") _, out("s25") _, out("s26") _, out("s27") _,
                out("s28") _, out("s29") _, out("s30") _, out("s31") _,
                options(nostack),
            );
        }
    }

    #[cfg(not(target_arch = "arm"))]
    {
        let mut a = [0.0f32; 18];
        for t in 0..6 {
            let b = t * 3;
            a[b] = cb[0];
            a[b + 1] = cb[1];
            a[b + 2] = cb[2];
        }
        let mut wk = 0usize;
        for &boff in tap_byte_offs {
            let base = (boff as usize) / 4 + f_offset * 3;
            let xk = &rb[base..base + 18];
            for ic in 0..3 {
                let w0 = w_conv[wk];
                let w1 = w_conv[wk + 1];
                let w2 = w_conv[wk + 2];
                for t in 0..6 {
                    let x = xk[t * 3 + ic];
                    let b = t * 3;
                    a[b] = fma_f32(w0, x, a[b]);
                    a[b + 1] = fma_f32(w1, x, a[b + 1]);
                    a[b + 2] = fma_f32(w2, x, a[b + 2]);
                }
                wk += 3;
            }
        }
        for t in 0..6 {
            let cf = cond[f_offset + t];
            let b = t * 3;
            let h_off = (f_offset + t) * 3;
            for oc in 0..3 {
                let z = fma_f32(mx[oc], cf, a[b + oc]);
                let act = z.max(0.01 * z);
                act_out[b + oc] = act;
                head[h_off + oc] += act;
            }
        }
    }
}

/// Evaluates a 6-frame A2-Lite 3x3 residual projection + skip add directly to `out[..18]`
/// and optionally writes the mirror ring copy (`mirror_out[..18]`) straight from registers.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn a2lite_res3x3_tile6(
    xin: &[f32],
    act: &[f32; 18],
    lw: &[f32; 9],
    lb: &[f32; 3],
    out: &mut [f32],
    mirror_out: Option<&mut [f32]>,
) {
    if xin.len() < 18 || out.len() < 18 || mirror_out.as_ref().is_some_and(|m| m.len() < 18) {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        #[repr(C)]
        struct ResTile6Args {
            act: *const f32,
            lw: *const f32,
            lb: *const f32,
            xin: *const f32,
            o: *mut f32,
            om: *mut f32,
        }
        let o_ptr = out.as_mut_ptr();
        let om_ptr = match mirror_out {
            Some(m) => m.as_mut_ptr(),
            None => o_ptr,
        };
        let args = ResTile6Args {
            act: act.as_ptr(),
            lw: lw.as_ptr(),
            lb: lb.as_ptr(),
            xin: xin.as_ptr(),
            o: o_ptr,
            om: om_ptr,
        };
        // Safety: slices >= 18 floats verified above.
        unsafe {
            core::arch::asm!(
                "ldr {rx}, [{a}, #0]",
                "ldr {rw}, [{a}, #4]",
                "ldr {rt}, [{a}, #8]",
                "ldr {rk}, [{a}, #12]",
                "vldr d0, [{rt}, #0]",
                "vldr s2, [{rt}, #8]",
                "vldr s3, [{rt}, #0]",
                "vldr d2, [{rt}, #4]",
                "vldr d3, [{rt}, #0]",
                "vldr s8, [{rt}, #8]",
                "vldr s9, [{rt}, #0]",
                "vldr d5, [{rt}, #4]",
                "vldr d6, [{rt}, #0]",
                "vldr s14, [{rt}, #8]",
                "vldr s15, [{rt}, #0]",
                "vldr d8, [{rt}, #4]",
                "vldr s18, [{rx}, #0]",
                "vldr s19, [{rx}, #12]",
                "vldr s20, [{rx}, #24]",
                "vldr s21, [{rx}, #36]",
                "vldr s22, [{rx}, #48]",
                "vldr s23, [{rx}, #60]",
                "vldr d12, [{rw}, #0]",
                "vldr s26, [{rw}, #8]",
                "vfma.f32 s0, s24, s18",
                "vfma.f32 s3, s24, s19",
                "vfma.f32 s6, s24, s20",
                "vfma.f32 s9, s24, s21",
                "vfma.f32 s12, s24, s22",
                "vfma.f32 s15, s24, s23",
                "vfma.f32 s1, s25, s18",
                "vfma.f32 s4, s25, s19",
                "vfma.f32 s7, s25, s20",
                "vfma.f32 s10, s25, s21",
                "vfma.f32 s13, s25, s22",
                "vfma.f32 s16, s25, s23",
                "vfma.f32 s2, s26, s18",
                "vfma.f32 s5, s26, s19",
                "vfma.f32 s8, s26, s20",
                "vfma.f32 s11, s26, s21",
                "vfma.f32 s14, s26, s22",
                "vfma.f32 s17, s26, s23",
                "vldr s18, [{rx}, #4]",
                "vldr s19, [{rx}, #16]",
                "vldr s20, [{rx}, #28]",
                "vldr s21, [{rx}, #40]",
                "vldr s22, [{rx}, #52]",
                "vldr s23, [{rx}, #64]",
                "vldr d12, [{rw}, #12]",
                "vldr s26, [{rw}, #20]",
                "vfma.f32 s0, s24, s18",
                "vfma.f32 s3, s24, s19",
                "vfma.f32 s6, s24, s20",
                "vfma.f32 s9, s24, s21",
                "vfma.f32 s12, s24, s22",
                "vfma.f32 s15, s24, s23",
                "vfma.f32 s1, s25, s18",
                "vfma.f32 s4, s25, s19",
                "vfma.f32 s7, s25, s20",
                "vfma.f32 s10, s25, s21",
                "vfma.f32 s13, s25, s22",
                "vfma.f32 s16, s25, s23",
                "vfma.f32 s2, s26, s18",
                "vfma.f32 s5, s26, s19",
                "vfma.f32 s8, s26, s20",
                "vfma.f32 s11, s26, s21",
                "vfma.f32 s14, s26, s22",
                "vfma.f32 s17, s26, s23",
                "vldr s18, [{rx}, #8]",
                "vldr s19, [{rx}, #20]",
                "vldr s20, [{rx}, #32]",
                "vldr s21, [{rx}, #44]",
                "vldr s22, [{rx}, #56]",
                "vldr s23, [{rx}, #68]",
                "vldr d12, [{rw}, #24]",
                "vldr s26, [{rw}, #32]",
                "vfma.f32 s0, s24, s18",
                "vfma.f32 s3, s24, s19",
                "vfma.f32 s6, s24, s20",
                "vfma.f32 s9, s24, s21",
                "vfma.f32 s12, s24, s22",
                "vfma.f32 s15, s24, s23",
                "vfma.f32 s1, s25, s18",
                "vfma.f32 s4, s25, s19",
                "vfma.f32 s7, s25, s20",
                "vfma.f32 s10, s25, s21",
                "vfma.f32 s13, s25, s22",
                "vfma.f32 s16, s25, s23",
                "vfma.f32 s2, s26, s18",
                "vfma.f32 s5, s26, s19",
                "vfma.f32 s8, s26, s20",
                "vfma.f32 s11, s26, s21",
                "vfma.f32 s14, s26, s22",
                "vfma.f32 s17, s26, s23",
                "vldr d9, [{rk}, #0]",
                "vldr d10, [{rk}, #8]",
                "vldr d11, [{rk}, #16]",
                "vldr d12, [{rk}, #24]",
                "vldr d13, [{rk}, #32]",
                "vldr d14, [{rk}, #40]",
                "vldr d15, [{rk}, #48]",
                "vadd.f32 s0, s0, s18",
                "vadd.f32 s1, s1, s19",
                "vadd.f32 s2, s2, s20",
                "vadd.f32 s3, s3, s21",
                "vadd.f32 s4, s4, s22",
                "vadd.f32 s5, s5, s23",
                "vadd.f32 s6, s6, s24",
                "vadd.f32 s7, s7, s25",
                "vadd.f32 s8, s8, s26",
                "vadd.f32 s9, s9, s27",
                "vadd.f32 s10, s10, s28",
                "vadd.f32 s11, s11, s29",
                "vadd.f32 s12, s12, s30",
                "vadd.f32 s13, s13, s31",
                "vldr d9, [{rk}, #56]",
                "vldr d10, [{rk}, #64]",
                "vadd.f32 s14, s14, s18",
                "vadd.f32 s15, s15, s19",
                "vadd.f32 s16, s16, s20",
                "vadd.f32 s17, s17, s21",
                "ldr {rtmp}, [{a}, #16]",
                "vstr d0, [{rtmp}, #0]",
                "vstr d1, [{rtmp}, #8]",
                "vstr d2, [{rtmp}, #16]",
                "vstr d3, [{rtmp}, #24]",
                "vstr d4, [{rtmp}, #32]",
                "vstr d5, [{rtmp}, #40]",
                "vstr d6, [{rtmp}, #48]",
                "vstr d7, [{rtmp}, #56]",
                "vstr d8, [{rtmp}, #64]",
                "ldr {rt}, [{a}, #20]",
                "cmp {rt}, {rtmp}",
                "beq 2f",
                "vstr d0, [{rt}, #0]",
                "vstr d1, [{rt}, #8]",
                "vstr d2, [{rt}, #16]",
                "vstr d3, [{rt}, #24]",
                "vstr d4, [{rt}, #32]",
                "vstr d5, [{rt}, #40]",
                "vstr d6, [{rt}, #48]",
                "vstr d7, [{rt}, #56]",
                "vstr d8, [{rt}, #64]",
                "2:",
                a = in(reg) &args,
                rt = out(reg) _,
                rx = out(reg) _,
                rw = out(reg) _,
                rk = out(reg) _,
                rtmp = out(reg) _,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                out("s24") _, out("s25") _, out("s26") _, out("s27") _,
                out("s28") _, out("s29") _, out("s30") _, out("s31") _,
                options(nostack),
            );
        }
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for t in 0..6 {
            let b = t * 3;
            let a0 = act[b];
            let a1 = act[b + 1];
            let a2 = act[b + 2];
            out[b] = fma_f32(lw[0], a0, fma_f32(lw[3], a1, fma_f32(lw[6], a2, xin[b] + lb[0])));
            out[b + 1] = fma_f32(lw[1], a0, fma_f32(lw[4], a1, fma_f32(lw[7], a2, xin[b + 1] + lb[1])));
            out[b + 2] = fma_f32(lw[2], a0, fma_f32(lw[5], a1, fma_f32(lw[8], a2, xin[b + 2] + lb[2])));
        }
        if let Some(m) = mirror_out {
            m[..18].copy_from_slice(&out[..18]);
        }
    }
}

/// Multi-tile full-block A2-Lite Conv1d + Mixin + LeakyReLU(0.01) + Head-Sum kernel.
/// Processes `n_tiles` contiguous 8-frame tiles (`nf = n_tiles * 8`; `64 -> 8` tiles, zero tail).
/// Outer tile loop runs inside ARMv7E-M ASM to cut `vpush/vpop {d8..d15}` by ~10x, with
/// interleaved next-`ic` `vldr` loads between `vfma.f32` instructions for Cortex-M7F dual-issue.
#[allow(clippy::too_many_arguments)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn a2lite_conv_lrelu_head_tiles8(
    w_conv: &[f32],
    cb: &[f32; 3],
    mx: &[f32; 3],
    rb: &[f32],
    tap_byte_offs: &[u32],
    cond: &[f32],
    head: &mut [f32],
    act_out: &mut [f32],
    n_tiles: usize,
) {
    let n_taps = tap_byte_offs.len();
    let nf = n_tiles * 8;
    if n_tiles == 0
        || n_taps == 0
        || w_conv.len() < n_taps * 9
        || cond.len() < nf
        || head.len() < nf * 3
        || act_out.len() < nf * 3
    {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        #[repr(C)]
        struct ConvTiles8Args {
            tap: *const u32,
            foff_rb: u32,
            n_taps: u32,
            w: *const f32,
            cb: *const f32,
            cond: *const f32,
            mx: *const f32,
            act: *mut f32,
            head: *mut f32,
            slope: f32,
            tile_cnt: u32,
        }
        let mut args = ConvTiles8Args {
            tap: tap_byte_offs.as_ptr(),
            foff_rb: rb.as_ptr() as u32,
            n_taps: n_taps as u32,
            w: w_conv.as_ptr(),
            cb: cb.as_ptr(),
            cond: cond.as_ptr(),
            mx: mx.as_ptr(),
            act: act_out.as_mut_ptr(),
            head: head.as_mut_ptr(),
            slope: 0.01f32,
            tile_cnt: n_tiles as u32,
        };
        // Safety: sizes verified above; `tap_byte_offs` keeps `[foff_rb + tap_off .. +96)` inside `rb`.
        unsafe {
            core::arch::asm!(
                "0:",
                "ldr {rk}, [{a}, #16]",
                "vldr d0, [{rk}, #0]",
                "vldr s2, [{rk}, #8]",
                "vldr s3, [{rk}, #0]",
                "vldr d2, [{rk}, #4]",
                "vldr d3, [{rk}, #0]",
                "vldr s8, [{rk}, #8]",
                "vldr s9, [{rk}, #0]",
                "vldr d5, [{rk}, #4]",
                "vldr d6, [{rk}, #0]",
                "vldr s14, [{rk}, #8]",
                "vldr s15, [{rk}, #0]",
                "vldr d8, [{rk}, #4]",
                "vldr d9, [{rk}, #0]",
                "vldr s20, [{rk}, #8]",
                "vldr s21, [{rk}, #0]",
                "vldr d11, [{rk}, #4]",
                "ldr {rt}, [{a}, #0]",
                "ldr {rw}, [{a}, #12]",
                "ldr {rk}, [{a}, #8]",
                "ldr {rtmp}, [{a}, #4]",
                "1:",
                "ldr {rx}, [{rt}], #4",
                "add {rx}, {rx}, {rtmp}",
                "pld [{rx}, #96]",
                // ic = 0 (channel byte offset 0)
                "vldr d12, [{rw}, #0]",
                "vldr s26, [{rw}, #8]",
                "vldr s27, [{rx}, #0]",
                "vldr s28, [{rx}, #12]",
                "vldr s29, [{rx}, #24]",
                "vldr s30, [{rx}, #36]",
                "vldr s31, [{rx}, #48]",
                "vfma.f32 s0, s24, s27",
                "vfma.f32 s3, s24, s28",
                "vfma.f32 s6, s24, s29",
                "vfma.f32 s9, s24, s30",
                "vfma.f32 s1, s25, s27",
                "vfma.f32 s4, s25, s28",
                "vfma.f32 s7, s25, s29",
                "vfma.f32 s10, s25, s30",
                "vfma.f32 s2, s26, s27",
                "vldr s27, [{rx}, #60]",
                "vfma.f32 s5, s26, s28",
                "vldr s28, [{rx}, #72]",
                "vfma.f32 s8, s26, s29",
                "vldr s29, [{rx}, #84]",
                "vfma.f32 s11, s26, s30",
                "vldr s30, [{rx}, #40]",
                "vfma.f32 s12, s24, s31",
                "vfma.f32 s15, s24, s27",
                "vfma.f32 s18, s24, s28",
                "vfma.f32 s21, s24, s29",
                "vfma.f32 s13, s25, s31",
                "vfma.f32 s16, s25, s27",
                "vfma.f32 s19, s25, s28",
                "vfma.f32 s22, s25, s29",
                "vfma.f32 s14, s26, s31",
                "vldr s31, [{rx}, #52]",
                "vfma.f32 s17, s26, s27",
                "vldr s27, [{rx}, #4]",
                "vfma.f32 s20, s26, s28",
                "vldr s28, [{rx}, #16]",
                "vfma.f32 s23, s26, s29",
                "vldr s29, [{rx}, #28]",
                // ic = 1 (channel byte offset 4; f0..f4 already in s27..s31)
                "vldr d12, [{rw}, #12]",
                "vldr s26, [{rw}, #20]",
                "vfma.f32 s0, s24, s27",
                "vfma.f32 s3, s24, s28",
                "vfma.f32 s6, s24, s29",
                "vfma.f32 s9, s24, s30",
                "vfma.f32 s1, s25, s27",
                "vfma.f32 s4, s25, s28",
                "vfma.f32 s7, s25, s29",
                "vfma.f32 s10, s25, s30",
                "vfma.f32 s2, s26, s27",
                "vldr s27, [{rx}, #64]",
                "vfma.f32 s5, s26, s28",
                "vldr s28, [{rx}, #76]",
                "vfma.f32 s8, s26, s29",
                "vldr s29, [{rx}, #88]",
                "vfma.f32 s11, s26, s30",
                "vldr s30, [{rx}, #44]",
                "vfma.f32 s12, s24, s31",
                "vfma.f32 s15, s24, s27",
                "vfma.f32 s18, s24, s28",
                "vfma.f32 s21, s24, s29",
                "vfma.f32 s13, s25, s31",
                "vfma.f32 s16, s25, s27",
                "vfma.f32 s19, s25, s28",
                "vfma.f32 s22, s25, s29",
                "vfma.f32 s14, s26, s31",
                "vldr s31, [{rx}, #56]",
                "vfma.f32 s17, s26, s27",
                "vldr s27, [{rx}, #8]",
                "vfma.f32 s20, s26, s28",
                "vldr s28, [{rx}, #20]",
                "vfma.f32 s23, s26, s29",
                "vldr s29, [{rx}, #32]",
                // ic = 2 (channel byte offset 8; f0..f4 already in s27..s31)
                "vldr d12, [{rw}, #24]",
                "vldr s26, [{rw}, #32]",
                "vfma.f32 s0, s24, s27",
                "vfma.f32 s3, s24, s28",
                "vfma.f32 s6, s24, s29",
                "vfma.f32 s9, s24, s30",
                "vfma.f32 s1, s25, s27",
                "vfma.f32 s4, s25, s28",
                "vfma.f32 s7, s25, s29",
                "vfma.f32 s10, s25, s30",
                "vfma.f32 s2, s26, s27",
                "vldr s27, [{rx}, #68]",
                "vfma.f32 s5, s26, s28",
                "vldr s28, [{rx}, #80]",
                "vfma.f32 s8, s26, s29",
                "vldr s29, [{rx}, #92]",
                "vfma.f32 s11, s26, s30",
                "vfma.f32 s12, s24, s31",
                "vfma.f32 s15, s24, s27",
                "vfma.f32 s18, s24, s28",
                "vfma.f32 s21, s24, s29",
                "vfma.f32 s13, s25, s31",
                "vfma.f32 s16, s25, s27",
                "vfma.f32 s19, s25, s28",
                "vfma.f32 s22, s25, s29",
                "vfma.f32 s14, s26, s31",
                "vfma.f32 s17, s26, s27",
                "vfma.f32 s20, s26, s28",
                "vfma.f32 s23, s26, s29",
                "add {rw}, {rw}, #36",
                "subs {rk}, {rk}, #1",
                "bne 1b",
                // Mixin across 8 frames
                "ldr {rx}, [{a}, #20]",
                "ldr {rw}, [{a}, #24]",
                "vldr d12, [{rw}, #0]",
                "vldr s26, [{rw}, #8]",
                "vldr s27, [{rx}, #0]",
                "vldr d14, [{rx}, #4]",
                "vldr d15, [{rx}, #12]",
                "vfma.f32 s0, s24, s27",
                "vfma.f32 s1, s25, s27",
                "vfma.f32 s2, s26, s27",
                "vldr s27, [{rx}, #20]",
                "vfma.f32 s3, s24, s28",
                "vfma.f32 s4, s25, s28",
                "vfma.f32 s5, s26, s28",
                "vldr s28, [{rx}, #24]",
                "vfma.f32 s6, s24, s29",
                "vfma.f32 s7, s25, s29",
                "vfma.f32 s8, s26, s29",
                "vldr s29, [{rx}, #28]",
                "vfma.f32 s9, s24, s30",
                "vfma.f32 s10, s25, s30",
                "vfma.f32 s11, s26, s30",
                "vfma.f32 s12, s24, s31",
                "vfma.f32 s13, s25, s31",
                "vfma.f32 s14, s26, s31",
                "vfma.f32 s15, s24, s27",
                "vfma.f32 s16, s25, s27",
                "vfma.f32 s17, s26, s27",
                "vfma.f32 s18, s24, s28",
                "vfma.f32 s19, s25, s28",
                "vfma.f32 s20, s26, s28",
                "vfma.f32 s21, s24, s29",
                "vfma.f32 s22, s25, s29",
                "vfma.f32 s23, s26, s29",
                // Branchless LeakyReLU (slope = 0.01f32) in 4 batches of 6
                "vldr s24, [{a}, #36]",
                "vmul.f32 s25, s0, s24",
                "vmul.f32 s26, s1, s24",
                "vmul.f32 s27, s2, s24",
                "vmul.f32 s28, s3, s24",
                "vmul.f32 s29, s4, s24",
                "vmul.f32 s30, s5, s24",
                "vmaxnm.f32 s0, s0, s25",
                "vmaxnm.f32 s1, s1, s26",
                "vmaxnm.f32 s2, s2, s27",
                "vmaxnm.f32 s3, s3, s28",
                "vmaxnm.f32 s4, s4, s29",
                "vmaxnm.f32 s5, s5, s30",
                "vmul.f32 s25, s6, s24",
                "vmul.f32 s26, s7, s24",
                "vmul.f32 s27, s8, s24",
                "vmul.f32 s28, s9, s24",
                "vmul.f32 s29, s10, s24",
                "vmul.f32 s30, s11, s24",
                "vmaxnm.f32 s6, s6, s25",
                "vmaxnm.f32 s7, s7, s26",
                "vmaxnm.f32 s8, s8, s27",
                "vmaxnm.f32 s9, s9, s28",
                "vmaxnm.f32 s10, s10, s29",
                "vmaxnm.f32 s11, s11, s30",
                "vmul.f32 s25, s12, s24",
                "vmul.f32 s26, s13, s24",
                "vmul.f32 s27, s14, s24",
                "vmul.f32 s28, s15, s24",
                "vmul.f32 s29, s16, s24",
                "vmul.f32 s30, s17, s24",
                "vmaxnm.f32 s12, s12, s25",
                "vmaxnm.f32 s13, s13, s26",
                "vmaxnm.f32 s14, s14, s27",
                "vmaxnm.f32 s15, s15, s28",
                "vmaxnm.f32 s16, s16, s29",
                "vmaxnm.f32 s17, s17, s30",
                "vmul.f32 s25, s18, s24",
                "vmul.f32 s26, s19, s24",
                "vmul.f32 s27, s20, s24",
                "vmul.f32 s28, s21, s24",
                "vmul.f32 s29, s22, s24",
                "vmul.f32 s30, s23, s24",
                "vmaxnm.f32 s18, s18, s25",
                "vmaxnm.f32 s19, s19, s26",
                "vmaxnm.f32 s20, s20, s27",
                "vmaxnm.f32 s21, s21, s28",
                "vmaxnm.f32 s22, s22, s29",
                "vmaxnm.f32 s23, s23, s30",
                // Store 24 activations & advance args.act
                "ldr {rx}, [{a}, #28]",
                "vstr d0, [{rx}, #0]",
                "vstr d1, [{rx}, #8]",
                "vstr d2, [{rx}, #16]",
                "vstr d3, [{rx}, #24]",
                "vstr d4, [{rx}, #32]",
                "vstr d5, [{rx}, #40]",
                "vstr d6, [{rx}, #48]",
                "vstr d7, [{rx}, #56]",
                "vstr d8, [{rx}, #64]",
                "vstr d9, [{rx}, #72]",
                "vstr d10, [{rx}, #80]",
                "vstr d11, [{rx}, #88]",
                "add {rx}, {rx}, #96",
                "str {rx}, [{a}, #28]",
                // Accumulate 24 floats into head & advance args.head
                "ldr {rw}, [{a}, #32]",
                "vldr d12, [{rw}, #0]",
                "vldr d13, [{rw}, #8]",
                "vldr d14, [{rw}, #16]",
                "vldr d15, [{rw}, #24]",
                "vadd.f32 s24, s24, s0",
                "vadd.f32 s25, s25, s1",
                "vadd.f32 s26, s26, s2",
                "vadd.f32 s27, s27, s3",
                "vadd.f32 s28, s28, s4",
                "vadd.f32 s29, s29, s5",
                "vadd.f32 s30, s30, s6",
                "vadd.f32 s31, s31, s7",
                "vstr d12, [{rw}, #0]",
                "vstr d13, [{rw}, #8]",
                "vstr d14, [{rw}, #16]",
                "vstr d15, [{rw}, #24]",
                "vldr d12, [{rw}, #32]",
                "vldr d13, [{rw}, #40]",
                "vldr d14, [{rw}, #48]",
                "vldr d15, [{rw}, #56]",
                "vadd.f32 s24, s24, s8",
                "vadd.f32 s25, s25, s9",
                "vadd.f32 s26, s26, s10",
                "vadd.f32 s27, s27, s11",
                "vadd.f32 s28, s28, s12",
                "vadd.f32 s29, s29, s13",
                "vadd.f32 s30, s30, s14",
                "vadd.f32 s31, s31, s15",
                "vstr d12, [{rw}, #32]",
                "vstr d13, [{rw}, #40]",
                "vstr d14, [{rw}, #48]",
                "vstr d15, [{rw}, #56]",
                "vldr d12, [{rw}, #64]",
                "vldr d13, [{rw}, #72]",
                "vldr d14, [{rw}, #80]",
                "vldr d15, [{rw}, #88]",
                "vadd.f32 s24, s24, s16",
                "vadd.f32 s25, s25, s17",
                "vadd.f32 s26, s26, s18",
                "vadd.f32 s27, s27, s19",
                "vadd.f32 s28, s28, s20",
                "vadd.f32 s29, s29, s21",
                "vadd.f32 s30, s30, s22",
                "vadd.f32 s31, s31, s23",
                "vstr d12, [{rw}, #64]",
                "vstr d13, [{rw}, #72]",
                "vstr d14, [{rw}, #80]",
                "vstr d15, [{rw}, #88]",
                "add {rw}, {rw}, #96",
                "str {rw}, [{a}, #32]",
                // Advance foff_rb, cond, decrement tile_cnt
                "ldr {rtmp}, [{a}, #4]",
                "add {rtmp}, {rtmp}, #96",
                "str {rtmp}, [{a}, #4]",
                "ldr {rx}, [{a}, #20]",
                "add {rx}, {rx}, #32",
                "str {rx}, [{a}, #20]",
                "ldr {rk}, [{a}, #40]",
                "subs {rk}, {rk}, #1",
                "str {rk}, [{a}, #40]",
                "bne 0b",
                a = in(reg) &mut args,
                rt = out(reg) _,
                rx = out(reg) _,
                rw = out(reg) _,
                rk = out(reg) _,
                rtmp = out(reg) _,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                out("s24") _, out("s25") _, out("s26") _, out("s27") _,
                out("s28") _, out("s29") _, out("s30") _, out("s31") _,
                options(nostack),
            );
        }
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for tile in 0..n_tiles {
            let f_offset = tile * 8;
            let mut a = [0.0f32; 24];
            for t in 0..8 {
                let b = t * 3;
                a[b] = cb[0];
                a[b + 1] = cb[1];
                a[b + 2] = cb[2];
            }
            let mut wk = 0usize;
            for &boff in tap_byte_offs {
                let base = (boff as usize) / 4 + f_offset * 3;
                let xk = &rb[base..base + 24];
                for ic in 0..3 {
                    let w0 = w_conv[wk];
                    let w1 = w_conv[wk + 1];
                    let w2 = w_conv[wk + 2];
                    for t in 0..8 {
                        let x = xk[t * 3 + ic];
                        let b = t * 3;
                        a[b] = fma_f32(w0, x, a[b]);
                        a[b + 1] = fma_f32(w1, x, a[b + 1]);
                        a[b + 2] = fma_f32(w2, x, a[b + 2]);
                    }
                    wk += 3;
                }
            }
            for t in 0..8 {
                let cf = cond[f_offset + t];
                let b = t * 3;
                let h_off = (f_offset + t) * 3;
                for oc in 0..3 {
                    let z = fma_f32(mx[oc], cf, a[b + oc]);
                    let act = z.max(0.01 * z);
                    act_out[h_off + oc] = act;
                    head[h_off + oc] += act;
                }
            }
        }
    }
}

/// Multi-tile full-block A2-Lite 3x3 residual projection + skip add across `n_tiles` 8-frame tiles.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn a2lite_res3x3_tiles8(
    xin: &[f32],
    act: &[f32],
    lw: &[f32; 9],
    lb: &[f32; 3],
    out: &mut [f32],
    mirror_out: Option<&mut [f32]>,
    n_tiles: usize,
) {
    let nf = n_tiles * 8;
    let n_f = nf * 3;
    if n_tiles == 0
        || xin.len() < n_f
        || act.len() < n_f
        || out.len() < n_f
        || mirror_out.as_ref().is_some_and(|m| m.len() < n_f)
    {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        #[repr(C)]
        struct ResTiles8Args {
            act: *const f32,
            lw: *const f32,
            lb: *const f32,
            xin: *const f32,
            o: *mut f32,
            om: *mut f32,
            tile_cnt: u32,
        }
        let o_ptr = out.as_mut_ptr();
        let om_ptr = match mirror_out {
            Some(m) => m.as_mut_ptr(),
            None => o_ptr,
        };
        let mut args = ResTiles8Args {
            act: act.as_ptr(),
            lw: lw.as_ptr(),
            lb: lb.as_ptr(),
            xin: xin.as_ptr(),
            o: o_ptr,
            om: om_ptr,
            tile_cnt: n_tiles as u32,
        };
        // Safety: slices >= n_tiles * 24 floats verified above.
        unsafe {
            core::arch::asm!(
                "0:",
                "ldr {rx}, [{a}, #0]",
                "ldr {rw}, [{a}, #4]",
                "ldr {rt}, [{a}, #8]",
                "ldr {rk}, [{a}, #12]",
                "vldr d0, [{rt}, #0]",
                "vldr s2, [{rt}, #8]",
                "vldr s3, [{rt}, #0]",
                "vldr d2, [{rt}, #4]",
                "vldr d3, [{rt}, #0]",
                "vldr s8, [{rt}, #8]",
                "vldr s9, [{rt}, #0]",
                "vldr d5, [{rt}, #4]",
                "vldr d6, [{rt}, #0]",
                "vldr s14, [{rt}, #8]",
                "vldr s15, [{rt}, #0]",
                "vldr d8, [{rt}, #4]",
                "vldr d9, [{rt}, #0]",
                "vldr s20, [{rt}, #8]",
                "vldr s21, [{rt}, #0]",
                "vldr d11, [{rt}, #4]",
                // ic = 0
                "vldr d12, [{rw}, #0]",
                "vldr s26, [{rw}, #8]",
                "vldr s27, [{rx}, #0]",
                "vldr s28, [{rx}, #12]",
                "vldr s29, [{rx}, #24]",
                "vldr s30, [{rx}, #36]",
                "vldr s31, [{rx}, #48]",
                "vfma.f32 s0, s24, s27",
                "vfma.f32 s3, s24, s28",
                "vfma.f32 s6, s24, s29",
                "vfma.f32 s9, s24, s30",
                "vfma.f32 s1, s25, s27",
                "vfma.f32 s4, s25, s28",
                "vfma.f32 s7, s25, s29",
                "vfma.f32 s10, s25, s30",
                "vfma.f32 s2, s26, s27",
                "vldr s27, [{rx}, #60]",
                "vfma.f32 s5, s26, s28",
                "vldr s28, [{rx}, #72]",
                "vfma.f32 s8, s26, s29",
                "vldr s29, [{rx}, #84]",
                "vfma.f32 s11, s26, s30",
                "vldr s30, [{rx}, #40]",
                "vfma.f32 s12, s24, s31",
                "vfma.f32 s15, s24, s27",
                "vfma.f32 s18, s24, s28",
                "vfma.f32 s21, s24, s29",
                "vfma.f32 s13, s25, s31",
                "vfma.f32 s16, s25, s27",
                "vfma.f32 s19, s25, s28",
                "vfma.f32 s22, s25, s29",
                "vfma.f32 s14, s26, s31",
                "vldr s31, [{rx}, #52]",
                "vfma.f32 s17, s26, s27",
                "vldr s27, [{rx}, #4]",
                "vfma.f32 s20, s26, s28",
                "vldr s28, [{rx}, #16]",
                "vfma.f32 s23, s26, s29",
                "vldr s29, [{rx}, #28]",
                // ic = 1
                "vldr d12, [{rw}, #12]",
                "vldr s26, [{rw}, #20]",
                "vfma.f32 s0, s24, s27",
                "vfma.f32 s3, s24, s28",
                "vfma.f32 s6, s24, s29",
                "vfma.f32 s9, s24, s30",
                "vfma.f32 s1, s25, s27",
                "vfma.f32 s4, s25, s28",
                "vfma.f32 s7, s25, s29",
                "vfma.f32 s10, s25, s30",
                "vfma.f32 s2, s26, s27",
                "vldr s27, [{rx}, #64]",
                "vfma.f32 s5, s26, s28",
                "vldr s28, [{rx}, #76]",
                "vfma.f32 s8, s26, s29",
                "vldr s29, [{rx}, #88]",
                "vfma.f32 s11, s26, s30",
                "vldr s30, [{rx}, #44]",
                "vfma.f32 s12, s24, s31",
                "vfma.f32 s15, s24, s27",
                "vfma.f32 s18, s24, s28",
                "vfma.f32 s21, s24, s29",
                "vfma.f32 s13, s25, s31",
                "vfma.f32 s16, s25, s27",
                "vfma.f32 s19, s25, s28",
                "vfma.f32 s22, s25, s29",
                "vfma.f32 s14, s26, s31",
                "vldr s31, [{rx}, #56]",
                "vfma.f32 s17, s26, s27",
                "vldr s27, [{rx}, #8]",
                "vfma.f32 s20, s26, s28",
                "vldr s28, [{rx}, #20]",
                "vfma.f32 s23, s26, s29",
                "vldr s29, [{rx}, #32]",
                // ic = 2
                "vldr d12, [{rw}, #24]",
                "vldr s26, [{rw}, #32]",
                "vfma.f32 s0, s24, s27",
                "vfma.f32 s3, s24, s28",
                "vfma.f32 s6, s24, s29",
                "vfma.f32 s9, s24, s30",
                "vfma.f32 s1, s25, s27",
                "vfma.f32 s4, s25, s28",
                "vfma.f32 s7, s25, s29",
                "vfma.f32 s10, s25, s30",
                "vfma.f32 s2, s26, s27",
                "vldr s27, [{rx}, #68]",
                "vfma.f32 s5, s26, s28",
                "vldr s28, [{rx}, #80]",
                "vfma.f32 s8, s26, s29",
                "vldr s29, [{rx}, #92]",
                "vfma.f32 s11, s26, s30",
                "vfma.f32 s12, s24, s31",
                "vfma.f32 s15, s24, s27",
                "vfma.f32 s18, s24, s28",
                "vfma.f32 s21, s24, s29",
                "vfma.f32 s13, s25, s31",
                "vfma.f32 s16, s25, s27",
                "vfma.f32 s19, s25, s28",
                "vfma.f32 s22, s25, s29",
                "vfma.f32 s14, s26, s31",
                "vfma.f32 s17, s26, s27",
                "vfma.f32 s20, s26, s28",
                "vfma.f32 s23, s26, s29",
                // Add xin in 3 chunks of 8
                "vldr d12, [{rk}, #0]",
                "vldr d13, [{rk}, #8]",
                "vldr d14, [{rk}, #16]",
                "vldr d15, [{rk}, #24]",
                "vadd.f32 s0, s0, s24",
                "vadd.f32 s1, s1, s25",
                "vadd.f32 s2, s2, s26",
                "vadd.f32 s3, s3, s27",
                "vadd.f32 s4, s4, s28",
                "vadd.f32 s5, s5, s29",
                "vadd.f32 s6, s6, s30",
                "vadd.f32 s7, s7, s31",
                "vldr d12, [{rk}, #32]",
                "vldr d13, [{rk}, #40]",
                "vldr d14, [{rk}, #48]",
                "vldr d15, [{rk}, #56]",
                "vadd.f32 s8, s8, s24",
                "vadd.f32 s9, s9, s25",
                "vadd.f32 s10, s10, s26",
                "vadd.f32 s11, s11, s27",
                "vadd.f32 s12, s12, s28",
                "vadd.f32 s13, s13, s29",
                "vadd.f32 s14, s14, s30",
                "vadd.f32 s15, s15, s31",
                "vldr d12, [{rk}, #64]",
                "vldr d13, [{rk}, #72]",
                "vldr d14, [{rk}, #80]",
                "vldr d15, [{rk}, #88]",
                "vadd.f32 s16, s16, s24",
                "vadd.f32 s17, s17, s25",
                "vadd.f32 s18, s18, s26",
                "vadd.f32 s19, s19, s27",
                "vadd.f32 s20, s20, s28",
                "vadd.f32 s21, s21, s29",
                "vadd.f32 s22, s22, s30",
                "vadd.f32 s23, s23, s31",
                // Store out + optional mirror
                "ldr {rtmp}, [{a}, #16]",
                "vstr d0, [{rtmp}, #0]",
                "vstr d1, [{rtmp}, #8]",
                "vstr d2, [{rtmp}, #16]",
                "vstr d3, [{rtmp}, #24]",
                "vstr d4, [{rtmp}, #32]",
                "vstr d5, [{rtmp}, #40]",
                "vstr d6, [{rtmp}, #48]",
                "vstr d7, [{rtmp}, #56]",
                "vstr d8, [{rtmp}, #64]",
                "vstr d9, [{rtmp}, #72]",
                "vstr d10, [{rtmp}, #80]",
                "vstr d11, [{rtmp}, #88]",
                "ldr {rt}, [{a}, #20]",
                "cmp {rt}, {rtmp}",
                "beq 2f",
                "vstr d0, [{rt}, #0]",
                "vstr d1, [{rt}, #8]",
                "vstr d2, [{rt}, #16]",
                "vstr d3, [{rt}, #24]",
                "vstr d4, [{rt}, #32]",
                "vstr d5, [{rt}, #40]",
                "vstr d6, [{rt}, #48]",
                "vstr d7, [{rt}, #56]",
                "vstr d8, [{rt}, #64]",
                "vstr d9, [{rt}, #72]",
                "vstr d10, [{rt}, #80]",
                "vstr d11, [{rt}, #88]",
                "2:",
                // Advance pointers & loop
                "add {rx}, {rx}, #96",
                "str {rx}, [{a}, #0]",
                "add {rk}, {rk}, #96",
                "str {rk}, [{a}, #12]",
                "add {rtmp}, {rtmp}, #96",
                "str {rtmp}, [{a}, #16]",
                "add {rt}, {rt}, #96",
                "str {rt}, [{a}, #20]",
                "ldr {rw}, [{a}, #24]",
                "subs {rw}, {rw}, #1",
                "str {rw}, [{a}, #24]",
                "bne 0b",
                a = in(reg) &mut args,
                rt = out(reg) _,
                rx = out(reg) _,
                rw = out(reg) _,
                rk = out(reg) _,
                rtmp = out(reg) _,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                out("s24") _, out("s25") _, out("s26") _, out("s27") _,
                out("s28") _, out("s29") _, out("s30") _, out("s31") _,
                options(nostack),
            );
        }
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for t in 0..nf {
            let b = t * 3;
            let a0 = act[b];
            let a1 = act[b + 1];
            let a2 = act[b + 2];
            out[b] = fma_f32(lw[0], a0, fma_f32(lw[3], a1, fma_f32(lw[6], a2, xin[b] + lb[0])));
            out[b + 1] = fma_f32(lw[1], a0, fma_f32(lw[4], a1, fma_f32(lw[7], a2, xin[b + 1] + lb[1])));
            out[b + 2] = fma_f32(lw[2], a0, fma_f32(lw[5], a1, fma_f32(lw[8], a2, xin[b + 2] + lb[2])));
        }
        if let Some(m) = mirror_out {
            m[..n_f].copy_from_slice(&out[..n_f]);
        }
    }
}

/// Single-stream sequential tap-outer A2-Lite Conv1d + Mixin + LeakyReLU(0.01) + Head-Sum kernel.
/// Loops taps `0..n_taps` outer and contiguous 4-frame quads `0..n_quads` inner so each tap reads
/// a single sequential ring-buffer stream with 64-bit `vldr d` loads and pins all 9 tap weights
/// in `s12..s20` across all 64 frames (including the final-tap Mixin/LeakyReLU/Head epilogue).
#[allow(clippy::too_many_arguments)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn a2lite_conv_lrelu_head_tap_outer(
    w_conv: &[f32],
    cb: &[f32; 3],
    mx: &[f32; 3],
    rb: &[f32],
    tap_byte_offs: &[u32],
    cond: &[f32],
    head: &mut [f32],
    act_out: &mut [f32],
    acc: &mut [f32],
    n_quads: usize,
) {
    let n_taps = tap_byte_offs.len();
    let nf = n_quads * 4;
    let n_floats = nf * 3;
    if n_quads == 0
        || n_taps < 2
        || w_conv.len() < n_taps * 9
        || cond.len() < nf
        || head.len() < n_floats
        || act_out.len() < n_floats
        || acc.len() < n_floats
    {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        #[repr(C)]
        struct TapOuterArgs {
            tap: *const u32,
            rb_base: u32,
            mid_taps: u32,
            w: *const f32,
            cb: *const f32,
            cond: *const f32,
            mx: *const f32,
            act: *mut f32,
            head: *mut f32,
            acc: *mut f32,
            slope: f32,
            n_quads: u32,
        }
        let mut args = TapOuterArgs {
            tap: tap_byte_offs.as_ptr(),
            rb_base: rb.as_ptr() as u32,
            mid_taps: (n_taps - 2) as u32,
            w: w_conv.as_ptr(),
            cb: cb.as_ptr(),
            cond: cond.as_ptr(),
            mx: mx.as_ptr(),
            act: act_out.as_mut_ptr(),
            head: head.as_mut_ptr(),
            acc: acc.as_mut_ptr(),
            slope: 0.01f32,
            n_quads: n_quads as u32,
        };
        // Safety: all slice lengths verified above; `tap_byte_offs` keeps `[rb_base + off .. +nf*12)` inside `rb`.
        unsafe {
            core::arch::asm!(
                // ---- Phase 0: Tap 0 (init acc from cb) ----
                "ldr {rw}, [{a}, #12]",
                "vldr d6, [{rw}, #0]",
                "vldr d7, [{rw}, #8]",
                "vldr d8, [{rw}, #16]",
                "vldr d9, [{rw}, #24]",
                "vldr s20, [{rw}, #32]",
                "add {rw}, {rw}, #36",
                "str {rw}, [{a}, #12]",
                "ldr {rk}, [{a}, #0]",
                "ldr {rx}, [{rk}], #4",
                "str {rk}, [{a}, #0]",
                "ldr {rk}, [{a}, #4]",
                "add {rx}, {rx}, {rk}",
                "ldr {ra}, [{a}, #36]",
                "ldr {rk}, [{a}, #16]",
                "ldr {rq}, [{a}, #44]",
                "1:",
                "vldr d0, [{rk}, #0]",
                "vldr s2, [{rk}, #8]",
                "vldr s3, [{rk}, #0]",
                "vldr d2, [{rk}, #4]",
                "vldr d3, [{rk}, #0]",
                "vldr s8, [{rk}, #8]",
                "vldr s9, [{rk}, #0]",
                "vldr d5, [{rk}, #4]",
                "vldr d11, [{rx}, #0]",
                "vldr d12, [{rx}, #8]",
                "vldr d13, [{rx}, #16]",
                "vldr d14, [{rx}, #24]",
                "vldr d15, [{rx}, #32]",
                "pld [{rx}, #96]",
                "vfma.f32 s0, s12, s22",
                "vfma.f32 s1, s13, s22",
                "vfma.f32 s2, s14, s22",
                "vfma.f32 s0, s15, s23",
                "vfma.f32 s1, s16, s23",
                "vfma.f32 s2, s17, s23",
                "vfma.f32 s0, s18, s24",
                "vfma.f32 s1, s19, s24",
                "vfma.f32 s2, s20, s24",
                "vldr d11, [{rx}, #40]",
                "vfma.f32 s3, s12, s25",
                "vfma.f32 s4, s13, s25",
                "vfma.f32 s5, s14, s25",
                "vfma.f32 s3, s15, s26",
                "vfma.f32 s4, s16, s26",
                "vfma.f32 s5, s17, s26",
                "vfma.f32 s3, s18, s27",
                "vfma.f32 s4, s19, s27",
                "vfma.f32 s5, s20, s27",
                "vfma.f32 s6, s12, s28",
                "vfma.f32 s7, s13, s28",
                "vfma.f32 s8, s14, s28",
                "vfma.f32 s6, s15, s29",
                "vfma.f32 s7, s16, s29",
                "vfma.f32 s8, s17, s29",
                "vfma.f32 s6, s18, s30",
                "vfma.f32 s7, s19, s30",
                "vfma.f32 s8, s20, s30",
                "vfma.f32 s9, s12, s31",
                "vfma.f32 s10, s13, s31",
                "vfma.f32 s11, s14, s31",
                "vfma.f32 s9, s15, s22",
                "vfma.f32 s10, s16, s22",
                "vfma.f32 s11, s17, s22",
                "vfma.f32 s9, s18, s23",
                "vfma.f32 s10, s19, s23",
                "vfma.f32 s11, s20, s23",
                "vstr d0, [{ra}, #0]",
                "vstr d1, [{ra}, #8]",
                "vstr d2, [{ra}, #16]",
                "vstr d3, [{ra}, #24]",
                "vstr d4, [{ra}, #32]",
                "vstr d5, [{ra}, #40]",
                "add {rx}, {rx}, #48",
                "add {ra}, {ra}, #48",
                "subs {rq}, {rq}, #1",
                "bne 1b",

                // ---- Phase 1: Middle taps (1..n_taps-2) ----
                "2:",
                "ldr {rk}, [{a}, #8]",
                "cmp {rk}, #0",
                "beq 4f",
                "subs {rk}, {rk}, #1",
                "str {rk}, [{a}, #8]",
                "ldr {rw}, [{a}, #12]",
                "vldr d6, [{rw}, #0]",
                "vldr d7, [{rw}, #8]",
                "vldr d8, [{rw}, #16]",
                "vldr d9, [{rw}, #24]",
                "vldr s20, [{rw}, #32]",
                "add {rw}, {rw}, #36",
                "str {rw}, [{a}, #12]",
                "ldr {rk}, [{a}, #0]",
                "ldr {rx}, [{rk}], #4",
                "str {rk}, [{a}, #0]",
                "ldr {rk}, [{a}, #4]",
                "add {rx}, {rx}, {rk}",
                "ldr {ra}, [{a}, #36]",
                "ldr {rq}, [{a}, #44]",
                "3:",
                "vldr d0, [{ra}, #0]",
                "vldr d1, [{ra}, #8]",
                "vldr d2, [{ra}, #16]",
                "vldr d3, [{ra}, #24]",
                "vldr d4, [{ra}, #32]",
                "vldr d5, [{ra}, #40]",
                "vldr d11, [{rx}, #0]",
                "vldr d12, [{rx}, #8]",
                "vldr d13, [{rx}, #16]",
                "vldr d14, [{rx}, #24]",
                "vldr d15, [{rx}, #32]",
                "pld [{rx}, #96]",
                "vfma.f32 s0, s12, s22",
                "vfma.f32 s1, s13, s22",
                "vfma.f32 s2, s14, s22",
                "vfma.f32 s0, s15, s23",
                "vfma.f32 s1, s16, s23",
                "vfma.f32 s2, s17, s23",
                "vfma.f32 s0, s18, s24",
                "vfma.f32 s1, s19, s24",
                "vfma.f32 s2, s20, s24",
                "vldr d11, [{rx}, #40]",
                "vfma.f32 s3, s12, s25",
                "vfma.f32 s4, s13, s25",
                "vfma.f32 s5, s14, s25",
                "vfma.f32 s3, s15, s26",
                "vfma.f32 s4, s16, s26",
                "vfma.f32 s5, s17, s26",
                "vfma.f32 s3, s18, s27",
                "vfma.f32 s4, s19, s27",
                "vfma.f32 s5, s20, s27",
                "vfma.f32 s6, s12, s28",
                "vfma.f32 s7, s13, s28",
                "vfma.f32 s8, s14, s28",
                "vfma.f32 s6, s15, s29",
                "vfma.f32 s7, s16, s29",
                "vfma.f32 s8, s17, s29",
                "vfma.f32 s6, s18, s30",
                "vfma.f32 s7, s19, s30",
                "vfma.f32 s8, s20, s30",
                "vfma.f32 s9, s12, s31",
                "vfma.f32 s10, s13, s31",
                "vfma.f32 s11, s14, s31",
                "vfma.f32 s9, s15, s22",
                "vfma.f32 s10, s16, s22",
                "vfma.f32 s11, s17, s22",
                "vfma.f32 s9, s18, s23",
                "vfma.f32 s10, s19, s23",
                "vfma.f32 s11, s20, s23",
                "vstr d0, [{ra}, #0]",
                "vstr d1, [{ra}, #8]",
                "vstr d2, [{ra}, #16]",
                "vstr d3, [{ra}, #24]",
                "vstr d4, [{ra}, #32]",
                "vstr d5, [{ra}, #40]",
                "add {rx}, {rx}, #48",
                "add {ra}, {ra}, #48",
                "subs {rq}, {rq}, #1",
                "bne 3b",
                "b 2b",

                // ---- Phase 2: Final tap + in-register Mixin + LeakyReLU + Act + Head ----
                // Preserves s12..s20 weights untouched across all quads!
                "4:",
                "ldr {rw}, [{a}, #12]",
                "vldr d6, [{rw}, #0]",
                "vldr d7, [{rw}, #8]",
                "vldr d8, [{rw}, #16]",
                "vldr d9, [{rw}, #24]",
                "vldr s20, [{rw}, #32]",
                "ldr {rk}, [{a}, #0]",
                "ldr {rx}, [{rk}]",
                "ldr {rk}, [{a}, #4]",
                "add {rx}, {rx}, {rk}",
                "ldr {ra}, [{a}, #36]",
                "ldr {rq}, [{a}, #44]",
                "5:",
                "vldr d0, [{ra}, #0]",
                "vldr d1, [{ra}, #8]",
                "vldr d2, [{ra}, #16]",
                "vldr d3, [{ra}, #24]",
                "vldr d4, [{ra}, #32]",
                "vldr d5, [{ra}, #40]",
                "vldr d11, [{rx}, #0]",
                "vldr d12, [{rx}, #8]",
                "vldr d13, [{rx}, #16]",
                "vldr d14, [{rx}, #24]",
                "vldr d15, [{rx}, #32]",
                "pld [{rx}, #96]",
                "vfma.f32 s0, s12, s22",
                "vfma.f32 s1, s13, s22",
                "vfma.f32 s2, s14, s22",
                "vfma.f32 s0, s15, s23",
                "vfma.f32 s1, s16, s23",
                "vfma.f32 s2, s17, s23",
                "vfma.f32 s0, s18, s24",
                "vfma.f32 s1, s19, s24",
                "vfma.f32 s2, s20, s24",
                "vldr d11, [{rx}, #40]",
                "vfma.f32 s3, s12, s25",
                "vfma.f32 s4, s13, s25",
                "vfma.f32 s5, s14, s25",
                "vfma.f32 s3, s15, s26",
                "vfma.f32 s4, s16, s26",
                "vfma.f32 s5, s17, s26",
                "vfma.f32 s3, s18, s27",
                "vfma.f32 s4, s19, s27",
                "vfma.f32 s5, s20, s27",
                "vfma.f32 s6, s12, s28",
                "vfma.f32 s7, s13, s28",
                "vfma.f32 s8, s14, s28",
                "vfma.f32 s6, s15, s29",
                "vfma.f32 s7, s16, s29",
                "vfma.f32 s8, s17, s29",
                "vfma.f32 s6, s18, s30",
                "vfma.f32 s7, s19, s30",
                "vfma.f32 s8, s20, s30",
                "vfma.f32 s9, s12, s31",
                "vfma.f32 s10, s13, s31",
                "vfma.f32 s11, s14, s31",
                "vfma.f32 s9, s15, s22",
                "vfma.f32 s10, s16, s22",
                "vfma.f32 s11, s17, s22",
                "vfma.f32 s9, s18, s23",
                "vfma.f32 s10, s19, s23",
                "vfma.f32 s11, s20, s23",
                "add {rx}, {rx}, #48",
                "add {ra}, {ra}, #48",
                // Mixin using s21..s27 only
                "ldr {rw}, [{a}, #20]",
                "ldr {rk}, [{a}, #24]",
                "vldr s21, [{rk}, #0]",
                "vldr d11, [{rk}, #4]",
                "vldr d12, [{rw}, #0]",
                "vldr d13, [{rw}, #8]",
                "vfma.f32 s0, s21, s24",
                "vfma.f32 s1, s22, s24",
                "vfma.f32 s2, s23, s24",
                "vfma.f32 s3, s21, s25",
                "vfma.f32 s4, s22, s25",
                "vfma.f32 s5, s23, s25",
                "vfma.f32 s6, s21, s26",
                "vfma.f32 s7, s22, s26",
                "vfma.f32 s8, s23, s26",
                "vfma.f32 s9, s21, s27",
                "vfma.f32 s10, s22, s27",
                "vfma.f32 s11, s23, s27",
                "add {rw}, {rw}, #16",
                "str {rw}, [{a}, #20]",
                // Branchless LeakyReLU (slope = 0.01f32) using s21..s27 only
                "vldr s21, [{a}, #40]",
                "vmul.f32 s22, s0, s21",
                "vmul.f32 s23, s1, s21",
                "vmul.f32 s24, s2, s21",
                "vmul.f32 s25, s3, s21",
                "vmul.f32 s26, s4, s21",
                "vmul.f32 s27, s5, s21",
                "vmaxnm.f32 s0, s0, s22",
                "vmaxnm.f32 s1, s1, s23",
                "vmaxnm.f32 s2, s2, s24",
                "vmaxnm.f32 s3, s3, s25",
                "vmaxnm.f32 s4, s4, s26",
                "vmaxnm.f32 s5, s5, s27",
                "vmul.f32 s22, s6, s21",
                "vmul.f32 s23, s7, s21",
                "vmul.f32 s24, s8, s21",
                "vmul.f32 s25, s9, s21",
                "vmul.f32 s26, s10, s21",
                "vmul.f32 s27, s11, s21",
                "vmaxnm.f32 s6, s6, s22",
                "vmaxnm.f32 s7, s7, s23",
                "vmaxnm.f32 s8, s8, s24",
                "vmaxnm.f32 s9, s9, s25",
                "vmaxnm.f32 s10, s10, s26",
                "vmaxnm.f32 s11, s11, s27",
                // Store 12 activations & advance args.act
                "ldr {rw}, [{a}, #28]",
                "vstr d0, [{rw}, #0]",
                "vstr d1, [{rw}, #8]",
                "vstr d2, [{rw}, #16]",
                "vstr d3, [{rw}, #24]",
                "vstr d4, [{rw}, #32]",
                "vstr d5, [{rw}, #40]",
                "add {rw}, {rw}, #48",
                "str {rw}, [{a}, #28]",
                // Accumulate 12 floats into head using s22..s29 only & advance args.head
                "ldr {rw}, [{a}, #32]",
                "vldr d11, [{rw}, #0]",
                "vldr d12, [{rw}, #8]",
                "vldr d13, [{rw}, #16]",
                "vldr d14, [{rw}, #24]",
                "vadd.f32 s22, s22, s0",
                "vadd.f32 s23, s23, s1",
                "vadd.f32 s24, s24, s2",
                "vadd.f32 s25, s25, s3",
                "vadd.f32 s26, s26, s4",
                "vadd.f32 s27, s27, s5",
                "vadd.f32 s28, s28, s6",
                "vadd.f32 s29, s29, s7",
                "vstr d11, [{rw}, #0]",
                "vstr d12, [{rw}, #8]",
                "vstr d13, [{rw}, #16]",
                "vstr d14, [{rw}, #24]",
                "vldr d11, [{rw}, #32]",
                "vldr d12, [{rw}, #40]",
                "vadd.f32 s22, s22, s8",
                "vadd.f32 s23, s23, s9",
                "vadd.f32 s24, s24, s10",
                "vadd.f32 s25, s25, s11",
                "vstr d11, [{rw}, #32]",
                "vstr d12, [{rw}, #40]",
                "add {rw}, {rw}, #48",
                "str {rw}, [{a}, #32]",
                "subs {rq}, {rq}, #1",
                "bne 5b",
                a = in(reg) &mut args,
                rx = out(reg) _,
                ra = out(reg) _,
                rw = out(reg) _,
                rq = out(reg) _,
                rk = out(reg) _,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                out("s24") _, out("s25") _, out("s26") _, out("s27") _,
                out("s28") _, out("s29") _, out("s30") _, out("s31") _,
                options(nostack),
            );
        }
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for f in 0..nf {
            let b = f * 3;
            acc[b] = cb[0];
            acc[b + 1] = cb[1];
            acc[b + 2] = cb[2];
        }
        let mut wk = 0usize;
        for &boff in tap_byte_offs {
            let base0 = (boff as usize) / 4;
            let xk = &rb[base0..base0 + n_floats];
            for ic in 0..3 {
                let w0 = w_conv[wk];
                let w1 = w_conv[wk + 1];
                let w2 = w_conv[wk + 2];
                for f in 0..nf {
                    let b = f * 3;
                    let x = xk[b + ic];
                    acc[b] = fma_f32(w0, x, acc[b]);
                    acc[b + 1] = fma_f32(w1, x, acc[b + 1]);
                    acc[b + 2] = fma_f32(w2, x, acc[b + 2]);
                }
                wk += 3;
            }
        }
        for f in 0..nf {
            let cf = cond[f];
            let b = f * 3;
            for oc in 0..3 {
                let z = fma_f32(mx[oc], cf, acc[b + oc]);
                let act = z.max(0.01 * z);
                act_out[b + oc] = act;
                head[b + oc] += act;
            }
        }
    }
}

/// Evaluates the 16-tap 3-to-1 A2-Lite Conv1d head stage across `n_tiles12` 12-frame tiles
/// (`tone-3000/nam-a2-engine` T=12 x O=1, J=1 schedule).
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn a2lite_head_k16_tile12(
    hw: &[f32],
    hbias: f32,
    hbuf: &[f32],
    out: &mut [f32],
    n_tiles12: usize,
) {
    let n = n_tiles12 * 12;
    if n_tiles12 == 0 || hw.len() < 48 || out.len() < n || hbuf.len() < (n + 15) * 3 {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        let mut hq_ptr = hbuf.as_ptr();
        let mut out_ptr = out.as_mut_ptr();
        let mut q_cnt = n_tiles12;
        let hw_base = hw.as_ptr();
        // Safety: sizes verified above.
        unsafe {
            core::arch::asm!(
                "1:",
                "vmov.f32 s0, s25",
                "vmov.f32 s1, s25",
                "vmov.f32 s2, s25",
                "vmov.f32 s3, s25",
                "vmov.f32 s4, s25",
                "vmov.f32 s5, s25",
                "vmov.f32 s6, s25",
                "vmov.f32 s7, s25",
                "vmov.f32 s8, s25",
                "vmov.f32 s9, s25",
                "vmov.f32 s10, s25",
                "vmov.f32 s11, s25",
                "mov {hp}, {hq}",
                "mov {wp}, {hw}",
                "movs {cnt}, #16",
                "2:",
                "pld [{hp}, #144]",
                "vldr s12, [{hp}, #0]",
                "vldr s13, [{hp}, #12]",
                "vldr s14, [{hp}, #24]",
                "vldr s15, [{hp}, #36]",
                "vldr s16, [{hp}, #48]",
                "vldr s17, [{hp}, #60]",
                "vldr s18, [{hp}, #72]",
                "vldr s19, [{hp}, #84]",
                "vldr s20, [{hp}, #96]",
                "vldr s21, [{hp}, #108]",
                "vldr s22, [{hp}, #120]",
                "vldr s23, [{hp}, #132]",
                "vldr s24, [{wp}, #0]",
                "vfma.f32 s0, s24, s12",
                "vfma.f32 s1, s24, s13",
                "vfma.f32 s2, s24, s14",
                "vfma.f32 s3, s24, s15",
                "vfma.f32 s4, s24, s16",
                "vfma.f32 s5, s24, s17",
                "vfma.f32 s6, s24, s18",
                "vfma.f32 s7, s24, s19",
                "vfma.f32 s8, s24, s20",
                "vfma.f32 s9, s24, s21",
                "vfma.f32 s10, s24, s22",
                "vfma.f32 s11, s24, s23",
                "vldr s12, [{hp}, #4]",
                "vldr s13, [{hp}, #16]",
                "vldr s14, [{hp}, #28]",
                "vldr s15, [{hp}, #40]",
                "vldr s16, [{hp}, #52]",
                "vldr s17, [{hp}, #64]",
                "vldr s18, [{hp}, #76]",
                "vldr s19, [{hp}, #88]",
                "vldr s20, [{hp}, #100]",
                "vldr s21, [{hp}, #112]",
                "vldr s22, [{hp}, #124]",
                "vldr s23, [{hp}, #136]",
                "vldr s24, [{wp}, #4]",
                "vfma.f32 s0, s24, s12",
                "vfma.f32 s1, s24, s13",
                "vfma.f32 s2, s24, s14",
                "vfma.f32 s3, s24, s15",
                "vfma.f32 s4, s24, s16",
                "vfma.f32 s5, s24, s17",
                "vfma.f32 s6, s24, s18",
                "vfma.f32 s7, s24, s19",
                "vfma.f32 s8, s24, s20",
                "vfma.f32 s9, s24, s21",
                "vfma.f32 s10, s24, s22",
                "vfma.f32 s11, s24, s23",
                "vldr s12, [{hp}, #8]",
                "vldr s13, [{hp}, #20]",
                "vldr s14, [{hp}, #32]",
                "vldr s15, [{hp}, #44]",
                "vldr s16, [{hp}, #56]",
                "vldr s17, [{hp}, #68]",
                "vldr s18, [{hp}, #80]",
                "vldr s19, [{hp}, #92]",
                "vldr s20, [{hp}, #104]",
                "vldr s21, [{hp}, #116]",
                "vldr s22, [{hp}, #128]",
                "vldr s23, [{hp}, #140]",
                "vldr s24, [{wp}, #8]",
                "vfma.f32 s0, s24, s12",
                "vfma.f32 s1, s24, s13",
                "vfma.f32 s2, s24, s14",
                "vfma.f32 s3, s24, s15",
                "vfma.f32 s4, s24, s16",
                "vfma.f32 s5, s24, s17",
                "vfma.f32 s6, s24, s18",
                "vfma.f32 s7, s24, s19",
                "vfma.f32 s8, s24, s20",
                "vfma.f32 s9, s24, s21",
                "vfma.f32 s10, s24, s22",
                "vfma.f32 s11, s24, s23",
                "add {hp}, {hp}, #12",
                "add {wp}, {wp}, #12",
                "subs {cnt}, {cnt}, #1",
                "bne 2b",
                "vstmia {out}!, {{s0, s1, s2, s3, s4, s5, s6, s7, s8, s9, s10, s11}}",
                "add {hq}, {hq}, #144",
                "subs {qcnt}, {qcnt}, #1",
                "bne 1b",
                hq = inout(reg) hq_ptr,
                out = inout(reg) out_ptr,
                qcnt = inout(reg) q_cnt,
                hw = in(reg) hw_base,
                hp = out(reg) _,
                wp = out(reg) _,
                cnt = out(reg) _,
                in("s25") hbias,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                out("s24") _,
                options(nostack),
            );
        }
        let _ = (hq_ptr, out_ptr, q_cnt);
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for q in 0..n_tiles12 {
            let f = q * 12;
            let mut acc = [hbias; 12];
            for k in 0..16 {
                let wk = &hw[k * 3..k * 3 + 3];
                let base = (f + k) * 3;
                for j in 0..3 {
                    let wj = wk[j];
                    for m in 0..12 {
                        acc[m] = fma_f32(wj, hbuf[base + m * 3 + j], acc[m]);
                    }
                }
            }
            out[f..f + 12].copy_from_slice(&acc);
        }
    }
}

/// Evaluates an A2-Lite 3x3 layer across `n_quads` 4-frame register tiles (legacy helper).
#[allow(clippy::too_many_arguments)]
#[inline(never)]
pub fn a2lite_conv_lrelu_head_quads(
    w_conv: &[f32],
    cb: &[f32; 3],
    mx: &[f32; 3],
    rb: &[f32],
    tap_byte_offs: &[u32],
    cond: &[f32],
    head: &mut [f32],
    act_out: &mut [f32],
    n_quads: usize,
) {
    let n = n_quads * 4;
    let n_taps = tap_byte_offs.len();
    if n_quads == 0
        || n_taps == 0
        || w_conv.len() < n_taps * 9
        || cond.len() < n
        || head.len() < n * 3
        || act_out.len() < n * 3
    {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        let cb_mx: [f32; 7] = [cb[0], cb[1], cb[2], mx[0], mx[1], mx[2], 0.01f32];
        let mut rb_ptr = rb.as_ptr();
        let mut cond_ptr = cond.as_ptr();
        let mut head_ptr = head.as_mut_ptr();
        let mut act_ptr = act_out.as_mut_ptr();
        let act_end = unsafe { act_ptr.add(n * 3) } as u32;
        let args: [u32; 5] = [
            w_conv.as_ptr() as u32,
            tap_byte_offs.as_ptr() as u32,
            n_taps as u32,
            cb_mx.as_ptr() as u32,
            act_end,
        ];
        // Safety: caller sizes verified above; `tap_byte_offs` offsets keep `rb + byte_off + 12` in bounds.
        unsafe {
            core::arch::asm!(
                "ldr {xp}, [{args}, #12]",
                "add {xp}, {xp}, #24",
                "vldr s30, [{xp}]",
                "1:",
                "vldmia {cond}!, {{s12, s13, s14, s15}}",
                "ldr {xp}, [{args}, #12]",
                "vldmia {xp}, {{s16, s17, s18, s19, s20, s21}}",
                "vmov.f32 s0, s16",
                "vmov.f32 s1, s16",
                "vmov.f32 s2, s16",
                "vmov.f32 s3, s16",
                "vmov.f32 s4, s17",
                "vmov.f32 s5, s17",
                "vmov.f32 s6, s17",
                "vmov.f32 s7, s17",
                "vmov.f32 s8, s18",
                "vmov.f32 s9, s18",
                "vmov.f32 s10, s18",
                "vmov.f32 s11, s18",
                "vfma.f32 s0, s12, s19",
                "vfma.f32 s1, s13, s19",
                "vfma.f32 s2, s14, s19",
                "vfma.f32 s3, s15, s19",
                "vfma.f32 s4, s12, s20",
                "vfma.f32 s5, s13, s20",
                "vfma.f32 s6, s14, s20",
                "vfma.f32 s7, s15, s20",
                "vfma.f32 s8, s12, s21",
                "vfma.f32 s9, s13, s21",
                "vfma.f32 s10, s14, s21",
                "vfma.f32 s11, s15, s21",
                "ldr {wp}, [{args}, #0]",
                "ldr {offs}, [{args}, #4]",
                "ldr {cnt}, [{args}, #8]",
                "2:",
                "ldr {xp}, [{offs}], #4",
                "add {xp}, {xp}, {rb}",
                "vldmia {xp}, {{s12, s13, s14, s15, s16, s17, s18, s19, s20, s21, s22, s23}}",
                "vldmia {wp}!, {{s24, s25, s26, s27, s28, s29}}",
                "vfma.f32 s0, s12, s24",
                "vfma.f32 s1, s15, s24",
                "vfma.f32 s2, s18, s24",
                "vfma.f32 s3, s21, s24",
                "vfma.f32 s4, s12, s25",
                "vfma.f32 s5, s15, s25",
                "vfma.f32 s6, s18, s25",
                "vfma.f32 s7, s21, s25",
                "vfma.f32 s8, s12, s26",
                "vfma.f32 s9, s15, s26",
                "vfma.f32 s10, s18, s26",
                "vfma.f32 s11, s21, s26",
                "vfma.f32 s0, s13, s27",
                "vfma.f32 s1, s16, s27",
                "vfma.f32 s2, s19, s27",
                "vfma.f32 s3, s22, s27",
                "vfma.f32 s4, s13, s28",
                "vfma.f32 s5, s16, s28",
                "vfma.f32 s6, s19, s28",
                "vfma.f32 s7, s22, s28",
                "vfma.f32 s8, s13, s29",
                "vfma.f32 s9, s16, s29",
                "vfma.f32 s10, s19, s29",
                "vfma.f32 s11, s22, s29",
                "vldmia {wp}!, {{s24, s25, s26}}",
                "vfma.f32 s0, s14, s24",
                "vfma.f32 s1, s17, s24",
                "vfma.f32 s2, s20, s24",
                "vfma.f32 s3, s23, s24",
                "vfma.f32 s4, s14, s25",
                "vfma.f32 s5, s17, s25",
                "vfma.f32 s6, s20, s25",
                "vfma.f32 s7, s23, s25",
                "vfma.f32 s8, s14, s26",
                "vfma.f32 s9, s17, s26",
                "vfma.f32 s10, s20, s26",
                "vfma.f32 s11, s23, s26",
                "subs {cnt}, {cnt}, #1",
                "bne 2b",
                // Branchless LeakyReLU (alpha = 0.01 in s30)
                "vmul.f32 s12, s0, s30",
                "vmul.f32 s13, s1, s30",
                "vmul.f32 s14, s2, s30",
                "vmul.f32 s15, s3, s30",
                "vmul.f32 s16, s4, s30",
                "vmul.f32 s17, s5, s30",
                "vmul.f32 s18, s6, s30",
                "vmul.f32 s19, s7, s30",
                "vmul.f32 s20, s8, s30",
                "vmul.f32 s21, s9, s30",
                "vmul.f32 s22, s10, s30",
                "vmul.f32 s23, s11, s30",
                "vmaxnm.f32 s0, s0, s12",
                "vmaxnm.f32 s1, s1, s13",
                "vmaxnm.f32 s2, s2, s14",
                "vmaxnm.f32 s3, s3, s15",
                "vmaxnm.f32 s4, s4, s16",
                "vmaxnm.f32 s5, s5, s17",
                "vmaxnm.f32 s6, s6, s18",
                "vmaxnm.f32 s7, s7, s19",
                "vmaxnm.f32 s8, s8, s20",
                "vmaxnm.f32 s9, s9, s21",
                "vmaxnm.f32 s10, s10, s22",
                "vmaxnm.f32 s11, s11, s23",
                // Interleave [oc][f] -> [f][oc] in s12..s23, store act_out, accumulate head
                "vmov.f32 s12, s0",
                "vmov.f32 s13, s4",
                "vmov.f32 s14, s8",
                "vmov.f32 s15, s1",
                "vmov.f32 s16, s5",
                "vmov.f32 s17, s9",
                "vmov.f32 s18, s2",
                "vmov.f32 s19, s6",
                "vmov.f32 s20, s10",
                "vmov.f32 s21, s3",
                "vmov.f32 s22, s7",
                "vmov.f32 s23, s11",
                "vstmia {act}!, {{s12, s13, s14, s15, s16, s17, s18, s19, s20, s21, s22, s23}}",
                "vldmia {head}, {{s0, s1, s2, s3, s4, s5, s6, s7, s8, s9, s10, s11}}",
                "vadd.f32 s0, s0, s12",
                "vadd.f32 s1, s1, s13",
                "vadd.f32 s2, s2, s14",
                "vadd.f32 s3, s3, s15",
                "vadd.f32 s4, s4, s16",
                "vadd.f32 s5, s5, s17",
                "vadd.f32 s6, s6, s18",
                "vadd.f32 s7, s7, s19",
                "vadd.f32 s8, s8, s20",
                "vadd.f32 s9, s9, s21",
                "vadd.f32 s10, s10, s22",
                "vadd.f32 s11, s11, s23",
                "vstmia {head}!, {{s0, s1, s2, s3, s4, s5, s6, s7, s8, s9, s10, s11}}",
                "add {rb}, {rb}, #48",
                "ldr {cnt}, [{args}, #16]",
                "cmp {act}, {cnt}",
                "bne 1b",
                rb = inout(reg) rb_ptr,
                cond = inout(reg) cond_ptr,
                head = inout(reg) head_ptr,
                act = inout(reg) act_ptr,
                args = in(reg) args.as_ptr(),
                wp = out(reg) _,
                offs = out(reg) _,
                cnt = out(reg) _,
                xp = out(reg) _,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                out("s24") _, out("s25") _, out("s26") _, out("s27") _,
                out("s28") _, out("s29") _, out("s30") _,
                options(nostack),
            );
        }
        let _ = (rb_ptr, cond_ptr, head_ptr, act_ptr);
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for q in 0..n_quads {
            let f = q * 4;
            let c0 = cond[f];
            let c1 = cond[f + 1];
            let c2 = cond[f + 2];
            let c3 = cond[f + 3];
            let mut a0_0 = cb[0] + mx[0] * c0;
            let mut a0_1 = cb[1] + mx[1] * c0;
            let mut a0_2 = cb[2] + mx[2] * c0;
            let mut a1_0 = cb[0] + mx[0] * c1;
            let mut a1_1 = cb[1] + mx[1] * c1;
            let mut a1_2 = cb[2] + mx[2] * c1;
            let mut a2_0 = cb[0] + mx[0] * c2;
            let mut a2_1 = cb[1] + mx[1] * c2;
            let mut a2_2 = cb[2] + mx[2] * c2;
            let mut a3_0 = cb[0] + mx[0] * c3;
            let mut a3_1 = cb[1] + mx[1] * c3;
            let mut a3_2 = cb[2] + mx[2] * c3;
            let mut wk = 0usize;
            for &boff in tap_byte_offs {
                let base = (boff as usize) / 4 + f * 3;
                let xk = &rb[base..base + 12];
                for ic in 0..3 {
                    let x0 = xk[ic];
                    let x1 = xk[3 + ic];
                    let x2 = xk[6 + ic];
                    let x3 = xk[9 + ic];
                    let w0 = w_conv[wk];
                    let w1 = w_conv[wk + 1];
                    let w2 = w_conv[wk + 2];
                    a0_0 += w0 * x0;
                    a1_0 += w0 * x1;
                    a2_0 += w0 * x2;
                    a3_0 += w0 * x3;
                    a0_1 += w1 * x0;
                    a1_1 += w1 * x1;
                    a2_1 += w1 * x2;
                    a3_1 += w1 * x3;
                    a0_2 += w2 * x0;
                    a1_2 += w2 * x1;
                    a2_2 += w2 * x2;
                    a3_2 += w2 * x3;
                    wk += 3;
                }
            }
            let lrelu = |v: f32| if v >= 0.0 { v } else { 0.01 * v };
            let act = [
                lrelu(a0_0), lrelu(a0_1), lrelu(a0_2),
                lrelu(a1_0), lrelu(a1_1), lrelu(a1_2),
                lrelu(a2_0), lrelu(a2_1), lrelu(a2_2),
                lrelu(a3_0), lrelu(a3_1), lrelu(a3_2),
            ];
            let ho = f * 3;
            act_out[ho..ho + 12].copy_from_slice(&act);
            for i in 0..12 {
                head[ho + i] += act[i];
            }
        }
    }
}

/// Evaluates an A2-Lite 3x3 residual projection + skip add linearly into `dst[..nf * 3]` (legacy helper).
#[inline(never)]
pub fn a2lite_res3x3_block(
    xin: &[f32],
    act: &[f32],
    lw: &[f32; 9],
    lb: &[f32; 3],
    dst: &mut [f32],
    nf: usize,
) {
    let n3 = nf * 3;
    if nf == 0 || xin.len() < n3 || act.len() < n3 || dst.len() < n3 {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        let mut xin_ptr = xin.as_ptr();
        let mut act_ptr = act.as_ptr();
        let mut dst_ptr = dst.as_mut_ptr();
        let mut pairs = nf >> 1;
        let odd = nf & 1;
        // Safety: `nf * 3 <= min(xin.len(), act.len(), dst.len())`; `lw` has 9 floats, `lb` has 3.
        unsafe {
            core::arch::asm!(
                "vldmia {lw}, {{s16, s17, s18, s19, s20, s21, s22, s23, s24}}",
                "vldmia {lb}, {{s25, s26, s27}}",
                "cbz {pairs}, 3f",
                "2:",
                "vldmia {xin}!, {{s0, s1, s2, s3, s4, s5}}",
                "vldmia {act}!, {{s6, s7, s8, s9, s10, s11}}",
                "vadd.f32 s0, s0, s25",
                "vadd.f32 s1, s1, s26",
                "vadd.f32 s2, s2, s27",
                "vadd.f32 s3, s3, s25",
                "vadd.f32 s4, s4, s26",
                "vadd.f32 s5, s5, s27",
                "vfma.f32 s0, s6, s16",
                "vfma.f32 s1, s6, s17",
                "vfma.f32 s2, s6, s18",
                "vfma.f32 s3, s9, s16",
                "vfma.f32 s4, s9, s17",
                "vfma.f32 s5, s9, s18",
                "vfma.f32 s0, s7, s19",
                "vfma.f32 s1, s7, s20",
                "vfma.f32 s2, s7, s21",
                "vfma.f32 s3, s10, s19",
                "vfma.f32 s4, s10, s20",
                "vfma.f32 s5, s10, s21",
                "vfma.f32 s0, s8, s22",
                "vfma.f32 s1, s8, s23",
                "vfma.f32 s2, s8, s24",
                "vfma.f32 s3, s11, s22",
                "vfma.f32 s4, s11, s23",
                "vfma.f32 s5, s11, s24",
                "vstmia {dst}!, {{s0, s1, s2, s3, s4, s5}}",
                "subs {pairs}, {pairs}, #1",
                "bne 2b",
                "3:",
                "cbz {odd}, 4f",
                "vldmia {xin}!, {{s0, s1, s2}}",
                "vldmia {act}!, {{s6, s7, s8}}",
                "vadd.f32 s0, s0, s25",
                "vadd.f32 s1, s1, s26",
                "vadd.f32 s2, s2, s27",
                "vfma.f32 s0, s6, s16",
                "vfma.f32 s1, s6, s17",
                "vfma.f32 s2, s6, s18",
                "vfma.f32 s0, s7, s19",
                "vfma.f32 s1, s7, s20",
                "vfma.f32 s2, s7, s21",
                "vfma.f32 s0, s8, s22",
                "vfma.f32 s1, s8, s23",
                "vfma.f32 s2, s8, s24",
                "vstmia {dst}!, {{s0, s1, s2}}",
                "4:",
                xin = inout(reg) xin_ptr,
                act = inout(reg) act_ptr,
                dst = inout(reg) dst_ptr,
                pairs = inout(reg) pairs,
                odd = in(reg) odd,
                lw = in(reg) lw.as_ptr(),
                lb = in(reg) lb.as_ptr(),
                out("s0") _, out("s1") _, out("s2") _,
                out("s3") _, out("s4") _, out("s5") _,
                out("s6") _, out("s7") _, out("s8") _,
                out("s9") _, out("s10") _, out("s11") _,
                out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                out("s24") _, out("s25") _, out("s26") _, out("s27") _,
                options(nostack),
            );
        }
        let _ = (xin_ptr, act_ptr, dst_ptr, pairs);
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for t in 0..nf {
            let b = t * 3;
            let a0 = act[b];
            let a1 = act[b + 1];
            let a2 = act[b + 2];
            dst[b] = xin[b] + lb[0] + lw[0] * a0 + lw[3] * a1 + lw[6] * a2;
            dst[b + 1] = xin[b + 1] + lb[1] + lw[1] * a0 + lw[4] * a1 + lw[7] * a2;
            dst[b + 2] = xin[b + 2] + lb[2] + lw[2] * a0 + lw[5] * a1 + lw[8] * a2;
        }
    }
}

/// Evaluates the 16-tap 3-to-1 A2-Lite Conv1d head stage across `n_quads` 4-frame tiles (legacy helper).
#[inline(never)]
pub fn a2lite_head_k16_quads(
    hw: &[f32],
    hbias: f32,
    hbuf: &[f32],
    out: &mut [f32],
    n_quads: usize,
) {
    let n = n_quads * 4;
    if n_quads == 0 || hw.len() < 48 || out.len() < n || hbuf.len() < (n + 15) * 3 {
        return;
    }

    #[cfg(target_arch = "arm")]
    {
        let mut hq_ptr = hbuf.as_ptr();
        let mut out_ptr = out.as_mut_ptr();
        let mut q_cnt = n_quads;
        let hw_base = hw.as_ptr();
        // Safety: sizes checked above; 3 preloaded frames + 16 taps * 3 floats = (n + 15) * 3 floats max.
        unsafe {
            core::arch::asm!(
                "1:",
                "vmov.f32 s0, s19",
                "vmov.f32 s1, s19",
                "vmov.f32 s2, s19",
                "vmov.f32 s3, s19",
                "mov {hp}, {hq}",
                "mov {wp}, {hw}",
                "vldmia {hp}!, {{s4, s5, s6, s7, s8, s9, s10, s11, s12}}",
                "movs {cnt}, #4",
                "2:",
                // Tap +0: window s4..s6, s7..s9, s10..s12, s13..s15
                "vldmia {hp}!, {{s13, s14, s15}}",
                "vldmia {wp}!, {{s16, s17, s18}}",
                "vfma.f32 s0, s4, s16",
                "vfma.f32 s1, s7, s16",
                "vfma.f32 s2, s10, s16",
                "vfma.f32 s3, s13, s16",
                "vfma.f32 s0, s5, s17",
                "vfma.f32 s1, s8, s17",
                "vfma.f32 s2, s11, s17",
                "vfma.f32 s3, s14, s17",
                "vfma.f32 s0, s6, s18",
                "vfma.f32 s1, s9, s18",
                "vfma.f32 s2, s12, s18",
                "vfma.f32 s3, s15, s18",
                // Tap +1: window s7..s9, s10..s12, s13..s15, s4..s6
                "vldmia {hp}!, {{s4, s5, s6}}",
                "vldmia {wp}!, {{s16, s17, s18}}",
                "vfma.f32 s0, s7, s16",
                "vfma.f32 s1, s10, s16",
                "vfma.f32 s2, s13, s16",
                "vfma.f32 s3, s4, s16",
                "vfma.f32 s0, s8, s17",
                "vfma.f32 s1, s11, s17",
                "vfma.f32 s2, s14, s17",
                "vfma.f32 s3, s5, s17",
                "vfma.f32 s0, s9, s18",
                "vfma.f32 s1, s12, s18",
                "vfma.f32 s2, s15, s18",
                "vfma.f32 s3, s6, s18",
                // Tap +2: window s10..s12, s13..s15, s4..s6, s7..s9
                "vldmia {hp}!, {{s7, s8, s9}}",
                "vldmia {wp}!, {{s16, s17, s18}}",
                "vfma.f32 s0, s10, s16",
                "vfma.f32 s1, s13, s16",
                "vfma.f32 s2, s4, s16",
                "vfma.f32 s3, s7, s16",
                "vfma.f32 s0, s11, s17",
                "vfma.f32 s1, s14, s17",
                "vfma.f32 s2, s5, s17",
                "vfma.f32 s3, s8, s17",
                "vfma.f32 s0, s12, s18",
                "vfma.f32 s1, s15, s18",
                "vfma.f32 s2, s6, s18",
                "vfma.f32 s3, s9, s18",
                // Tap +3: window s13..s15, s4..s6, s7..s9, s10..s12
                "vldmia {hp}!, {{s10, s11, s12}}",
                "vldmia {wp}!, {{s16, s17, s18}}",
                "vfma.f32 s0, s13, s16",
                "vfma.f32 s1, s4, s16",
                "vfma.f32 s2, s7, s16",
                "vfma.f32 s3, s10, s16",
                "vfma.f32 s0, s14, s17",
                "vfma.f32 s1, s5, s17",
                "vfma.f32 s2, s8, s17",
                "vfma.f32 s3, s11, s17",
                "vfma.f32 s0, s15, s18",
                "vfma.f32 s1, s6, s18",
                "vfma.f32 s2, s9, s18",
                "vfma.f32 s3, s12, s18",
                "subs {cnt}, {cnt}, #1",
                "bne 2b",
                "vstmia {out}!, {{s0, s1, s2, s3}}",
                "add {hq}, {hq}, #48",
                "subs {qcnt}, {qcnt}, #1",
                "bne 1b",
                hq = inout(reg) hq_ptr,
                out = inout(reg) out_ptr,
                qcnt = inout(reg) q_cnt,
                hw = in(reg) hw_base,
                hp = out(reg) _,
                wp = out(reg) _,
                cnt = out(reg) _,
                in("s19") hbias,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                out("s16") _, out("s17") _, out("s18") _,
                options(nostack),
            );
        }
        let _ = (hq_ptr, out_ptr, q_cnt);
    }

    #[cfg(not(target_arch = "arm"))]
    {
        for q in 0..n_quads {
            let f = q * 4;
            let mut a0 = hbias;
            let mut a1 = hbias;
            let mut a2 = hbias;
            let mut a3 = hbias;
            for k in 0..16 {
                let base = (f + k) * 3;
                let xk = &hbuf[base..base + 12];
                let wk = &hw[k * 3..k * 3 + 3];
                a0 += wk[0] * xk[0] + wk[1] * xk[1] + wk[2] * xk[2];
                a1 += wk[0] * xk[3] + wk[1] * xk[4] + wk[2] * xk[5];
                a2 += wk[0] * xk[6] + wk[1] * xk[7] + wk[2] * xk[8];
                a3 += wk[0] * xk[9] + wk[1] * xk[10] + wk[2] * xk[11];
            }
            out[f] = a0;
            out[f + 1] = a1;
            out[f + 2] = a2;
            out[f + 3] = a3;
        }
    }
}

/// Complex-conjugate-free packed half-spectrum MAC across 64 complex bins (`[f32; 128]`),
/// treating slot 0 as packed real `(DC, Nyquist)` and slots `1..64` as `(re, im)`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn fft_cmac_64_bins(x: &[f32; 128], h: &[f32; 128], acc: &mut [f32; 128]) {
    acc[0] += x[0] * h[0];
    acc[1] += x[1] * h[1];

    #[cfg(target_arch = "arm")]
    {
        let mut xp = unsafe { x.as_ptr().add(2) };
        let mut hp = unsafe { h.as_ptr().add(2) };
        let mut ap = unsafe { acc.as_mut_ptr().add(2) };
        let mut cnt = 15usize; // 15 * 4 = 60 complex bins (bins 1..=60), leaving 3 tail bins (61..=63)
        // Safety: `[2..128]` holds 63 `(re, im)` pairs (126 floats: 15*8 + 3*2).
        unsafe {
            core::arch::asm!(
                "2:",
                "vldmia {xp}!, {{s0, s1, s2, s3, s4, s5, s6, s7}}",
                "vldmia {hp}!, {{s8, s9, s10, s11, s12, s13, s14, s15}}",
                "vldmia {ap}, {{s16, s17, s18, s19, s20, s21, s22, s23}}",
                "vfma.f32 s16, s0, s8",
                "vfma.f32 s17, s0, s9",
                "vfma.f32 s18, s2, s10",
                "vfma.f32 s19, s2, s11",
                "vfma.f32 s20, s4, s12",
                "vfma.f32 s21, s4, s13",
                "vfma.f32 s22, s6, s14",
                "vfma.f32 s23, s6, s15",
                "vfms.f32 s16, s1, s9",
                "vfma.f32 s17, s1, s8",
                "vfms.f32 s18, s3, s11",
                "vfma.f32 s19, s3, s10",
                "vfms.f32 s20, s5, s13",
                "vfma.f32 s21, s5, s12",
                "vfms.f32 s22, s7, s15",
                "vfma.f32 s23, s7, s14",
                "vstmia {ap}!, {{s16, s17, s18, s19, s20, s21, s22, s23}}",
                "subs {cnt}, {cnt}, #1",
                "bne 2b",
                // Tail 3 complex bins (6 floats = bins 61..=63)
                "vldmia {xp}!, {{s0, s1, s2, s3, s4, s5}}",
                "vldmia {hp}!, {{s8, s9, s10, s11, s12, s13}}",
                "vldmia {ap}, {{s16, s17, s18, s19, s20, s21}}",
                "vfma.f32 s16, s0, s8",
                "vfma.f32 s17, s0, s9",
                "vfma.f32 s18, s2, s10",
                "vfma.f32 s19, s2, s11",
                "vfma.f32 s20, s4, s12",
                "vfma.f32 s21, s4, s13",
                "vfms.f32 s16, s1, s9",
                "vfma.f32 s17, s1, s8",
                "vfms.f32 s18, s3, s11",
                "vfma.f32 s19, s3, s10",
                "vfms.f32 s20, s5, s13",
                "vfma.f32 s21, s5, s12",
                "vstmia {ap}!, {{s16, s17, s18, s19, s20, s21}}",
                xp = inout(reg) xp,
                hp = inout(reg) hp,
                ap = inout(reg) ap,
                cnt = inout(reg) cnt,
                out("s0") _, out("s1") _, out("s2") _, out("s3") _,
                out("s4") _, out("s5") _, out("s6") _, out("s7") _,
                out("s8") _, out("s9") _, out("s10") _, out("s11") _,
                out("s12") _, out("s13") _, out("s14") _, out("s15") _,
                out("s16") _, out("s17") _, out("s18") _, out("s19") _,
                out("s20") _, out("s21") _, out("s22") _, out("s23") _,
                options(nostack),
            );
        }
        let _ = (xp, hp, ap, cnt);
    }

    #[cfg(not(target_arch = "arm"))]
    {
        let mut b = 2usize;
        while b < 128 {
            let xr = x[b];
            let xi = x[b + 1];
            let hr = h[b];
            let hi = h[b + 1];
            acc[b] += xr * hr - xi * hi;
            acc[b + 1] += xr * hi + xi * hr;
            b += 2;
        }
    }
}
