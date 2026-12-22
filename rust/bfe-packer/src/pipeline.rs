//! Game folder auto-detection and preparation + `.bfepack` build orchestration.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use bfe_family::GameFamily;
use serde::Serialize;

use crate::embedded::ensure_extracted_runtime;
use crate::pack_writer::{export_pack, ExportInput, ExportSummary};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedGame {
    pub family: GameFamily,
    /// Root path suitable for `BFE_GAME_DIR` (parent directory of `GameData`).
    pub game_dir: PathBuf,
    /// Resolved `_LVL_PC` directory holding `.lvl` archives.
    pub lvl_pc_dir: PathBuf,
}

fn child_ci(base: &Path, name: &str) -> Option<PathBuf> {
    let direct = base.join(name);
    if direct.exists() {
        return Some(direct);
    }
    let entries = fs::read_dir(base).ok()?;
    for entry in entries.flatten() {
        if let Some(s) = entry.file_name().to_str() {
            if s.eq_ignore_ascii_case(name) {
                return Some(entry.path());
            }
        }
    }
    None
}

fn classify_lvl_pc(lvl_pc: &Path) -> Option<GameFamily> {
    if !lvl_pc.is_dir() {
        return None;
    }
    let has_side = child_ci(lvl_pc, "SIDE").is_some();
    let has_common = child_ci(lvl_pc, "common.lvl").is_some() || child_ci(lvl_pc, "Common").is_some();
    if !has_side || !has_common {
        return None;
    }
    if child_ci(lvl_pc, "ingame.lvl").is_some()
        && child_ci(lvl_pc, "mission.lvl").is_some()
        && child_ci(lvl_pc, "shell.lvl").is_some()
    {
        return Some(GameFamily::Swbf2);
    }
    if child_ci(lvl_pc, "shell.lvl").is_some()
        || child_ci(lvl_pc, "Shell").is_some()
        || child_ci(lvl_pc, "mission.lvl").is_some()
    {
        return Some(GameFamily::Swbf1);
    }
    None
}

fn resolve_under_install(install_root: &Path) -> Option<(PathBuf, PathBuf)> {
    // Expects `install_root` -> `GameData` -> `Data` -> `_LVL_PC`.
    let gd = child_ci(install_root, "GameData")?;
    let data = child_ci(&gd, "Data")?;
    let lvl = child_ci(&data, "_LVL_PC")?;
    Some((install_root.to_path_buf(), lvl))
}

fn install_root_above_lvl_pc(lvl_pc: &Path) -> PathBuf {
    let mut cur = if lvl_pc
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("_LVL_PC"))
    {
        lvl_pc.parent().unwrap_or(lvl_pc)
    } else {
        lvl_pc
    };
    if cur
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("Data"))
    {
        if let Some(p) = cur.parent() {
            cur = p;
        }
    }
    if cur
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("GameData"))
    {
        if let Some(p) = cur.parent() {
            cur = p;
        }
    }
    cur.to_path_buf()
}

