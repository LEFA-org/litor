//! Measure "Find by photo" on pictures of library parts. **Not part of any test
//! run**, and the only thing here that sends anything sends pictures of
//! library parts drawn by this tool: never a screenshot, never a file of the
//! person's.
//!
//! ```sh
//! export LITOR_LDRAW_PATH=~/ldraw LITOR_ENV_FILE=/path/to/.env
//! E="cargo run --release -p litor-desktop --example photo_eval --"
//! $E make DIR [--all]            # draw the eval set (no network)
//! $E s1v1 DIR --exp base         # the first prompt, one request a photo
//! $E s1   DIR --exp s1           # the new first step
//! $E s2   DIR --exp s2 --from s1 # the picture step, on what s1 found
//! $E report DIR base s1 s2       # the numbers, from what was saved
//! ```
//!
//! The set: 28 parts of the library across the tree (bricks, plates, tiles,
//! slopes, Technic, minifig, wheels, round bricks). `make` draws each at two
//! viewing angles, in two colours, on four backgrounds (white, grey table,
//! wood, noise) with a soft shadow, blur, noise and uneven light, which is
//! 16 pictures a part (`--all`; they go in `DIR/all/`). The live runs use
//! `DIR/run/<part>.png`: one of the 16 for each part, spread so that every
//! angle, colour and background is used. Every live call goes through the
//! same gate as the app's, with a daily cap of this tool's own.
//!
//! Every answer is saved under `DIR/results/`, so a re-run asks only what it
//! has not asked and `report` can be rerun, and the pool of the picture step
//! re-scored, for nothing.

use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

use glam::Vec3;
use image::{DynamicImage, Rgb, RgbImage, Rgba, RgbaImage, imageops};
use litor_ai::parts::{self, Candidate, Identification, Tuning};
use litor_ai::verify::{self, Agreement, Options, Verdict};
use litor_ai::{AiError, AiGate, Feature, KeyProvider, KeyStatus, Payload, Settings};
use litor_desktop::part_pictures::{self, PartPictures, THREE_QUARTER};
use litor_lefa::TokenStore;
use litor_parts::Catalog;
use litor_parts::taxonomy::Leaf;
use serde::{Deserialize, Serialize};

/// The set, by library part number.
const SET: [&str; 28] = [
    "3001", "3004", "3010", "3622", "3003", "3020", "3022", "3710", "3795", "3034", "3069b", "3068b", "2431", "3040b", "3039", "3045", "3037", "32524",
    "32523", "3701", "2780", "3705", "3647", "3626b", "973", "3641", "3062b", "3941",
];
const CANVAS: (u32, u32) = (1024, 768);
const ANGLES: [Vec3; 2] = [THREE_QUARTER, Vec3::new(-0.7, 1.0, 0.55)];
const ALT_COLOURS: [u16; 6] = [4, 1, 14, 2, 15, 25];

// ---------------------------------------------------------------------------
// a little deterministic randomness
// ---------------------------------------------------------------------------

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    /// 0 to 1.
    fn unit(&mut self) -> f32 {
        (self.next() % 1_000_000) as f32 / 1_000_000.0
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
    /// About a bell: the sum of three.
    fn bell(&mut self) -> f32 {
        (self.unit() + self.unit() + self.unit()) / 1.5 - 1.0
    }
}

// ---------------------------------------------------------------------------
// drawing the set
// ---------------------------------------------------------------------------

/// Which of the 16 variants a part is in the live run.
fn run_variant(i: usize) -> (usize, usize, usize) {
    (i % 4, (i / 4) % 2, (i / 8) % 2)
}

