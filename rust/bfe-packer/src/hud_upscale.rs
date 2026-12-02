//! Pure-Rust replacement for `tools/upscale_hud.py` (uses `png`, Lanczos-3, and
//! lossless `image-webp`) so portable builds run `[hud]` without external Pillow.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::BufReader;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Deserialize)]
struct FontEntry {
    #[serde(default)]
    pages: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommonJson {
    #[serde(default)]
    textures: BTreeMap<String, String>,
    #[serde(default)]
    fonts: BTreeMap<String, FontEntry>,
    #[serde(default)]
    raster_hud: Vec<String>,
}

#[derive(Debug, Serialize)]
struct RasterManifest {
    version: u32,
    scale: u32,
    textures: BTreeMap<String, RasterTextureInfo>,
}

#[derive(Debug, Serialize)]
struct RasterTextureInfo {
    file: String,
    width: u32,
    height: u32,
    sha256: String,
}

fn hex_encode(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{:02x}", b);
    }
    out
}

fn decode_png_rgba(raw_bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = png::Decoder::new(BufReader::new(std::io::Cursor::new(raw_bytes)));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("Failed reading PNG header: {e}"))?;
    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| "PNG output buffer size overflow".to_string())?;
    let mut buf = vec![0u8; buf_size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("Failed decoding PNG frame: {e}"))?;
    let src = &buf[..info.buffer_size()];
    let w = info.width;
    let h = info.height;
    let pixels = (w as usize)
        .checked_mul(h as usize)
        .ok_or_else(|| "Image dimensions overflow".to_string())?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => src[..pixels * 4].to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(pixels * 4);
            for chunk in src[..pixels * 3].chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(pixels * 4);
            for chunk in src[..pixels * 2].chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(pixels * 4);
            for &g in &src[..pixels] {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::Indexed => {
            return Err("Unexpected unexpanded indexed PNG".to_string());
        }
    };
    Ok((w, h, rgba))
}

fn lanczos3_weight(x: f64) -> f64 {
    let ax = x.abs();
    if ax < 1e-8 {
        return 1.0;
    }
    if ax >= 3.0 {
        return 0.0;
    }
    let pi_x = std::f64::consts::PI * ax;
    let pi_x3 = pi_x / 3.0;
    (pi_x.sin() / pi_x) * (pi_x3.sin() / pi_x3)
}

/// Premultiplied RGBA Lanczos-3 scaling, avoiding dark halo fringes around transparent glyphs.
fn resize_lanczos3_premultiplied(rgba: &[u8], src_w: u32, src_h: u32, scale: u32) -> Vec<u8> {
    if src_w == 0 || src_h == 0 || scale <= 1 {
        return rgba.to_vec();
    }
    let dst_w = src_w * scale;
    let dst_h = src_h * scale;
    let sw = src_w as usize;
    let sh = src_h as usize;
    let dw = dst_w as usize;
    let dh = dst_h as usize;

    // Premultiply RGB by alpha in f32 once.
    let mut premul = vec![0.0f32; sw * sh * 4];
    for (i, px) in rgba.chunks_exact(4).enumerate() {
        let a = px[3] as f32 / 255.0;
        let base = i * 4;
        premul[base] = (px[0] as f32 / 255.0) * a;
        premul[base + 1] = (px[1] as f32 / 255.0) * a;
        premul[base + 2] = (px[2] as f32 / 255.0) * a;
        premul[base + 3] = a;
    }

    let build_taps = |src_len: usize, dst_len: usize| -> Vec<(usize, Vec<f32>)> {
        let ratio = src_len as f64 / dst_len as f64;
        (0..dst_len)
            .map(|d| {
                let center = (d as f64 + 0.5) * ratio - 0.5;
                let left = (center - 3.0).ceil().max(0.0) as isize;
                let right = (center + 3.0).floor().min((src_len - 1) as f64) as isize;
                let mut weights = Vec::with_capacity((right - left + 1).max(1) as usize);
                let mut sum = 0.0f64;
                for s in left..=right {
                    let w = lanczos3_weight(s as f64 - center);
                    weights.push(w);
                    sum += w;
                }
                let inv = if sum.abs() > 1e-12 { 1.0 / sum } else { 1.0 };
                let norm = weights.into_iter().map(|w| (w * inv) as f32).collect();
                (left.max(0) as usize, norm)
            })
            .collect()
    };

    let h_taps = build_taps(sw, dw);
    let v_taps = build_taps(sh, dh);

    // Horizontal pass: sh x dw
    let mut horiz = vec![0.0f32; sh * dw * 4];
    for y in 0..sh {
        let src_row = &premul[y * sw * 4..(y + 1) * sw * 4];
        let dst_row = &mut horiz[y * dw * 4..(y + 1) * dw * 4];
        for (dx, (start, weights)) in h_taps.iter().enumerate() {
            let mut c0 = 0.0f32;
            let mut c1 = 0.0f32;
            let mut c2 = 0.0f32;
            let mut c3 = 0.0f32;
            for (k, &w) in weights.iter().enumerate() {
                let off = (*start + k) * 4;
                c0 += src_row[off] * w;
                c1 += src_row[off + 1] * w;
                c2 += src_row[off + 2] * w;
                c3 += src_row[off + 3] * w;
            }
            let out = dx * 4;
            dst_row[out] = c0;
            dst_row[out + 1] = c1;
            dst_row[out + 2] = c2;
            dst_row[out + 3] = c3;
        }
    }

    // Vertical pass + un-premultiply -> straight RGBA8
    let mut out = vec![0u8; dh * dw * 4];
    for (dy, (start, weights)) in v_taps.iter().enumerate() {
        for dx in 0..dw {
            let mut c0 = 0.0f32;
            let mut c1 = 0.0f32;
            let mut c2 = 0.0f32;
            let mut c3 = 0.0f32;
            for (k, &w) in weights.iter().enumerate() {
                let off = ((*start + k) * dw + dx) * 4;
                c0 += horiz[off] * w;
                c1 += horiz[off + 1] * w;
                c2 += horiz[off + 2] * w;
                c3 += horiz[off + 3] * w;
            }
            let a = c3.clamp(0.0, 1.0);
            let a8 = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            let (r8, g8, b8) = if a8 == 0 {
                (0, 0, 0)
            } else {
                let inv_a = 255.0 / a;
                (
                    (c0 * inv_a).round().clamp(0.0, 255.0) as u8,
                    (c1 * inv_a).round().clamp(0.0, 255.0) as u8,
                    (c2 * inv_a).round().clamp(0.0, 255.0) as u8,
                )
            };
            let dst = (dy * dw + dx) * 4;
            out[dst] = r8;
            out[dst + 1] = g8;
            out[dst + 2] = b8;
            out[dst + 3] = a8;
        }
    }
    out
}

