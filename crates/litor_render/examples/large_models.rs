//! What a large real model costs: opening it, its first frame, every frame
//! after, and the memory it holds.
//!
//! `cargo run --release -p litor_render --example large_models -- [options] [counts...]`
//!
//! ```text
//!   counts      part counts to measure; 0 means the sample as it is
//!               (default: 0 10000 50000)
//!   --frames N  frames timed per model after warm-up (default 120)
//!   --size WxH  frame size (default 1920x1080)
//!   --out DIR   where the record goes (default target/perf)
//!   --samples N samples a pixel: 4 smooths edges as the editor does by
//!               default, 1 is the editor with Smooth edges off (default 4)
//! ```
//!
//! [`stress`](stress.rs) measures a wall of three kinds of brick, which is the
//! renderer's best case. This measures the shipped sample (Voltron, 2,317
//! parts, 115 submodels) and the sample repeated side by side to ten and
//! fifty thousand parts with [`litor_build::demo::tiled`]: hundreds of
//! distinct parts, free rotations, the colours and the transparent parts a
//! real build has. A repeated model is written out to an `.mpd` first, with
//! the sample's own part files in it, so opening it goes through exactly the
//! import the editor uses.
//!
//! Each model is measured in **a process of its own** (the example runs
//! itself once per model), so memory is that model's and nothing is cached
//! from the one before — opening the parts library included, which every
//! launch of the editor pays.
//!
//! What is measured, per model:
//!
//! * **library** — indexing the LDraw library ([`Catalog::with_default_ldraw`]).
//! * **open** — reading the file and building the workspace from it: the
//!   parser, the parts the file carries itself, the occupancy and connector
//!   indexes ([`litor_build::import::into_workspace`]).
//! * **scene** — one instance per part, grouped by part, as the viewport
//!   builds them.
//! * **upload** — every distinct part's mesh worked out from the library and
//!   put on the GPU with the instances ([`Renderer::set_instances`]).
//! * **first frame** — drawing it and waiting for the GPU to finish.
//! * **to first frame** — open + scene + upload + first frame: from choosing
//!   the file to seeing it.
//! * **frame p50 / p95** — a frame from encoding to the GPU being done with
//!   it, the whole model in view at the level of detail the app would pick.
//!   Each frame is waited for on its own, so this is latency, not throughput.
//! * **RSS** — the process's resident memory after the frames, and its peak.
//! * **GPU** — the buffers and targets the renderer holds ([`Renderer::memory`]);
//!   and the driver allocator's own total where the backend reports one.
//!
//! The record is written as `large_models.json` and `large_models.md`, with
//! the machine, the adapter and the settings, so a number never travels
//! without what it was measured on. Not run in CI: it needs a GPU, a parts
//! library, and a minute.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use glam::Vec3;
use litor_parts::Catalog;
use litor_render::{CameraView, Instance, Renderer};
use serde_json::{Value, json};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--child") {
        return child(&args[1..]);
    }

    let mut counts: Vec<usize> = Vec::new();
    let (mut frames, mut size, mut out) = (120usize, (1920u32, 1080u32), PathBuf::from("target/perf"));
    let mut samples = litor_render::DEFAULT_SAMPLES;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--frames" => frames = it.next().and_then(|s| s.parse().ok()).ok_or("--frames N")?,
            "--size" => {
                let s = it.next().ok_or("--size WxH")?;
                let (w, h) = s.split_once('x').ok_or("--size WxH")?;
                size = (w.parse()?, h.parse()?);
            }
            "--out" => out = PathBuf::from(it.next().ok_or("--out DIR")?),
            "--samples" => samples = it.next().and_then(|s| s.parse().ok()).ok_or("--samples N")?,
            n => counts.push(n.parse().map_err(|_| format!("not a part count: {n}"))?),
        }
    }
    if counts.is_empty() {
        counts = vec![0, 10_000, 50_000];
    }

    // The models: the sample's own file, and files written from it.
    let sample_path = litor_build::demo::sample_path().ok_or("no sample file in assets/samples")?;
    let library = Catalog::with_default_ldraw();
    if !library.has_ldraw() {
        return Err("no LDraw library: set LITOR_LDRAW_PATH".into());
    }
    let sample = litor_build::demo::sample(&library);
    let catalog = sample.catalog.as_ref().unwrap_or(&library);
    let base = sample.workspace.model().clone();
    let carried = litor_io::read(&sample_path)?.part_files;
    let scratch = std::env::temp_dir().join("litor-large-models");
    std::fs::create_dir_all(&scratch)?;
    println!("{}", sample.status);

    let mut rows: Vec<Value> = Vec::new();
    for count in counts {
        let (path, label) = if count == 0 || count == base.len() {
            (sample_path.clone(), format!("{} (sample)", base.len()))
        } else {
            let path = scratch.join(format!("tiled-{count}.mpd"));
            write_tiled(&path, &base, catalog, count, &carried)?;
            (path, format!("{count} (sample tiled)"))
        };
        eprint!("measuring {label} … ");
        let started = Instant::now();
        let output = Command::new(std::env::current_exe()?)
            .args([
                "--child",
                &path.to_string_lossy(),
                &frames.to_string(),
                &size.0.to_string(),
                &size.1.to_string(),
                &samples.to_string(),
            ])
            .output()?;
        let line = String::from_utf8_lossy(&output.stdout)
            .lines()
            .find_map(|l| l.strip_prefix("RESULT ").map(str::to_owned))
            .ok_or_else(|| format!("the measurement of {label} failed:\n{}", String::from_utf8_lossy(&output.stderr)))?;
        eprintln!("{:.1}s", started.elapsed().as_secs_f64());
        let mut row: Value = serde_json::from_str(&line)?;
        row["model"] = json!(label);
        rows.push(row);
    }

    let machine = machine(rows.first());
    let settings = json!({ "frames": frames, "width": size.0, "height": size.1, "samples": samples, "build": "release" });
    let table = markdown(&rows);
    println!("\n{}\n{table}", describe(&machine, &settings));

    std::fs::create_dir_all(&out)?;
    let record = json!({ "machine": machine, "settings": settings, "models": rows });
    std::fs::write(out.join("large_models.json"), serde_json::to_string_pretty(&record)?)?;
    std::fs::write(out.join("large_models.md"), format!("{}\n\n{table}\n", describe(&machine, &settings)))?;
    println!("wrote {}", out.join("large_models.{json,md}").display());
    Ok(())
}

