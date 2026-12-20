#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod anim;
mod app;
mod ini;
mod manifest;
mod pipeline;
mod updater;
mod vulkan;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use clap::Parser;

use crate::app::{LauncherApp, LauncherConfig, Tab, load_window_icon};
use crate::ini::{read_ini_settings, save_ini_settings};
use crate::manifest::TitleManifest;
use crate::pipeline::{find_expected_json, run_prepare_headless};
use crate::vulkan::enumerate_vulkan_adapters;

#[derive(Parser, Debug)]
#[command(
    name = "st-launcher",
    version,
    about = "SteelTemple universal data-driven native GUI launcher (Windows + Linux/Steam Deck)"
)]
struct Cli {
    /// Path to title.json manifest (default: title.json beside exe or ./titles/yatmb.json)
    #[arg(long)]
    title: Option<PathBuf>,

    /// Install / data root directory (default: exe dir, or XDG_DATA_HOME on read-only Linux bundles)
    #[arg(long)]
    root: Option<PathBuf>,

    /// Optional explicit path to expected-*.json (used by --selftest or custom bundle layouts)
    #[arg(long)]
    expected: Option<PathBuf>,

    /// Initial UI tab: play | setup | settings | diagnostics
    #[arg(long, default_value = "play")]
    tab: String,

    /// Run headless verification (manifest schema, expected-*.json module parity, languages, Vulkan enum, INI round-trip)
    #[arg(long)]
    selftest: bool,

    /// Render the live animated GUI window, capture ~20th frame to PNG, and exit cleanly
    #[arg(long)]
    screenshot: Option<PathBuf>,

    /// Build the game from --game with no window, printing progress for RecompLauncher's prepare step, then exit
    #[arg(long)]
    prepare: bool,

    /// With --prepare: the game's .nup file or a dump folder holding exefs/ and romfs/
    #[arg(long)]
    game: Option<PathBuf>,
}

fn resolve_title_path(explicit: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(p) = explicit {
        if p.is_file() {
            return Ok(p);
        }
        bail!("specified --title manifest not found: {}", p.display());
    }
    let mut cands = Vec::new();
    for env_key in ["ST_BUNDLE_DIR", "YATMB_BUNDLE_DIR"] {
        if let Some(dir) = std::env::var_os(env_key) {
            cands.push(PathBuf::from(dir).join("title.json"));
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        cands.push(dir.join("title.json"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        cands.push(cwd.join("title.json"));
        cands.push(cwd.join("titles").join("yatmb.json"));
    }
    cands
        .into_iter()
        .find(|p| p.is_file())
        .context("could not find title.json (pass --title <path/to/title.json>)")
}

fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(".st_launcher_write_probe");
    if fs::write(&probe, b"").is_ok() {
        let _ = fs::remove_file(&probe);
        true
    } else {
        false
    }
}

fn resolve_roots(explicit_root: Option<PathBuf>, manifest: &TitleManifest) -> (PathBuf, PathBuf) {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let bundle_dir = ["ST_BUNDLE_DIR", "YATMB_BUNDLE_DIR"]
        .into_iter()
        .find_map(|k| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_dir()))
        .unwrap_or_else(|| exe_dir.clone());

    if let Some(r) = explicit_root {
        let _ = fs::create_dir_all(&r);
        let b = if r.join("title.json").is_file() || r.join("runtime").is_dir() {
            r.clone()
        } else {
            bundle_dir
        };
        return (r, b);
    }

    #[cfg(target_os = "linux")]
    {
        let env_data_key = format!("{}_DATA_DIR", manifest.env_prefix_resolved());
        let env_data = std::env::var_os(&env_data_key)
            .or_else(|| std::env::var_os("ST_DATA_DIR"))
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        if let Some(data_root) = env_data {
            let _ = fs::create_dir_all(&data_root);
            return (data_root, bundle_dir);
        }
        if !is_dir_writable(&bundle_dir) {
            let xdg = std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share"))
                })
                .unwrap_or_else(|| PathBuf::from("/tmp"));
            let data_root = xdg.join("SteelTemple").join(&manifest.id);
            let _ = fs::create_dir_all(&data_root);
            return (data_root, bundle_dir);
        }
    }

    let _ = is_dir_writable(&bundle_dir);
    let _ = manifest;
    (bundle_dir.clone(), bundle_dir)
}

