//! Frame representation, change detection, image preparation, and platform capture backend.

use anyhow::{anyhow, Result};
use image::{imageops::FilterType, DynamicImage, ImageBuffer, Rgba};
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Owned RGBA screenshot; pixels are row-major and sized `width * height * 4`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Frame {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self> {
        let expected = width.checked_mul(height).and_then(|n| n.checked_mul(4))
            .ok_or_else(|| anyhow!("Frame dimensions overflow"))? as usize;
        if width == 0 || height == 0 || rgba.len() != expected {
            return Err(anyhow!("Invalid RGBA frame dimensions or buffer length"));
        }
        Ok(Self { width, height, rgba })
    }

    /// Downscale to at most `max_width` and encode as JPEG; dimensions are aspect-ratio preserved.
    pub fn jpeg(&self, max_width: u32, quality: u8) -> Result<Vec<u8>> {
        let max_width = max_width.max(1);
        let (width, height) = if self.width > max_width {
            let height = ((self.height as u64 * max_width as u64) / self.width as u64).max(1) as u32;
            (max_width, height)
        } else {
            (self.width, self.height)
        };
        let source: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_raw(self.width, self.height, self.rgba.clone())
            .ok_or_else(|| anyhow!("Could not create image view from frame"))?;
        let resized = if width != self.width || height != self.height {
            DynamicImage::ImageRgba8(source).resize_exact(width, height, FilterType::Triangle).to_rgba8()
        } else {
            source
        };
        let mut output = Cursor::new(Vec::new());
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, quality.clamp(20, 95))
            .encode_image(&DynamicImage::ImageRgba8(resized))
            .map_err(|error| anyhow!("JPEG encoding failed: {error}"))?;
        Ok(output.into_inner())
    }

    pub fn jpeg_data_url(&self, max_width: u32, quality: u8) -> Result<String> {
        use base64::Engine as _;
        let jpeg = self.jpeg(max_width, quality)?;
        Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(jpeg)))
    }

    /// Copy a normalized `(x, y, width, height)` rectangle into a new frame. Bounds are clamped to
    /// the frame and the result is always at least one pixel in each dimension.
    pub fn crop_normalized(&self, x: f32, y: f32, width: f32, height: f32) -> Result<Self> {
        if ![x, y, width, height].into_iter().all(f32::is_finite) {
            return Err(anyhow!("Crop rectangle must contain finite coordinates"));
        }
        let left = ((x.clamp(0.0, 1.0) * self.width as f32).floor() as u32).min(self.width - 1);
        let top = ((y.clamp(0.0, 1.0) * self.height as f32).floor() as u32).min(self.height - 1);
        let right = (((x + width).clamp(0.0, 1.0) * self.width as f32).ceil() as u32).max(left + 1).min(self.width);
        let bottom = (((y + height).clamp(0.0, 1.0) * self.height as f32).ceil() as u32).max(top + 1).min(self.height);
        let crop_width = right - left;
        let crop_height = bottom - top;
        let mut rgba = Vec::with_capacity((crop_width * crop_height * 4) as usize);
        let row_bytes = self.width as usize * 4;
        for row in top..bottom {
            let start = row as usize * row_bytes + left as usize * 4;
            let end = start + crop_width as usize * 4;
            rgba.extend_from_slice(&self.rgba[start..end]);
        }
        Self::new(crop_width, crop_height, rgba)
    }
}

/// A capture backend is deliberately synchronous and small; polling can be moved to a worker.
pub trait CaptureBackend {
    fn capture(&mut self) -> Result<Frame>;
}

/// Compares low-cost regularly spaced RGB samples, retaining only the previous sample grid.
#[derive(Clone, Debug)]
pub struct FrameDiffer {
    sample_stride: usize,
    pixel_threshold: u8,
    changed_ratio_threshold: f32,
    previous_size: Option<(u32, u32)>,
    previous_samples: Vec<[u8; 3]>,
}

impl Default for FrameDiffer {
    fn default() -> Self {
        Self::new(12, 18, 0.008)
    }
}

impl FrameDiffer {
    pub fn new(sample_stride: usize, pixel_threshold: u8, changed_ratio_threshold: f32) -> Self {
        Self {
            sample_stride: sample_stride.max(1),
            pixel_threshold,
            changed_ratio_threshold: changed_ratio_threshold.clamp(0.0, 1.0),
            previous_size: None,
            previous_samples: Vec::new(),
        }
    }

