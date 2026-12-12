
use crate::weights::{Data, Mat};

#[derive(Clone, Copy)]
pub(crate) struct Simd {
    avx2: bool,
}

impl Simd {
    pub fn new() -> Self {
        #[cfg(target_arch = "x86_64")]
        let avx2 = is_x86_feature_detected!("avx2")
            && is_x86_feature_detected!("fma")
            && is_x86_feature_detected!("f16c");
        #[cfg(not(target_arch = "x86_64"))]
        let avx2 = false;
        Self { avx2 }
    }

    pub fn reads_halves_fast(self) -> bool {
        self.avx2
    }

    #[allow(clippy::too_many_arguments)]
    pub fn gemm(
        self,
        m: usize,
        a: &[f32],
        lda: usize,
        w: &Mat,
        bias: Option<&[f32]>,
        acc: bool,
        relu: bool,
        out: &mut [f32],
        ldo: usize,
    ) {
        assert!(m == 1 || m.is_multiple_of(4));
        assert!(a.len() >= (m - 1) * lda + w.k && out.len() >= (m - 1) * ldo + w.n);
        assert!(w.w.len() == w.k * w.n && bias.is_none_or(|b| b.len() >= w.n));
        macro_rules! run {
            ($weights:expr, $expand:expr, $half:literal) => {{
                let weights = $weights;
                #[cfg(target_arch = "x86_64")]
                if self.avx2 {
                    // SAFETY: CPU support checked at construction; bounds asserted above.
                    return unsafe {
                        x86::gemm::<$half>(
                            m,
                            a,
                            lda,
                            w.k,
                            w.n,
                            weights.as_ptr().cast(),
                            bias,
                            acc,
                            relu,
                            out,
                            ldo,
                        )
                    };
                }
                portable::gemm(m, a, lda, w.k, w.n, weights, $expand, bias, acc, relu, out, ldo);
            }};
        }
        match w.w {
            Data::F32(weights) => run!(weights, std::convert::identity, false),
            Data::F16(weights) => run!(weights, crate::weights::expand, true),
        }
    }

    pub fn gru_gates(self, gi: &[f32; 768], gh: &[f32; 768], h: &mut [f32; 256]) {
        #[cfg(target_arch = "x86_64")]
        if self.avx2 {
            // SAFETY: CPU support checked at construction; fixed sizes.
            return unsafe { x86::gru_gates(gi, gh, h) };
        }
        for j in 0..256 {
            let z = sigmoid(gi[j] + gh[j]);
            let r = sigmoid(gi[256 + j] + gh[256 + j]);
            let n = (gi[512 + j] + r * gh[512 + j]).tanh();
            h[j] = n + z * (h[j] - n);
        }
    }

    pub fn tanh(self, x: &mut [f32]) {
        #[cfg(target_arch = "x86_64")]
        if self.avx2 {
            // SAFETY: CPU support checked at construction.
            return unsafe { x86::tanh_slice(x) };
        }
        x.iter_mut().for_each(|v| *v = v.tanh());
    }
}

mod portable {
    const TILE: usize = 16;

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub(super) fn gemm<W: Copy>(
        m: usize,
        a: &[f32],
        lda: usize,
        k: usize,
        n: usize,
        weights: &[W],
        expand: impl Fn(W) -> f32 + Copy,
        bias: Option<&[f32]>,
        acc: bool,
        relu: bool,
        out: &mut [f32],
        ldo: usize,
    ) {
        for t in 0..n / TILE {
            let tile = &weights[t * k * TILE..(t + 1) * k * TILE];
            for r in 0..m {
                let row = &a[r * lda..r * lda + k];
                let mut sum = [0.0f32; TILE];
                for (x, w) in row.iter().zip(tile.chunks_exact(TILE)) {
                    for (s, &w) in sum.iter_mut().zip(w) {
                        *s += x * expand(w);
                    }
                }
                let o = &mut out[r * ldo + t * TILE..r * ldo + (t + 1) * TILE];
                for (j, (o, s)) in o.iter_mut().zip(sum).enumerate() {
                    let v = s + bias.map_or(0.0, |b| b[t * TILE + j]) + if acc { *o } else { 0.0 };
                    *o = if relu { v.max(0.0) } else { v };
                }
            }
        }
    }
}

