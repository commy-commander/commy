use image::RgbaImage;

const ONE: u32 = 1 << 14;
const CHANNELS: usize = 4;

struct Tap {
    start: usize,
    weights: Vec<u32>,
}

fn taps(from_len: u32, to_len: u32) -> Vec<Tap> {
    let scale = from_len as f64 / to_len as f64;
    (0..to_len)
        .map(|i| {
            let from = i as f64 * scale;
            let to = from + scale;
            let start = from.floor() as usize;
            let end = (to.ceil() as usize).clamp(start + 1, from_len as usize);
            let covered: Vec<f64> = (start..end).map(|s| ((s + 1) as f64).min(to) - (s as f64).max(from)).collect();
            let total: f64 = covered.iter().sum();
            let mut weights: Vec<u32> = covered.iter().map(|c| (c / total * ONE as f64).round() as u32).collect();
            let sum: u32 = weights.iter().sum();
            if let Some(last) = weights.last_mut() {
                *last = (*last + ONE).saturating_sub(sum);
            }
            Tap { start, weights }
        })
        .collect()
}

fn to_u8(acc: u32) -> u8 {
    ((acc + ONE / 2) >> 14).min(255) as u8
}

fn resize_rows(src: &[u8], src_width: usize, rows: usize, cols: &[Tap]) -> Vec<u8> {
    let out_stride = cols.len() * CHANNELS;
    let mut out = vec![0u8; out_stride * rows];
    for (line, dst) in src.chunks_exact(src_width * CHANNELS).zip(out.chunks_exact_mut(out_stride)) {
        for (tap, pixel) in cols.iter().zip(dst.chunks_exact_mut(CHANNELS)) {
            let mut acc = [0u32; CHANNELS];
            let span = &line[tap.start * CHANNELS..(tap.start + tap.weights.len()) * CHANNELS];
            for (weight, source) in tap.weights.iter().zip(span.chunks_exact(CHANNELS)) {
                for c in 0..CHANNELS {
                    acc[c] += source[c] as u32 * weight;
                }
            }
            for c in 0..CHANNELS {
                pixel[c] = to_u8(acc[c]);
            }
        }
    }
    out
}

fn resize_columns(src: &[u8], stride: usize, rows: &[Tap]) -> Vec<u8> {
    let mut out = vec![0u8; stride * rows.len()];
    let mut acc = vec![0u32; stride];
    for (tap, dst) in rows.iter().zip(out.chunks_exact_mut(stride)) {
        acc.fill(0);
        for (k, weight) in tap.weights.iter().enumerate() {
            let line = &src[(tap.start + k) * stride..(tap.start + k + 1) * stride];
            for (a, s) in acc.iter_mut().zip(line) {
                *a += *s as u32 * weight;
            }
        }
        for (d, a) in dst.iter_mut().zip(&acc) {
            *d = to_u8(*a);
        }
    }
    out
}

pub fn area_resize(src: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    let (width, height) = (width.max(1), height.max(1));
    let narrower = resize_rows(src.as_raw(), src.width() as usize, src.height() as usize, &taps(src.width(), width));
    let pixels = resize_columns(&narrower, width as usize * CHANNELS, &taps(src.height(), height));
    RgbaImage::from_raw(width, height, pixels).expect("buffer sized for the image")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_solid_colour() {
        let src = RgbaImage::from_pixel(2560, 1440, image::Rgba([12, 200, 99, 255]));
        let out = area_resize(&src, 1600, 900);
        assert_eq!(out.dimensions(), (1600, 900));
        assert!(out.pixels().all(|p| p.0 == [12, 200, 99, 255]));
    }

    #[test]
    fn averages_the_pixels_each_output_pixel_covers() {
        let src = RgbaImage::from_fn(3, 1, |x, _| image::Rgba([[0, 90, 180][x as usize], 0, 0, 255]));
        let out = area_resize(&src, 2, 1);
        assert_eq!(out.get_pixel(0, 0).0, [30, 0, 0, 255]);
        assert_eq!(out.get_pixel(1, 0).0, [150, 0, 0, 255]);
    }

    #[test]
    fn weights_of_every_tap_add_up_to_one() {
        for (from, to) in [(2560, 1600), (1920, 1600), (1440, 900), (7, 3), (5, 5)] {
            for tap in taps(from, to) {
                assert_eq!(tap.weights.iter().sum::<u32>(), ONE, "{from} to {to}");
                assert!(tap.start + tap.weights.len() <= from as usize);
            }
        }
    }
}