fn background(kind: usize, rng: &mut Rng) -> RgbImage {
    let (w, h) = CANVAS;
    let mut img = RgbImage::new(w, h);
    let phase = rng.range(0.0, 6.28);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let c = match kind {
                // plain white paper, a little darker toward the corners
                0 => {
                    let v = 248.0 - 22.0 * ((fx - 0.5).powi(2) + (fy - 0.5).powi(2));
                    [v, v, v - 2.0]
                }
                // a grey desk, lit from the top left
                1 => {
                    let v = 168.0 - 38.0 * (fx * 0.6 + fy * 0.8) + rng.bell() * 3.0;
                    [v, v + 1.0, v + 3.0]
                }
                // wood: grain along x, with knots of brightness
                2 => {
                    let grain = (fy * 70.0 + (fx * 5.0 + phase).sin() * 1.6 + (fy * 330.0).sin() * 0.25).sin();
                    let base = 128.0 + 22.0 * grain + rng.bell() * 6.0 - 30.0 * fx * 0.4;
                    [base + 28.0, base - 4.0, base - 52.0]
                }
                // a busy, noisy surface: speckled cloth
                _ => {
                    let blotch = ((fx * 9.0 + phase).sin() * (fy * 7.0).cos()) * 18.0;
                    let v = 120.0 + blotch + rng.bell() * 34.0;
                    [v + rng.bell() * 8.0, v, v + rng.bell() * 8.0]
                }
            };
            img.put_pixel(x, y, Rgb([c[0].clamp(0.0, 255.0) as u8, c[1].clamp(0.0, 255.0) as u8, c[2].clamp(0.0, 255.0) as u8]));
        }
    }
    img
}

/// A part with an alpha channel, from two renders on black and on white.
fn sprite(device: &wgpu::Device, queue: &wgpu::Queue, catalog: &Catalog, pictures: &mut PartPictures, part: litor_model::PartId, colour: u16, dir: Vec3) -> Option<RgbaImage> {
    pictures.set_background([0.0; 3]);
    let black = pictures.render(device, queue, catalog, part, colour, dir)?;
    pictures.set_background([1.0; 3]);
    let white = pictures.render(device, queue, catalog, part, colour, dir)?;
    let side = pictures.side();
    let mut out = RgbaImage::new(side, side);
    for (i, (b, w)) in black.chunks_exact(4).zip(white.chunks_exact(4)).enumerate() {
        let diff = (0..3).map(|k| (255 - (i32::from(w[k]) - i32::from(b[k]))).clamp(0, 255)).sum::<i32>() as f32 / 3.0 / 255.0;
        let a = diff.clamp(0.0, 1.0);
        let col = |k: usize| if a > 0.02 { (f32::from(b[k]) / a).clamp(0.0, 255.0) as u8 } else { 0 };
        out.put_pixel((i as u32) % side, (i as u32) / side, Rgba([col(0), col(1), col(2), (a * 255.0) as u8]));
    }
    Some(out)
}