/// The sample repeated to `count` parts, as an `.mpd` that carries the
/// sample's own part files so it opens by itself.
fn write_tiled(
    path: &Path,
    base: &litor_model::Model,
    catalog: &Catalog,
    count: usize,
    carried: &[(String, String)],
) -> std::io::Result<()> {
    let model = litor_build::demo::tiled(base, catalog, count);
    let exchange = litor_build::export::to_exchange(&model, catalog, &[], &format!("Sample tiled to {count}"));
    let options = litor_io::WriteOptions {
        name: format!("tiled-{count}"),
        assemblies: litor_io::Assemblies::Keep,
        steps: true,
    };
    let mut text = litor_io::to_ldr(&exchange, &options);
    for (file, body) in carried {
        let name = file.split_once('/').map_or(file.as_str(), |(_, name)| name);
        text.push_str(&format!("\n0 FILE {name}\n{body}\n0 NOFILE\n"));
    }
    std::fs::write(path, text)
}

/// One model, in this process: `<file> <frames> <width> <height> <samples>`.
fn child(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let path = PathBuf::from(&args[0]);
    let frames: usize = args[1].parse()?;
    let (width, height): (u32, u32) = (args[2].parse()?, args[3].parse()?);
    let samples: u32 = args.get(4).map_or(Ok(litor_render::DEFAULT_SAMPLES), |s| s.parse())?;

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    let info = adapter.get_info();

    let started = Instant::now();
    let library = Catalog::with_default_ldraw();
    let library_ms = ms(started);

    // Open: what the editor does with a file it is given.
    let started = Instant::now();
    let imported = litor_io::read(&path)?;
    let extended = litor_build::import::catalog_for(&library, &imported).map(|(c, _)| c);
    let catalog = extended.as_ref().unwrap_or(&library);
    let mut workspace = litor_build::Workspace::new();
    let report = litor_build::import::into_workspace(&mut workspace, catalog, &imported);
    let open_ms = ms(started);

    let started = Instant::now();
    let mut grouped: HashMap<_, Vec<Instance>> = HashMap::new();
    let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    for inst in workspace.model().iter() {
        let extent = catalog.size(inst.part).extent();
        let b = inst.aabb(extent);
        lo = lo.min(Vec3::from(b.min));
        hi = hi.max(Vec3::from(b.max));
        grouped.entry(inst.part).or_default().push(Instance::new(
            inst.model_matrix(extent),
            catalog.color(inst.color).linear(),
            0,
        ));
    }
    let scene_ms = ms(started);

    let mut renderer = Renderer::with_samples(&device, samples);
    renderer.resize(&device, width, height);
    let started = Instant::now();
    renderer.set_instances(&device, &queue, catalog, &grouped);
    let upload_ms = ms(started);

    // The whole model in view, fitted the way the offscreen example frames
    // it, at the level of detail the app picks for that zoom.
    let target = (lo + hi) * 0.5;
    let extent = (hi - lo) * 0.5;
    let (fov, aspect) = (0.7f32, width as f32 / height as f32);
    let half = (fov * 0.5).tan();
    let distance = (extent.y.max(1.0) / half).max(extent.x.max(extent.z) / (half * aspect)) + extent.max_element() * 0.5;
    let eye = target + Vec3::new(0.72, 0.42, 0.92).normalize() * distance;
    let view_proj = glam::camera::rh::proj::directx::perspective(fov, aspect, 4.0, distance * 4.0)
        * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
    let camera = CameraView { view_proj, eye, light_dir: Vec3::new(0.45, 0.82, 0.35) };
    let pixels_per_ldu = height as f32 / (2.0 * half * (eye - target).length());
    for _ in 0..4 {
        renderer.set_detail_scale(pixels_per_ldu);
    }

    let frame = |renderer: &mut Renderer| {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("large") });
        renderer.render(&queue, &mut encoder, camera);
        queue.submit([encoder.finish()]);
    };
    let started = Instant::now();
    frame(&mut renderer);
    let _ = renderer.read_pixels(&device, &queue);
    let first_ms = ms(started);

    for _ in 0..10 {
        frame(&mut renderer);
    }
    device.poll(wgpu::PollType::wait_indefinitely())?;
    let mut times = Vec::with_capacity(frames);
    for _ in 0..frames {
        let started = Instant::now();
        frame(&mut renderer);
        device.poll(wgpu::PollType::wait_indefinitely())?;
        times.push(ms(started));
    }
    times.sort_by(f64::total_cmp);
    let pick = |p: usize| times[(times.len() * p / 100).min(times.len() - 1)];

    let stats = renderer.stats();
    let gpu = renderer.memory();
    let allocator = device.generate_allocator_report().map(|r| r.total_allocated_bytes);
    let (rss, peak) = (rss_bytes(), peak_rss_bytes());
    let result = json!({
        "parts": workspace.model().len(),
        "distinct_parts": grouped.len(),
        "missing": report.missing(),
        "file_bytes": std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0),
        "library_ms": library_ms,
        "open_ms": open_ms,
        "scene_ms": scene_ms,
        "upload_ms": upload_ms,
        "first_frame_ms": first_ms,
        "to_first_frame_ms": open_ms + scene_ms + upload_ms + first_ms,
        "frame_p50_ms": pick(50),
        "frame_p95_ms": pick(95),
        "triangles": stats.triangles,
        "draw_calls": stats.draw_calls,
        "lod": renderer.lod(),
        "rss_bytes": rss,
        "peak_rss_bytes": peak,
        "gpu_bytes": gpu.total(),
        "gpu_geometry_bytes": gpu.geometry,
        "gpu_instance_bytes": gpu.instances,
        "gpu_allocator_bytes": allocator,
        "adapter": info.name,
        "backend": format!("{:?}", info.backend),
    });
    println!("RESULT {result}");
    Ok(())
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

