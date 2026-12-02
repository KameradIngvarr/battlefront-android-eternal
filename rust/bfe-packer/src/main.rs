#![forbid(unsafe_code)]

use std::env;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{self, Command};

use bfe_family::GameFamily;
use bfe_packer::hud_upscale::upscale_hud;
use bfe_packer::pack_writer::{export_pack, ExportInput};
use bfe_packer::pipeline::{detect_game_install, run_pack_job, PackEvent, PackJobConfig};

fn print_help() {
    println!(
        "\
Battlefront Eternal — Portable .bfepack Builder v0.1.0

Usage:
  bfe-packer                                  Interactive mode (choose SWBF1/SWBF2 folders and output file)
  bfe-packer --swbf1 <dir> --out <out.bfepack>
  bfe-packer --swbf2 <dir> --out <out.bfepack>
  bfe-packer --swbf1 <dir1> --swbf2 <dir2> --out <out.bfepack>
  bfe-packer <game_dir> [<game_dir2>] [--out <out.bfepack>]

Options:
  --swbf1 <dir>       Star Wars: Battlefront (2004) folder (or GameData / _LVL_PC)
  --swbf2 <dir>       Star Wars: Battlefront II (2005) folder (or GameData / _LVL_PC)
  --out <file>        Output .bfepack file path (default: ./Battlefront-Eternal-content.bfepack)
  --jobs <N>          Number of parallel worker threads (default: auto)
  --python <exe>      Explicit path to Python 3 executable
  --enhanced-sound    Include Enhanced Sound stage (requires ffmpeg + numpy/scipy/soundfile/soxr)
  --staging <dir>     Temporary staging workspace directory
  --keep-staging      Keep temporary staging directory after building .bfepack
  -h, --help          Show this help message"
    );
}

#[cfg(windows)]
fn win_pick_folder(title: &str) -> Option<PathBuf> {
    let escaped = title.replace('\'', "''");
    let script = format!(
        "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; \
        Add-Type -AssemblyName System.Windows.Forms; \
        [System.Windows.Forms.Application]::EnableVisualStyles(); \
        $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
        $d.Description = '{escaped}'; \
        $d.UseDescriptionForTitle = $true; \
        if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ [Console]::Out.Write($d.SelectedPath) }}"
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", &script])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

