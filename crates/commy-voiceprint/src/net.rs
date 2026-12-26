use crate::fbank::MELS;

pub const EMBEDDING_SIZE: usize = 512;
const HEAD_CHANNELS: usize = 32;
const GROWTH: usize = 32;
const BOTTLENECK: usize = 128;
const SEGMENT: usize = 100;
const BLOCKS: [(usize, usize); 3] = [(12, 1), (24, 2), (16, 2)];
const MAGIC: &[u8; 8] = b"CAMPP1\0\0";

pub struct Conv {
    weights: Vec<f32>,
    bias: Vec<f32>,
    outputs: usize,
    taps: usize,
}

pub struct Norm {
    scale: Vec<f32>,
    shift: Vec<f32>,
}

struct DenseLayer {
    norm: Norm,
    squeeze: Conv,
    local: Conv,
    context_in: Conv,
    context_out: Conv,
}

struct Block {
    layers: Vec<DenseLayer>,
    dilation: usize,
    transit_norm: Norm,
    transit: Conv,
}

pub struct Model {
    head: [Conv; 12],
    tdnn: Conv,
    blocks: Vec<Block>,
    dense: Conv,
    dense_norm: Norm,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ModelError {
    Header,
    Truncated,
    Leftover(usize),
}

struct Reader<'a> {
    bytes: &'a [u8],
}

fn half_to_f32(h: u16) -> f32 {
    let sign = u32::from(h >> 15) << 31;
    let exponent = (h >> 10) & 0x1f;
    let mantissa = u32::from(h & 0x3ff);
    let bits = match exponent {
        0 if mantissa == 0 => sign,
        0 => {
            let shift = mantissa.leading_zeros() - 21;
            sign | ((113 - shift) << 23) | ((mantissa << shift) & 0x3ff) << 13
        }
        0x1f => sign | 0x7f80_0000 | (mantissa << 13),
        e => sign | ((u32::from(e) + 112) << 23) | (mantissa << 13),
    };
    f32::from_bits(bits)
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], ModelError> {
        if self.bytes.len() < count {
            return Err(ModelError::Truncated);
        }
        let (head, rest) = self.bytes.split_at(count);
        self.bytes = rest;
        Ok(head)
    }

    fn floats(&mut self, count: usize) -> Result<Vec<f32>, ModelError> {
        Ok(self.take(count * 4)?.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect())
    }

    fn halves(&mut self, count: usize) -> Result<Vec<f32>, ModelError> {
        Ok(self.take(count * 2)?.chunks_exact(2).map(|b| half_to_f32(u16::from_le_bytes([b[0], b[1]]))).collect())
    }

    fn conv(&mut self, outputs: usize, inputs: usize, taps: usize) -> Result<Conv, ModelError> {
        let weights = interleave(&self.halves(outputs * inputs * taps)?, outputs, inputs * taps);
        let bias = self.floats(outputs)?;
        Ok(Conv { weights, bias, outputs, taps })
    }

    fn norm(&mut self, channels: usize) -> Result<Norm, ModelError> {
        Ok(Norm { scale: self.floats(channels)?, shift: self.floats(channels)? })
    }
}

impl Model {
    pub fn parse(bytes: &[u8]) -> Result<Self, ModelError> {
        let mut r = Reader { bytes };
        if r.take(MAGIC.len())? != MAGIC {
            return Err(ModelError::Header);
        }
        let c = HEAD_CHANNELS;
        let mut head = Vec::with_capacity(12);
        head.push(r.conv(c, 1, 9)?);
        for _ in 0..2 {
            head.push(r.conv(c, c, 9)?);
            head.push(r.conv(c, c, 9)?);
            head.push(r.conv(c, c, 1)?);
            head.push(r.conv(c, c, 9)?);
            head.push(r.conv(c, c, 9)?);
        }
        head.push(r.conv(c, c, 9)?);
        let head: [Conv; 12] = head.try_into().map_err(|_| ModelError::Truncated)?;
        let mut channels = BOTTLENECK;
        let tdnn = r.conv(channels, c * MELS / 8, 5)?;
        let mut blocks = Vec::new();
        for (count, dilation) in BLOCKS {
            let mut layers = Vec::with_capacity(count);
            for i in 0..count {
                let inputs = channels + i * GROWTH;
                layers.push(DenseLayer {
                    norm: r.norm(inputs)?,
                    squeeze: r.conv(BOTTLENECK, inputs, 1)?,
                    local: r.conv(GROWTH, BOTTLENECK, 3)?,
                    context_in: r.conv(BOTTLENECK / 2, BOTTLENECK, 1)?,
                    context_out: r.conv(GROWTH, BOTTLENECK / 2, 1)?,
                });
            }
            channels += count * GROWTH;
            let transit_norm = r.norm(channels)?;
            let transit = r.conv(channels / 2, channels, 1)?;
            channels /= 2;
            blocks.push(Block { layers, dilation, transit_norm, transit });
        }
        let dense = r.conv(EMBEDDING_SIZE, channels * 2, 1)?;
        let dense_norm = r.norm(EMBEDDING_SIZE)?;
        if !r.bytes.is_empty() {
            return Err(ModelError::Leftover(r.bytes.len()));
        }
        Ok(Self { head, tdnn, blocks, dense, dense_norm })
    }