/// Inspects any user-supplied directory (game root, `GameData`, `Data`, or `_LVL_PC`)
/// and resolves the game family, `BFE_GAME_DIR` parent, and `_LVL_PC` path.
pub fn detect_game_install(path: &Path) -> Result<DetectedGame, String> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    if !abs.is_dir() {
        return Err(format!("Directory does not exist: {}", abs.display()));
    }

    // 1. Standard game root containing GameData/Data/_LVL_PC.
    if let Some((game_dir, lvl_pc)) = resolve_under_install(&abs) {
        if let Some(family) = classify_lvl_pc(&lvl_pc) {
            return Ok(DetectedGame {
                family,
                game_dir,
                lvl_pc_dir: lvl_pc,
            });
        }
    }

    // 2. Passed `GameData` (or root containing `Data/_LVL_PC`).
    if let Some(data) = child_ci(&abs, "Data") {
        if let Some(lvl_pc) = child_ci(&data, "_LVL_PC") {
            if let Some(family) = classify_lvl_pc(&lvl_pc) {
                return Ok(DetectedGame {
                    family,
                    game_dir: install_root_above_lvl_pc(&lvl_pc),
                    lvl_pc_dir: lvl_pc,
                });
            }
        }
    }

    // 3. Passed `Data` (or root directly holding `_LVL_PC`).
    if let Some(lvl_pc) = child_ci(&abs, "_LVL_PC") {
        if let Some(family) = classify_lvl_pc(&lvl_pc) {
            return Ok(DetectedGame {
                family,
                game_dir: install_root_above_lvl_pc(&lvl_pc),
                lvl_pc_dir: lvl_pc,
            });
        }
    }

    // 4. Passed `_LVL_PC` (or flat directory holding `.lvl` archives) directly.
    if let Some(family) = classify_lvl_pc(&abs) {
        return Ok(DetectedGame {
            family,
            game_dir: install_root_above_lvl_pc(&abs),
            lvl_pc_dir: abs,
        });
    }

    Err(format!(
        "Could not detect SWBF1 (2004) or SWBF2 (2005) game data in {}",
        path.display()
    ))
}

#[derive(Debug, Clone)]
pub enum PackEvent {
    Log(String),
    Progress {
        phase: String,
        detail: String,
        fraction: f64,
    },
}

#[derive(Debug, Clone)]
pub struct PackJobConfig {
    pub swbf1_dir: Option<PathBuf>,
    pub swbf2_dir: Option<PathBuf>,
    pub out_path: PathBuf,
    pub staging_dir: Option<PathBuf>,
    pub python_override: Option<PathBuf>,
    pub jobs: usize,
    pub enhanced_sound: bool,
    pub keep_staging: bool,
}

fn find_python(override_path: Option<&Path>, embedded_py: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(p) = override_path {
        if p.is_file() {
            return Ok(p.to_path_buf());
        }
        return Err(format!("Specified Python not found: {}", p.display()));
    }
    if let Ok(env_py) = std::env::var("BFE_PYTHON") {
        let p = PathBuf::from(env_py.trim());
        if p.is_file() {
            return Ok(p);
        }
    }
    if let Some(p) = embedded_py {
        if p.is_file() {
            return Ok(p.to_path_buf());
        }
    }
    for candidate in ["python3", "python"] {
        if let Ok(out) = Command::new(candidate).arg("--version").output() {
            if out.status.success() {
                return Ok(PathBuf::from(candidate));
            }
        }
    }
    Err(
        "Python 3 was not found on PATH (and this build does not embed Python). Install Python 3.12+ or pass --python <path>."
            .to_string(),
    )
}