#[cfg(windows)]
fn win_save_file(default_name: &str) -> Option<PathBuf> {
    let escaped = default_name.replace('\'', "''");
    let script = format!(
        "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; \
        Add-Type -AssemblyName System.Windows.Forms; \
        [System.Windows.Forms.Application]::EnableVisualStyles(); \
        $d = New-Object System.Windows.Forms.SaveFileDialog; \
        $d.Title = 'Save .bfepack'; \
        $d.Filter = 'Battlefront Eternal Pack (*.bfepack)|*.bfepack'; \
        $d.FileName = '{escaped}'; \
        if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ [Console]::Out.Write($d.FileName) }}"
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", &script])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

#[cfg(unix)]
fn unix_pick_folder(title: &str) -> Option<PathBuf> {
    let has_gui = env::var_os("DISPLAY").is_some() || env::var_os("WAYLAND_DISPLAY").is_some();
    if !has_gui {
        return None;
    }
    let out = Command::new("zenity")
        .args(["--file-selection", "--directory", "--title", title])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

#[cfg(unix)]
fn unix_save_file(default_name: &str) -> Option<PathBuf> {
    let has_gui = env::var_os("DISPLAY").is_some() || env::var_os("WAYLAND_DISPLAY").is_some();
    if !has_gui {
        return None;
    }
    let out = Command::new("zenity")
        .args([
            "--file-selection",
            "--save",
            "--confirm-overwrite",
            "--title",
            "Save .bfepack",
            "--filename",
            default_name,
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

fn prompt_line(label: &str) -> String {
    print!("{label}");
    let _ = io::stdout().flush();
    let mut line = String::new();
    let _ = io::stdin().lock().read_line(&mut line);
    line.trim().trim_matches('"').to_string()
}

#[cfg(any(windows, unix))]
fn pick_gui_folders() -> (Option<PathBuf>, Option<PathBuf>) {
    #[cfg(windows)]
    {
        return (
            win_pick_folder("Select SWBF1 (2004) folder or click Cancel to skip"),
            win_pick_folder("Select SWBF2 (2005) folder or click Cancel to skip"),
        );
    }
    #[cfg(all(unix, not(windows)))]
    {
        if env::var_os("DISPLAY").is_some() || env::var_os("WAYLAND_DISPLAY").is_some() {
            return (
                unix_pick_folder("Select SWBF1 (2004) folder (Cancel to skip)"),
                unix_pick_folder("Select SWBF2 (2005) folder (Cancel to skip)"),
            );
        }
        (None, None)
    }
}

#[cfg(not(any(windows, unix)))]
fn pick_gui_folders() -> (Option<PathBuf>, Option<PathBuf>) {
    (None, None)
}

fn run_interactive() -> Result<PackJobConfig, String> {
    println!("Battlefront Eternal — Portable .bfepack Builder\n");
    let (mut swbf1, mut swbf2) = pick_gui_folders();

    if swbf1.is_none() && swbf2.is_none() {
        println!("Enter paths to game source folders (press Enter to skip):");
        let p1 = prompt_line("SWBF1 (2004) path: ");
        if !p1.is_empty() {
            swbf1 = Some(PathBuf::from(p1));
        }
        let p2 = prompt_line("SWBF2 (2005) path: ");
        if !p2.is_empty() {
            swbf2 = Some(PathBuf::from(p2));
        }
    }

    if swbf1.is_none() && swbf2.is_none() {
        return Err("No game folder selected.".to_string());
    }

    let default_name = match (&swbf1, &swbf2) {
        (Some(_), Some(_)) => "Battlefront-Eternal-both.bfepack",
        (Some(_), None) => "Battlefront-Eternal-SWBF1.bfepack",
        (None, Some(_)) => "Battlefront-Eternal-SWBF2.bfepack",
        _ => "Battlefront-Eternal-content.bfepack",
    };

    #[cfg(windows)]
    let out_gui = win_save_file(default_name);
    #[cfg(unix)]
    let out_gui = unix_save_file(default_name);
    #[cfg(not(any(windows, unix)))]
    let out_gui: Option<PathBuf> = None;

    let out_path = if let Some(p) = out_gui {
        p
    } else {
        let entered = prompt_line(&format!("Output .bfepack [{default_name}]: "));
        if entered.is_empty() {
            PathBuf::from(default_name)
        } else {
            PathBuf::from(entered)
        }
    };

    let jobs = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 6))
        .unwrap_or(2);

    Ok(PackJobConfig {
        swbf1_dir: swbf1,
        swbf2_dir: swbf2,
        out_path,
        staging_dir: None,
        python_override: None,
        jobs,
        enhanced_sound: false,
        keep_staging: false,
    })
}

fn parse_cli(args: &[String]) -> Result<PackJobConfig, String> {
    let mut swbf1_dir: Option<PathBuf> = None;
    let mut swbf2_dir: Option<PathBuf> = None;
    let mut out_path: Option<PathBuf> = None;
    let mut staging_dir: Option<PathBuf> = None;
    let mut python_override: Option<PathBuf> = None;
    let mut jobs = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 6))
        .unwrap_or(2);
    let mut enhanced_sound = false;
    let mut keep_staging = false;
    let mut positional: Vec<PathBuf> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                print_help();
                process::exit(0);
            }
            "--swbf1" => {
                i += 1;
                swbf1_dir = Some(PathBuf::from(
                    args.get(i).ok_or("--swbf1 requires a folder path")?,
                ));
            }
            "--swbf2" => {
                i += 1;
                swbf2_dir = Some(PathBuf::from(
                    args.get(i).ok_or("--swbf2 requires a folder path")?,
                ));
            }
            "--out" | "-o" => {
                i += 1;
                out_path = Some(PathBuf::from(
                    args.get(i).ok_or("--out requires a file path")?,
                ));
            }
            "--staging" => {
                i += 1;
                staging_dir = Some(PathBuf::from(
                    args.get(i).ok_or("--staging requires a folder path")?,
                ));
            }
            "--python" => {
                i += 1;
                python_override = Some(PathBuf::from(
                    args.get(i).ok_or("--python requires a python executable path")?,
                ));
            }
            "--jobs" | "-j" => {
                i += 1;
                let s = args.get(i).ok_or("--jobs requires a number")?;
                jobs = s.parse::<usize>().map_err(|_| format!("Invalid thread count: {s}"))?;
            }
            "--enhanced-sound" => enhanced_sound = true,
            "--keep-staging" => keep_staging = true,
            other if other.starts_with('-') => {
                return Err(format!("Unknown option: {other}"));
            }
            pos => positional.push(PathBuf::from(pos)),
        }
        i += 1;
    }

    for p in positional {
        let det = detect_game_install(&p)?;
        match det.family {
            GameFamily::Swbf1 => swbf1_dir = Some(p),
            GameFamily::Swbf2 => swbf2_dir = Some(p),
        }
    }

    if swbf1_dir.is_none() && swbf2_dir.is_none() {
        return Err("No game paths specified (--swbf1 and/or --swbf2).".to_string());
    }

    let default_out = match (&swbf1_dir, &swbf2_dir) {
        (Some(_), Some(_)) => "Battlefront-Eternal-content.bfepack",
        (Some(_), None) => "Battlefront-Eternal-SWBF1.bfepack",
        (None, Some(_)) => "Battlefront-Eternal-SWBF2.bfepack",
        _ => "Battlefront-Eternal-content.bfepack",
    };

    Ok(PackJobConfig {
        swbf1_dir,
        swbf2_dir,
        out_path: out_path.unwrap_or_else(|| PathBuf::from(default_out)),
        staging_dir,
        python_override,
        jobs,
        enhanced_sound,
        keep_staging,
    })
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();

    if let Some(first) = args.first().map(String::as_str) {
        if first == "--mission-recorder" {
            if let Err(err) = bfe_script::tool::run(&args[1..]) {
                eprintln!("error: {err}");
                process::exit(1);
            }
            return;
        }
        if first == "--upscale-hud" {
            let Some(common) = args.get(1) else {
                eprintln!("error: --upscale-hud <common_dir> [scale]");
                process::exit(1);
            };
            let scale = args
                .get(2)
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(4);
            if let Err(err) = upscale_hud(Path::new(common), scale) {
                eprintln!("error: {err}");
                process::exit(1);
            }
            return;
        }
        if first == "--pack-existing" {
            if args.len() < 4 {
                eprintln!("Usage: bfe-packer --pack-existing <staging_dir> <swbf1|swbf2|both> <out.bfepack>");
                process::exit(1);
            }
            let staging = Path::new(&args[1]);
            let mode = args[2].as_str();
            let out = Path::new(&args[3]);
            let mut inputs = Vec::new();
            if mode == "swbf1" || mode == "both" {
                let p = if staging.join(".prepare.json").is_file() {
                    staging.to_path_buf()
                } else {
                    staging.join("swbf1")
                };
                inputs.push(ExportInput {
                    family: GameFamily::Swbf1,
                    prepared_dir: p,
                });
            }
            if mode == "swbf2" || mode == "both" {
                inputs.push(ExportInput {
                    family: GameFamily::Swbf2,
                    prepared_dir: staging.to_path_buf(),
                });
            }
            match export_pack(&inputs, out, None, |phase, file, done, total| {
                if total > 0 && done == total {
                    println!("{phase}: {file} ({done}/{total})");
                }
                Ok(())
            }) {
                Ok(s) => {
                    println!("Created pack: {} ({} bytes, {} files)", s.archive_path.display(), s.archive_bytes, s.files);
                    return;
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    process::exit(1);
                }
            }
        }
    }

    let interactive = args.is_empty();
    let cfg = if interactive {
        match run_interactive() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("Error: {e}");
                let _ = prompt_line("Press Enter to exit...");
                process::exit(1);
            }
        }
    } else {
        match parse_cli(&args) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("Error: {e}");
                eprintln!("Run with --help for usage.");
                process::exit(1);
            }
        }
    };

    let mut last_pct: i32 = -1;
    let res = run_pack_job(&cfg, &mut |ev| match ev {
        PackEvent::Log(line) => println!("{line}"),
        PackEvent::Progress {
            phase,
            detail,
            fraction,
        } => {
            let pct = (fraction * 100.0).round() as i32;
            if pct != last_pct {
                last_pct = pct;
                if detail.is_empty() {
                    println!("[{pct:3}%] {phase}");
                } else {
                    println!("[{pct:3}%] {phase} ({detail})");
                }
            }
        }
    });

    match res {
        Ok(summary) => {
            let mb = summary.archive_bytes as f64 / (1024.0 * 1024.0);
            println!(
                "\nDone! Pack saved: {}\nGames: {:?} | Files: {} | Size: {:.1} MB",
                summary.archive_path.display(),
                summary.games,
                summary.files,
                mb
            );
            if interactive {
                let _ = prompt_line("Press Enter to exit...");
            }
        }
        Err(err) => {
            eprintln!("\nPack build failed: {err}");
            if interactive {
                let _ = prompt_line("Press Enter to exit...");
            }
            process::exit(1);
        }
    }
}