    pub fn embed(&self, features: &[f32], frames: usize) -> [f32; EMBEDDING_SIZE] {
        let cols = frames;
        let x = relu(conv2d(&transpose(features, frames, MELS), 1, MELS, cols, &self.head[0], 1).0);
        let (x, rows) = res_block(x, MELS, cols, &self.head[1..4]);
        let (x, rows) = res_block(x, rows, cols, &self.head[4..6]);
        let (x, rows) = res_block(x, rows, cols, &self.head[6..9]);
        let (x, rows) = res_block(x, rows, cols, &self.head[9..11]);
        let (y, out_rows) = conv2d(&x, HEAD_CHANNELS, rows, cols, &self.head[11], 2);
        let mut channels = HEAD_CHANNELS * out_rows;
        let (y, time) = conv1d(&relu(y), channels, cols, &self.tdnn, 2, 1);
        let mut x = relu(y);
        channels = BOTTLENECK;
        for block in &self.blocks {
            x.reserve(block.layers.len() * GROWTH * time);
            for dense in &block.layers {
                let grown = dense.grow(&x, channels, time, block.dilation);
                x.extend_from_slice(&grown);
                channels += GROWTH;
            }
            let normed = block.transit_norm.apply_relu(&x, time);
            x = conv1d(&normed, channels, time, &block.transit, 1, 1).0;
            channels /= 2;
        }
        let x = relu(x);
        let mut stats = vec![0.0f32; channels * 2];
        for (c, row) in x.chunks_exact(time).enumerate() {
            let mean = row.iter().sum::<f32>() / time as f32;
            let var = row.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / (time.max(2) - 1) as f32;
            stats[c] = mean;
            stats[channels + c] = var.sqrt();
        }
        let e = conv1d(&stats, channels * 2, 1, &self.dense, 1, 1).0;
        let mut out = [0.0f32; EMBEDDING_SIZE];
        for (i, o) in out.iter_mut().enumerate() {
            *o = e[i] * self.dense_norm.scale[i] + self.dense_norm.shift[i];
        }
        out
    }
}

impl DenseLayer {
    fn grow(&self, x: &[f32], channels: usize, time: usize, dilation: usize) -> Vec<f32> {
        let normed = self.norm.apply_relu(x, time);
        let h = relu(conv1d(&normed, channels, time, &self.squeeze, 1, 1).0);
        let (mut y, _) = conv1d(&h, BOTTLENECK, time, &self.local, 1, dilation);
        let context = segment_context(&h, BOTTLENECK, time);
        let inner = relu(conv1d(&context, BOTTLENECK, time, &self.context_in, 1, 1).0);
        let gate = conv1d(&inner, BOTTLENECK / 2, time, &self.context_out, 1, 1).0;
        for (v, g) in y.iter_mut().zip(gate) {
            *v *= 1.0 / (1.0 + (-g).exp());
        }
        y
    }
}

impl Norm {
    fn apply_relu(&self, x: &[f32], time: usize) -> Vec<f32> {
        let mut out = x.to_vec();
        for ((row, s), b) in out.chunks_exact_mut(time).zip(&self.scale).zip(&self.shift) {
            for v in row {
                *v = (*v * s + b).max(0.0);
            }
        }
        out
    }
}

