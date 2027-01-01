//! Static and animated glyphs are generated together from the design catalogue.
//! The UI thread only sees embedded SVGs, without filesystem or JSON lookups.
use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
    let root = PathBuf::from("../../design/airlock-icons");
    let manifest = root.join("manifest.json");
    println!("cargo:rerun-if-changed={}", manifest.display());
    let data: serde_json::Value = serde_json::from_slice(&fs::read(manifest).unwrap()).unwrap();
    let icons = data["functionalIcons"].as_array().unwrap();
    assert_eq!(
        icons.len() as u64,
        data["counts"]["functionalIcons"].as_u64().unwrap()
    );
    let mut code = String::from("artwork! {\n");
    for record in icons {
        let id = record["id"].as_str().unwrap();
        let slug = record["slug"].as_str().unwrap();
        assert!(id.chars().all(|c| c.is_ascii_alphanumeric()));
        assert!(slug.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
        let path = root.join(format!("svg-line/{slug}.svg"));
        println!("cargo:rerun-if-changed={}", path.display());
        let svg = fs::read_to_string(path).unwrap();
        let svg = svg.trim();
        let (head, group) = svg
            .split_once("<g>")
            .unwrap_or_else(|| panic!("{id}: expected a group"));
        let body = group.rsplit_once("</g>").unwrap().0;
        assert!(svg.is_ascii() && head.contains("viewBox=\"0 0 24 24\""));
        writeln!(code, "{id} => (b{svg:?}, [").unwrap();
        // The line artwork consists of a single group of self-closing primitives.
        // Reject a changed format instead of silently dropping a layer on hover.
        for shape in body.split_inclusive("/>") {
            assert!(
                shape.ends_with("/>") && shape.matches('<').count() == 1,
                "{id}: {shape}"
            );
            let layer = format!("{head}{shape}</svg>");
            writeln!(code, "b{layer:?},").unwrap();
        }
        code.push_str("]),\n");
    }
    code.push_str("}\n");
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("atelier.rs"),
        code,
    )
    .unwrap();
}