pub(crate) fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

#[cfg(target_arch = "x86_64")]
mod x86 {
    use core::arch::x86_64::*;

    #[target_feature(enable = "avx2,fma,f16c")]
    #[allow(clippy::too_many_arguments)]
    unsafe fn tile<const R: usize, const T: usize, const HALF: bool>(
        k: usize,
        a: *const f32,
        lda: usize,
        w: *const u8,
        bias: *const f32,
        acc: bool,
        relu: bool,
        out: *mut f32,
        ldo: usize,
    ) {
        unsafe {
            let mut sum = [[[_mm256_setzero_ps(); 2]; T]; R];
            for i in 0..k {
                for t in 0..T {
                    let p = w.add((t * k + i) * 16 * if HALF { 2 } else { 4 });
                    let v = if HALF {
                        [
                            _mm256_cvtph_ps(_mm_load_si128(p.cast())),
                            _mm256_cvtph_ps(_mm_load_si128(p.add(16).cast())),
                        ]
                    } else {
                        [_mm256_load_ps(p.cast()), _mm256_load_ps(p.add(32).cast())]
                    };
                    for (r, row) in sum.iter_mut().enumerate() {
                        let x = _mm256_set1_ps(*a.add(r * lda + i));
                        row[t][0] = _mm256_fmadd_ps(x, v[0], row[t][0]);
                        row[t][1] = _mm256_fmadd_ps(x, v[1], row[t][1]);
                    }
                }
            }
            for (r, row) in sum.iter().enumerate() {
                for (t, s) in row.iter().enumerate() {
                    for (h, &v) in s.iter().enumerate() {
                        let o = out.add(r * ldo + t * 16 + h * 8);
                        let mut v = v;
                        if !bias.is_null() {
                            v = _mm256_add_ps(v, _mm256_loadu_ps(bias.add(t * 16 + h * 8)));
                        }
                        if acc {
                            v = _mm256_add_ps(v, _mm256_loadu_ps(o));
                        }
                        if relu {
                            v = _mm256_max_ps(v, _mm256_setzero_ps());
                        }
                        _mm256_storeu_ps(o, v);
                    }
                }
            }
        }
    }

    #[target_feature(enable = "avx2,fma,f16c")]
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn gemm<const HALF: bool>(
        m: usize,
        a: &[f32],
        lda: usize,
        k: usize,
        n: usize,
        wp: *const u8,
        bias: Option<&[f32]>,
        acc: bool,
        relu: bool,
        out: &mut [f32],
        ldo: usize,
    ) {
        let tiles = n / 16;
        let bytes = if HALF { 2 } else { 4 };
        let (a, o) = (a.as_ptr(), out.as_mut_ptr());
        let bias = |t: usize| bias.map_or(std::ptr::null(), |b| b[t * 16..].as_ptr());
        unsafe {
            if m == 1 {
                let mut t = 0;
                while t + 4 <= tiles {
                    tile::<1, 4, HALF>(
                        k,
                        a,
                        0,
                        wp.add(t * k * 16 * bytes),
                        bias(t),
                        acc,
                        relu,
                        o.add(t * 16),
                        0,
                    );
                    t += 4;
                }
                while t + 2 <= tiles {
                    tile::<1, 2, HALF>(
                        k,
                        a,
                        0,
                        wp.add(t * k * 16 * bytes),
                        bias(t),
                        acc,
                        relu,
                        o.add(t * 16),
                        0,
                    );
                    t += 2;
                }
                if t < tiles {
                    tile::<1, 1, HALF>(
                        k,
                        a,
                        0,
                        wp.add(t * k * 16 * bytes),
                        bias(t),
                        acc,
                        relu,
                        o.add(t * 16),
                        0,
                    );
                }
            } else {
                for t in 0..tiles {
                    for r in (0..m).step_by(4) {
                        let (a, o) = (a.add(r * lda), o.add(r * ldo + t * 16));
                        tile::<4, 1, HALF>(
                            k,
                            a,
                            lda,
                            wp.add(t * k * 16 * bytes),
                            bias(t),
                            acc,
                            relu,
                            o,
                            ldo,
                        );
                    }
                }
            }
        }
    }