fn res_block(x: Vec<f32>, rows: usize, cols: usize, convs: &[Conv]) -> (Vec<f32>, usize) {
    let stride = if convs.len() == 3 { 2 } else { 1 };
    let (a, out_rows) = conv2d(&x, HEAD_CHANNELS, rows, cols, &convs[0], stride);
    let (mut y, _) = conv2d(&relu(a), HEAD_CHANNELS, out_rows, cols, &convs[1], 1);
    let shortcut = match convs.get(2) {
        Some(down) => conv2d(&x, HEAD_CHANNELS, rows, cols, down, stride).0,
        None => x,
    };
    for (v, s) in y.iter_mut().zip(&shortcut) {
        *v = (*v + s).max(0.0);
    }
    (y, out_rows)
}

fn segment_context(h: &[f32], channels: usize, time: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; channels * time];
    for (src, dst) in h.chunks_exact(time).zip(out.chunks_exact_mut(time)) {
        let whole = src.iter().sum::<f32>() / time as f32;
        for (s, d) in src.chunks(SEGMENT).zip(dst.chunks_mut(SEGMENT)) {
            let part = s.iter().sum::<f32>() / s.len() as f32;
            d.fill(whole + part);
        }
    }
    out
}

fn relu(mut x: Vec<f32>) -> Vec<f32> {
    for v in &mut x {
        *v = v.max(0.0);
    }
    x
}

fn transpose(x: &[f32], rows: usize, cols: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; rows * cols];
    for r in 0..rows {
        for c in 0..cols {
            out[c * rows + r] = x[r * cols + c];
        }
    }
    out
}

fn conv2d(x: &[f32], inputs: usize, rows: usize, cols: usize, conv: &Conv, stride: usize) -> (Vec<f32>, usize) {
    let k = if conv.taps == 9 { 3 } else { 1 };
    let pad = k / 2;
    let out_rows = (rows + 2 * pad - k) / stride + 1;
    let positions = out_rows * cols;
    let depth = inputs * k * k;
    let mut columns = vec![0.0f32; depth * positions];
    for c in 0..inputs {
        let plane = &x[c * rows * cols..(c + 1) * rows * cols];
        for i in 0..k {
            for j in 0..k {
                let dst = &mut columns[((c * k + i) * k + j) * positions..][..positions];
                for r in 0..out_rows {
                    let src_row = (r * stride + i) as isize - pad as isize;
                    if src_row < 0 || src_row >= rows as isize {
                        continue;
                    }
                    let src = &plane[src_row as usize * cols..][..cols];
                    let out = &mut dst[r * cols..][..cols];
                    let shift = j as isize - pad as isize;
                    for (t, o) in out.iter_mut().enumerate() {
                        let s = t as isize + shift;
                        if s >= 0 && s < cols as isize {
                            *o = src[s as usize];
                        }
                    }
                }
            }
        }
    }
    (matmul(conv, &columns, depth, positions), out_rows)
}

fn conv1d(x: &[f32], inputs: usize, time: usize, conv: &Conv, stride: usize, dilation: usize) -> (Vec<f32>, usize) {
    let k = conv.taps;
    if k == 1 && stride == 1 {
        return (matmul(conv, x, inputs, time), time);
    }
    let pad = (k - 1) / 2 * dilation;
    let out_time = (time + 2 * pad - dilation * (k - 1) - 1) / stride + 1;
    let depth = inputs * k;
    let mut columns = vec![0.0f32; depth * out_time];
    for c in 0..inputs {
        let src = &x[c * time..(c + 1) * time];
        for tap in 0..k {
            let dst = &mut columns[(c * k + tap) * out_time..][..out_time];
            for (t, o) in dst.iter_mut().enumerate() {
                let s = (t * stride + tap * dilation) as isize - pad as isize;
                if s >= 0 && s < time as isize {
                    *o = src[s as usize];
                }
            }
        }
    }
    (matmul(conv, &columns, depth, out_time), out_time)
}

const TILE_ROWS: usize = 4;
const TILE_COLS: usize = 8;