/// Put the part on a background the way a phone would see it: a soft shadow,
/// uneven light and colour cast, blur and sensor noise.
fn photograph(sprite: &RgbaImage, bg_kind: usize, seed: u64) -> RgbImage {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let (w, h) = CANVAS;
    let mut canvas = background(bg_kind, &mut rng);
    // The part's own bounding box (the render has margins), scaled to a
    // 45 to 70 % share of the picture's height.
    let (mut x0, mut y0, mut x1, mut y1) = (sprite.width(), sprite.height(), 0, 0);
    for (x, y, p) in sprite.enumerate_pixels() {
        if p[3] > 40 {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    let cropped = imageops::crop_imm(sprite, x0, y0, (x1 - x0 + 1).max(1), (y1 - y0 + 1).max(1)).to_image();
    let target = rng.range(0.45, 0.7) * h as f32;
    let scale = (target / cropped.height() as f32).min(0.92 * w as f32 / cropped.width() as f32);
    let (sw, sh) = (((cropped.width() as f32 * scale) as u32).max(8), ((cropped.height() as f32 * scale) as u32).max(8));
    let part = imageops::resize(&cropped, sw, sh, imageops::FilterType::Lanczos3);
    let px = ((w - sw) as f32 * rng.range(0.25, 0.75)) as i64;
    let py = ((h - sh) as f32 * rng.range(0.3, 0.7)) as i64;

    // The shadow: the part's own outline, blurred, pushed down and right.
    let mut shadow = RgbaImage::new(w, h);
    for (x, y, p) in part.enumerate_pixels() {
        let (tx, ty) = (px + i64::from(x) + 14, py + i64::from(y) + 20);
        if (0..i64::from(w)).contains(&tx) && (0..i64::from(h)).contains(&ty) {
            shadow.put_pixel(tx as u32, ty as u32, Rgba([0, 0, 0, p[3]]));
        }
    }
    let shadow = imageops::blur(&shadow, 12.0);
    for (x, y, s) in shadow.enumerate_pixels() {
        let a = f32::from(s[3]) / 255.0 * 0.45;
        let p = canvas.get_pixel_mut(x, y);
        for k in 0..3 {
            p[k] = (f32::from(p[k]) * (1.0 - a)) as u8;
        }
    }
    for (x, y, p) in part.enumerate_pixels() {
        let (tx, ty) = (px + i64::from(x), py + i64::from(y));
        if !(0..i64::from(w)).contains(&tx) || !(0..i64::from(h)).contains(&ty) {
            continue;
        }
        let a = f32::from(p[3]) / 255.0;
        let q = canvas.get_pixel_mut(tx as u32, ty as u32);
        for k in 0..3 {
            q[k] = (f32::from(p[k]) * a + f32::from(q[k]) * (1.0 - a)) as u8;
        }
    }
    // Light: a gradient across the picture, a brightness and a colour cast.
    let gain = rng.range(0.82, 1.08);
    let cast = [rng.range(0.94, 1.06), 1.0, rng.range(0.9, 1.04)];
    let tilt = rng.range(-0.18, 0.18);
    for (x, y, p) in canvas.enumerate_pixels_mut() {
        let l = gain * (1.0 + tilt * (x as f32 / w as f32 - 0.5) * 2.0 - 0.06 * (y as f32 / h as f32));
        for k in 0..3 {
            p[k] = (f32::from(p[k]) * l * cast[k]).clamp(0.0, 255.0) as u8;
        }
    }
    let blur = [0.6, 1.0, 1.5][(rng.next() % 3) as usize];
    let mut out = DynamicImage::ImageRgb8(canvas).blur(blur).to_rgb8();
    let noise = rng.range(3.0, 8.0);
    for p in out.pixels_mut() {
        let n = rng.bell() * noise;
        for k in 0..3 {
            p[k] = (f32::from(p[k]) + n + rng.bell() * noise * 0.4).clamp(0.0, 255.0) as u8;
        }
    }
    out
}

fn device() -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).expect("an adapter");
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("a device")
}

fn make(dir: &str, all: bool) {
    let catalog = Catalog::with_default_ldraw();
    let (device, queue) = device();
    let mut pictures = PartPictures::new(&device, 640, [0.0; 3]);
    std::fs::create_dir_all(format!("{dir}/run")).expect("a folder");
    if all {
        std::fs::create_dir_all(format!("{dir}/all")).expect("a folder");
    }
    let mut montage = RgbImage::new(CANVAS.0 / 4 * 7, CANVAS.1 / 4 * 4);
    for (i, designation) in SET.iter().enumerate() {
        let Some(part) = catalog.find(designation) else {
            println!("{designation}: NOT IN THE LIBRARY");
            continue;
        };
        let usual = catalog.usual_colour(part);
        let alt = ALT_COLOURS.iter().copied().cycle().skip(i).find(|c| *c != usual).unwrap_or(4);
        let colours = [usual, alt];
        let (run_bg, run_angle, run_colour) = run_variant(i);
        for (a, angle) in ANGLES.iter().enumerate() {
            for (c, colour) in colours.iter().enumerate() {
                if !all && (a, c) != (run_angle, run_colour) {
                    continue;
                }
                let Some(sprite) = sprite(&device, &queue, &catalog, &mut pictures, part, *colour, *angle) else { continue };
                for bg in 0..4 {
                    if !all && bg != run_bg {
                        continue;
                    }
                    let img = photograph(&sprite, bg, (i * 1000 + a * 100 + c * 10 + bg) as u64 + 7);
                    if all {
                        let mut jpeg = Vec::new();
                        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90).encode_image(&img).expect("a jpeg");
                        std::fs::write(format!("{dir}/all/{designation}_a{a}c{c}b{bg}.jpg"), jpeg).expect("a file");
                    }
                    if (a, c, bg) == (run_angle, run_colour, run_bg) {
                        img.save(format!("{dir}/run/{designation}.png")).expect("a file");
                        let small = imageops::resize(&img, CANVAS.0 / 4, CANVAS.1 / 4, imageops::FilterType::Triangle);
                        imageops::replace(&mut montage, &small, (i as i64 % 7) * i64::from(CANVAS.0 / 4), (i as i64 / 7) * i64::from(CANVAS.1 / 4));
                    }
                }
            }
        }
        println!("{designation}  {}  (angle {run_angle}, colour {}, background {run_bg})", catalog.description(part), colours[run_colour]);
    }
    montage.save(format!("{dir}/run_overview.png")).expect("a file");
}

