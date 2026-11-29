//! What is in a model file.
//!
//! `cargo run --release -p litor_io --example inspect -- "some model.io"`

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: inspect <file.io|file.ldr>");
        return Ok(());
    };
    let model = litor_io::read(std::path::Path::new(&path))?;

    println!("{}  ({})", model.name, if model.source.is_empty() { "ldr" } else { &model.source });
    println!("  parts      {}", model.parts.len());
    println!("  steps      {}", model.steps);
    let mut per_step = vec![0usize; model.steps];
    for part in &model.parts {
        if let Some(n) = per_step.get_mut(part.step) {
            *n += 1;
        }
    }
    println!("  parts per step {per_step:?}");
    println!("  submodels  {} (flattened)", model.submodels.len());
    println!("  skipped    {}", model.skipped.len());
    if !model.unknown_colors.is_empty() {
        println!("  colours this build has no code for: {:?}", model.unknown_colors);
    }
    for line in model.skipped.iter().take(5) {
        println!("     {line}");
    }

    let mut kinds: std::collections::BTreeMap<&str, usize> = Default::default();
    let mut colors: std::collections::BTreeMap<u16, usize> = Default::default();
    let mut free = 0;
    for part in &model.parts {
        *kinds.entry(part.designation.as_str()).or_default() += 1;
        *colors.entry(part.color).or_default() += 1;
        let lattice = part.transform[..3]
            .iter()
            .all(|axis| axis.iter().all(|v| (v - v.round()).abs() < 1e-6 && v.abs() <= 1.0));
        if !lattice {
            free += 1;
        }
    }
    println!("  distinct parts {}, colours {}", kinds.len(), colors.len());
    println!(
        "  free transforms {} ({:.0}%)",
        free,
        free as f32 / model.parts.len().max(1) as f32 * 100.0
    );

    let mut common: Vec<_> = kinds.into_iter().collect();
    common.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    println!("  most used:");
    for (name, n) in common.into_iter().take(5) {
        println!("     {n:5}  {name}");
    }
    Ok(())
}