fn run_selftest(
    manifest: &TitleManifest,
    manifest_path: &Path,
    root_dir: &Path,
    bundle_dir: &Path,
    expected_override: Option<&Path>,
) -> Result<()> {
    println!(
        "[selftest] Title: {} ({}, id={}, title_id={}, port={})",
        manifest.display_name,
        manifest.short_name,
        manifest.id,
        manifest.title_id,
        manifest.port_version
    );
    manifest.validate_basic()?;
    println!("[selftest] Manifest schema & clean default profile: OK");

    // 1-to-1 module parity check with expected-*.json
    let expected_path = expected_override
        .map(Path::to_path_buf)
        .or_else(|| find_expected_json(manifest, root_dir, bundle_dir))
        .with_context(|| {
            format!(
                "could not locate expected manifest `{}` (pass --expected <path> or --root <repo>)",
                manifest.expected_json
            )
        })?;
    let exp = manifest.verify_expected_parity(&expected_path)?;
    println!(
        "[selftest] Module parity vs {} ({} static modules: {}): OK",
        expected_path.display(),
        manifest.modules.len(),
        manifest.modules.join(", ")
    );
    if let Some(dv) = exp.display_version.as_deref() {
        println!("[selftest] Expected game display_version: {dv}");
    }

    // Supported languages sanity
    let codes: Vec<&str> = manifest
        .supported_languages
        .iter()
        .map(|l| l.code.as_str())
        .collect();
    println!(
        "[selftest] Supported languages ({} entries): {}",
        codes.len(),
        codes.join(", ")
    );

    // Vulkan GPU enumeration smoke check
    let adapters = enumerate_vulkan_adapters();
    if adapters.is_empty() {
        println!("[selftest] Vulkan enumeration: 0 adapters (graceful fallback OK)");
    } else {
        println!(
            "[selftest] Vulkan enumeration: {} adapter(s) -> {}",
            adapters.len(),
            adapters
                .iter()
                .map(|a| a.display_label())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }

    // Clean-install INI round-trip test in temp dir
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp_ini = std::env::temp_dir().join(format!(
        "st_launcher_selftest_{}_{}.ini",
        manifest.short_name, stamp
    ));
    let mut cfg = manifest.clean_defaults();
    let sample_lang = manifest
        .supported_languages
        .get(1)
        .map(|l| l.code.clone())
        .unwrap_or_else(|| "en-US".to_owned());
    cfg.insert("lang".to_owned(), sample_lang.clone());
    cfg.insert("fullscreen".to_owned(), "1".to_owned());
    save_ini_settings(&tmp_ini, &cfg)?;
    let parsed = read_ini_settings(&tmp_ini);
    if parsed.get("lang").map(String::as_str) != Some(sample_lang.as_str()) {
        let _ = fs::remove_file(&tmp_ini);
        bail!("INI round-trip failed for lang={sample_lang}");
    }
    if parsed.get("fullscreen").map(String::as_str) != Some("1") {
        let _ = fs::remove_file(&tmp_ini);
        bail!("INI round-trip failed for fullscreen=1");
    }
    // Now reset lang to "auto" and verify key is omitted cleanly
    let mut reset = BTreeMap::new();
    reset.insert("lang".to_owned(), "auto".to_owned());
    reset.insert("gpu_name".to_owned(), String::new());
    save_ini_settings(&tmp_ini, &reset)?;
    let parsed_auto = read_ini_settings(&tmp_ini);
    let _ = fs::remove_file(&tmp_ini);
    if parsed_auto.contains_key("lang") || parsed_auto.contains_key("gpu_name") {
        bail!("INI auto-reset failed to omit lang/gpu_name");
    }
    println!(
        "[selftest] Clean-install INI round-trip ({} from {}): OK",
        manifest.ini_name,
        manifest_path.display()
    );

    println!("[selftest] ALL CHECKS PASSED");
    Ok(())
}

fn run() -> Result<ExitCode> {
    let cli = Cli::parse();
    let title_path = resolve_title_path(cli.title)?;
    let manifest = TitleManifest::from_file(&title_path)?;
    let (root_dir, bundle_dir) = resolve_roots(cli.root, &manifest);

    if cli.selftest {
        run_selftest(
            &manifest,
            &title_path,
            &root_dir,
            &bundle_dir,
            cli.expected.as_deref(),
        )?;
        return Ok(ExitCode::SUCCESS);
    }

    if cli.prepare {
        let game = cli.game.as_deref().filter(|g| !g.as_os_str().is_empty());
        return Ok(ExitCode::from(run_prepare_headless(&manifest, &root_dir, &bundle_dir, game)));
    }

    let mut search_roots = vec![root_dir.clone(), bundle_dir.clone()];
    if let Some(mp) = title_path.parent() {
        search_roots.push(mp.to_path_buf());
        if let Some(p2) = mp.parent() {
            search_roots.push(p2.to_path_buf());
        }
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(format!(
            "SteelTemple  ·  {} v{}",
            manifest.display_name, manifest.port_version
        ))
        .with_inner_size([1060.0, 700.0])
        .with_min_inner_size([860.0, 580.0]);
    if let Some(icon) = load_window_icon(&manifest, &search_roots) {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let cfg = LauncherConfig {
        manifest,
        manifest_path: title_path,
        root_dir,
        bundle_dir,
        initial_tab: Tab::from_str_opt(&cli.tab),
        screenshot_out: cli.screenshot,
    };

    eframe::run_native(
        "SteelTemple Launcher",
        options,
        Box::new(move |_cc| Ok(Box::new(LauncherApp::new(cfg)))),
    )
    .map_err(|e| anyhow::anyhow!("eframe error: {e}"))?;

    Ok(ExitCode::SUCCESS)
}

#[cfg(windows)]
fn attach_parent_console_if_cli() {
    let wants_console = std::env::args().skip(1).any(|a| {
        matches!(
            a.as_str(),
            "--selftest" | "--prepare" | "--help" | "-h" | "--version" | "-V"
        )
    });
    if !wants_console {
        return;
    }
    const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    unsafe extern "system" {
        fn GetStdHandle(n_std_handle: u32) -> isize;
        fn GetFileType(h_file: isize) -> u32;
        fn AttachConsole(dw_process_id: u32) -> i32;
    }
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        // Only attach if stdout is not already redirected to a pipe or file
        if h == 0 || h == -1 || GetFileType(h) == 0 {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

fn main() -> ExitCode {
    #[cfg(windows)]
    attach_parent_console_if_cli();

    match run() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}
