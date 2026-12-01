//! A picture to keep, rather than a frame to show.
//!
//! The viewport draws on the window's device, whose limits egui chose for a
//! window: 8192 pixels a side and a 256 MiB buffer, whatever the GPU can
//! really do. An exported photograph is drawn on a device of its own, asked
//! of the same adapter, for two reasons:
//!
//! - **Its limits are the GPU's.** It asks for everything the adapter has,
//!   so the largest picture is set by the card and not by the window.
//! - **It can fail on its own.** A device that is lost or runs out of memory
//!   in the middle of a 7000-pixel render takes nothing with it: the window
//!   keeps drawing on its own device, this one is dropped, and the next
//!   render asks for a new one.
//!
//! Nothing here knows what is being drawn. It answers whether a frame of a
//! size can be made, what it costs, and what went wrong on the GPU.

use std::sync::{Arc, Mutex};

/// What a frame holds on the GPU per pixel: its colour and depth, and the
/// post-processing frame's colour and depth again. As [`crate::GpuMemory`]
/// counts them.
pub const GPU_BYTES_PER_PIXEL: u64 = 16;

/// Why a frame of some size cannot be made on a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TooLarge {
    /// A side is longer than the device's textures may be.
    Side { most: u32 },
    /// Reading it back needs a buffer larger than the device allows.
    Readback { most: u64 },
}

/// The bytes the readback buffer for a frame takes: rows padded to wgpu's
/// copy alignment, as [`crate::Renderer::read_pixels`] lays them out.
pub fn readback_bytes(width: u32, height: u32) -> u64 {
    let row = (u64::from(width) * 4).next_multiple_of(u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT));
    row * u64::from(height)
}

/// Whether a frame of `width` × `height` can be drawn and read back on a
/// device with `limits`.
pub fn check_frame(limits: &wgpu::Limits, width: u32, height: u32) -> Result<(), TooLarge> {
    let most = limits.max_texture_dimension_2d;
    if width > most || height > most {
        return Err(TooLarge::Side { most });
    }
    if readback_bytes(width, height) > limits.max_buffer_size {
        return Err(TooLarge::Readback { most: limits.max_buffer_size });
    }
    Ok(())
}

/// The largest frame of the shape `width` : `height` that [`check_frame`]
/// accepts, both sides even as exports are.
pub fn largest_frame(limits: &wgpu::Limits, width: u32, height: u32) -> (u32, u32) {
    let (width, height) = (width.max(1), height.max(1));
    let ratio = f64::from(width) / f64::from(height);
    let most = f64::from(limits.max_texture_dimension_2d);
    // Bound by the longer side first, then shrink until the readback fits.
    let mut h = if ratio >= 1.0 { most / ratio } else { most }.floor();
    loop {
        let w = ((h * ratio).floor() as u32).min(limits.max_texture_dimension_2d) & !1;
        let hh = (h as u32) & !1;
        if hh <= 2 || check_frame(limits, w, hh).is_ok() {
            return (w.max(2), hh.max(2));
        }
        // Readback scales with the area: step down by the square root of
        // how far over it is, and a little more so the loop ends.
        let over = readback_bytes(w, hh) as f64 / limits.max_buffer_size as f64;
        h = (h / over.sqrt().max(1.0001)).floor() - 2.0;
    }
}

/// The most pixels a picture is drawn with smoothed edges.
///
/// A multisampled frame holds colour and depth for every sample — 32 more
/// bytes a pixel at four samples, a quarter of a gigabyte at 4K. Past that a
/// pixel is too small on a print to see a step in an edge, and a picture is
/// worth more made at all than made smooth.
pub const SMOOTH_PIXELS_MOST: u64 = 3840 * 2160;

/// Samples a pixel an exported picture of `width` × `height` is drawn with:
/// [`crate::DEFAULT_SAMPLES`] up to [`SMOOTH_PIXELS_MOST`], one past it. The
/// device may allow fewer; [`crate::Renderer::with_samples`] settles that.
pub fn samples_for(width: u32, height: u32) -> u32 {
    if u64::from(width) * u64::from(height) <= SMOOTH_PIXELS_MOST { crate::DEFAULT_SAMPLES } else { 1 }
}

/// What drawing a frame and reading it back holds at once, in bytes: the
/// frame's targets on the GPU — multisampled ones too, as [`samples_for`]
/// has them — the readback buffer, and the copy of the pixels the caller is
/// handed. Geometry is not in it — it depends on the model, not the size.
pub fn frame_memory(width: u32, height: u32) -> u64 {
    let pixels = u64::from(width) * u64::from(height);
    let samples = u64::from(samples_for(width, height));
    let msaa = if samples > 1 { pixels * samples * 8 } else { 0 };
    pixels * GPU_BYTES_PER_PIXEL + msaa + readback_bytes(width, height) + pixels * 4
}

/// What went wrong on the GPU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GpuError {
    /// The device was lost: a driver reset, the GPU removed, or `destroy`.
    /// With what wgpu said about it.
    Lost(String),
    /// An allocation failed.
    OutOfMemory,
    /// Anything else wgpu reported, which is a bug here rather than in the
    /// circumstances.
    Failed(String),
}

