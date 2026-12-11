use anyhow::{Context, Result};
use image::RgbaImage;
use std::time::{Duration, Instant};

use super::{encode_frame, BackgroundPause, ScreenFrame, ShareSource, SourceKind, SourceRect};

const PAUSED_FRAME_EVERY: Duration = Duration::from_millis(500);
const FRONT_CHECK_EVERY: Duration = Duration::from_millis(50);

pub struct Capturer {
    source: Source,
    window: Option<xcap::Window>,
    pause: BackgroundPause,
}

enum Source {
    Monitor(xcap::Monitor),
    Window(xcap::Window),
    #[cfg(windows)]
    Graphics(crate::wgc::Capture),
    #[cfg(target_os = "macos")]
    Kit(crate::sck::Capture),
}

impl Capturer {
    pub fn open(source: Option<(SourceKind, u32)>) -> Result<Self> {
        let window = match source {
            Some((SourceKind::Window, id)) => find_window(id).ok(),
            _ => None,
        };
        Ok(Self { source: Source::open(source)?, window, pause: BackgroundPause::default() })
    }

    pub fn grab(&mut self) -> Result<RgbaImage> {
        let was_paused = self.pause.is_paused();
        let frame = self.pause.frame(self.in_background(), || self.source.grab());
        match (was_paused, self.pause.is_paused()) {
            (false, true) => tracing::info!("shared window went to the background, pausing the stream"),
            (true, false) => tracing::info!("shared window is in front again, resuming the stream"),
            _ => {}
        }
        if self.pause.is_paused() {
            self.wait_in_background(PAUSED_FRAME_EVERY);
        }
        frame
    }

    fn in_background(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(|w| w.is_minimized().unwrap_or(false) || !w.is_focused().unwrap_or(true))
    }

    fn wait_in_background(&self, limit: Duration) {
        let started = Instant::now();
        while started.elapsed() < limit && self.in_background() {
            std::thread::sleep(FRONT_CHECK_EVERY);
        }
    }
}

#[cfg(windows)]
fn graphics_target(source: Option<(SourceKind, u32)>) -> Result<crate::wgc::Target> {
    use crate::wgc::Target;
    match source {
        Some((SourceKind::Window, id)) => Ok(Target::Window(id)),
        Some((SourceKind::Monitor, id)) => Ok(Target::Monitor(id)),
        None => {
            let monitors = xcap::Monitor::all().context("cannot enumerate monitors")?;
            monitors
                .iter()
                .find(|m| m.is_primary().unwrap_or(false))
                .or_else(|| monitors.first())
                .and_then(|m| m.id().ok())
                .map(Target::Monitor)
                .context("no monitor found")
        }
    }
}

#[cfg(target_os = "macos")]
fn kit_target(source: Option<(SourceKind, u32)>) -> Result<crate::sck::Target> {
    use crate::sck::Target;
    match source {
        Some((SourceKind::Window, id)) => Ok(Target::Window(id)),
        Some((SourceKind::Monitor, id)) => Ok(Target::Display(id)),
        None => {
            let monitors = xcap::Monitor::all().context("cannot enumerate monitors")?;
            monitors
                .iter()
                .find(|m| m.is_primary().unwrap_or(false))
                .or_else(|| monitors.first())
                .and_then(|m| m.id().ok())
                .map(Target::Display)
                .context("no monitor found")
        }
    }
}

fn find_window(id: u32) -> Result<xcap::Window> {
    xcap::Window::all()
        .context("cannot enumerate windows")?
        .into_iter()
        .find(|w| w.id().map(|w_id| w_id == id).unwrap_or(false))
        .context("window is gone or closed")
}

impl Source {
    fn open(source: Option<(SourceKind, u32)>) -> Result<Self> {
        #[cfg(windows)]
        match graphics_target(source).and_then(crate::wgc::Capture::start) {
            Ok(capture) => return Ok(Self::Graphics(capture)),
            Err(e) => tracing::warn!("graphics capture unavailable, using GDI: {e:#}"),
        }
        #[cfg(target_os = "macos")]
        match kit_target(source).and_then(crate::sck::Capture::start) {
            Ok(capture) => return Ok(Self::Kit(capture)),
            Err(e) => tracing::warn!("ScreenCaptureKit unavailable, using window snapshots: {e:#}"),
        }
        Self::open_xcap(source)
    }