    /// Returns true on the first frame, size changes, or meaningful sampled pixel changes.
    pub fn changed(&mut self, frame: &Frame) -> bool {
        let size = (frame.width, frame.height);
        let samples = sample_rgb(frame, self.sample_stride);
        let changed = if self.previous_size != Some(size) || self.previous_samples.len() != samples.len() {
            true
        } else if samples.is_empty() {
            false
        } else {
            let changed_count = samples.iter().zip(&self.previous_samples)
                .filter(|(current, old)| {
                    (0..3).any(|channel| current[channel].abs_diff(old[channel]) > self.pixel_threshold)
                })
                .count();
            changed_count as f32 / samples.len() as f32 >= self.changed_ratio_threshold
        };
        self.previous_size = Some(size);
        self.previous_samples = samples;
        changed
    }
}

/// Continuous low-frequency capture pump. It keeps a single latest changed frame in memory,
/// coalescing intermediate updates so a slow model never builds an unbounded frame queue.
pub struct CapturePump {
    receiver: mpsc::Receiver<std::result::Result<Frame, String>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    last_frame: Option<Frame>,
}

impl CapturePump {
    pub fn spawn<F, C>(factory: F, interval: Duration) -> Self
    where
        F: FnOnce() -> Result<C> + Send + 'static,
        C: CaptureBackend + 'static,
    {
        let (sender, receiver) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let interval = interval.max(Duration::from_millis(25));
        let worker = thread::spawn(move || {
            let mut backend = match factory() {
                Ok(backend) => backend,
                Err(error) => {
                    let _ = sender.try_send(Err(error.to_string()));
                    return;
                }
            };
            let mut differ = FrameDiffer::default();
            let mut pending: Option<Frame> = None;
            while !worker_stop.load(Ordering::Relaxed) {
                match backend.capture() {
                    Ok(frame) => {
                        if differ.changed(&frame) { pending = Some(frame); }
                    }
                    Err(error) => {
                        let _ = sender.try_send(Err(error.to_string()));
                        break;
                    }
                }
                if let Some(frame) = pending.take() {
                    match sender.try_send(Ok(frame)) {
                        Ok(()) => {}
                        Err(mpsc::TrySendError::Full(Ok(frame))) => pending = Some(frame),
                        Err(mpsc::TrySendError::Disconnected(_)) => break,
                        Err(mpsc::TrySendError::Full(Err(_))) => unreachable!("capture pump only enqueues frames here"),
                    }
                }
                thread::sleep(interval);
            }
        });
        Self { receiver, stop, worker: Some(worker), last_frame: None }
    }
}

impl CaptureBackend for CapturePump {
    fn capture(&mut self) -> Result<Frame> {
        loop {
            match self.receiver.try_recv() {
                Ok(Ok(frame)) => self.last_frame = Some(frame),
                Ok(Err(error)) => return Err(anyhow!("Capture worker stopped: {error}")),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) if self.last_frame.is_none() => return Err(anyhow!("Capture worker stopped before its first frame")),
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        }
        if let Some(frame) = &self.last_frame { return Ok(frame.clone()); }
        match self.receiver.recv_timeout(Duration::from_secs(2)) {
            Ok(Ok(frame)) => {
                self.last_frame = Some(frame.clone());
                Ok(frame)
            }
            Ok(Err(error)) => Err(anyhow!("Capture worker stopped: {error}")),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(anyhow!("Timed out waiting for the first captured frame")),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(anyhow!("Capture worker stopped before its first frame")),
        }
    }
}

impl Drop for CapturePump {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() { let _ = worker.join(); }
    }
}

fn sample_rgb(frame: &Frame, stride: usize) -> Vec<[u8; 3]> {
    let step = stride * 4;
    let row_bytes = frame.width as usize * 4;
    let mut output = Vec::with_capacity((frame.rgba.len() / step / stride).max(1));
    for y in (0..frame.height as usize).step_by(stride) {
        for x in (0..frame.width as usize).step_by(stride) {
            let offset = y * row_bytes + x * 4;
            output.push([frame.rgba[offset], frame.rgba[offset + 1], frame.rgba[offset + 2]]);
        }
    }
    output
}

/// Windows desktop capture via xcap's DirectX Desktop Duplication backend.
#[cfg(windows)]
pub struct WindowsCapture {
    monitor: xcap::Monitor,
}

