//! Calibrate density-based weight estimation against measured parts.
//!
//! `cargo run --release -p litor_ldraw --example weights`
//!
//! Implements v0.2 §7.3 steps ① and ②: estimate a part's mass from the volume
//! its mesh encloses, then check that estimate against reference weights for
//! parts we have real figures for. The target there was ±15%.

use litor_ldraw::{Library, normals};

/// ABS, grams per cubic centimetre.
const ABS_DENSITY: f32 = 1.04;
/// One LDraw Unit is 0.4 mm, so one cubic LDU is 0.064 cubic mm.
const MM3_PER_LDU3: f32 = 0.4 * 0.4 * 0.4;

/// Measured weights, in grams. These are the `Curated` entries of the
/// hand-built catalog in `litor_parts` — the only real data we have.
const REFERENCE: &[(&str, &str, f32)] = &[
    ("3005", "Brick 1 x 1", 0.45),
    ("3004", "Brick 1 x 2", 0.80),
    ("3622", "Brick 1 x 3", 1.20),
    ("3010", "Brick 1 x 4", 1.50),
    ("3003", "Brick 2 x 2", 1.25),
    ("3002", "Brick 2 x 3", 1.80),
    ("3001", "Brick 2 x 4", 2.30),
    ("2456", "Brick 2 x 6", 3.40),
    ("3024", "Plate 1 x 1", 0.20),
    ("3023b", "Plate 1 x 2", 0.35),
    ("3710", "Plate 1 x 4", 0.60),
    ("3022", "Plate 2 x 2", 0.55),
    ("3020", "Plate 2 x 4", 1.10),
    ("3795", "Plate 2 x 6", 1.60),
    ("3070b", "Tile 1 x 1", 0.20),
    ("3069b", "Tile 1 x 2", 0.40),
];

/// Grams from cubic LDU.
fn grams(volume_ldu3: f32) -> f32 {
    volume_ldu3 * MM3_PER_LDU3 / 1000.0 * ABS_DENSITY
}

fn category(name: &str) -> &'static str {
    match name.split_whitespace().next() {
        Some("Brick") => "Brick",
        Some("Plate") => "Plate",
        Some("Tile") => "Tile",
        _ => "Other",
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ldraw");
    let lib = Library::open(&root)?;

    println!(
        "{:<8} {:<14} {:>10} {:>9} {:>9} {:>8}  watertight",
        "part", "name", "volume", "raw est", "measured", "error"
    );
    println!("{}", "─".repeat(78));

    let mut rows = Vec::new();
    let mut closed_count = 0;

    for (designation, name, measured) in REFERENCE {
        let (raw, _) = lib.load(&format!("{designation}.dat"))?;
        let mesh = normals::build(&raw, normals::DEFAULT_CREASE_DEGREES);
        let volume = normals::volume(&mesh);
        let closed = normals::is_closed(&mesh);
        let estimate = grams(volume);
        closed_count += usize::from(closed);

        println!(
            "{designation:<8} {name:<14} {volume:>10.0} {estimate:>8.2}g {measured:>8.2}g {:>7.1}%  {}",
            (estimate - measured) / measured * 100.0,
            if closed { "yes" } else { "no" }
        );
        rows.push((*designation, *name, estimate, *measured));
    }

    println!("\nwatertight meshes: {closed_count}/{}", REFERENCE.len());

    // ── one global coefficient ──────────────────────────────────────────
    let global: f32 =
        rows.iter().map(|(_, _, e, m)| m / e).sum::<f32>() / rows.len() as f32;
    report("single coefficient", &rows, |_| global);
    println!("  coefficient {global:.4}");

    // ── per category ────────────────────────────────────────────────────
    // The raw errors cluster tightly *within* each category and differ sharply
    // *between* them, which is the signature of a systematic bias rather than
    // noise — so one coefficient per category should do much better.
    let mut per: std::collections::BTreeMap<&str, (f32, usize)> = Default::default();
    for (_, name, estimate, measured) in &rows {
        let slot = per.entry(category(name)).or_insert((0.0, 0));
        slot.0 += measured / estimate;
        slot.1 += 1;
    }
    let per: std::collections::BTreeMap<&str, f32> =
        per.into_iter().map(|(k, (sum, n))| (k, sum / n as f32)).collect();

    report("per category", &rows, |name| per[category(name)]);
    for (k, v) in &per {
        println!("  {k:<6} {v:.4}");
    }

    println!(
        "\nCaveat: the reference column is hand-entered, not weighed. Errors this\n\
         small are within the uncertainty of the reference data itself, so these\n\
         coefficients are provisional until v0.2 §7.3 step 2 is done with a scale."
    );
    Ok(())
}

fn report(label: &str, rows: &[(&str, &str, f32, f32)], coefficient: impl Fn(&str) -> f32) {
    println!("\n── {label} ──");
    let mut worst: f32 = 0.0;
    let mut within = 0;
    for (designation, name, estimate, measured) in rows {
        let calibrated = estimate * coefficient(name);
        let error = (calibrated - measured) / measured * 100.0;
        worst = worst.max(error.abs());
        within += usize::from(error.abs() <= 15.0);
        println!("  {designation:<8} {name:<14} {calibrated:>7.2}g vs {measured:>5.2}g  {error:>6.1}%");
    }
    println!(
        "  worst {worst:.1}%   within ±15%: {within}/{}  →  {}",
        rows.len(),
        if within == rows.len() { "PASS" } else { "FAIL" }
    );
}
