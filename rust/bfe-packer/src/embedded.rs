//! Extraction of bundled `tools/` scripts and the optional bundled CPython runtime.

use std::fs;
#[cfg(feature = "embed-python")]
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

include!(concat!(env!("OUT_DIR"), "/embedded_meta.rs"));

const EMBEDDED_TOOLS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/embedded_tools.bin"));

#[allow(dead_code)]
pub struct ExtractedRuntime {
    pub tools_dir: PathBuf,
    pub python_exe: Option<PathBuf>,
}

fn cache_base_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CACHE_HOME"))
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
    {
        return Ok(dir.join("battlefront-eternal").join(format!("packer-{TOOLS_HASH}")));
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        return Ok(home
            .join(".cache")
            .join("battlefront-eternal")
            .join(format!("packer-{TOOLS_HASH}")));
    }
    Ok(std::env::temp_dir().join(format!("bfe-packer-{TOOLS_HASH}")))
}

fn read_u32_le(buf: &[u8], off: &mut usize) -> Result<u32, String> {
    let end = off.checked_add(4).ok_or("Embedded bundle truncated")?;
    let slice: [u8; 4] = buf
        .get(*off..end)
        .ok_or("Embedded bundle truncated")?
        .try_into()
        .map_err(|_| "Embedded bundle truncated")?;
    *off = end;
    Ok(u32::from_le_bytes(slice))
}

fn extract_tools_bundle(tools_dir: &Path) -> Result<(), String> {
    let marker = tools_dir.join(".extracted-ok");
    if marker.is_file() {
        return Ok(());
    }
    fs::create_dir_all(tools_dir)
        .map_err(|e| format!("Failed creating {}: {e}", tools_dir.display()))?;
    let mut off = 0usize;
    let count = read_u32_le(EMBEDDED_TOOLS, &mut off)?;
    for _ in 0..count {
        let name_len = read_u32_le(EMBEDDED_TOOLS, &mut off)? as usize;
        let name_end = off.checked_add(name_len).ok_or("Embedded bundle corrupt")?;
        let name = std::str::from_utf8(
            EMBEDDED_TOOLS
                .get(off..name_end)
                .ok_or("Embedded bundle corrupt")?,
        )
        .map_err(|_| "Non-UTF-8 name in embedded bundle")?;
        off = name_end;

        let data_len = read_u32_le(EMBEDDED_TOOLS, &mut off)? as usize;
        let data_end = off.checked_add(data_len).ok_or("Embedded bundle corrupt")?;
        let data = EMBEDDED_TOOLS
            .get(off..data_end)
            .ok_or("Embedded bundle corrupt")?;
        off = data_end;

        if name.contains('/') || name.contains('\\') || name == ".." {
            return Err(format!("Invalid embedded filename: {name}"));
        }
        fs::write(tools_dir.join(name), data)
            .map_err(|e| format!("Failed writing embedded {name}: {e}"))?;
    }
    fs::write(&marker, TOOLS_HASH)
        .map_err(|e| format!("Failed writing marker {}: {e}", marker.display()))?;
    Ok(())
}

#[cfg(feature = "embed-python")]
fn extract_embedded_python(py_dir: &Path) -> Result<PathBuf, String> {
    let executable = if cfg!(windows) { "python.exe" } else { "bin/python3" };
    let exe = py_dir.join(executable);
    let ready = || py_dir.join(".extracted-ok").is_file() && exe.is_file();
    if ready() {
        return Ok(exe);
    }

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let staged = py_dir.with_extension(format!("tmp-{}-{stamp}", std::process::id()));
    fs::create_dir(&staged).map_err(|e| format!("Failed creating {}: {e}", staged.display()))?;
    let result = (|| -> Result<(), String> {
        extract_zip_entries(EMBED_PYTHON_ZIP, &staged)?;
        if !staged.join(executable).is_file() {
            return Err(format!("Embedded Python is missing {executable}"));
        }
        // Support the older official Windows embeddable ZIP as well.
        let pth = staged.join("python312._pth");
        if pth.is_file() {
            fs::write(&pth, "python312.zip\n.\n../tools\nimport site\n")
                .map_err(|e| format!("Failed writing {}: {e}", pth.display()))?;
        }
        fs::write(staged.join(".extracted-ok"), TOOLS_HASH)
            .map_err(|e| format!("Failed writing Python marker: {e}"))?;
        match fs::rename(&staged, py_dir) {
            Ok(()) => Ok(()),
            Err(_) if ready() => Ok(()),
            Err(e) => Err(format!("Failed installing {}: {e}", py_dir.display())),
        }
    })();
    if staged.exists() {
        let _ = fs::remove_dir_all(&staged);
    }
    result?;
    Ok(exe)
}

#[cfg(not(feature = "embed-python"))]
fn extract_embedded_python(_py_dir: &Path) -> Result<Option<PathBuf>, String> {
    Ok(None)
}