/// Resident memory now, from `ps`, which every Unix has.
fn rss_bytes() -> Option<u64> {
    let out = Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse::<u64>().ok().map(|kb| kb * 1024)
}

/// The most this process has ever had resident.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn peak_rss_bytes() -> Option<u64> {
    // `struct rusage`: two `timeval`s, then fourteen `long`s, the first of
    // which is the peak — in bytes on macOS and in kilobytes on Linux.
    #[repr(C)]
    struct Usage {
        times: [i64; 4],
        max_rss: i64,
        rest: [i64; 13],
    }
    unsafe extern "C" {
        fn getrusage(who: i32, usage: *mut Usage) -> i32;
    }
    let mut usage = Usage { times: [0; 4], max_rss: 0, rest: [0; 13] };
    // SAFETY: `Usage` has the layout of `struct rusage` on both platforms,
    // and RUSAGE_SELF (0) asks about this process.
    if unsafe { getrusage(0, &mut usage) } != 0 {
        return None;
    }
    let unit = if cfg!(target_os = "macos") { 1 } else { 1024 };
    Some(usage.max_rss as u64 * unit)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn peak_rss_bytes() -> Option<u64> {
    None
}

/// The machine, as far as this can tell without asking anyone.
fn machine(first: Option<&Value>) -> Value {
    let run = |cmd: &str, args: &[&str]| {
        Command::new(cmd).args(args).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).filter(|s| !s.is_empty())
    };
    let cpu = run("sysctl", &["-n", "machdep.cpu.brand_string"])
        .or_else(|| run("sh", &["-c", "grep -m1 'model name' /proc/cpuinfo | cut -d: -f2"]));
    let memory = run("sysctl", &["-n", "hw.memsize"]).and_then(|s| s.parse::<u64>().ok());
    json!({
        "os": format!("{} {}", std::env::consts::OS, run("sw_vers", &["-productVersion"]).or_else(|| run("uname", &["-r"])).unwrap_or_default()),
        "cpu": cpu,
        "cores": std::thread::available_parallelism().map(|n| n.get()).ok(),
        "memory_bytes": memory,
        "adapter": first.and_then(|r| r.get("adapter")).cloned(),
        "backend": first.and_then(|r| r.get("backend")).cloned(),
        "date": run("date", &["+%Y-%m-%d"]),
    })
}