    #[target_feature(enable = "avx2,fma")]
    fn exp(x: __m256) -> __m256 {
        let x = _mm256_min_ps(
            _mm256_max_ps(x, _mm256_set1_ps(-87.0)),
            _mm256_set1_ps(88.0),
        );
        let n = _mm256_round_ps::<{ _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC }>(
            _mm256_mul_ps(x, _mm256_set1_ps(std::f32::consts::LOG2_E)),
        );
        let f = _mm256_fnmadd_ps(n, _mm256_set1_ps(0.693_359_4), x);
        let f = _mm256_fnmadd_ps(n, _mm256_set1_ps(-2.121_944_4e-4), f);
        let mut p = _mm256_set1_ps(1.987_569_1e-4);
        for c in [
            1.398_199_9e-3,
            8.333_452e-3,
            4.166_579_6e-2,
            1.666_666_5e-1,
            0.5,
        ] {
            p = _mm256_fmadd_ps(p, f, _mm256_set1_ps(c));
        }
        let y = _mm256_fmadd_ps(
            p,
            _mm256_mul_ps(f, f),
            _mm256_add_ps(f, _mm256_set1_ps(1.0)),
        );
        let scale = _mm256_slli_epi32::<23>(_mm256_add_epi32(
            _mm256_cvtps_epi32(n),
            _mm256_set1_epi32(127),
        ));
        _mm256_mul_ps(y, _mm256_castsi256_ps(scale))
    }

    #[target_feature(enable = "avx2,fma")]
    fn sigmoid(x: __m256) -> __m256 {
        let one = _mm256_set1_ps(1.0);
        _mm256_div_ps(
            one,
            _mm256_add_ps(one, exp(_mm256_sub_ps(_mm256_setzero_ps(), x))),
        )
    }

    #[target_feature(enable = "avx2,fma")]
    fn tanh(x: __m256) -> __m256 {
        let two = _mm256_set1_ps(2.0);
        _mm256_fmsub_ps(two, sigmoid(_mm256_mul_ps(two, x)), _mm256_set1_ps(1.0))
    }

    #[target_feature(enable = "avx2,fma")]
    pub(super) unsafe fn gru_gates(gi: &[f32; 768], gh: &[f32; 768], h: &mut [f32; 256]) {
        let (gi, gh, hp) = (gi.as_ptr(), gh.as_ptr(), h.as_mut_ptr());
        for j in (0..256).step_by(8) {
            unsafe {
                let ld = |p: *const f32, o: usize| _mm256_loadu_ps(p.add(o + j));
                let z = sigmoid(_mm256_add_ps(ld(gi, 0), ld(gh, 0)));
                let r = sigmoid(_mm256_add_ps(ld(gi, 256), ld(gh, 256)));
                let n = tanh(_mm256_fmadd_ps(r, ld(gh, 512), ld(gi, 512)));
                let old = _mm256_loadu_ps(hp.add(j));
                _mm256_storeu_ps(hp.add(j), _mm256_fmadd_ps(z, _mm256_sub_ps(old, n), n));
            }
        }
    }

    #[target_feature(enable = "avx2,fma")]
    pub(super) unsafe fn tanh_slice(x: &mut [f32]) {
        let (chunks, tail) = x.as_chunks_mut::<8>();
        for c in chunks {
            unsafe { _mm256_storeu_ps(c.as_mut_ptr(), tanh(_mm256_loadu_ps(c.as_ptr()))) };
        }
        tail.iter_mut().for_each(|v| *v = v.tanh());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(count: usize, seed: u32) -> Vec<f32> {
        let mut state = seed;
        (0..count)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect()
    }

    fn aligned<T: Copy + Default>(values: &[T]) -> &'static [T] {
        const WEIGHT_ALIGNMENT: usize = 64;
        let room = WEIGHT_ALIGNMENT / std::mem::size_of::<T>();
        let buffer: &'static mut [T] = Box::leak(vec![T::default(); values.len() + room].into_boxed_slice());
        let start = buffer.as_ptr().align_offset(WEIGHT_ALIGNMENT);
        let slot = &mut buffer[start..start + values.len()];
        slot.copy_from_slice(values);
        slot
    }