impl std::fmt::Display for GpuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Lost(why) => write!(f, "the GPU device was lost ({why})"),
            Self::OutOfMemory => f.write_str("the GPU ran out of memory"),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

/// A device and its queue, and whether it has been lost. Cloned into the
/// thread that renders on it.
#[derive(Clone)]
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// Set by the device's lost callback, with its reason.
    lost: Arc<Mutex<Option<String>>>,
    /// An error raised outside any scope — from a callback, say — that would
    /// otherwise have been a panic.
    stray: Arc<Mutex<Option<String>>>,
}

impl Gpu {
    /// Wrap a device: watch for its loss, and keep its uncaptured errors
    /// rather than letting wgpu panic on them.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let lost = Arc::new(Mutex::new(None));
        let stray = Arc::new(Mutex::new(None));
        let theirs = lost.clone();
        device.set_device_lost_callback(move |reason, message| {
            if let Ok(mut lost) = theirs.lock() {
                *lost = Some(match message.trim() {
                    "" => format!("{reason:?}"),
                    said => format!("{reason:?}: {said}"),
                });
            }
        });
        let theirs = stray.clone();
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            if let Ok(mut stray) = theirs.lock() {
                stray.get_or_insert_with(|| e.to_string());
            }
        }));
        Self { device, queue, lost, stray }
    }

    /// Why the device was lost, once it has been.
    pub fn lost(&self) -> Option<String> {
        self.lost.lock().ok().and_then(|l| l.clone())
    }

    /// Run `work` with every error the device raises on this thread caught,
    /// instead of wgpu's default of panicking on it.
    ///
    /// `work` returns `None` when it got nothing back (a readback that never
    /// mapped, say); that is the device's loss if it was lost, and a failure
    /// otherwise.
    pub fn guarded<T>(&self, work: impl FnOnce(&wgpu::Device, &wgpu::Queue) -> Option<T>) -> Result<T, GpuError> {
        if let Some(why) = self.lost() {
            return Err(GpuError::Lost(why));
        }
        let memory = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let internal = self.device.push_error_scope(wgpu::ErrorFilter::Internal);
        let out = work(&self.device, &self.queue);
        // Popped in the reverse order they were pushed.
        let internal = pollster::block_on(internal.pop());
        let validation = pollster::block_on(validation.pop());
        let memory = pollster::block_on(memory.pop());
        if let Some(why) = self.lost() {
            return Err(GpuError::Lost(why));
        }
        if memory.is_some() {
            return Err(GpuError::OutOfMemory);
        }
        if let Some(e) = validation.or(internal) {
            return Err(GpuError::Failed(e.to_string()));
        }
        if let Some(why) = self.stray.lock().ok().and_then(|mut s| s.take()) {
            return Err(GpuError::Failed(why));
        }
        out.ok_or_else(|| GpuError::Failed("the GPU gave nothing back".into()))
    }
}

/// The device pictures are rendered on, asked for when first wanted and
/// asked for again after it is lost.
pub struct ExportDevice {
    adapter: wgpu::Adapter,
    current: Mutex<Option<Gpu>>,
    /// How many devices have been dropped after a loss and asked for anew.
    recovered: std::sync::atomic::AtomicU32,
}

impl ExportDevice {
    pub fn new(adapter: wgpu::Adapter) -> Self {
        Self { adapter, current: Mutex::new(None), recovered: Default::default() }
    }

    /// What a device from here may do: everything the adapter can.
    pub fn limits(&self) -> wgpu::Limits {
        self.adapter.limits()
    }