fn prepare_single_game(
    python: &Path,
    tools_dir: &Path,
    self_exe: &Path,
    game: &DetectedGame,
    content_dir: &Path,
    cfg: &PackJobConfig,
    game_index: usize,
    total_games: usize,
    on_event: &mut dyn FnMut(PackEvent),
) -> Result<(), String> {
    fs::create_dir_all(content_dir)
        .map_err(|e| format!("Failed creating {}: {e}", content_dir.display()))?;

    let script = tools_dir.join("prepare.py");
    let mut cmd = Command::new(python);
    cmd.arg("-u").arg(&script).arg("--jobs").arg(cfg.jobs.max(1).to_string());
    if !cfg.enhanced_sound {
        cmd.arg("--no-enhanced-sound");
    }
    if std::env::var_os("KTX2_ENCODER").is_none() {
        cmd.arg("--no-compressed-textures");
    }
    let work_cwd = tools_dir.parent().unwrap_or(tools_dir);
    cmd.current_dir(work_cwd)
        .env("BFE_FAMILY", game.family.as_str())
        .env("BFE_GAME_DIR", &game.game_dir)
        .env("BFE_CONTENT_DIR", content_dir)
        .env("BFE_SCRIPT_TOOL", self_exe)
        .env("BFE_SCRIPT_TOOL_ARG", "--mission-recorder")
        .env("BFE_PACKER_TOOL", self_exe)
        .env("BFE_ALLOW_PCM_FALLBACK", "1")
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONTZDATA_DISABLE", "1")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    // Prepend tools_dir on PYTHONPATH so child scripts always resolve embedded modules cleanly.
    let existing_pypath = std::env::var("PYTHONPATH").unwrap_or_default();
    let sep = if cfg!(windows) { ";" } else { ":" };
    let new_pypath = if existing_pypath.is_empty() {
        tools_dir.to_string_lossy().into_owned()
    } else {
        format!("{}{sep}{existing_pypath}", tools_dir.display())
    };
    cmd.env("PYTHONPATH", new_pypath);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed launching {}: {e}", python.display()))?;

    let stderr = child.stderr.take();
    let stderr_handle = stderr.map(|err_pipe| {
        std::thread::spawn(move || {
            let mut lines = Vec::new();
            let reader = BufReader::new(err_pipe);
            for line in reader.lines().map_while(Result::ok) {
                lines.push(line);
            }
            lines
        })
    });

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Failed capturing prepare.py stdout".to_string())?;
    let reader = BufReader::new(stdout);

    let mut step_weights: HashMap<String, f64> = HashMap::new();
    let mut step_prog: HashMap<String, f64> = HashMap::new();
    let mut total_weight = 1.0f64;
    let mut error_msg: Option<String> = None;

    let base_share = game_index as f64 / total_games as f64;
    let game_span = 0.80 / total_games as f64;
    let title = game.family.title();

    for line in reader.lines().map_while(Result::ok) {
        if let Some(json_str) = line.strip_prefix("@@") {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(json_str) {
                match val.get("event").and_then(|v| v.as_str()) {
                    Some("plan") => {
                        step_weights.clear();
                        if let Some(steps) = val.get("steps").and_then(|v| v.as_array()) {
                            let mut sum = 0.0;
                            for s in steps {
                                let avail = s.get("available").and_then(|v| v.as_bool()).unwrap_or(true);
                                if let (Some(k), Some(w)) = (
                                    s.get("key").and_then(|v| v.as_str()),
                                    s.get("weight").and_then(|v| v.as_f64()),
                                ) {
                                    if avail {
                                        step_weights.insert(k.to_string(), w.max(0.1));
                                        sum += w.max(0.1);
                                    }
                                }
                            }
                            if sum > 0.0 {
                                total_weight = sum;
                            }
                        }
                    }
                    Some("step") => {
                        let key = val.get("key").and_then(|v| v.as_str()).unwrap_or("");
                        let label = val.get("label").and_then(|v| v.as_str()).unwrap_or(key);
                        let status = val.get("status").and_then(|v| v.as_str()).unwrap_or("");
                        let frac = match status {
                            "done" | "left-out" | "off" | "unavailable" => 1.0,
                            "running" => val.get("progress").and_then(|v| v.as_f64()).unwrap_or(0.0),
                            _ => 0.0,
                        };
                        if !key.is_empty() {
                            step_prog.insert(key.to_string(), frac.clamp(0.0, 1.0));
                        }
                        let done_weight: f64 = step_weights
                            .iter()
                            .map(|(k, w)| w * step_prog.get(k).copied().unwrap_or(0.0))
                            .sum();
                        let pct = (done_weight / total_weight).clamp(0.0, 1.0);
                        on_event(PackEvent::Progress {
                            phase: format!("[{title}] {label}"),
                            detail: status.to_string(),
                            fraction: base_share * 0.80 + pct * game_span,
                        });
                    }
                    Some("error") => {
                        error_msg = val
                            .get("message")
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                    }
                    Some("finished") => {
                        if let Some(failed) = val.get("failed").and_then(|v| v.as_array()) {
                            if !failed.is_empty() {
                                let reason = val
                                    .get("failures")
                                    .and_then(|v| v.as_array())
                                    .and_then(|arr| arr.first())
                                    .and_then(|item| item.get("reason").or_else(|| item.get("error")))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("One or more preparation steps failed.");
                                error_msg = Some(reason.to_string());
                            }
                        }
                    }
                    _ => {}
                }
            }
        } else if !line.trim().is_empty() {
            on_event(PackEvent::Log(format!("[{title}] {line}")));
        }
    }

    let status = child
        .wait()
        .map_err(|e| format!("Failed waiting for prepare.py: {e}"))?;
    let stderr_lines = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    for line in &stderr_lines {
        if !line.trim().is_empty() {
            on_event(PackEvent::Log(format!("[{title} err] {line}")));
        }
    }

    if !status.success() {
        return Err(error_msg.unwrap_or_else(|| {
            let tail = stderr_lines.last().map(String::as_str).unwrap_or("unknown error");
            format!("prepare.py failed for {title} ({status}): {tail}")
        }));
    }
    if let Some(msg) = error_msg {
        return Err(msg);
    }
    Ok(())
}

