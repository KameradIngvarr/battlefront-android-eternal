//! Pure-Rust stored ZIP64 `.bfepack` exporter compatible with `bfe-desktop::pack` /
//! `bfe-desktop::archive` (`battlefront-eternal-content`, `battlefront-eternal-swbf2-content`,
//! and v2 `battlefront-eternal-content-pack`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use bfe_content::layout::{SWBF2_MARKER_FILE, SWBF2_PREPARE_STATE_FILE};
use bfe_content::prepare::{
    checkout_content_version, prepared_content_current, read_content_version, read_prepare_state,
    ContentVersion,
};
use bfe_family::GameFamily;
use crc32fast::Hasher as Crc32Hasher;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MANIFEST_NAME: &str = "bfe-content-manifest.json";
pub const ARCHIVE_FORMAT: &str = "battlefront-eternal-content";
pub const ARCHIVE_FORMAT_SWBF2: &str = "battlefront-eternal-swbf2-content";
pub const ARCHIVE_VERSION: u32 = 1;
pub const PACK_FORMAT: &str = "battlefront-eternal-content-pack";
pub const PACK_VERSION: u32 = 2;

const CONTENT_ROOTS: &[&str] = &["common", "sides", "maps", "audio"];
const MAX_FILES: usize = 300_000;
const MAX_BYTES: u64 = 256 * 1024 * 1024 * 1024;
const MAX_MANIFEST: u64 = 64 * 1024 * 1024;

const SWBF2_BOOKKEEPING: &[&str] = &[
    ".prepare.lock",
    ".locks",
    SWBF2_MARKER_FILE,
    ".bfe-import.json",
    ".prepare-swbf2.tmp",
    ".prepare.tmp",
];

