//! With the `bundle-client` feature: list the browser client's files (from `MULTIGAME_WEB_DIR`,
//! default `target/package/web`, as `scripts/package.sh` builds them) for `web.rs` to embed.

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=MULTIGAME_WEB_DIR");
    if std::env::var_os("CARGO_FEATURE_BUNDLE_CLIENT").is_none() {
        return;
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let dir = std::env::var_os("MULTIGAME_WEB_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest.join("../../target/package/web"));
    let dir = dir.canonicalize().unwrap_or_else(|_| {
        panic!(
            "bundle-client: no browser client build at {} (run scripts/package.sh, or set MULTIGAME_WEB_DIR)",
            dir.display()
        )
    });
    assert!(dir.join("index.html").exists(), "bundle-client: {} has no index.html", dir.display());
    let mut files = Vec::new();
    collect(&dir, &dir, &mut files);
    files.sort();
    let mut out = String::from("&[\n");
    for (name, path) in &files {
        println!("cargo:rerun-if-changed={}", path.display());
        out += &format!("    ({name:?}, include_bytes!({:?}) as &[u8]),\n", path.display().to_string());
    }
    out += "]\n";
    println!("cargo:rerun-if-changed={}", dir.display());
    let target = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("client_files.rs");
    std::fs::write(target, out).unwrap();
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(root, &path, out);
        } else {
            let name = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            out.push((name, path));
        }
    }
}