fn interleave(weights: &[f32], outputs: usize, depth: usize) -> Vec<f32> {
    let blocks = outputs.div_ceil(TILE_ROWS);
    let mut packed = vec![0.0f32; blocks * depth * TILE_ROWS];
    for o in 0..outputs {
        let (block, lane) = (o / TILE_ROWS, o % TILE_ROWS);
        for j in 0..depth {
            packed[(block * depth + j) * TILE_ROWS + lane] = weights[o * depth + j];
        }
    }
    packed
}

fn matmul(conv: &Conv, columns: &[f32], depth: usize, width: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; conv.outputs * width];
    let mut panel = vec![0.0f32; depth * TILE_COLS];
    for t in (0..width).step_by(TILE_COLS) {
        let cols = TILE_COLS.min(width - t);
        for (j, col) in columns.chunks_exact(width).enumerate() {
            let dst = &mut panel[j * TILE_COLS..(j + 1) * TILE_COLS];
            dst[..cols].copy_from_slice(&col[t..t + cols]);
            dst[cols..].fill(0.0);
        }
        for block in 0..conv.outputs.div_ceil(TILE_ROWS) {
            let acc = tile(&conv.weights[block * depth * TILE_ROWS..(block + 1) * depth * TILE_ROWS], &panel);
            for (lane, row) in acc.iter().enumerate() {
                let o = block * TILE_ROWS + lane;
                if o >= conv.outputs {
                    break;
                }
                let bias = conv.bias[o];
                for (dst, v) in out[o * width + t..][..cols].iter_mut().zip(row) {
                    *dst = v + bias;
                }
            }
        }
    }
    out
}

type Acc = [[f32; TILE_COLS]; TILE_ROWS];

#[inline(always)]
fn tile_body(weights: &[f32], panel: &[f32]) -> Acc {
    let mut acc = [[0.0f32; TILE_COLS]; TILE_ROWS];
    for (w, c) in weights.chunks_exact(TILE_ROWS).zip(panel.chunks_exact(TILE_COLS)) {
        let w: &[f32; TILE_ROWS] = w.try_into().expect("a whole weight group");
        let c: &[f32; TILE_COLS] = c.try_into().expect("a whole panel row");
        for (row, weight) in acc.iter_mut().zip(w) {
            for (v, x) in row.iter_mut().zip(c) {
                *v = multiply_add(*weight, *x, *v);
            }
        }
    }
    acc
}

#[cfg(target_arch = "aarch64")]
#[inline(always)]
fn multiply_add(a: f32, b: f32, c: f32) -> f32 {
    a.mul_add(b, c)
}

#[cfg(not(target_arch = "aarch64"))]
#[inline(always)]
fn multiply_add(a: f32, b: f32, c: f32) -> f32 {
    a * b + c
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn tile_avx2(weights: &[f32], panel: &[f32]) -> Acc {
    tile_body(weights, panel)
}

#[cfg(target_arch = "x86_64")]
fn tile(weights: &[f32], panel: &[f32]) -> Acc {
    static AVX2: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *AVX2.get_or_init(|| is_x86_feature_detected!("avx2")) {
        // SAFETY: the CPU reports AVX2, the only feature tile_avx2 enables.
        unsafe { tile_avx2(weights, panel) }
    } else {
        tile_body(weights, panel)
    }
}

#[cfg(not(target_arch = "x86_64"))]
fn tile(weights: &[f32], panel: &[f32]) -> Acc {
    tile_body(weights, panel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_expand_exactly() {
        assert_eq!(half_to_f32(0x3c00), 1.0);
        assert_eq!(half_to_f32(0xc000), -2.0);
        assert_eq!(half_to_f32(0x0000), 0.0);
        assert_eq!(half_to_f32(0x7bff), 65504.0);
        assert_eq!(half_to_f32(0x0001), 5.960_464_5e-8);
        assert_eq!(half_to_f32(0x3555), 0.333_251_95);
        assert!(half_to_f32(0x7c00).is_infinite());
    }

    #[test]
    fn a_short_or_foreign_file_is_refused() {
        assert_eq!(Model::parse(b"nope").err(), Some(ModelError::Truncated));
        assert_eq!(Model::parse(b"NOTCAMPPxxxx").err(), Some(ModelError::Header));
        assert_eq!(Model::parse(MAGIC).err(), Some(ModelError::Truncated));
    }
}
