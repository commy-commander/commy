use anyhow::Result;
use image::RgbaImage;
use rayon::prelude::*;

#[cfg(windows)]
mod media_foundation;
#[cfg(target_os = "macos")]
mod video_toolbox;
#[cfg(all(target_os = "linux", feature = "vaapi"))]
mod va_api;

const H264_IDR: u8 = 5;
const H264_SPS: u8 = 7;
const H264_PPS: u8 = 8;
const START_CODE: [u8; 4] = [0, 0, 0, 1];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nv12 {
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedPicture {
    pub keyframe: bool,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncoderSettings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bits_per_second: u32,
}

impl EncoderSettings {
    pub fn for_size(width: u32, height: u32, fps: u32) -> Self {
        let (width, height) = (even(width), even(height));
        Self { width, height, fps, bits_per_second: bitrate_for(width, height, fps) }
    }

    pub fn within(self, limit: Option<u32>) -> Self {
        Self { bits_per_second: self.bits_per_second.min(limit.unwrap_or(u32::MAX)), ..self }
    }

    pub fn width_within(&self, limit: u32) -> u32 {
        let share = f64::from(limit) / f64::from(self.bits_per_second.max(1));
        if share >= 1.0 {
            return self.width;
        }
        let shrunk = f64::from(self.width) * share.powf(0.5 / BITRATE_SCALE_POWER);
        (shrunk as u32 / WHOLE_BLOCK * WHOLE_BLOCK).max(LEAST_SHRUNK_WIDTH.min(self.width))
    }

    pub fn keyframe_every(&self) -> u32 {
        self.fps.max(1) * KEYFRAME_EVERY_SECONDS
    }
}

pub trait VideoEncoder: Send {
    fn encode(&mut self, frame: &Nv12, force_keyframe: bool) -> Result<Vec<EncodedPicture>>;
    fn name(&self) -> &str;
}

pub fn open_h264(settings: EncoderSettings) -> Result<Box<dyn VideoEncoder>> {
    #[cfg(windows)]
    {
        media_foundation::open(settings)
    }
    #[cfg(target_os = "macos")]
    {
        video_toolbox::open(settings)
    }
    #[cfg(all(target_os = "linux", feature = "vaapi"))]
    {
        va_api::open(settings)
    }
    #[cfg(not(any(windows, target_os = "macos", all(target_os = "linux", feature = "vaapi"))))]
    {
        let _ = settings;
        anyhow::bail!("no hardware H.264 encoder on this platform yet")
    }
}

const FULL_HD_60_BITS: f64 = 8_000_000.0;
const FULL_HD_60_PIXELS_PER_SECOND: f64 = 1920.0 * 1080.0 * 60.0;
const BITRATE_SCALE_POWER: f64 = 0.75;
const MIN_BITS: f64 = 1_500_000.0;
const MAX_BITS: f64 = 40_000_000.0;
const KEYFRAME_EVERY_SECONDS: u32 = 10;
const LEAST_SHRUNK_WIDTH: u32 = 640;
const WHOLE_BLOCK: u32 = 16;

pub fn bitrate_for(width: u32, height: u32, fps: u32) -> u32 {
    let pixels_per_second = width as f64 * height as f64 * fps.max(1) as f64;
    let scaled = FULL_HD_60_BITS * (pixels_per_second / FULL_HD_60_PIXELS_PER_SECOND).powf(BITRATE_SCALE_POWER);
    scaled.clamp(MIN_BITS, MAX_BITS) as u32
}

fn even(value: u32) -> u32 {
    (value & !1).max(2)
}

fn edge_extended_to_two(image: &RgbaImage) -> RgbaImage {
    let (width, height) = (image.width().max(2), image.height().max(2));
    let last = |value: u32, size: u32| value.min(size.saturating_sub(1));
    RgbaImage::from_fn(width, height, |x, y| {
        if image.width() == 0 || image.height() == 0 {
            return image::Rgba([0, 0, 0, 255]);
        }
        *image.get_pixel(last(x, image.width()), last(y, image.height()))
    })
}

pub fn rgba_to_nv12(image: &RgbaImage) -> Nv12 {
    if image.width() < 2 || image.height() < 2 {
        return rgba_to_nv12(&edge_extended_to_two(image));
    }
    let (width, height) = (even(image.width()), even(image.height()));
    let (w, h) = (width as usize, height as usize);
    let stride = image.width() as usize * 4;
    let raw = image.as_raw();
    let mut bytes = vec![0u8; w * h * 3 / 2];
    let (luma, chroma) = bytes.split_at_mut(w * h);
    luma.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let src = &raw[y * stride..];
        for (x, out) in row.iter_mut().enumerate() {
            let p = &src[x * 4..x * 4 + 3];
            *out = luma_of(p[0], p[1], p[2]);
        }
    });
    chroma.par_chunks_mut(w).enumerate().for_each(|(cy, row)| {
        let top = &raw[2 * cy * stride..];
        let bottom = &raw[(2 * cy + 1) * stride..];
        for cx in 0..w / 2 {
            let mut sum = [0u32; 3];
            for src in [&top[cx * 8..cx * 8 + 8], &bottom[cx * 8..cx * 8 + 8]] {
                for c in 0..3 {
                    sum[c] += src[c] as u32 + src[4 + c] as u32;
                }
            }
            let [r, g, b] = sum.map(|s| ((s + 2) / 4) as u8);
            row[cx * 2] = blue_difference(r, g, b);
            row[cx * 2 + 1] = red_difference(r, g, b);
        }
    });
    Nv12 { width, height, bytes }
}