// ---------------------------------------------------------------------------
// what is saved
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Default)]
struct Cand {
    part_type: String,
    size: Option<String>,
    features: Vec<String>,
    search: String,
    confidence: f32,
    evidence: String,
    category: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
struct Rec {
    part: String,
    error: String,
    ms: u64,
    /// The first step's descriptions.
    candidates: Vec<Cand>,
    unsure: bool,
    /// The picture step: the sheet's parts in cell order, the cells picked.
    sheet: Vec<String>,
    picks: Vec<usize>,
    reasons: Vec<String>,
    seen: String,
    none: bool,
}

fn to_cand(c: &Candidate) -> Cand {
    Cand {
        part_type: c.part_type.clone(),
        size: c.size.clone(),
        features: c.features.clone(),
        search: c.search.clone(),
        confidence: c.confidence,
        evidence: c.evidence.clone(),
        category: c.category.map(|l| l.name().to_owned()),
    }
}

fn from_cands(cands: &[Cand], unsure: bool) -> Identification {
    Identification {
        candidates: cands
            .iter()
            .map(|c| Candidate {
                part_type: c.part_type.clone(),
                size: c.size.clone(),
                features: c.features.clone(),
                colour: None,
                search: c.search.clone(),
                confidence: c.confidence,
                evidence: c.evidence.clone(),
                category: c.category.as_deref().and_then(|n| Leaf::ALL.iter().copied().find(|l| l.name() == n)),
            })
            .collect(),
        caveats: vec![],
        unsure,
    }
}

type Results = BTreeMap<String, Rec>;

fn load(dir: &str, exp: &str) -> Results {
    std::fs::read_to_string(format!("{dir}/results/{exp}.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save(dir: &str, exp: &str, results: &Results) {
    std::fs::create_dir_all(format!("{dir}/results")).expect("a folder");
    std::fs::write(format!("{dir}/results/{exp}.json"), serde_json::to_string_pretty(results).expect("json")).expect("a file");
}

// ---------------------------------------------------------------------------
// the live runs
// ---------------------------------------------------------------------------

struct Flags {
    exp: String,
    from: String,
    model: Option<String>,
    names: bool,
    temp: Option<f32>,
    thinking: Option<String>,
    side: u32,
    timeout: u64,
    cap: u32,
    every3: bool,
    only: Vec<String>,
    key_check: bool,
}

fn flags(args: &[String]) -> Flags {
    let mut f = Flags {
        exp: "exp".into(),
        from: "s1".into(),
        model: None,
        names: false,
        temp: None,
        thinking: None,
        side: 1024,
        timeout: 30,
        cap: 40,
        every3: false,
        only: vec![],
        key_check: false,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().unwrap_or_default();
        match a.as_str() {
            "--exp" => f.exp = value(),
            "--from" => f.from = value(),
            "--model" => f.model = Some(value()),
            "--names" => f.names = true,
            "--temp" => f.temp = value().parse().ok(),
            "--thinking" => f.thinking = Some(value()),
            "--side" => f.side = value().parse().unwrap_or(1024),
            "--timeout" => f.timeout = value().parse().unwrap_or(30),
            "--cap" => f.cap = value().parse().unwrap_or(40),
            "--every3" => f.every3 = true,
            "--only" => f.only = value().split(',').map(str::to_owned).collect(),
            "--check-key" => f.key_check = true,
            _ => {}
        }
    }
    f
}

fn gate(f: &Flags) -> Option<AiGate> {
    let keys = KeyProvider::new(TokenStore::memory(), None);
    match keys.status() {
        KeyStatus::Found(source) => println!("key: found ({source:?})"),
        _ => {
            println!("key: not found");
            return None;
        }
    }
    let dir = std::env::temp_dir().join("litor-ai-photo-eval");
    let gate = AiGate::new(Some(dir), keys).with_endpoint(litor_ai::gemini::ENDPOINT, Duration::from_secs(f.timeout), vec![Duration::from_secs(4), Duration::from_secs(10)]);
    let mut policy = Settings { online: true, daily_cap: f.cap, ..Settings::default() };
    if let Some(m) = &f.model {
        policy.model = m.clone();
    }
    for feature in Feature::CONSENTED {
        policy.consent(feature, true);
    }
    gate.set_policy(&policy);
    println!("model: {}; requests so far today: {} of {}", policy.model_id(), gate.usage().count, gate.usage().cap);
    Some(gate)
}

/// Four near-twins of other parts in the set are drawn but not sent, to
/// keep the live run within its request budget.
const NOT_SENT: [&str; 4] = ["3004", "3003", "2431", "3039"];

fn wanted(f: &Flags) -> Vec<(usize, &'static str)> {
    SET.iter()
        .copied()
        .enumerate()
        .filter(|(_, d)| !NOT_SENT.contains(d))
        .enumerate()
        .filter(|(n, (_, d))| (!f.every3 || n % 3 == 0) && (f.only.is_empty() || f.only.iter().any(|o| o == d)))
        .map(|(_, x)| x)
        .collect()
}

fn picture(dir: &str, part: &str, side: u32) -> Option<litor_ai::image::Prepared> {
    litor_ai::image::prepare_to(&std::fs::read(format!("{dir}/run/{part}.png")).ok()?, side).ok()
}

fn payload(what: &str, bytes: usize) -> Payload {
    Payload::new(what, bytes).confirmed()
}

fn step_one(dir: &str, f: &Flags, legacy: bool) {
    let Some(gate) = gate(f) else { return };
    let mut results = load(dir, &f.exp);
    let tuning = Tuning { temperature: f.temp, thinking: f.thinking.clone() };
    for (_, part) in wanted(f) {
        // A photograph that failed is asked again; one that answered is not.
        if results.get(part).is_some_and(|r| r.error.is_empty()) {
            continue;
        }
        let Some(prepared) = picture(dir, part, f.side) else {
            println!("{part}: no picture");
            continue;
        };
        let started = Instant::now();
        let result = gate.run(Feature::PartPhoto, &payload("a picture of a part", prepared.jpeg.len()), |g| {
            if legacy { parts::identify_v1(g, &prepared.jpeg) } else { parts::identify_with(g, &prepared.jpeg, &tuning) }
        });
        let mut rec = Rec { part: part.to_owned(), ms: started.elapsed().as_millis() as u64, ..Rec::default() };
        match result {
            Ok(found) => {
                rec.candidates = found.candidates.iter().map(to_cand).collect();
                rec.unsure = found.unsure;
                println!("{part}: {} ms, {} descriptions, best: {}", rec.ms, rec.candidates.len(), found.candidates.first().map_or("-".into(), |c| c.describe()));
            }
            Err(e) => {
                rec.error = e.kind().to_owned();
                println!("{part}: {} after {} ms", e.kind(), rec.ms);
                if matches!(e, AiError::LimitReached { .. } | AiError::NoKey | AiError::KeyRejected | AiError::BadRequest) {
                    break;
                }
            }
        }
        results.insert(part.to_owned(), rec);
        save(dir, &f.exp, &results);
    }
    println!("requests today: {} of {}", gate.usage().count, gate.usage().cap);
}

fn step_two(dir: &str, f: &Flags) {
    let Some(gate) = gate(f) else { return };
    let catalog = Catalog::with_default_ldraw();
    let (device, queue) = device();
    let first = load(dir, &f.from);
    let mut results = load(dir, &f.exp);
    let options = Options { names: f.names, tuning: Tuning { temperature: f.temp, thinking: f.thinking.clone() } };
    for (_, part) in wanted(f) {
        let Some(one) = first.get(part).filter(|r| r.error.is_empty() && !r.candidates.is_empty()) else { continue };
        if results.contains_key(part) {
            continue;
        }
        let Some(prepared) = picture(dir, part, f.side) else { continue };
        let found = from_cands(&one.candidates, one.unsure);
        let pool = verify::pool(&catalog, &found, verify::POOL);
        let Ok(sheet) = part_pictures::contact_sheet(&device, &queue, &catalog, &pool) else { continue };
        let _ = std::fs::write(format!("{dir}/sheet_{part}.jpg"), &sheet.jpeg);
        let names: Vec<String> = pool.iter().map(|p| catalog.description(*p).to_owned()).collect();
        let started = Instant::now();
        let bytes = prepared.jpeg.len() + sheet.jpeg.len();
        let result = gate.run(Feature::PartPhoto, &payload("the photograph and a sheet", bytes), |g| verify::verify(g, &prepared.jpeg, &sheet, &names, &options));
        let mut rec = Rec {
            part: part.to_owned(),
            ms: started.elapsed().as_millis() as u64,
            sheet: pool.iter().map(|p| catalog.designation(*p).to_owned()).collect(),
            ..Rec::default()
        };
        match result {
            Ok(v) => {
                rec.picks = v.picks.iter().map(|p| p.number).collect();
                rec.reasons = v.picks.iter().map(|p| p.reason.clone()).collect();
                rec.seen = v.seen.clone();
                rec.none = v.none_match;
                let named: Vec<&str> = v.picks.iter().map(|p| rec.sheet[p.number - 1].as_str()).collect();
                println!("{part}: {} ms, {} cells, picked {named:?}", rec.ms, pool.len());
            }
            Err(e) => {
                rec.error = e.kind().to_owned();
                println!("{part}: {} after {} ms", e.kind(), rec.ms);
                if matches!(e, AiError::LimitReached { .. } | AiError::NoKey | AiError::KeyRejected | AiError::BadRequest) {
                    break;
                }
            }
        }
        results.insert(part.to_owned(), rec);
        save(dir, &f.exp, &results);
    }
    println!("requests today: {} of {}", gate.usage().count, gate.usage().cap);
}

// ---------------------------------------------------------------------------
// the numbers
// ---------------------------------------------------------------------------

/// Parts that are the same part for a photograph: the one asked about, and
/// any other listed part with the same name.
fn equivalents(catalog: &Catalog, designation: &str) -> HashSet<String> {
    let mut set = HashSet::from([designation.to_owned()]);
    if let Some(id) = catalog.find(designation) {
        let name = catalog.description(id).to_lowercase();
        for (_, d, desc) in catalog.browse() {
            if desc.to_lowercase() == name {
                set.insert(d.to_owned());
            }
        }
    }
    set
}

fn rank_of(list: &[String], truth: &HashSet<String>) -> Option<usize> {
    list.iter().position(|d| truth.contains(d)).map(|i| i + 1)
}

fn percentile(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    sorted[(((sorted.len() - 1) as f64) * p).round() as usize]
}

#[derive(Default)]
struct Tally {
    n: usize,
    ok: usize,
    ranks: Vec<Option<usize>>,
    strict: Vec<Option<usize>>,
    ms: Vec<u64>,
}

impl Tally {
    fn add(&mut self, rec: &Rec, equiv: Option<usize>, strict: Option<usize>) {
        self.n += 1;
        self.ok += usize::from(rec.error.is_empty());
        self.ranks.push(equiv);
        self.strict.push(strict);
        if rec.error.is_empty() {
            self.ms.push(rec.ms);
        }
    }

    fn line(&self, name: &str, requests: f64) -> String {
        let at = |v: &[Option<usize>], k: usize| v.iter().filter(|r| r.is_some_and(|r| r <= k)).count();
        let mut ms = self.ms.clone();
        ms.sort_unstable();
        format!(
            "| {name} | {} | {}/{} | {}/{} | {}/{} | {}/{} | {:.1} | {:.1} s | {:.1} s |",
            self.n,
            at(&self.ranks, 1),
            self.n,
            at(&self.ranks, 3),
            self.n,
            at(&self.ranks, 5),
            self.n,
            at(&self.strict, 1),
            self.n,
            requests,
            percentile(&ms, 0.5) as f64 / 1000.0,
            percentile(&ms, 0.95) as f64 / 1000.0,
        )
    }
}

fn report(dir: &str, names: &[String]) {
    let catalog = Catalog::with_default_ldraw();
    println!("| step | photos | rank 1 | within 3 | within 5 | exact part at 1 | requests a photo | p50 | p95 |");
    println!("|---|---|---|---|---|---|---|---|---|");
    let truth = |part: &str| (equivalents(&catalog, part), HashSet::from([part.to_owned()]));
    for name in names {
        let results = load(dir, name);
        let is_two = results.values().any(|r| !r.sheet.is_empty());
        let mut stage: BTreeMap<&str, Tally> = BTreeMap::new();
        let mut pool_hit = 0;
        let mut wrong_first = Vec::new();
        for (part, rec) in &results {
            let (eq, ex) = truth(part);
            let rank_both = |list: &[String]| (rank_of(list, &eq), rank_of(list, &ex));
            if !is_two {
                let found = from_cands(&rec.candidates, rec.unsure);
                let possible = parts::map_candidates(&catalog, &found);
                let list: Vec<String> = possible.iter().map(|p| catalog.designation(p.part).to_owned()).collect();
                let (e, s) = rank_both(&list);
                stage.entry("description").or_default().add(rec, e, s);
                if e != Some(1) {
                    wrong_first.push(format!("{part}: {} -> {:?}", rec.candidates.first().map_or("-".into(), |c| format!("{} {}", c.part_type, c.size.clone().unwrap_or_default())), &list[..list.len().min(3)]));
                }
                // the pool the picture step would draw
                let pool: Vec<String> = verify::pool(&catalog, &found, verify::POOL).iter().map(|p| catalog.designation(*p).to_owned()).collect();
                pool_hit += usize::from(rank_of(&pool, &eq).is_some());
                continue;
            }
            // the picture step, on its own and combined
            let picks: Vec<String> = rec.picks.iter().filter_map(|n| rec.sheet.get(n - 1).cloned()).collect();
            let (e, s) = rank_both(&picks);
            stage.entry("picture step alone").or_default().add(rec, e, s);
            pool_hit += usize::from(rank_of(&rec.sheet, &eq).is_some());
            let one = Rec { candidates: vec![], ..rec.clone() };
            let _ = one;
        }
        println!("<!-- {name}: sheet/pool held the part for {pool_hit} of {} -->", results.len());
        for (label, tally) in &stage {
            println!("{}", tally.line(&format!("{name}: {label}"), 1.0));
        }
        for w in wrong_first.iter().take(40) {
            println!("<!--   {w} -->");
        }
        let errors: Vec<&str> = results.values().filter(|r| !r.error.is_empty()).map(|r| r.error.as_str()).collect();
        if !errors.is_empty() {
            println!("<!-- {name}: failed: {errors:?} -->");
        }
    }
}

/// Both steps together: the description step's list, the picture step's
/// picks, combined in the orders the app could use.
fn combined(dir: &str, first: &str, second: &str) {
    let catalog = Catalog::with_default_ldraw();
    let (one, two) = (load(dir, first), load(dir, second));
    let mut tallies: BTreeMap<&str, Tally> = BTreeMap::new();
    let mut agree = (0, 0, 0, 0); // both-first correct at 1 | wrong | picture-only at 1 correct | wrong
    for (part, a) in &one {
        let Some(b) = two.get(part) else { continue };
        let eq = equivalents(&catalog, part);
        let ex = HashSet::from([part.to_owned()]);
        let found = from_cands(&a.candidates, a.unsure);
        let described = parts::map_candidates(&catalog, &found);
        let list = |m: &[verify::Match]| m.iter().map(|m| catalog.designation(m.part).to_owned()).collect::<Vec<_>>();
        let sheet: Vec<litor_model::PartId> = b.sheet.iter().filter_map(|d| catalog.find(d)).collect();
        let verdict = Verdict {
            seen: String::new(),
            picks: b.picks.iter().zip(&b.reasons).map(|(n, r)| verify::Pick { number: *n, reason: r.clone() }).collect(),
            none_match: b.none,
        };
        let both_first = if b.error.is_empty() { verify::combine(&described, &sheet, &verdict) } else { verify::combine(&described, &sheet, &Verdict { picks: vec![], ..verdict.clone() }) };
        let both_list = list(&both_first);
        // picture picks in their own order, then the descriptions
        let mut pick_first: Vec<String> = verdict.picks.iter().filter_map(|p| sheet.get(p.number - 1)).map(|p| catalog.designation(*p).to_owned()).collect();
        for p in &described {
            let d = catalog.designation(p.part).to_owned();
            if !pick_first.contains(&d) {
                pick_first.push(d);
            }
        }
        let desc_only: Vec<String> = described.iter().map(|p| catalog.designation(p.part).to_owned()).collect();
        for (label, l) in [("description step alone", &desc_only), ("both agree first (app order)", &both_list), ("picture picks first, then descriptions", &pick_first)] {
            tallies.entry(label).or_default().add(a, rank_of(l, &eq), rank_of(l, &ex));
        }
        if let Some(top) = both_first.first() {
            let right = eq.contains(catalog.designation(top.part));
            match (top.agreement, right) {
                (Agreement::Both, true) => agree.0 += 1,
                (Agreement::Both, false) => agree.1 += 1,
                (Agreement::PictureOnly, true) => agree.2 += 1,
                (Agreement::PictureOnly, false) => agree.3 += 1,
                _ => {}
            }
        }
    }
    println!("| order | photos | rank 1 | within 3 | within 5 | exact part at 1 | | | |");
    println!("|---|---|---|---|---|---|---|---|---|");
    for (label, t) in &tallies {
        println!("{}", t.line(label, 2.0));
    }
    println!("top of the app's order: named by both steps: {} right, {} wrong; picture step only: {} right, {} wrong", agree.0, agree.1, agree.2, agree.3);
}

/// How often the part is among the parts the picture step would draw, for
/// the descriptions of each saved first step. Free: no request.
fn pool_recall(dir: &str, names: &[String]) {
    let catalog = Catalog::with_default_ldraw();
    for name in names {
        let results = load(dir, name);
        let (mut held, mut n, mut total) = (0, 0, 0);
        let mut missed = Vec::new();
        for (part, rec) in &results {
            if rec.candidates.is_empty() {
                continue;
            }
            n += 1;
            let found = from_cands(&rec.candidates, rec.unsure);
            let pool = verify::pool(&catalog, &found, verify::POOL);
            total += pool.len();
            let list: Vec<String> = pool.iter().map(|p| catalog.designation(*p).to_owned()).collect();
            let truth = equivalents(&catalog, part);
            if rank_of(&list, &truth).is_some() {
                held += 1;
            } else {
                let leaf = catalog.find(part).map(|p| catalog.leaf(p).name()).unwrap_or("?");
                let said: Vec<String> = rec.candidates.iter().take(3).map(|c| format!("{} {} [{}]", c.part_type, c.size.clone().unwrap_or_default(), c.category.clone().unwrap_or_default())).collect();
                missed.push(format!("{part} ({leaf}) said {said:?}"));
            }
        }
        println!("{name}: the part is on the sheet for {held} of {n} photos (sheets of {:.1} parts on average)", total as f64 / n.max(1) as f64);
        for m in missed {
            println!("   missed: {m}");
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mode, dir) = (args.first().cloned().unwrap_or_default(), args.get(1).cloned().unwrap_or_default());
    let rest = args.get(2..).unwrap_or_default();
    let f = flags(rest);
    let _ = f.key_check;
    match mode.as_str() {
        "make" => make(&dir, rest.iter().any(|a| a == "--all")),
        "s1v1" => step_one(&dir, &f, true),
        "s1" => step_one(&dir, &f, false),
        "s2" => step_two(&dir, &f),
        "report" => report(&dir, &rest.iter().filter(|a| !a.starts_with("--")).cloned().collect::<Vec<_>>()),
        "pool" => pool_recall(&dir, &rest.iter().filter(|a| !a.starts_with("--")).cloned().collect::<Vec<_>>()),
        "combined" => combined(&dir, rest.first().map_or("s1", String::as_str), rest.get(1).map_or("s2", String::as_str)),
        _ => println!("make | s1v1 | s1 | s2 | report | combined; see the top of this file"),
    }
}
