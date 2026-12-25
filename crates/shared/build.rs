//! Works out `PROTOCOL_ID`: a hash of everything a client and a server must have in common (this
//! crate's source, the maps, and the versions of the dependencies). It only depends on the files,
//! so native and browser builds of the same source agree.

use std::path::{Path, PathBuf};

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let mut files = vec![("Cargo.lock".to_string(), root.join("../../Cargo.lock"))];
    for dir in ["src", "maps"] {
        println!("cargo:rerun-if-changed={dir}");
        collect(&root, &root.join(dir), &mut files);
    }
    println!("cargo:rerun-if-changed=../../Cargo.lock");
    files.sort();
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    // 64-bit FNV-1a, with a separator after each piece.
    let mut add = |bytes: &[u8]| {
        // (Not counting carriage returns: git on Windows may add them.)
        for b in bytes.iter().filter(|b| **b != b'\r').chain(&[0]) {
            hash = (hash ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for (name, path) in &files {
        add(name.as_bytes());
        add(&std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())));
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("protocol_id.rs");
    std::fs::write(out, format!("{hash:#018x}")).unwrap();
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        if path.is_dir() {
            collect(root, &path, out);
        } else if !name.rsplit('/').next().unwrap().starts_with('.') {
            out.push((name, path));
        }
    }
}