#[cfg(feature = "embed-python")]
fn u16_at(buf: &[u8], off: usize) -> Result<u16, String> {
    let b: [u8; 2] = buf
        .get(off..off + 2)
        .ok_or("Embedded python zip truncated")?
        .try_into()
        .map_err(|_| "Embedded python zip truncated")?;
    Ok(u16::from_le_bytes(b))
}

#[cfg(feature = "embed-python")]
fn u32_at(buf: &[u8], off: usize) -> Result<u32, String> {
    let b: [u8; 4] = buf
        .get(off..off + 4)
        .ok_or("Embedded python zip truncated")?
        .try_into()
        .map_err(|_| "Embedded python zip truncated")?;
    Ok(u32::from_le_bytes(b))
}

#[cfg(feature = "embed-python")]
fn extract_zip_entries(zip: &[u8], dest_dir: &Path) -> Result<(), String> {
    if zip.len() < 22 {
        return Err("Embedded python zip is too small".to_string());
    }
    let min_off = zip.len().saturating_sub(22 + 65535);
    let eocd_off = (min_off..=zip.len() - 22)
        .rev()
        .find(|&i| zip.get(i..i + 4) == Some(&[0x50, 0x4b, 0x05, 0x06]))
        .ok_or("EOCD missing in embedded python zip")?;
    let total_entries = u16_at(zip, eocd_off + 10)? as usize;
    let cd_size = u32_at(zip, eocd_off + 12)? as usize;
    let cd_off = u32_at(zip, eocd_off + 16)? as usize;
    let mut pos = cd_off;
    let cd_end = cd_off + cd_size;

    for _ in 0..total_entries {
        if pos + 46 > cd_end || zip.get(pos..pos + 4) != Some(&[0x50, 0x4b, 0x01, 0x02]) {
            return Err("Corrupt central directory in embedded python zip".to_string());
        }
        let method = u16_at(zip, pos + 10)?;
        let comp_size = u32_at(zip, pos + 20)? as usize;
        let uncomp_size = u32_at(zip, pos + 24)? as usize;
        let name_len = u16_at(zip, pos + 28)? as usize;
        let extra_len = u16_at(zip, pos + 30)? as usize;
        let comment_len = u16_at(zip, pos + 32)? as usize;
        #[cfg(unix)]
        let executable = (u32_at(zip, pos + 38)? >> 16) & 0o111 != 0;
        let local_off = u32_at(zip, pos + 42)? as usize;

        let name = std::str::from_utf8(
            zip.get(pos + 46..pos + 46 + name_len)
                .ok_or("Invalid filename in embedded python zip")?,
        )
        .map_err(|_| "Non-UTF-8 filename in embedded python zip")?;
        pos += 46 + name_len + extra_len + comment_len;

        if name.ends_with('/') {
            continue;
        }
        let mut target = dest_dir.to_path_buf();
        for seg in name.split('/') {
            if seg.is_empty() || seg == "." || seg == ".." || seg.contains(['\\', ':']) {
                return Err(format!("Unsafe zip entry path: {name}"));
            }
            target.push(seg);
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Mkdir failed: {e}"))?;
        }
        if zip.get(local_off..local_off + 4) != Some(&[0x50, 0x4b, 0x03, 0x04]) {
            return Err(format!("Invalid local header for {name}"));
        }
        let lh_name_len = u16_at(zip, local_off + 26)? as usize;
        let lh_extra_len = u16_at(zip, local_off + 28)? as usize;
        let data_start = local_off + 30 + lh_name_len + lh_extra_len;
        let comp = zip
            .get(data_start..data_start + comp_size)
            .ok_or("Truncated data in embedded python zip")?;

        let decoded = match method {
            0 => comp.to_vec(),
            8 => {
                let mut out = Vec::with_capacity(uncomp_size);
                flate2::read::DeflateDecoder::new(Cursor::new(comp))
                    .read_to_end(&mut out)
                    .map_err(|e| format!("Failed inflating {name}: {e}"))?;
                out
            }
            _ => return Err(format!("Unsupported compression method {method} for {name}")),
        };
        if decoded.len() != uncomp_size {
            return Err(format!("Wrong uncompressed size for {name}"));
        }
        fs::write(&target, decoded)
            .map_err(|e| format!("Failed writing {}: {e}", target.display()))?;
        #[cfg(unix)]
        if executable {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&target, fs::Permissions::from_mode(0o755))
                .map_err(|e| format!("Failed making {} executable: {e}", target.display()))?;
        }
    }
    Ok(())
}

/// Ensures bundled `tools/` (and embedded Python on `embed-python` builds) are unpacked.
pub fn ensure_extracted_runtime() -> Result<ExtractedRuntime, String> {
    let base = cache_base_dir()?;
    let tools_dir = base.join("tools");
    extract_tools_bundle(&tools_dir)?;

    #[cfg(feature = "embed-python")]
    let python_exe = Some(extract_embedded_python(&base.join("python"))?);
    #[cfg(not(feature = "embed-python"))]
    let python_exe = extract_embedded_python(&base.join("python"))?;

    Ok(ExtractedRuntime {
        tools_dir,
        python_exe,
    })
}