fn luma_of(r: u8, g: u8, b: u8) -> u8 {
    ((47 * r as u32 + 157 * g as u32 + 16 * b as u32 + 128) / 256 + 16) as u8
}

fn blue_difference(r: u8, g: u8, b: u8) -> u8 {
    ((-26 * r as i32 - 87 * g as i32 + 112 * b as i32 + 128) / 256 + 128) as u8
}

fn red_difference(r: u8, g: u8, b: u8) -> u8 {
    ((112 * r as i32 - 102 * g as i32 - 10 * b as i32 + 128) / 256 + 128) as u8
}

pub fn h264_units(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut at = 0;
    while at + 3 <= data.len() {
        let code = match data[at..] {
            [0, 0, 1, ..] => 3,
            [0, 0, 0, 1, ..] => 4,
            _ => 0,
        };
        if code > 0 {
            starts.push((at, at + code));
            at += code;
        } else {
            at += 1;
        }
    }
    starts
        .iter()
        .enumerate()
        .map(|(i, &(_, body))| &data[body..starts.get(i + 1).map_or(data.len(), |next| next.0)])
        .collect()
}

fn unit_type(unit: &[u8]) -> Option<u8> {
    unit.first().map(|header| header & 0x1f)
}

pub fn annex_b_from_length_prefixed(data: &[u8], length_size: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    let mut at = 0;
    while at + length_size <= data.len() {
        let length = data[at..at + length_size].iter().fold(0usize, |len, byte| (len << 8) | *byte as usize);
        at += length_size;
        let Some(unit) = data.get(at..at + length) else { break };
        out.extend_from_slice(&START_CODE);
        out.extend_from_slice(unit);
        at += length;
    }
    out
}

pub fn is_h264_keyframe(data: &[u8]) -> bool {
    h264_units(data).iter().any(|unit| unit_type(unit) == Some(H264_IDR))
}

#[derive(Default)]
pub struct ParameterSets {
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
}

impl ParameterSets {
    pub fn learn(&mut self, data: &[u8]) {
        for unit in h264_units(data) {
            match unit_type(unit) {
                Some(H264_SPS) => self.sps = Some(unit.to_vec()),
                Some(H264_PPS) => self.pps = Some(unit.to_vec()),
                _ => {}
            }
        }
    }