    /// The device, asked for now if there is none yet or the last was lost.
    pub fn gpu(&self) -> Result<Gpu, String> {
        let mut current = self.current.lock().map_err(|_| "the render device is unavailable".to_owned())?;
        if let Some(gpu) = current.as_ref() {
            if gpu.lost().is_none() {
                return Ok(gpu.clone());
            }
            *current = None;
            self.recovered.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let descriptor = wgpu::DeviceDescriptor {
            label: Some("litor.export"),
            required_limits: self.adapter.limits(),
            // A render is one frame, made once: the smallest footprint, not
            // the fastest allocation.
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        };
        let (device, queue) = pollster::block_on(self.adapter.request_device(&descriptor)).map_err(|e| e.to_string())?;
        let gpu = Gpu::new(device, queue);
        *current = Some(gpu.clone());
        Ok(gpu)
    }

    /// Let go of the device after it failed, so the next render starts on a
    /// fresh one. What it held is freed with the last clone of it.
    pub fn forget(&self) {
        if let Ok(mut current) = self.current.lock()
            && current.take().is_some()
        {
            self.recovered.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// How many times a device was dropped and another asked for.
    pub fn recovered(&self) -> u32 {
        self.recovered.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(side: u32, buffer: u64) -> wgpu::Limits {
        wgpu::Limits { max_texture_dimension_2d: side, max_buffer_size: buffer, ..wgpu::Limits::default() }
    }

    #[test]
    fn a_frame_within_the_limits_is_accepted() {
        let l = limits(8192, 1 << 28);
        assert_eq!(check_frame(&l, 1920, 1080), Ok(()));
        assert_eq!(check_frame(&l, 8192, 8), Ok(()));
    }

    #[test]
    fn a_side_past_the_limit_is_refused_with_the_limit() {
        let l = limits(8192, u64::MAX);
        assert_eq!(check_frame(&l, 8194, 3000), Err(TooLarge::Side { most: 8192 }));
        assert_eq!(check_frame(&l, 100, 9000), Err(TooLarge::Side { most: 8192 }));
    }

    #[test]
    fn a_readback_past_the_buffer_limit_is_refused() {
        // 7000 × 3000 needs 28,160 × 3000 bytes of readback: 84 MB.
        let l = limits(16384, 64 << 20);
        assert_eq!(readback_bytes(7000, 3000), 28_160 * 3000);
        assert_eq!(check_frame(&l, 7000, 3000), Err(TooLarge::Readback { most: 64 << 20 }));
    }

    #[test]
    fn the_largest_frame_fits_keeps_the_shape_and_is_close_to_the_limit() {
        for (side, buffer) in [(8192, 1u64 << 28), (16384, 1 << 28), (2048, 1 << 28), (16384, 64 << 20)] {
            let l = limits(side, buffer);
            for (w, h) in [(21, 9), (16, 9), (1, 1), (9, 16), (4, 5)] {
                let (lw, lh) = largest_frame(&l, w, h);
                assert_eq!(check_frame(&l, lw, lh), Ok(()), "{w}:{h} on {side}/{buffer}");
                assert_eq!((lw % 2, lh % 2), (0, 0));
                let ratio = f64::from(w) / f64::from(h);
                assert!((f64::from(lw) / f64::from(lh) - ratio).abs() < 0.01, "{w}:{h} became {lw}×{lh}");
                // Close: a frame a tenth larger would not fit.
                let bigger = ((f64::from(lw) * 1.1) as u32 & !1, (f64::from(lh) * 1.1) as u32 & !1);
                assert!(check_frame(&l, bigger.0, bigger.1).is_err(), "{w}:{h} on {side}/{buffer}: {lw}×{lh} is not the largest");
            }
        }
    }

    /// The export device, where there is a GPU.
    fn exports() -> Option<ExportDevice> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        Some(ExportDevice::new(adapter))
    }

    #[test]
    fn a_device_lost_halfway_through_a_render_is_reported_not_a_panic() {
        let Some(exports) = exports() else {
            eprintln!("no wgpu adapter — skipping");
            return;
        };
        let gpu = exports.gpu().expect("a device");
        let catalog = litor_parts::Catalog::new();
        let brick = catalog.find("3001").expect("a 2 x 4 brick");
        let drawn = gpu.guarded(|device, queue| {
            let mut renderer = crate::Renderer::new(device);
            renderer.resize(device, 640, 480);
            // Lost between the targets and the geometry, as a driver reset
            // would do it: everything after is on a device that is gone.
            device.destroy();
            renderer.upload_part(device, &catalog, brick);
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            renderer.render(
                queue,
                &mut encoder,
                crate::CameraView { view_proj: glam::Mat4::IDENTITY, eye: glam::Vec3::Z, light_dir: glam::Vec3::Y },
            );
            queue.submit([encoder.finish()]);
            renderer.read_pixels(device, queue)
        });
        assert!(matches!(drawn, Err(GpuError::Lost(_))), "{drawn:?}");
        // Another render on it is refused straight away, and the device
        // handed out next is a new one that works.
        assert!(matches!(gpu.guarded(|_, _| Some(())), Err(GpuError::Lost(_))));
        let fresh = exports.gpu().expect("a new device");
        assert_eq!(exports.recovered(), 1);
        let pixels = fresh.guarded(|device, queue| {
            let mut renderer = crate::Renderer::new(device);
            renderer.resize(device, 64, 48);
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            renderer.render(
                queue,
                &mut encoder,
                crate::CameraView { view_proj: glam::Mat4::IDENTITY, eye: glam::Vec3::Z, light_dir: glam::Vec3::Y },
            );
            queue.submit([encoder.finish()]);
            renderer.read_pixels(device, queue)
        });
        assert_eq!(pixels.map(|p| p.len()), Ok(64 * 48 * 4));
    }

    #[test]
    fn frame_memory_counts_targets_readback_and_the_copy() {
        let (w, h) = (1920u32, 1080u32);
        let px = u64::from(w) * u64::from(h);
        // Smoothed at this size: four samples of colour and depth on top.
        assert_eq!(samples_for(w, h), crate::DEFAULT_SAMPLES);
        assert_eq!(frame_memory(w, h), px * 16 + px * 4 * 8 + readback_bytes(w, h) + px * 4);
        assert!(frame_memory(7000, 3000) > 400 << 20, "a print-size frame is hundreds of megabytes");
        // Past 4K a picture is drawn one sample a pixel, and costs no more.
        assert_eq!(samples_for(7000, 3000), 1);
        let big = 7000u64 * 3000;
        assert_eq!(frame_memory(7000, 3000), big * 16 + readback_bytes(7000, 3000) + big * 4);
    }
}
