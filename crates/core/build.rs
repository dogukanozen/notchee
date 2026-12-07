//! embeds every `locales/<tag>/<area>.json`; adding a language is adding a folder, adding an area is adding a file.

use std::path::{Path, PathBuf};
use std::{env, fs};

fn sorted(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> =
        fs::read_dir(dir).expect("locales folder").filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    paths
}

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales").canonicalize().expect("locales folder");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut rows = String::new();
    for tag in sorted(&dir).into_iter().filter(|p| p.is_dir()) {
        rows += &format!("    ({:?}, &[\n", tag.file_name().unwrap().to_string_lossy());
        for file in sorted(&tag).into_iter().filter(|p| p.extension().is_some_and(|x| x == "json")) {
            let area = file.file_stem().unwrap().to_string_lossy().into_owned();
            rows += &format!("        ({area:?}, include_str!({:?})),\n", file.display().to_string());
        }
        rows += "    ]),\n";
    }
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("locales.rs");
    fs::write(out, format!("pub static LOCALES: &[(&str, &[(&str, &str)])] = &[\n{rows}];\n")).unwrap();
}