    pub fn complete(&mut self, picture: EncodedPicture) -> EncodedPicture {
        self.learn(&picture.data);
        let carries_sps = h264_units(&picture.data).iter().any(|unit| unit_type(unit) == Some(H264_SPS));
        let (Some(sps), Some(pps)) = (&self.sps, &self.pps) else { return picture };
        if !picture.keyframe || carries_sps {
            return picture;
        }
        let mut data = Vec::with_capacity(picture.data.len() + sps.len() + pps.len() + 8);
        for unit in [sps, pps] {
            data.extend_from_slice(&START_CODE);
            data.extend_from_slice(unit);
        }
        data.extend_from_slice(&picture.data);
        EncodedPicture { keyframe: true, data }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPS: [u8; 9] = [0, 0, 0, 1, 0x67, 0x64, 0x00, 0x34, 0xac];
    const PPS: [u8; 7] = [0, 0, 0, 1, 0x68, 0xee, 0x3c];
    const IDR: [u8; 6] = [0, 0, 1, 0x65, 0x88, 0x84];
    const SLICE: [u8; 5] = [0, 0, 1, 0x41, 0x9a];

    fn joined(parts: &[&[u8]]) -> Vec<u8> {
        parts.concat()
    }

    #[test]
    fn a_capture_one_pixel_wide_or_high_still_converts() {
        for (width, height) in [(1, 1), (1, 40), (40, 1), (0, 0), (3, 1)] {
            let frame = rgba_to_nv12(&RgbaImage::from_pixel(width, height, image::Rgba([128, 128, 128, 255])));
            assert!(frame.width >= 2 && frame.height >= 2, "{width}x{height}");
            assert_eq!(frame.bytes.len(), (frame.width * frame.height * 3 / 2) as usize, "{width}x{height}");
        }
    }

    #[test]
    fn nv12_keeps_grey_neutral_and_matches_bt709_for_colours() {
        let grey = rgba_to_nv12(&RgbaImage::from_pixel(4, 2, image::Rgba([128, 128, 128, 255])));
        assert_eq!(grey.bytes.len(), 4 * 2 * 3 / 2);
        assert!(grey.bytes[..8].iter().all(|&y| (125..=128).contains(&y)));
        assert!(grey.bytes[8..].iter().all(|&c| c == 128));
        let white = rgba_to_nv12(&RgbaImage::from_pixel(2, 2, image::Rgba([255, 255, 255, 255])));
        assert_eq!(white.bytes[0], 235);
        let black = rgba_to_nv12(&RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 0, 255])));
        assert_eq!(black.bytes[0], 16);
        let red = rgba_to_nv12(&RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255])));
        assert!(red.bytes[5] > 200, "red pushes the red difference up, got {}", red.bytes[5]);
        assert!(red.bytes[4] < 128);
    }

    #[test]
    fn odd_sizes_lose_one_edge_row_or_column() {
        let frame = rgba_to_nv12(&RgbaImage::new(1921, 1081));
        assert_eq!((frame.width, frame.height), (1920, 1080));
        assert_eq!(frame.bytes.len(), 1920 * 1080 * 3 / 2);
        assert_eq!(EncoderSettings::for_size(1921, 1081, 60).width, 1920);
    }

    #[test]
    fn bitrates_grow_with_size_and_frame_rate_inside_the_caps() {
        assert_eq!(bitrate_for(1920, 1080, 60), 8_000_000);
        let quad = bitrate_for(3840, 2160, 60);
        assert!((20_000_000..=25_000_000).contains(&quad), "4K60 {quad}");
        assert!(bitrate_for(1280, 720, 60) < 8_000_000);
        assert_eq!(bitrate_for(320, 180, 15), 1_500_000);
        assert_eq!(bitrate_for(7680, 4320, 120), 40_000_000);
        assert_eq!(EncoderSettings::for_size(1920, 1080, 60).keyframe_every(), 600);
    }

    #[test]
    fn a_smaller_allowance_shrinks_the_picture_so_it_stays_as_sharp_per_pixel() {
        let full = EncoderSettings::for_size(1600, 900, 30);
        assert_eq!(full.width_within(full.bits_per_second), 1600);
        assert_eq!(full.width_within(full.bits_per_second * 2), 1600);
        assert_eq!(full.width_within(full.bits_per_second / 2), 992, "whole blocks, about 63% as wide for half the bits");
        assert_eq!(full.width_within(100_000), 640);
        assert_eq!(EncoderSettings::for_size(480, 270, 30).width_within(100_000), 480, "a small share is never enlarged");
        assert_eq!(full.within(Some(500_000)).bits_per_second, 500_000);
        assert_eq!(full.within(None), full);
    }

    #[test]
    fn units_split_on_both_start_code_lengths() {
        let stream = joined(&[&SPS, &PPS, &IDR]);
        let units = h264_units(&stream);
        assert_eq!(units.iter().map(|u| u[0] & 0x1f).collect::<Vec<_>>(), vec![7, 8, 5]);
        assert!(is_h264_keyframe(&joined(&[&SPS, &PPS, &IDR])));
        assert!(!is_h264_keyframe(&SLICE));
        assert!(h264_units(&[1, 2, 3]).is_empty());
    }

    #[test]
    fn keyframes_without_parameter_sets_get_the_last_ones_seen() {
        let mut sets = ParameterSets::default();
        sets.learn(&joined(&[&SPS, &PPS]));
        let bare = sets.complete(EncodedPicture { keyframe: true, data: IDR.to_vec() });
        assert_eq!(bare.data, joined(&[&SPS, &PPS, &IDR]));
        let delta = sets.complete(EncodedPicture { keyframe: false, data: SLICE.to_vec() });
        assert_eq!(delta.data, SLICE.to_vec());
        let full = joined(&[&SPS, &PPS, &IDR]);
        assert_eq!(sets.complete(EncodedPicture { keyframe: true, data: full.clone() }).data, full);
    }

    fn moving_picture(width: u32, height: u32, step: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| image::Rgba([((x + step * 8) % 256) as u8, ((y + step * 4) % 256) as u8, (step % 256) as u8, 255]))
    }

    #[test]
    #[ignore]
    fn nv12_conversion_speed_at_4k() {
        let picture = moving_picture(3840, 2160, 1);
        let started = std::time::Instant::now();
        for _ in 0..20 {
            rgba_to_nv12(&picture);
        }
        println!("4K RGBA to NV12: {:?} per frame", started.elapsed() / 20);
    }

    #[cfg(any(windows, target_os = "macos", all(target_os = "linux", feature = "vaapi")))]
    #[test]
    #[ignore]
    fn hardware_h264_keeps_up_with_4k_at_60_fps() {
        let settings = EncoderSettings::for_size(3840, 2160, 60);
        let mut encoder = open_h264(settings).expect("an H.264 encoder on this machine");
        let frames: Vec<Nv12> = (0..30).map(|step| rgba_to_nv12(&moving_picture(3840, 2160, step))).collect();
        let started = std::time::Instant::now();
        let mut pictures = Vec::new();
        for i in 0..240usize {
            pictures.extend(encoder.encode(&frames[i % frames.len()], i == 150).unwrap());
        }
        let took = started.elapsed();
        let bytes: usize = pictures.iter().map(|p| p.data.len()).sum();
        let first = pictures.first().expect("some output");
        println!(
            "{}: 240 frames in {took:?} ({:.0} fps), {} pictures, {} keyframes, {:.1} Mbps",
            encoder.name(),
            240.0 / took.as_secs_f64(),
            pictures.len(),
            pictures.iter().filter(|p| p.keyframe).count(),
            bytes as f64 * 8.0 / 4.0 / 1_000_000.0,
        );
        assert!(240.0 / took.as_secs_f64() >= 55.0, "{} keeps up with 4K at 60 fps", encoder.name());
        assert!(first.keyframe, "the stream starts on a keyframe");
        assert!(h264_units(&first.data).iter().any(|unit| unit_type(unit) == Some(H264_SPS)), "the first keyframe carries its SPS");
        assert!(pictures.iter().skip(1).any(|p| p.keyframe), "asking for a keyframe gets one");
    }

    #[test]
    fn length_prefixed_units_become_start_code_units() {
        let data = [0, 0, 0, 2, 0x65, 0x88, 0, 0, 0, 1, 0x41];
        assert_eq!(annex_b_from_length_prefixed(&data, 4), [0, 0, 0, 1, 0x65, 0x88, 0, 0, 0, 1, 0x41]);
        assert!(is_h264_keyframe(&annex_b_from_length_prefixed(&data, 4)));
    }

    #[test]
    fn a_truncated_unit_is_dropped() {
        let data = [0, 0, 0, 1, 0x41, 0, 0, 0, 9, 0x65];
        assert_eq!(annex_b_from_length_prefixed(&data, 4), [0, 0, 0, 1, 0x41]);
    }

    #[test]
    fn nothing_is_added_before_any_parameter_sets_are_known() {
        let mut sets = ParameterSets::default();
        assert_eq!(sets.complete(EncodedPicture { keyframe: true, data: IDR.to_vec() }).data, IDR.to_vec());
    }
}
