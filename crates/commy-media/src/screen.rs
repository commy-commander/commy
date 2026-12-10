use anyhow::{Context, Result};
use image::codecs::jpeg::JpegEncoder;
use image::RgbaImage;

#[derive(Debug, Clone)]
pub struct ScreenFrame {
    pub width: u32,
    pub height: u32,
    pub jpeg: Vec<u8>,
}

pub fn encode_frame(image: RgbaImage, max_width: u32, quality: u8) -> Result<ScreenFrame> {
    let image = downscale(image, max_width);
    let (width, height) = (image.width(), image.height());
    let rgb = image::DynamicImage::ImageRgba8(image).to_rgb8();
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, quality)
        .encode_image(&rgb)
        .context("jpeg encode failed")?;
    Ok(ScreenFrame {
        width,
        height,
        jpeg,
    })
}

pub fn downscale(mut image: RgbaImage, max_width: u32) -> RgbaImage {
    let max_width = max_width.max(1);
    while image.width() >= max_width * 2 && image.height() >= 2 {
        image = halve(&image);
    }
    if image.width() > max_width {
        let height = ((image.height() as u64 * max_width as u64) / image.width() as u64).max(1) as u32;
        image = image::imageops::resize(&image, max_width, height, image::imageops::FilterType::Triangle);
    }
    image
}