/// Runs end-to-end game detection, content extraction (`prepare.py`), and `.bfepack` assembly.
pub fn run_pack_job(
    cfg: &PackJobConfig,
    on_event: &mut dyn FnMut(PackEvent),
) -> Result<ExportSummary, String> {
    let mut games: Vec<DetectedGame> = Vec::new();
    if let Some(p) = &cfg.swbf1_dir {
        let det = detect_game_install(p)?;
        if det.family != GameFamily::Swbf1 {
            return Err(format!(
                "Expected SWBF1 (2004) in {}, found {}",
                p.display(),
                det.family.title()
            ));
        }
        games.push(det);
    }
    if let Some(p) = &cfg.swbf2_dir {
        let det = detect_game_install(p)?;
        if det.family != GameFamily::Swbf2 {
            return Err(format!(
                "Expected SWBF2 (2005) in {}, found {}",
                p.display(),
                det.family.title()
            ));
        }
        games.push(det);
    }
    if games.is_empty() {
        return Err("Specify at least one game directory (--swbf1 and/or --swbf2).".to_string());
    }

    let runtime = ensure_extracted_runtime()?;
    let python = find_python(cfg.python_override.as_deref(), runtime.python_exe.as_deref())?;
    let self_exe = std::env::current_exe()
        .map_err(|e| format!("Failed resolving current executable path: {e}"))?;

    let auto_staging = cfg.staging_dir.is_none();
    let staging_root = cfg.staging_dir.clone().unwrap_or_else(|| {
        std::env::temp_dir().join(format!(
            "bfe-packer-stage-{}-{:x}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ))
    });
    fs::create_dir_all(&staging_root)
        .map_err(|e| format!("Failed creating staging dir {}: {e}", staging_root.display()))?;

    on_event(PackEvent::Log(format!(
        "Tools: {} | Python: {} | Staging: {}",
        runtime.tools_dir.display(),
        python.display(),
        staging_root.display()
    )));

    let run_result = (|| -> Result<ExportSummary, String> {
        let mut export_inputs = Vec::with_capacity(games.len());
        for (idx, game) in games.iter().enumerate() {
            let content_dir = match game.family {
                GameFamily::Swbf1 => staging_root.join("swbf1"),
                GameFamily::Swbf2 => staging_root.join("swbf2").join(".content"),
            };
            prepare_single_game(
                &python,
                &runtime.tools_dir,
                &self_exe,
                game,
                &content_dir,
                cfg,
                idx,
                games.len(),
                on_event,
            )?;
            export_inputs.push(ExportInput {
                family: game.family,
                prepared_dir: content_dir,
            });
        }

        let summary = export_pack(
            &export_inputs,
            &cfg.out_path,
            Some(&runtime.tools_dir),
            |phase, file, done, total| {
                let sub = if total > 0 {
                    done as f64 / total as f64
                } else {
                    0.0
                };
                on_event(PackEvent::Progress {
                    phase: phase.to_string(),
                    detail: file.to_string(),
                    fraction: 0.80 + sub * 0.20,
                });
                Ok(())
            },
        )?;
        Ok(summary)
    })();

    if auto_staging && !cfg.keep_staging {
        let _ = fs::remove_dir_all(&staging_root);
    }

    run_result
}