/// Runs the equivalent of `tools/upscale_hud.py --common <common_dir> --scale <scale>`.
pub fn upscale_hud(common_dir: &Path, scale: u32) -> Result<usize, String> {
    if scale != 2 && scale != 4 {
        return Err(format!("Unsupported HUD scale {scale} (expected 2 or 4)"));
    }
    let common_path = common_dir.join("common.json");
    let raw_json = fs::read_to_string(&common_path)
        .map_err(|e| format!("Failed reading {}: {e}", common_path.display()))?;
    let data: CommonJson = serde_json::from_str(&raw_json)
        .map_err(|e| format!("Failed parsing {}: {e}", common_path.display()))?;

    let output = common_dir.join("raster-hud");
    fs::create_dir_all(&output)
        .map_err(|e| format!("Failed creating {}: {e}", output.display()))?;

    let mut names: BTreeSet<String> = BTreeSet::new();
    for font in data.fonts.values() {
        for page in &font.pages {
            names.insert(page.clone());
        }
    }
    for name in data.textures.keys() {
        if name.starts_with("hud")
            || name.ends_with("_icon")
            || name == "map_mask"
            || name == "flag_icon"
        {
            names.insert(name.clone());
        }
    }
    for name in &data.raster_hud {
        names.insert(name.clone());
    }

    let mut manifest = RasterManifest {
        version: 1,
        scale,
        textures: BTreeMap::new(),
    };

    for name in names {
        let Some(relative) = data.textures.get(&name) else {
            continue;
        };
        let mut source = common_dir.to_path_buf();
        for seg in relative.split(['/', '\\']) {
            if seg.is_empty() || seg == "." || seg == ".." {
                return Err(format!("Unsafe texture path in common.json: {relative}"));
            }
            source.push(seg);
        }
        let png_bytes = fs::read(&source)
            .map_err(|e| format!("Failed reading HUD texture {}: {e}", source.display()))?;
        let digest = hex_encode(&Sha256::digest(&png_bytes));
        let (w, h, rgba) = decode_png_rgba(&png_bytes)?;
        let upscaled = resize_lanczos3_premultiplied(&rgba, w, h, scale);
        let filename = format!("{name}-{}-{scale}x.webp", &digest[..12]);
        let dst = output.join(&filename);
        let file = File::create(&dst)
            .map_err(|e| format!("Failed creating {}: {e}", dst.display()))?;
        image_webp::WebPEncoder::new(file)
            .encode(&upscaled, w * scale, h * scale, image_webp::ColorType::Rgba8)
            .map_err(|e| format!("Failed encoding WebP {}: {e}", dst.display()))?;
        manifest.textures.insert(
            relative.clone(),
            RasterTextureInfo {
                file: filename,
                width: w,
                height: h,
                sha256: digest,
            },
        );
    }

    let count = manifest.textures.len();
    let encoded = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("Failed serializing raster-hud manifest: {e}"))?;
    fs::write(output.join("manifest.json"), format!("{encoded}\n"))
        .map_err(|e| format!("Failed writing raster-hud/manifest.json: {e}"))?;
    println!("  raster HUD: {count} lossless WebP atlases at {scale}x (pure Rust)");
    Ok(count)
}
