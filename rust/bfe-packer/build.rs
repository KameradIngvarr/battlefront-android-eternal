use std::env;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::PathBuf;

fn include_tool_file(name: &str) -> bool {
    if matches!(
        name,
        "content-version.json" | "swbf2-held-missions.txt" | "swbf2-property-names.txt"
    ) {
        return true;
    }
    if !name.ends_with(".py") {
        return false;
    }
    const EXCLUDED_PREFIXES: &[&str] = &[
        "audit-",
        "actor-shader-",
        "platform-smoke-",
        "renderer-smoke-",
    ];
    const EXCLUDED_EXACT: &[&str] = &[
        "server-soak.py",
        "texture-fixtures.py",
        "prepare_server.py",
        "prepare-page-font.py",
        "vectorize_hud.py",
    ];
    !EXCLUDED_PREFIXES.iter().any(|p| name.starts_with(p)) && !EXCLUDED_EXACT.contains(&name)
}

fn fnv1a_update(hash: &mut u64, bytes: &[u8]) {
    const PRIME: u64 = 0x100000001b3;
    for &b in bytes {
        *hash ^= u64::from(b);
        *hash = hash.wrapping_mul(PRIME);
    }
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let tools_dir = manifest_dir.join("..").join("..").join("tools");
    println!("cargo:rerun-if-changed={}", tools_dir.display());
    println!("cargo:rerun-if-env-changed=BFE_EMBED_PYTHON_ZIP");

    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let entries = fs::read_dir(&tools_dir)
        .unwrap_or_else(|e| panic!("Failed to read {}: {e}", tools_dir.display()));
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !include_tool_file(name) {
            continue;
        }
        println!("cargo:rerun-if-changed={}", path.display());
        let mut data = Vec::new();
        File::open(&path)
            .and_then(|mut f| f.read_to_end(&mut data))
            .unwrap_or_else(|e| panic!("Failed to read {}: {e}", path.display()));
        files.push((name.to_string(), data));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut h1: u64 = 0xcbf29ce484222325;
    let mut h2: u64 = 0x84222325cbf29ce4;
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let bundle_path = out_dir.join("embedded_tools.bin");
    {
        let file = File::create(&bundle_path).unwrap();
        let mut w = BufWriter::new(file);
        w.write_all(&(files.len() as u32).to_le_bytes()).unwrap();
        for (name, data) in &files {
            fnv1a_update(&mut h1, name.as_bytes());
            fnv1a_update(&mut h1, &[0]);
            fnv1a_update(&mut h1, data);
            fnv1a_update(&mut h2, &(data.len() as u64).to_le_bytes());
            fnv1a_update(&mut h2, data);
            w.write_all(&(name.len() as u32).to_le_bytes()).unwrap();
            w.write_all(name.as_bytes()).unwrap();
            w.write_all(&(data.len() as u32).to_le_bytes()).unwrap();
            w.write_all(data).unwrap();
        }
        w.flush().unwrap();
    }

    let embed_py = env::var_os("CARGO_FEATURE_EMBED_PYTHON").is_some();
    let py_rs = if embed_py {
        let zip_path = env::var("BFE_EMBED_PYTHON_ZIP")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                manifest_dir
                    .join("..")
                    .join("..")
                    .join("..")
                    .join(".tmp")
                    .join("python-3.12.9-embed-amd64.zip")
            });
        let abs_zip = fs::canonicalize(&zip_path).unwrap_or_else(|e| {
            panic!(
                "embed-python feature requires embedded python zip at {}: {e}",
                zip_path.display()
            )
        });
        println!("cargo:rerun-if-changed={}", abs_zip.display());
        let py_meta = fs::metadata(&abs_zip).unwrap();
        fnv1a_update(&mut h2, &py_meta.len().to_le_bytes());
        format!(
            "pub const EMBED_PYTHON_ZIP: &[u8] = include_bytes!({:?});\n",
            abs_zip.to_string_lossy()
        )
    } else {
        "#[allow(dead_code)]\npub const EMBED_PYTHON_ZIP: &[u8] = &[];\n".to_string()
    };

    let meta_rs = format!(
        "pub const TOOLS_HASH: &str = \"{:016x}{:016x}\";\n{}",
        h1, h2, py_rs
    );
    fs::write(out_dir.join("embedded_meta.rs"), meta_rs).unwrap();
}