#[cfg(windows)]
impl WindowsCapture {
    pub fn primary() -> Result<Self> {
        let monitors = xcap::Monitor::all().map_err(|error| anyhow!("Could not enumerate displays: {error}"))?;
        let monitor = monitors.into_iter().find(|monitor| monitor.is_primary().unwrap_or(false))
            .or_else(|| xcap::Monitor::all().ok().and_then(|mut monitors| if monitors.is_empty() { None } else { Some(monitors.remove(0)) }))
            .ok_or_else(|| anyhow!("No display is available for capture"))?;
        Ok(Self { monitor })
    }
}

#[cfg(windows)]
impl CaptureBackend for WindowsCapture {
    fn capture(&mut self) -> Result<Frame> {
        let image = self.monitor.capture_image().map_err(|error| anyhow!("Desktop capture failed: {error}"))?;
        Frame::new(image.width(), image.height(), image.into_raw())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageFormat;

    fn solid_frame(color: [u8; 4]) -> Frame {
        Frame::new(24, 24, color.repeat(24 * 24)).unwrap()
    }

    #[test]
    fn first_frame_changed_then_unchanged() {
        let frame = solid_frame([20, 40, 80, 255]);
        let mut differ = FrameDiffer::default();
        assert!(differ.changed(&frame));
        assert!(!differ.changed(&frame));
    }

    #[test]
    fn meaningful_pixel_change_is_detected() {
        let mut differ = FrameDiffer::new(1, 10, 0.01);
        let first = solid_frame([0, 0, 0, 255]);
        let mut second = first.clone();
        second.rgba.fill(255);
        assert!(differ.changed(&first));
        assert!(differ.changed(&second));
    }

    #[test]
    fn jpeg_is_downscaled_and_encoded() {
        let frame = Frame::new(64, 32, [120, 180, 220, 255].repeat(64 * 32)).unwrap();
        let jpeg = frame.jpeg(32, 80).unwrap();
        assert_eq!(&jpeg[..2], &[0xff, 0xd8]);
        let decoded = image::load_from_memory_with_format(&jpeg, ImageFormat::Jpeg).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (32, 16));
    }

    struct CounterCapture(std::sync::atomic::AtomicUsize);

    impl CaptureBackend for CounterCapture {
        fn capture(&mut self) -> Result<Frame> {
            let value = ((self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed) * 40) % 240) as u8;
            Frame::new(24, 24, vec![value; 24 * 24 * 4])
        }
    }

    #[test]
    fn capture_pump_keeps_a_latest_changed_frame_without_a_display() {
        let mut pump = CapturePump::spawn(
            || Ok(CounterCapture(std::sync::atomic::AtomicUsize::new(1))),
            std::time::Duration::from_millis(25),
        );
        let first = pump.capture().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(65));
        let later = pump.capture().unwrap();
        assert_ne!(first.rgba, later.rgba);
    }

    #[test]
    fn rejects_invalid_buffer() {
        assert!(Frame::new(4, 4, vec![0; 15]).is_err());
    }

    #[test]
    fn crop_normalized_copies_only_the_requested_region() {
        let mut rgba = vec![0u8; 8 * 8 * 4];
        for y in 2..6 {
            for x in 1..5 {
                let offset = (y * 8 + x) * 4;
                rgba[offset..offset + 4].copy_from_slice(&[10, 20, 30, 255]);
            }
        }
        let frame = Frame::new(8, 8, rgba).unwrap();
        let crop = frame.crop_normalized(0.0, 0.25, 0.75, 0.5).unwrap();
        assert_eq!((crop.width, crop.height), (6, 4));
        // Source pixel (1, 2) is the first pixel of the crop; (0, 2) is outside the crop.
        assert_eq!(&crop.rgba[0..4], &[0, 0, 0, 0]);
        assert_eq!(&crop.rgba[4..8], &[10, 20, 30, 255]);
        assert_eq!(&crop.rgba[3 * 6 * 4 + 4..3 * 6 * 4 + 8], &[10, 20, 30, 255]);
    }

    #[test]
    fn crop_normalized_clamps_out_of_bounds_and_rejects_non_finite_input() {
        let frame = Frame::new(10, 4, vec![255; 10 * 4 * 4]).unwrap();
        let crop = frame.crop_normalized(0.9, 0.75, 0.5, 0.5).unwrap();
        assert_eq!((crop.width, crop.height), (1, 1));
        assert!(frame.crop_normalized(f32::NAN, 0.0, 0.5, 0.5).is_err());
        assert!(frame.crop_normalized(0.0, 0.0, f32::INFINITY, 0.5).is_err());
    }
}