fn halve(src: &RgbaImage) -> RgbaImage {
    let (w, h) = (src.width() / 2, src.height() / 2);
    let stride = src.width() as usize * 4;
    let raw = src.as_raw();
    let mut out = vec![0u8; w as usize * h as usize * 4];
    for y in 0..h as usize {
        let row0 = &raw[2 * y * stride..];
        let row1 = &raw[(2 * y + 1) * stride..];
        let dst = &mut out[y * w as usize * 4..(y + 1) * w as usize * 4];
        for x in 0..w as usize {
            let i = x * 8;
            for c in 0..4 {
                let sum = row0[i + c] as u16 + row0[i + 4 + c] as u16 + row1[i + c] as u16 + row1[i + 4 + c] as u16;
                dst[x * 4 + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    RgbaImage::from_raw(w, h, out).expect("buffer sized for the image")
}

const PAUSED_DIM: u8 = 3;
const PAUSE_SIGN: image::Rgba<u8> = image::Rgba([242, 239, 230, 255]);

pub fn paused_frame(image: &RgbaImage) -> RgbaImage {
    let mut out = image.clone();
    for pixel in out.pixels_mut() {
        let [r, g, b, _] = pixel.0;
        pixel.0 = [r / PAUSED_DIM, g / PAUSED_DIM, b / PAUSED_DIM, 255];
    }
    let (width, height) = out.dimensions();
    let bar_height = (width.min(height) / 5).max(3);
    let bar_width = (bar_height / 3).max(1);
    let top = height.saturating_sub(bar_height) / 2;
    let left = width.saturating_sub(bar_width * 3) / 2;
    for bar_left in [left, left + bar_width * 2] {
        for y in top..(top + bar_height).min(height) {
            for x in bar_left..(bar_left + bar_width).min(width) {
                out.put_pixel(x, y, PAUSE_SIGN);
            }
        }
    }
    out
}

#[derive(Default)]
pub struct BackgroundPause {
    last: Option<RgbaImage>,
    held: Option<RgbaImage>,
}

impl BackgroundPause {
    pub fn frame(&mut self, in_background: bool, live: impl FnOnce() -> Result<RgbaImage>) -> Result<RgbaImage> {
        let image = live()?;
        let Some(last) = self.last.as_ref().filter(|_| in_background) else {
            self.held = None;
            self.last = Some(image.clone());
            return Ok(image);
        };
        Ok(self.held.get_or_insert_with(|| paused_frame(last)).clone())
    }

    pub fn is_paused(&self) -> bool {
        self.held.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StreamQuality {
    Sharp,
    #[default]
    Balanced,
    Smooth,
    Hd60,
    Qhd60,
    Uhd60,
}

impl StreamQuality {
    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "sharp" => Self::Sharp,
            "smooth" => Self::Smooth,
            "1080p60" => Self::Hd60,
            "1440p60" => Self::Qhd60,
            "4k60" => Self::Uhd60,
            _ => Self::Balanced,
        }
    }

    pub fn fps(self) -> u32 {
        match self {
            Self::Sharp => 15,
            Self::Balanced => 30,
            Self::Smooth | Self::Hd60 | Self::Qhd60 | Self::Uhd60 => 60,
        }
    }

    pub fn max_width(self) -> u32 {
        match self {
            Self::Sharp => 1920,
            Self::Balanced => 1600,
            Self::Smooth => 1280,
            Self::Hd60 => 1920,
            Self::Qhd60 => 2560,
            Self::Uhd60 => 3840,
        }
    }

    pub fn needs_video_codec(self) -> bool {
        matches!(self, Self::Hd60 | Self::Qhd60 | Self::Uhd60)
    }

    pub fn jpeg_fps(self) -> u32 {
        if self.needs_video_codec() {
            JPEG_FALLBACK_FPS
        } else {
            self.fps()
        }
    }

    pub fn jpeg_width(self) -> u32 {
        if self.needs_video_codec() {
            JPEG_FALLBACK_WIDTH
        } else {
            self.max_width()
        }
    }
}

pub const JPEG_FALLBACK_FPS: u32 = 30;
pub const JPEG_FALLBACK_WIDTH: u32 = 1600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Monitor,
    Window,
}

#[derive(Debug, Clone)]
pub struct ShareSource {
    pub kind: SourceKind,
    pub id: u32,
    pub name: String,
    pub is_primary: bool,
    pub pid: Option<u32>,
    pub minimized: bool,
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod desktop;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub use desktop::{capture_source, list_sources, source_rect, Capturer};

#[cfg(any(target_os = "android", target_os = "ios"))]
mod phone;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use phone::{capture_source, list_sources, source_rect, Capturer};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn capture_speed() {
        let mut capturer = Capturer::open(None).unwrap();
        for width in [1280u32, 1600, 1920] {
            let (mut cap, mut enc) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
            for _ in 0..20 {
                let t = std::time::Instant::now();
                let image = capturer.grab().unwrap();
                cap += t.elapsed();
                let t = std::time::Instant::now();
                encode_frame(image, width, 60).unwrap();
                enc += t.elapsed();
            }
            println!("width {width}: capture {:?}, downscale and encode {:?}", cap / 20, enc / 20);
        }
    }

    #[test]
    fn halving_averages_blocks() {
        let mut img = RgbaImage::new(4, 2);
        img.put_pixel(0, 0, image::Rgba([0, 0, 0, 255]));
        img.put_pixel(1, 0, image::Rgba([100, 0, 0, 255]));
        img.put_pixel(0, 1, image::Rgba([100, 0, 0, 255]));
        img.put_pixel(1, 1, image::Rgba([200, 0, 0, 255]));
        let half = halve(&img);
        assert_eq!((half.width(), half.height()), (2, 1));
        assert_eq!(half.get_pixel(0, 0).0, [100, 0, 0, 255]);
    }

    #[test]
    fn downscale_hits_the_target_width() {
        for (w, h, max) in [(2560, 1440, 1280), (3840, 2160, 1280), (2560, 1440, 1600), (800, 600, 1280)] {
            let out = downscale(RgbaImage::new(w, h), max);
            assert_eq!(out.width(), w.min(max), "{w}x{h} to {max}");
            let expected_h = (h as u64 * out.width() as u64 / w as u64) as i64;
            assert!((out.height() as i64 - expected_h).abs() <= 1);
        }
    }

    fn gradient(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255])
        })
    }

    #[test]
    fn encodes_valid_jpeg() {
        let frame = encode_frame(gradient(320, 200), 1280, 70).unwrap();
        assert_eq!(frame.width, 320);
        assert_eq!(frame.height, 200);
        assert_eq!(&frame.jpeg[..2], &[0xff, 0xd8]);
        assert!(!frame.jpeg.is_empty());
    }

    #[test]
    fn downscales_wide_frames() {
        let frame = encode_frame(gradient(2560, 1440), 1280, 70).unwrap();
        assert_eq!(frame.width, 1280);
        assert_eq!(frame.height, 720);
    }

    #[test]
    fn quality_parses_known_names() {
        assert_eq!(StreamQuality::from_name("sharp"), StreamQuality::Sharp);
        assert_eq!(StreamQuality::from_name(" Smooth "), StreamQuality::Smooth);
        assert_eq!(StreamQuality::from_name("balanced"), StreamQuality::Balanced);
    }

    #[test]
    fn compressed_presets_keep_a_light_jpeg_fallback() {
        assert_eq!(StreamQuality::from_name("4K60"), StreamQuality::Uhd60);
        assert_eq!(StreamQuality::from_name("1440p60"), StreamQuality::Qhd60);
        assert_eq!(StreamQuality::from_name("1080p60"), StreamQuality::Hd60);
        for preset in [StreamQuality::Hd60, StreamQuality::Qhd60, StreamQuality::Uhd60] {
            assert!(preset.needs_video_codec());
            assert_eq!(preset.fps(), 60);
            assert_eq!((preset.jpeg_fps(), preset.jpeg_width()), (30, 1600));
        }
        assert_eq!(StreamQuality::Uhd60.max_width(), 3840);
        for preset in [StreamQuality::Smooth, StreamQuality::Balanced, StreamQuality::Sharp] {
            assert!(!preset.needs_video_codec());
            assert_eq!((preset.jpeg_fps(), preset.jpeg_width()), (preset.fps(), preset.max_width()));
        }
    }

    #[test]
    fn quality_falls_back_to_balanced() {
        assert_eq!(StreamQuality::from_name(""), StreamQuality::Balanced);
        assert_eq!(StreamQuality::from_name("ultra"), StreamQuality::Balanced);
        assert_eq!(StreamQuality::default(), StreamQuality::Balanced);
    }

    #[test]
    fn sharper_presets_trade_fps_for_width() {
        let presets = [StreamQuality::Smooth, StreamQuality::Balanced, StreamQuality::Sharp];
        for pair in presets.windows(2) {
            assert!(pair[0].max_width() < pair[1].max_width());
            assert!(pair[0].fps() > pair[1].fps());
        }
        assert_eq!((StreamQuality::Balanced.fps(), StreamQuality::Balanced.max_width()), (30, 1600));
    }

    #[test]
    fn a_paused_frame_is_dimmed_with_a_pause_sign_in_the_middle() {
        let image = RgbaImage::from_pixel(300, 200, image::Rgba([90, 120, 150, 255]));
        let paused = paused_frame(&image);
        assert_eq!(paused.dimensions(), (300, 200));
        assert_eq!(paused.get_pixel(5, 5).0, [30, 40, 50, 255]);
        assert_eq!(*paused.get_pixel(150 - 15, 100), PAUSE_SIGN);
        assert_eq!(*paused.get_pixel(150 + 15, 100), PAUSE_SIGN);
        assert_eq!(paused.get_pixel(150, 100).0, [30, 40, 50, 255]);
    }

    #[test]
    fn a_paused_frame_survives_tiny_windows() {
        for (w, h) in [(1, 1), (2, 9), (9, 2)] {
            assert_eq!(paused_frame(&RgbaImage::new(w, h)).dimensions(), (w, h));
        }
    }

    #[test]
    fn the_stream_holds_the_last_frame_while_the_window_is_in_the_background() {
        let shade = |v: u8| RgbaImage::from_pixel(60, 40, image::Rgba([v, v, v, 255]));
        let mut pause = BackgroundPause::default();
        assert_eq!(pause.frame(false, || Ok(shade(90))).unwrap(), shade(90));
        assert!(!pause.is_paused());
        let held = pause.frame(true, || Ok(shade(0))).unwrap();
        assert!(pause.is_paused());
        assert_eq!(held.get_pixel(0, 0).0, [30, 30, 30, 255]);
        assert_eq!(pause.frame(true, || Ok(shade(200))).unwrap(), held);
        assert_eq!(pause.frame(false, || Ok(shade(120))).unwrap(), shade(120));
        assert!(!pause.is_paused());
    }

    #[test]
    fn a_stream_that_starts_in_the_background_shows_a_frame_first() {
        let mut pause = BackgroundPause::default();
        let first = pause.frame(true, || Ok(RgbaImage::from_pixel(4, 4, image::Rgba([9, 9, 9, 255])))).unwrap();
        assert_eq!(first.get_pixel(0, 0).0, [9, 9, 9, 255]);
        assert!(!pause.is_paused());
        assert!(pause.frame(true, || Ok(RgbaImage::new(4, 4))).is_ok());
        assert!(pause.is_paused());
    }

    #[test]
    fn a_closed_window_still_ends_a_paused_stream() {
        let mut pause = BackgroundPause::default();
        pause.frame(false, || Ok(RgbaImage::new(4, 4))).unwrap();
        assert!(pause.frame(true, || anyhow::bail!("window is gone")).is_err());
    }

    #[test]
    fn narrow_frames_keep_native_size() {
        let frame = encode_frame(gradient(800, 600), 1280, 70).unwrap();
        assert_eq!((frame.width, frame.height), (800, 600));
    }
}