fn describe(machine: &Value, settings: &Value) -> String {
    let s = |v: &Value| v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string());
    let gb = machine["memory_bytes"].as_u64().map_or(String::from("?"), |b| format!("{} GB", b >> 30));
    format!(
        "Measured {} on {} · {} cores · {gb} · {} ({}) · {}\n{}x{} · {} samples a pixel · {} frames per model · {} build",
        s(&machine["date"]),
        s(&machine["cpu"]),
        s(&machine["cores"]),
        s(&machine["adapter"]),
        s(&machine["backend"]),
        s(&machine["os"]),
        settings["width"],
        settings["height"],
        settings["samples"],
        settings["frames"],
        s(&settings["build"]),
    )
}

/// The record as a Markdown table.
fn markdown(rows: &[Value]) -> String {
    let ms = |r: &Value, k: &str| r[k].as_f64().map_or("—".into(), |v| if v >= 100.0 { format!("{v:.0}") } else { format!("{v:.1}") });
    let mb = |r: &Value, k: &str| r[k].as_u64().map_or("—".into(), |b| format!("{:.0}", b as f64 / 1_048_576.0));
    let mut out = String::from(
        "| model | open ms | upload ms | to first frame ms | frame p50 ms | frame p95 ms | fps (p50) | triangles | RSS MB | peak RSS MB | GPU MB |\n\
         |---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for r in rows {
        let fps = r["frame_p50_ms"].as_f64().map_or("—".into(), |v| format!("{:.0}", 1000.0 / v));
        out.push_str(&format!(
            "| {} | {} | {} | **{}** | {} | {} | {fps} | {} | {} | {} | {} |\n",
            r["model"].as_str().unwrap_or("?"),
            ms(r, "open_ms"),
            ms(r, "upload_ms"),
            ms(r, "to_first_frame_ms"),
            ms(r, "frame_p50_ms"),
            ms(r, "frame_p95_ms"),
            r["triangles"],
            mb(r, "rss_bytes"),
            mb(r, "peak_rss_bytes"),
            mb(r, "gpu_bytes"),
        ));
    }
    out.push_str("\nLibrary indexing, paid once per launch: ");
    out.push_str(&rows.iter().map(|r| format!("{} ms", ms(r, "library_ms"))).collect::<Vec<_>>().join(", "));
    out.push_str(". GPU is the renderer's own buffers and targets");
    if rows.iter().any(|r| r["gpu_allocator_bytes"].is_u64()) {
        out.push_str("; the driver allocator reported its own total in the JSON");
    } else {
        out.push_str(" (this backend reports no allocator total)");
    }
    out.push('.');
    out
}