    fn halves(values: &[f32]) -> Vec<u16> {
        values
            .iter()
            .map(|v| {
                let bits = v.to_bits();
                let sign = ((bits >> 16) & 0x8000) as u16;
                let exponent = ((bits >> 23) & 0xff) as i32 - 127 + 15;
                if exponent <= 0 {
                    sign
                } else {
                    sign | ((exponent as u16) << 10) | ((bits >> 13) & 0x3ff) as u16
                }
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn reference(m: usize, a: &[f32], k: usize, n: usize, weight: impl Fn(usize, usize) -> f32, bias: &[f32], out: &[f32], relu: bool) -> Vec<f32> {
        (0..m * n)
            .map(|cell| {
                let (r, c) = (cell / n, cell % n);
                let sum = (0..k).map(|i| a[r * k + i] * weight(i, c)).sum::<f32>() + bias[c] + out[cell];
                if relu { sum.max(0.0) } else { sum }
            })
            .collect()
    }

    fn check(simd: Simd, m: usize, k: usize, n: usize, half: bool) {
        let a = numbers(m * k, 1);
        let packed = numbers(k * n, 2);
        let bias = numbers(n, 3);
        let start = numbers(m * n, 4);
        let data = if half {
            Data::F16(aligned(&halves(&packed)))
        } else {
            Data::F32(aligned(&packed))
        };
        let w = Mat { k, n, w: data };
        let weight = |i: usize, c: usize| match w.w {
            Data::F32(v) => v[c / 16 * k * 16 + i * 16 + c % 16],
            Data::F16(v) => crate::weights::expand(v[c / 16 * k * 16 + i * 16 + c % 16]),
        };
        for relu in [false, true] {
            let mut out = start.clone();
            simd.gemm(m, &a, k, &w, Some(&bias), true, relu, &mut out, n);
            let expected = reference(m, &a, k, n, weight, &bias, &start, relu);
            for (got, want) in out.iter().zip(&expected) {
                assert!((got - want).abs() < 1e-4, "m {m} k {k} n {n} half {half} relu {relu}: {got} vs {want}");
            }
        }
    }

    #[test]
    fn the_portable_kernel_matches_a_plain_matrix_product() {
        let portable = Simd { avx2: false };
        for (m, k, n) in [(1, 7, 16), (1, 96, 64), (4, 33, 48), (8, 256, 32)] {
            check(portable, m, k, n, false);
            check(portable, m, k, n, true);
        }
    }

    #[test]
    fn the_detected_kernel_matches_a_plain_matrix_product() {
        let detected = Simd::new();
        for (m, k, n) in [(1, 7, 16), (1, 96, 112), (4, 33, 48), (8, 256, 32)] {
            check(detected, m, k, n, false);
            check(detected, m, k, n, true);
        }
    }

    #[test]
    fn gates_and_tanh_agree_with_the_plain_formulas() {
        let simd = Simd::new();
        let gi: [f32; 768] = numbers(768, 5).iter().map(|v| v * 8.0).collect::<Vec<_>>().try_into().unwrap();
        let gh: [f32; 768] = numbers(768, 6).iter().map(|v| v * 8.0).collect::<Vec<_>>().try_into().unwrap();
        let start: [f32; 256] = numbers(256, 7).try_into().unwrap();
        let mut h = start;
        simd.gru_gates(&gi, &gh, &mut h);
        for j in 0..256 {
            let z = sigmoid(gi[j] + gh[j]);
            let r = sigmoid(gi[256 + j] + gh[256 + j]);
            let n = (gi[512 + j] + r * gh[512 + j]).tanh();
            assert!((h[j] - (n + z * (start[j] - n))).abs() < 1e-5);
        }
        let mut x: Vec<f32> = numbers(37, 8).iter().map(|v| v * 20.0).collect();
        let plain: Vec<f32> = x.iter().map(|v| v.tanh()).collect();
        simd.tanh(&mut x);
        for (got, want) in x.iter().zip(plain) {
            assert!((got - want).abs() < 1e-5);
        }
    }
}