    fn open_xcap(source: Option<(SourceKind, u32)>) -> Result<Self> {
        match source {
            Some((SourceKind::Window, id)) => Ok(Self::Window(find_window(id)?)),
            Some((SourceKind::Monitor, id)) => {
                let monitor = xcap::Monitor::all()
                    .context("cannot enumerate monitors")?
                    .into_iter()
                    .find(|m| m.id().map(|m_id| m_id == id).unwrap_or(false))
                    .context("monitor is gone")?;
                Ok(Self::Monitor(monitor))
            }
            None => {
                let monitors = xcap::Monitor::all().context("cannot enumerate monitors")?;
                let primary = monitors.iter().position(|m| m.is_primary().unwrap_or(false)).unwrap_or(0);
                let monitor = monitors.into_iter().nth(primary).context("no monitor found")?;
                Ok(Self::Monitor(monitor))
            }
        }
    }

    fn grab(&mut self) -> Result<RgbaImage> {
        match self {
            Self::Monitor(m) => m.capture_image().context("monitor capture failed"),
            Self::Window(w) => w.capture_image().context("window capture failed"),
            #[cfg(windows)]
            Self::Graphics(c) => c.grab(),
            #[cfg(target_os = "macos")]
            Self::Kit(c) => c.grab(),
        }
    }
}

pub fn list_sources() -> Result<Vec<ShareSource>> {
    let mut sources = Vec::new();
    for monitor in xcap::Monitor::all().context("cannot enumerate monitors")? {
        let id = monitor.id().unwrap_or(0);
        let name = monitor
            .name()
            .unwrap_or_else(|_| format!("Monitor {id}"));
        sources.push(ShareSource {
            kind: SourceKind::Monitor,
            id,
            name,
            is_primary: monitor.is_primary().unwrap_or(false),
            pid: None,
            minimized: false,
        });
    }
    for window in xcap::Window::all().context("cannot enumerate windows")? {
        let title = window.title().unwrap_or_default();
        if title.trim().is_empty() {
            continue;
        }
        sources.push(ShareSource {
            kind: SourceKind::Window,
            id: window.id().unwrap_or(0),
            name: title,
            is_primary: false,
            pid: window.pid().ok(),
            minimized: window.is_minimized().unwrap_or(true),
        });
    }
    Ok(sources)
}

pub fn source_rect(kind: SourceKind, id: u32) -> Option<SourceRect> {
    let rect = match kind {
        SourceKind::Monitor => {
            let monitor = xcap::Monitor::all().ok()?.into_iter().find(|m| m.id().is_ok_and(|m_id| m_id == id))?;
            SourceRect { x: monitor.x().ok()?, y: monitor.y().ok()?, width: monitor.width().ok()?, height: monitor.height().ok()? }
        }
        SourceKind::Window => {
            let window = find_window(id).ok()?;
            if window.is_minimized().unwrap_or(false) {
                return None;
            }
            SourceRect { x: window.x().ok()?, y: window.y().ok()?, width: window.width().ok()?, height: window.height().ok()? }
        }
    };
    (rect.width > 0 && rect.height > 0).then_some(rect)
}

pub fn capture_source(
    kind: SourceKind,
    id: u32,
    max_width: u32,
    quality: u8,
) -> Result<ScreenFrame> {
    encode_frame(grab_once(kind, id)?, max_width, quality)
}

fn grab_once(kind: SourceKind, id: u32) -> Result<RgbaImage> {
    #[cfg(windows)]
    if let Some(target) = graphics_target(Some((kind, id))).ok().filter(|target| target.hdr_white().is_some()) {
        match crate::wgc::Capture::start(target).and_then(|mut capture| capture.grab()) {
            Ok(image) => return Ok(image),
            Err(e) => tracing::warn!("HDR preview capture failed, using GDI: {e:#}"),
        }
    }
    Source::open_xcap(Some((kind, id)))?.grab()
}