const ZIP_LOCAL_SIG: u32 = 0x04034b50;
const ZIP_CENTRAL_SIG: u32 = 0x02014b50;
const ZIP_EOCD_SIG: u32 = 0x06054b50;
const ZIP64_EOCD_SIG: u32 = 0x06064b50;
const ZIP64_LOCATOR_SIG: u32 = 0x07064b50;
const ZIP64_EXTRA_ID: u16 = 0x0001;
const UTF8_FLAG: u16 = 0x0800;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestFileEntry {
    pub path: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtime: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardlink: Option<bool>,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceReceipt {
    pub base: String,
    pub files: Vec<ManifestFileEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchiveManifest {
    pub format: String,
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    #[serde(default)]
    pub source: Option<SourceReceipt>,
    pub files: Vec<ManifestFileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PackIndex {
    format: String,
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    created: Option<String>,
    games: Vec<PackIndexGame>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PackIndexGame {
    family: String,
    files: usize,
    bytes: u64,
    stored: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportSummary {
    pub archive_path: PathBuf,
    pub games: Vec<GameFamily>,
    pub files: usize,
    pub bytes: u64,
    pub archive_bytes: u64,
}

pub struct ExportInput {
    pub family: GameFamily,
    /// Path to prepared tree: flat root for `Swbf1`, `<root>/swbf2/.content` (or tree holding `.prepare-swbf2.json`) for `Swbf2`.
    pub prepared_dir: PathBuf,
}

struct ContentFileRecord {
    rel: String,
    full: PathBuf,
    size: u64,
    unix_inode: Option<(u64, u64)>,
}

struct PlannedGame {
    family: GameFamily,
    files: Vec<ContentFileRecord>,
    manifest: ArchiveManifest,
    crcs: BTreeMap<String, u32>,
    total: u64,
    stored: u64,
}

struct CentralRecord {
    name: Vec<u8>,
    crc: u32,
    size: u64,
    offset: u64,
    mode: u32,
}

struct ZipStoreWriter {
    file: File,
    offset: u64,
    entries: Vec<CentralRecord>,
}

impl ZipStoreWriter {
    fn create(path: &Path) -> Result<Self, String> {
        let file = File::create(path)
            .map_err(|e| format!("Failed creating archive {}: {e}", path.display()))?;
        Ok(Self {
            file,
            offset: 0,
            entries: Vec::new(),
        })
    }

    fn write_all_bytes(&mut self, buf: &[u8]) -> Result<(), String> {
        self.file
            .write_all(buf)
            .map_err(|e| format!("Failed writing archive bytes: {e}"))?;
        self.offset += buf.len() as u64;
        Ok(())
    }

    fn write_local_header(&mut self, name: &[u8], crc: u32, size: u64) -> Result<u64, String> {
        let offset = self.offset;
        let zip64 = size >= 0xffff_ffff || offset >= 0xffff_ffff;
        let extra_len: u16 = if zip64 { 20 } else { 0 };
        let mut header = Vec::with_capacity(30 + name.len() + extra_len as usize);
        header.extend_from_slice(&ZIP_LOCAL_SIG.to_le_bytes());
        header.extend_from_slice(&(if zip64 { 45u16 } else { 20u16 }).to_le_bytes());
        header.extend_from_slice(&UTF8_FLAG.to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes());
        header.extend_from_slice(&0x21u16.to_le_bytes());
        header.extend_from_slice(&crc.to_le_bytes());
        let size32 = if zip64 { 0xffff_ffffu32 } else { size as u32 };
        header.extend_from_slice(&size32.to_le_bytes());
        header.extend_from_slice(&size32.to_le_bytes());
        header.extend_from_slice(&(name.len() as u16).to_le_bytes());
        header.extend_from_slice(&extra_len.to_le_bytes());
        header.extend_from_slice(name);
        if zip64 {
            header.extend_from_slice(&ZIP64_EXTRA_ID.to_le_bytes());
            header.extend_from_slice(&16u16.to_le_bytes());
            header.extend_from_slice(&size.to_le_bytes());
            header.extend_from_slice(&size.to_le_bytes());
        }
        self.write_all_bytes(&header)?;
        Ok(offset)
    }

    fn add_bytes(&mut self, name: &str, data: &[u8], mode: u32) -> Result<(), String> {
        let mut crc_hasher = Crc32Hasher::new();
        crc_hasher.update(data);
        let crc = crc_hasher.finalize();
        let name_bytes = name.as_bytes().to_vec();
        let size = data.len() as u64;
        let offset = self.write_local_header(&name_bytes, crc, size)?;
        self.write_all_bytes(data)?;
        self.entries.push(CentralRecord {
            name: name_bytes,
            crc,
            size,
            offset,
            mode,
        });
        Ok(())
    }

    fn add_file(
        &mut self,
        name: &str,
        file_path: &Path,
        expected_size: u64,
        crc: u32,
        mut progress: impl FnMut(u64) -> Result<(), String>,
    ) -> Result<(), String> {
        let name_bytes = name.as_bytes().to_vec();
        let offset = self.write_local_header(&name_bytes, crc, expected_size)?;
        let mut src = File::open(file_path)
            .map_err(|e| format!("Failed opening {}: {e}", file_path.display()))?;
        let mut written = 0u64;
        let mut buf = [0u8; 65536];
        loop {
            let n = src
                .read(&mut buf)
                .map_err(|e| format!("Failed reading {}: {e}", file_path.display()))?;
            if n == 0 {
                break;
            }
            self.write_all_bytes(&buf[..n])?;
            written += n as u64;
            progress(n as u64)?;
        }
        if written != expected_size {
            return Err(format!("File size changed while exporting: {name}"));
        }
        self.entries.push(CentralRecord {
            name: name_bytes,
            crc,
            size: expected_size,
            offset,
            mode: 0o100644,
        });
        Ok(())
    }

    fn finish(mut self) -> Result<u64, String> {
        let central_offset = self.offset;
        let entries = std::mem::take(&mut self.entries);
        for entry in &entries {
            let zip64 = entry.size >= 0xffff_ffff || entry.offset >= 0xffff_ffff;
            let extra_len: u16 = if zip64 { 28 } else { 0 };
            let mut rec = Vec::with_capacity(46 + entry.name.len() + extra_len as usize);
            rec.extend_from_slice(&ZIP_CENTRAL_SIG.to_le_bytes());
            rec.extend_from_slice(&45u16.to_le_bytes());
            rec.extend_from_slice(&(if zip64 { 45u16 } else { 20u16 }).to_le_bytes());
            rec.extend_from_slice(&UTF8_FLAG.to_le_bytes());
            rec.extend_from_slice(&0u16.to_le_bytes());
            rec.extend_from_slice(&0u16.to_le_bytes());
            rec.extend_from_slice(&0x21u16.to_le_bytes());
            rec.extend_from_slice(&entry.crc.to_le_bytes());
            let size32 = if zip64 { 0xffff_ffffu32 } else { entry.size as u32 };
            let off32 = if zip64 { 0xffff_ffffu32 } else { entry.offset as u32 };
            rec.extend_from_slice(&size32.to_le_bytes());
            rec.extend_from_slice(&size32.to_le_bytes());
            rec.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
            rec.extend_from_slice(&extra_len.to_le_bytes());
            rec.extend_from_slice(&0u16.to_le_bytes());
            rec.extend_from_slice(&0u16.to_le_bytes());
            rec.extend_from_slice(&0u16.to_le_bytes());
            rec.extend_from_slice(&(entry.mode << 16).to_le_bytes());
            rec.extend_from_slice(&off32.to_le_bytes());
            rec.extend_from_slice(&entry.name);
            if zip64 {
                rec.extend_from_slice(&ZIP64_EXTRA_ID.to_le_bytes());
                rec.extend_from_slice(&24u16.to_le_bytes());
                rec.extend_from_slice(&entry.size.to_le_bytes());
                rec.extend_from_slice(&entry.size.to_le_bytes());
                rec.extend_from_slice(&entry.offset.to_le_bytes());
            }
            self.write_all_bytes(&rec)?;
        }
        let central_size = self.offset - central_offset;
        let count = entries.len() as u64;
        let zip64 = count >= 0xffff || central_size >= 0xffff_ffff || central_offset >= 0xffff_ffff;
        if zip64 {
            let eocd64_offset = self.offset;
            let mut eocd64 = Vec::with_capacity(56);
            eocd64.extend_from_slice(&ZIP64_EOCD_SIG.to_le_bytes());
            eocd64.extend_from_slice(&44u64.to_le_bytes());
            eocd64.extend_from_slice(&45u16.to_le_bytes());
            eocd64.extend_from_slice(&45u16.to_le_bytes());
            eocd64.extend_from_slice(&0u32.to_le_bytes());
            eocd64.extend_from_slice(&0u32.to_le_bytes());
            eocd64.extend_from_slice(&count.to_le_bytes());
            eocd64.extend_from_slice(&count.to_le_bytes());
            eocd64.extend_from_slice(&central_size.to_le_bytes());
            eocd64.extend_from_slice(&central_offset.to_le_bytes());
            self.write_all_bytes(&eocd64)?;

            let mut locator = Vec::with_capacity(20);
            locator.extend_from_slice(&ZIP64_LOCATOR_SIG.to_le_bytes());
            locator.extend_from_slice(&0u32.to_le_bytes());
            locator.extend_from_slice(&eocd64_offset.to_le_bytes());
            locator.extend_from_slice(&1u32.to_le_bytes());
            self.write_all_bytes(&locator)?;
        }

        let mut eocd = Vec::with_capacity(22);
        eocd.extend_from_slice(&ZIP_EOCD_SIG.to_le_bytes());
        eocd.extend_from_slice(&0u16.to_le_bytes());
        eocd.extend_from_slice(&0u16.to_le_bytes());
        eocd.extend_from_slice(&(if zip64 { 0xffffu16 } else { count as u16 }).to_le_bytes());
        eocd.extend_from_slice(&(if zip64 { 0xffffu16 } else { count as u16 }).to_le_bytes());
        eocd.extend_from_slice(&(if zip64 { 0xffff_ffffu32 } else { central_size as u32 }).to_le_bytes());
        eocd.extend_from_slice(&(if zip64 { 0xffff_ffffu32 } else { central_offset as u32 }).to_le_bytes());
        eocd.extend_from_slice(&0u16.to_le_bytes());
        self.write_all_bytes(&eocd)?;
        self.file
            .flush()
            .map_err(|e| format!("Failed flushing archive: {e}"))?;
        Ok(self.offset)
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{:02x}", b);
    }
    out
}

fn iso_timestamp(time: std::time::SystemTime) -> String {
    let since = time
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = since.as_secs() as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60,
        since.subsec_millis()
    )
}

fn random_suffix() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{:x}-{}", nanos, std::process::id())
}

fn mtime_ms(meta: &fs::Metadata) -> Option<f64> {
    let since = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some(since.as_secs_f64() * 1000.0)
}

#[cfg(unix)]
fn unix_hardlink_key(meta: &fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    if meta.nlink() > 1 && meta.ino() > 0 {
        Some((meta.dev(), meta.ino()))
    } else {
        None
    }
}

#[cfg(not(unix))]
fn unix_hardlink_key(_meta: &fs::Metadata) -> Option<(u64, u64)> {
    None
}

fn safe_path(name: &str, content_only: bool) -> Result<(), String> {
    if name.len() > 1024
        || name
            .chars()
            .any(|c| (c as u32) <= 0x1f || c == '\\' || c == ':')
    {
        return Err(format!("Invalid archive path: {name}"));
    }
    let parts: Vec<&str> = name.split('/').collect();
    for part in &parts {
        if part.is_empty()
            || *part == "."
            || *part == ".."
            || part.ends_with('.')
            || part.ends_with(' ')
        {
            return Err(format!("Unsafe archive path: {name}"));
        }
        let stem = part.split('.').next().unwrap_or("").to_ascii_lowercase();
        let reserved = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
            || ((stem.starts_with("com") || stem.starts_with("lpt"))
                && stem.len() == 4
                && stem.as_bytes()[3].is_ascii_digit()
                && stem.as_bytes()[3] != b'0');
        if reserved {
            return Err(format!("Unsafe archive path: {name}"));
        }
    }
    if content_only
        && name != ".prepare.json"
        && !(CONTENT_ROOTS.contains(&parts[0]) && parts.len() > 1)
    {
        return Err(format!("Not prepared game content: {name}"));
    }
    Ok(())
}

fn walk_swbf1(dir: &Path, prefix: &str, out: &mut Vec<ContentFileRecord>) -> Result<(), String> {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(dir)
        .map_err(|e| format!("Failed reading {}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(|a| a.file_name());
    for entry in entries {
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "Content directory contains non-UTF-8 filename.".to_string())?;
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let full = dir.join(&name);
        let meta = fs::symlink_metadata(&full)
            .map_err(|e| format!("Failed stating {}: {e}", full.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!("Symbolic links are not allowed: {rel}"));
        }
        if meta.is_dir() {
            walk_swbf1(&full, &rel, out)?;
        } else if meta.is_file() {
            safe_path(&rel, true)?;
            out.push(ContentFileRecord {
                rel,
                full,
                size: meta.len(),
                unix_inode: unix_hardlink_key(&meta),
            });
        }
    }
    Ok(())
}

fn list_swbf1_files(root: &Path, content_version: &ContentVersion) -> Result<Vec<ContentFileRecord>, String> {
    let state = read_prepare_state(Some(root));
    if !prepared_content_current(state.as_ref(), content_version) {
        return Err("Prepared SWBF1 content is incomplete or outdated.".to_string());
    }
    let mut out = Vec::new();
    for top in CONTENT_ROOTS {
        let dir = root.join(top);
        if dir.is_dir() {
            walk_swbf1(&dir, top, &mut out)?;
        }
    }
    let prep = root.join(".prepare.json");
    if prep.exists() {
        let meta = fs::symlink_metadata(&prep)
            .map_err(|e| format!("Failed stating .prepare.json: {e}"))?;
        if meta.file_type().is_symlink() {
            return Err("Symbolic link .prepare.json is not allowed".to_string());
        }
        if meta.is_file() {
            out.push(ContentFileRecord {
                rel: ".prepare.json".to_string(),
                full: prep,
                size: meta.len(),
                unix_inode: unix_hardlink_key(&meta),
            });
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(out)
}

fn is_swbf2_bookkeeping(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SWBF2_BOOKKEEPING.iter().any(|b| b.eq_ignore_ascii_case(name))
        || (lower.starts_with(".bfe-family.json.") && lower.ends_with(".tmp"))
}

fn walk_swbf2_sub(dir: &Path, prefix: &str, out: &mut Vec<ContentFileRecord>) -> Result<(), String> {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(dir)
        .map_err(|e| format!("Failed reading {}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(|a| a.file_name());
    for entry in entries {
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "Content directory contains non-UTF-8 filename.".to_string())?;
        let rel = format!("{prefix}/{name}");
        let full = dir.join(&name);
        let meta = fs::symlink_metadata(&full)
            .map_err(|e| format!("Failed stating {}: {e}", full.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!("Symbolic links are not allowed: {rel}"));
        }
        if meta.is_dir() {
            walk_swbf2_sub(&full, &rel, out)?;
        } else if meta.is_file() {
            safe_path(&rel, false)?;
            out.push(ContentFileRecord {
                rel,
                full,
                size: meta.len(),
                unix_inode: unix_hardlink_key(&meta),
            });
        }
    }
    Ok(())
}

fn list_swbf2_files(root: &Path) -> Result<(PathBuf, Option<String>, Vec<ContentFileRecord>), String> {
    let tree = if root.join(SWBF2_PREPARE_STATE_FILE).is_file() {
        root.to_path_buf()
    } else if root.join("swbf2").join(".content").join(SWBF2_PREPARE_STATE_FILE).is_file() {
        root.join("swbf2").join(".content")
    } else {
        return Err(format!(
            "Prepared SWBF2 content has no {} in {}",
            SWBF2_PREPARE_STATE_FILE,
            root.display()
        ));
    };

    let raw_state = fs::read_to_string(tree.join(SWBF2_PREPARE_STATE_FILE))
        .map_err(|e| format!("Failed reading {}: {e}", SWBF2_PREPARE_STATE_FILE))?;
    let val: serde_json::Value = serde_json::from_str(&raw_state)
        .map_err(|e| format!("Failed parsing {}: {e}", SWBF2_PREPARE_STATE_FILE))?;
    if val.get("family").and_then(|v| v.as_str()) != Some("swbf2")
        || val.get("complete").and_then(|v| v.as_bool()) != Some(true)
    {
        return Err("Prepared SWBF2 content is incomplete or invalid.".to_string());
    }
    let state_game = val.get("game").and_then(|v| v.as_str()).map(str::to_string);

    let mut entries: Vec<fs::DirEntry> = fs::read_dir(&tree)
        .map_err(|e| format!("Failed reading {}: {e}", tree.display()))?
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(|a| a.file_name());
    let mut out = Vec::new();
    for entry in entries {
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "Content directory contains non-UTF-8 filename.".to_string())?;
        if is_swbf2_bookkeeping(&name) {
            continue;
        }
        if name.eq_ignore_ascii_case(MANIFEST_NAME) || name.eq_ignore_ascii_case(".prepare.json") {
            return Err(format!(
                "Prepared SWBF2 tree contains reserved entry {name}"
            ));
        }
        let full = tree.join(&name);
        let meta = fs::symlink_metadata(&full)
            .map_err(|e| format!("Failed stating {}: {e}", full.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!("Symbolic links are not allowed: {name}"));
        }
        if meta.is_dir() {
            walk_swbf2_sub(&full, &name, &mut out)?;
        } else if meta.is_file() {
            safe_path(&name, false)?;
            out.push(ContentFileRecord {
                rel: name,
                full,
                size: meta.len(),
                unix_inode: unix_hardlink_key(&meta),
            });
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok((tree, state_game, out))
}

fn hash_and_crc_file(
    path: &Path,
    mut on_bytes: impl FnMut(u64) -> Result<(), String>,
) -> Result<(String, u32), String> {
    let mut f = File::open(path)
        .map_err(|e| format!("Failed opening {}: {e}", path.display()))?;
    let mut crc = Crc32Hasher::new();
    let mut sha = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        crc.update(&buf[..n]);
        sha.update(&buf[..n]);
        on_bytes(n as u64)?;
    }
    Ok((hex_encode(&sha.finalize()), crc.finalize()))
}

fn plan_game(
    input: &ExportInput,
    content_version: &ContentVersion,
    mut progress: impl FnMut(&str, &str, u64, u64) -> Result<(), String>,
) -> Result<PlannedGame, String> {
    let (files, _state_game) = match input.family {
        GameFamily::Swbf1 => {
            let state = read_prepare_state(Some(&input.prepared_dir));
            let state_game = state.and_then(|s| s.game);
            (list_swbf1_files(&input.prepared_dir, content_version)?, state_game)
        }
        GameFamily::Swbf2 => {
            let (_tree, state_game, files) = list_swbf2_files(&input.prepared_dir)?;
            (files, state_game)
        }
    };
    if files.is_empty() || files.len() > MAX_FILES {
        return Err("No valid prepared files found to export.".to_string());
    }
    if !files.iter().any(|f| f.rel == "common/common.json") {
        return Err("Prepared content lacks common/common.json.".to_string());
    }
    let has_map = files.iter().any(|f| {
        let mut it = f.rel.split('/');
        it.next() == Some("maps")
            && it.next().is_some_and(|s| !s.is_empty())
            && it.next() == Some("map.json")
            && it.next().is_none()
    });
    if !has_map {
        return Err("Prepared content has no playable maps.".to_string());
    }

    let total: u64 = files.iter().map(|f| f.size).sum();
    if total > MAX_BYTES {
        return Err("Exported content exceeds maximum supported byte limit.".to_string());
    }

    let mut records: Vec<ManifestFileEntry> = Vec::with_capacity(files.len());
    let mut crcs: BTreeMap<String, u32> = BTreeMap::new();
    let mut inodes: BTreeMap<(u64, u64), usize> = BTreeMap::new();
    let mut cases: BTreeMap<String, usize> = BTreeMap::new();
    let mut content_hashes: BTreeMap<(u64, String), usize> = BTreeMap::new();
    let mut case_counts: BTreeMap<String, usize> = BTreeMap::new();
    for file in &files {
        *case_counts.entry(file.rel.to_lowercase()).or_default() += 1;
    }
    let mut done = 0u64;

    for rec in &files {
        let meta = fs::symlink_metadata(&rec.full)
            .map_err(|e| format!("Content changed while exporting {}: {e}", rec.rel))?;
        if !meta.is_file() || meta.len() != rec.size {
            return Err(format!("Content changed while exporting: {}", rec.rel));
        }

        let case_key = rec.rel.to_lowercase();
        let case_idx = cases.get(&case_key).copied();
        let linked_idx = rec.unix_inode.and_then(|k| inodes.get(&k).copied());
        // A case variant must point directly to the group's first path. Store
        // that path even when its contents already exist under another name.
        let store_case_original = case_idx.is_none() && case_counts[&case_key] > 1;
        let (sha256, crc_opt) = if let Some(idx) = linked_idx.filter(|_| !store_case_original) {
            done += rec.size;
            progress("Checking content", &rec.rel, done, total)?;
            (records[idx].sha256.clone(), None)
        } else {
            let (sha, crc) = hash_and_crc_file(&rec.full, |n| {
                done += n;
                progress("Checking content", &rec.rel, done, total)
            })?;
            (sha, Some(crc))
        };

        let content_key = (rec.size, sha256.clone());
        let alias_target = if store_case_original {
            None
        } else {
            case_idx
                .or(linked_idx)
                .or_else(|| content_hashes.get(&content_key).copied())
        };

        let mut entry = ManifestFileEntry {
            path: rec.rel.clone(),
            size: rec.size,
            mtime: mtime_ms(&meta),
            link_to: None,
            hardlink: None,
            sha256: sha256.clone(),
        };

        if let Some(target_idx) = alias_target {
            let target = &records[target_idx];
            if target.sha256 != sha256 || target.size != rec.size {
                return Err(format!(
                    "Conflicting case variants: {} and {}",
                    target.path, rec.rel
                ));
            }
            entry.link_to = Some(target.path.clone());
            entry.hardlink = Some(case_idx.is_none());
        } else {
            let idx = records.len();
            if let Some(inode) = rec.unix_inode {
                inodes.entry(inode).or_insert(idx);
            }
            cases.insert(case_key, idx);
            content_hashes.entry(content_key).or_insert(idx);
            if let Some(crc) = crc_opt {
                crcs.insert(rec.rel.clone(), crc);
            }
        }
        records.push(entry);
    }

    let manifest = ArchiveManifest {
        format: match input.family {
            GameFamily::Swbf1 => ARCHIVE_FORMAT.to_string(),
            GameFamily::Swbf2 => ARCHIVE_FORMAT_SWBF2.to_string(),
        },
        version: ARCHIVE_VERSION,
        created: Some(iso_timestamp(std::time::SystemTime::now())),
        source: None,
        files: records,
    };
    let stored = manifest
        .files
        .iter()
        .filter(|f| f.link_to.is_none())
        .map(|f| f.size)
        .sum();
    Ok(PlannedGame {
        family: input.family,
        files,
        manifest,
        crcs,
        total,
        stored,
    })
}

fn manifest_bytes(manifest: &ArchiveManifest) -> Result<Vec<u8>, String> {
    check_case_aliases(&manifest.files)?;
    let bytes = serde_json::to_vec(manifest)
        .map_err(|e| format!("Failed serializing manifest: {e}"))?;
    if bytes.len() as u64 > MAX_MANIFEST {
        return Err("Content manifest exceeds 64 MiB limit.".to_string());
    }
    Ok(bytes)
}

// Keep new exports readable by clients that require every case variant to
// point directly to the first spelling, even when an older importer is used.
fn check_case_aliases(files: &[ManifestFileEntry]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    let mut first_by_path = BTreeMap::new();
    for file in files {
        if !seen.insert(file.path.as_str()) {
            return Err(format!("Cannot export duplicate path: {}", file.path));
        }
        let key = file.path.to_lowercase();
        let Some(first) = first_by_path.get(&key).copied() else {
            first_by_path.insert(key, file);
            continue;
        };
        if first.link_to.is_some()
            || file.link_to.as_deref() != Some(first.path.as_str())
            || file.size != first.size
            || file.sha256 != first.sha256
        {
            return Err(format!(
                "Cannot export conflicting case variants: {} and {}",
                first.path, file.path
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_writer_requires_case_aliases_to_target_the_stored_spelling() {
        let stored_path = "maps/nab1/vehicles/nab1c/textures/IMP_blasterrifle_icon.png";
        let alias_path = "maps/nab1/vehicles/nab1c/textures/imp_blasterrifle_icon.png";
        let stored = ManifestFileEntry {
            path: stored_path.to_owned(),
            size: 1,
            mtime: None,
            link_to: None,
            hardlink: None,
            sha256: hex_encode(&Sha256::digest(b"a")),
        };
        let alias = ManifestFileEntry {
            path: alias_path.to_owned(),
            link_to: Some(stored_path.to_owned()),
            ..stored.clone()
        };
        let mut manifest = ArchiveManifest {
            format: ARCHIVE_FORMAT.to_owned(),
            version: ARCHIVE_VERSION,
            created: None,
            source: None,
            files: vec![stored, alias],
        };
        manifest_bytes(&manifest).unwrap();

        manifest.files[0].link_to = Some("common/textures/weapon.png".to_owned());
        manifest.files[1].link_to = manifest.files[0].link_to.clone();
        let error = manifest_bytes(&manifest).unwrap_err();
        assert!(error.contains(stored_path) && error.contains(alias_path), "{error}");
    }
}

fn write_game_files(
    writer: &mut ZipStoreWriter,
    prefix: &str,
    game: &PlannedGame,
    written: &mut u64,
    total_all: u64,
    progress: &mut dyn FnMut(&str, &str, u64, u64) -> Result<(), String>,
) -> Result<(), String> {
    let by_path: BTreeMap<&str, &ContentFileRecord> =
        game.files.iter().map(|f| (f.rel.as_str(), f)).collect();
    for rec in &game.manifest.files {
        if rec.link_to.is_some() {
            *written += rec.size;
            continue;
        }
        let item = by_path
            .get(rec.path.as_str())
            .copied()
            .ok_or_else(|| format!("Content changed while exporting: {}", rec.path))?;
        let crc = game.crcs.get(&rec.path).copied().unwrap_or(0);
        let zip_name = format!("{prefix}{}", rec.path);
        writer.add_file(&zip_name, &item.full, item.size, crc, |n| {
            *written += n;
            progress("Exporting content", &rec.path, *written, total_all)
        })?;
    }
    Ok(())
}

/// Exports 1 game (v1 `.bfepack`) or 2 games (v2 `.bfepack`) atomically via a `.part` sibling file.
pub fn export_pack(
    inputs: &[ExportInput],
    out_path: &Path,
    tools_dir: Option<&Path>,
    mut progress: impl FnMut(&str, &str, u64, u64) -> Result<(), String>,
) -> Result<ExportSummary, String> {
    if inputs.is_empty() {
        return Err("At least one prepared game directory is required.".to_string());
    }
    let mut ordered: Vec<&ExportInput> = Vec::new();
    for fam in GameFamily::ALL {
        if let Some(item) = inputs.iter().find(|i| i.family == fam) {
            ordered.push(item);
        }
    }
    if ordered.is_empty() {
        return Err("No valid game families supplied.".to_string());
    }
    let content_version = match tools_dir {
        Some(dir) => read_content_version(dir)?,
        None => checkout_content_version()?,
    };

    let mut planned = Vec::with_capacity(ordered.len());
    for item in &ordered {
        planned.push(plan_game(item, &content_version, &mut progress)?);
    }

    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating {}: {e}", parent.display()))?;
    }
    let temp_path = out_path.with_file_name(format!(
        ".{}.{}.part",
        out_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("pack"),
        random_suffix()
    ));

    let total_all: u64 = planned.iter().map(|g| g.total).sum();
    let total_files: usize = planned.iter().map(|g| g.manifest.files.len()).sum();
    let families: Vec<GameFamily> = planned.iter().map(|g| g.family).collect();

    let result = (|| -> Result<u64, String> {
        let mut writer = ZipStoreWriter::create(&temp_path)?;
        if planned.len() == 1 {
            let game = &planned[0];
            let mbytes = manifest_bytes(&game.manifest)?;
            writer.add_bytes(MANIFEST_NAME, &mbytes, 0o100664)?;
            let mut written = 0u64;
            write_game_files(&mut writer, "", game, &mut written, total_all, &mut progress)?;
        } else {
            let index = PackIndex {
                format: PACK_FORMAT.to_string(),
                version: PACK_VERSION,
                created: Some(iso_timestamp(std::time::SystemTime::now())),
                games: planned
                    .iter()
                    .map(|g| PackIndexGame {
                        family: g.family.as_str().to_string(),
                        files: g.manifest.files.len(),
                        bytes: g.total,
                        stored: g.stored,
                    })
                    .collect(),
            };
            let index_bytes = serde_json::to_vec(&index)
                .map_err(|e| format!("Failed serializing pack index: {e}"))?;
            writer.add_bytes(MANIFEST_NAME, &index_bytes, 0o100664)?;
            let mut manifests = Vec::with_capacity(planned.len());
            for g in &planned {
                manifests.push(manifest_bytes(&g.manifest)?);
            }
            let mut written = 0u64;
            for (g, mbytes) in planned.iter().zip(&manifests) {
                let prefix = format!("{}/", g.family.as_str());
                writer.add_bytes(&format!("{prefix}{MANIFEST_NAME}"), mbytes, 0o100664)?;
                write_game_files(
                    &mut writer,
                    &prefix,
                    g,
                    &mut written,
                    total_all,
                    &mut progress,
                )?;
            }
        }
        let archive_bytes = writer.finish()?;
        if out_path.exists() {
            let _ = fs::remove_file(out_path);
        }
        fs::rename(&temp_path, out_path)
            .map_err(|e| format!("Failed finalizing {}: {e}", out_path.display()))?;
        Ok(archive_bytes)
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    let archive_bytes = result?;
    Ok(ExportSummary {
        archive_path: out_path.to_path_buf(),
        games: families,
        files: total_files,
        bytes: total_all,
        archive_bytes,
    })
}
