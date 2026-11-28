//! Writes the JSON Schema of every package file into a directory.
//!
//! `cargo run -p litor_pack --bin litor-pack-schema -- <dir>`

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| "schema".into());
    std::fs::create_dir_all(&dir).expect("create schema directory");
    for (name, schema) in litor_pack::schemas() {
        let path = std::path::Path::new(&dir).join(format!("{name}.schema.json"));
        let json = serde_json::to_string_pretty(&schema).expect("serialise schema");
        std::fs::write(&path, json + "\n").expect("write schema");
        println!("{}", path.display());
    }
}
