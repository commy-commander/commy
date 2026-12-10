
#[cfg(not(target_endian = "little"))]
compile_error!("dfn3_rs weights require little-endian storage");

pub const WEIGHTS_SIZE: usize = 5_260_224;

#[cfg(feature = "embedded-model")]
#[repr(C, align(64))]
struct Aligned<T: ?Sized>(T);

#[cfg(feature = "embedded-model")]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".dfn3"))]
static BLOB: Aligned<[u8; WEIGHTS_SIZE]> = Aligned(*include_bytes!("../weights/dfn3.bin"));

#[derive(Clone, Copy, Debug)]
pub struct Model {
    bytes: &'static [u8],
}

impl Model {
    #[cfg(feature = "embedded-model")]
    pub fn embedded() -> Self {
        Self { bytes: &BLOB.0 }
    }

    pub fn from_bytes(bytes: &'static [u8]) -> Result<Self, ModelError> {
        if bytes.len() != WEIGHTS_SIZE {
            return Err(ModelError::Size);
        }
        if !(bytes.as_ptr() as usize).is_multiple_of(64) {
            return Err(ModelError::Alignment);
        }
        Ok(Self { bytes })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelError {
    Size,
    Alignment,
}

impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Size => "weight blob size mismatch",
            Self::Alignment => "weight blob must be aligned to 64 bytes",
        })
    }
}

impl std::error::Error for ModelError {}

#[derive(Clone, Copy)]
pub(crate) enum Data {
    F32(&'static [f32]),
    F16(&'static [u16]),
}

impl Data {
    pub fn len(self) -> usize {
        match self {
            Self::F32(w) => w.len(),
            Self::F16(w) => w.len(),
        }
    }

    fn slice(self, start: usize, len: usize) -> Self {
        match self {
            Self::F32(w) => Self::F32(&w[start..][..len]),
            Self::F16(w) => Self::F16(&w[start..][..len]),
        }
    }
}

pub(crate) fn expand(w: u16) -> f32 {
    const HALF_TO_SINGLE_EXPONENT_SHIFT: f32 = 5.192_297e33;
    let sign = ((w & 0x8000) as u32) << 16;
    let magnitude = f32::from_bits(((w & 0x7fff) as u32) << 13) * HALF_TO_SINGLE_EXPONENT_SHIFT;
    f32::from_bits(sign | magnitude.to_bits())
}

fn widened(halves: &'static [u16]) -> &'static [f32] {
    type Key = (usize, usize);
    static WIDENED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<Key, &'static [f32]>>> = std::sync::OnceLock::new();
    let key = (halves.as_ptr() as usize, halves.len());
    let mut cache = WIDENED.get_or_init(Default::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    cache.entry(key).or_insert_with(|| Box::leak(halves.iter().map(|&w| expand(w)).collect::<Box<[f32]>>()))
}

#[derive(Clone, Copy)]
pub(crate) struct Mat {
    pub k: usize,
    pub n: usize,
    pub w: Data,
}

#[derive(Clone, Copy)]
pub(crate) struct Grouped {
    pub groups: usize,
    pub mat: Mat,
}

impl Grouped {
    pub fn group(&self, g: usize) -> Mat {
        let len = self.mat.k * self.mat.n;
        Mat {
            w: self.mat.w.slice(g * len, len),
            ..self.mat
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Gru {
    pub w: Mat,
    pub r: Mat,
    pub bias_w: &'static [f32],
    pub bias_r: &'static [f32],
}

pub(crate) struct Reader {
    bytes: &'static [u8],
    pub decoder: bool,
    widen_halves: bool,
}

impl Reader {
    pub fn new(model: Model, widen_halves: bool) -> Self {
        Self {
            bytes: model.bytes,
            decoder: false,
            widen_halves,
        }
    }

    fn tensor<T>(&mut self, len: usize) -> &'static [T] {
        let size = len * std::mem::size_of::<T>();
        let (head, rest) = self.bytes.split_at(size.next_multiple_of(64));
        self.bytes = rest;
        // SAFETY: validated tensors start at 64-byte boundaries; T is f32 or u16,
        // both accept every bit pattern. The exporter writes little-endian data.
        unsafe { std::slice::from_raw_parts(head.as_ptr().cast(), len) }
    }

    pub fn take(&mut self, len: usize) -> &'static [f32] {
        self.tensor(len.next_multiple_of(16))
    }

    fn matrix(&mut self, len: usize) -> Data {
        if self.decoder {
            let halves = self.tensor(len);
            if self.widen_halves {
                return Data::F32(widened(halves));
            }
            return Data::F16(halves);
        }
        Data::F32(self.tensor(len))
    }

    pub fn mat(&mut self, k: usize, n: usize) -> Mat {
        let n = n.next_multiple_of(16);
        Mat {
            k,
            n,
            w: self.matrix(k * n),
        }
    }

    pub fn grouped(&mut self, groups: usize, k: usize, n: usize) -> Grouped {
        let n = n.next_multiple_of(16);
        let w = self.matrix(groups * k * n);
        Grouped {
            groups,
            mat: Mat { k, n, w },
        }
    }

    pub fn gru(&mut self, inputs: usize) -> Gru {
        Gru {
            w: self.mat(inputs, 768),
            r: self.mat(256, 768),
            bias_w: self.take(768),
            bias_r: self.take(768),
        }
    }

    pub fn finish(self) {
        assert!(self.bytes.is_empty(), "weight blob layout mismatch");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expand_by_cases(w: u16) -> f32 {
        let sign = ((w & 0x8000) as u32) << 16;
        let exp = (w >> 10) & 31;
        let mantissa = (w & 1023) as u32;
        let value = match exp {
            0 => (mantissa as f32 * (1.0 / 16_777_216.0)).to_bits(),
            _ => ((exp as u32 + 112) << 23) | (mantissa << 13),
        };
        f32::from_bits(sign | value)
    }

    #[test]
    fn every_finite_half_expands_exactly() {
        for w in 0..=u16::MAX {
            if (w >> 10) & 31 == 31 {
                continue;
            }
            assert_eq!(expand(w).to_bits(), expand_by_cases(w).to_bits(), "half {w:#06x}");
        }
    }

    #[test]
    fn widened_halves_are_exact_and_made_once() {
        let halves: &'static [u16] = Box::leak(vec![0x3c00u16, 0xbc00, 0x0001, 0x7bff, 0x3555].into_boxed_slice());
        let first = widened(halves);
        let again = widened(halves);
        assert_eq!(first.as_ptr(), again.as_ptr());
        for (&h, &w) in halves.iter().zip(first) {
            assert_eq!(w.to_bits(), expand(h).to_bits());
        }
    }

    #[test]
    fn the_embedded_weights_load() {
        let bytes = &BLOB.0;
        assert_eq!(bytes.len(), WEIGHTS_SIZE);
        assert!(Model::from_bytes(bytes).is_ok());
    }
}
