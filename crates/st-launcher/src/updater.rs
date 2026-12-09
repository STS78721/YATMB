use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::manifest::TitleManifest;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct UpdateReleaseInfo {
    pub tag: String,
    pub asset_name: String,
    pub download_url: String,
    pub size_bytes: u64,
    pub sha256sums_url: Option<String>,
    pub html_url: String,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate { latest_tag: String },
    Available(UpdateReleaseInfo),
    Downloading { tag: String, status: String },
    ReadyToRestart { tag: String },
    Error(String),
}

pub type SharedUpdateState = Arc<Mutex<UpdateState>>;

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Parses a SteelTemple version tag (`v0.3.0`, `0.2.1a`, `Alpha-1g`) into a comparable tuple.
pub fn parse_semver(raw: &str) -> (u32, u32, u32, u32) {
    let s = raw.trim().trim_start_matches('v').trim_start_matches('V');
    if s.to_ascii_lowercase().starts_with("alpha") {
        // Legacy Alpha-* tags sort strictly below 0.1.0
        let tail = s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>();
        let sub = tail
            .chars()
            .last()
            .filter(|c| c.is_ascii_alphabetic())
            .map(|c| (c.to_ascii_lowercase() as u32).saturating_sub('a' as u32) + 1)
            .unwrap_or(0);
        return (0, 0, 1, sub);
    }
    let mut parts = s.split('.');
    let major = parts
        .next()
        .and_then(|p| p.parse::<u32>().ok())
        .unwrap_or(0);
    let minor = parts
        .next()
        .and_then(|p| p.parse::<u32>().ok())
        .unwrap_or(0);
    let patch_part = parts.next().unwrap_or("0");
    let digits: String = patch_part.chars().take_while(|c| c.is_ascii_digit()).collect();
    let patch = digits.parse::<u32>().unwrap_or(0);
    let suffix = patch_part[digits.len()..]
        .chars()
        .find(|c| c.is_ascii_alphabetic())
        .map(|c| (c.to_ascii_lowercase() as u32).saturating_sub('a' as u32) + 1)
        .unwrap_or(0);
    (major, minor, patch, suffix)
}

pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    parse_semver(candidate) > parse_semver(current)
}

pub fn parse_github_owner_repo(repo_url: &str) -> Option<(String, String)> {
    let trimmed = repo_url.trim().trim_end_matches('/').trim_end_matches(".git");
    let rest = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("http://github.com/"))?;
    let mut it = rest.split('/');
    let owner = it.next()?.trim();
    let repo = it.next()?.trim();
    if owner.is_empty() || repo.is_empty() {
        return None;
    }
    Some((owner.to_owned(), repo.to_owned()))
}

fn curl_exe() -> &'static str {
    if cfg!(windows) {
        "curl.exe"
    } else {
        "curl"
    }
}

fn http_get_text(url: &str) -> Result<String> {
    let mut cmd = Command::new(curl_exe());
    cmd.args([
        "-fsSL",
        "--connect-timeout",
        "10",
        "--max-time",
        "25",
        "-H",
        "Accept: application/vnd.github+json",
        "-H",
        "User-Agent: SteelTemple-Launcher/0.3.0",
        url,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().with_context(|| format!("failed to run {} for {url}", curl_exe()))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("HTTP request failed ({}): {}", out.status, err.trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn http_download_file(url: &str, dest: &Path) -> Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut cmd = Command::new(curl_exe());
    cmd.args([
        "-fsSL",
        "--connect-timeout",
        "15",
        "--max-time",
        "600",
        "-H",
        "User-Agent: SteelTemple-Launcher/0.3.0",
        "-o",
    ])
    .arg(dest)
    .arg(url)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().with_context(|| format!("failed to download {url}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("Download failed ({}): {}", out.status, err.trim());
    }
    Ok(())
}

pub fn check_latest_release(manifest: &TitleManifest) -> Result<UpdateState> {
    let Some((owner, repo)) = parse_github_owner_repo(&manifest.repo_url) else {
        bail!("Repository URL is not a GitHub URL: {}", manifest.repo_url);
    };
    let api_url = format!("https://api.github.com/repos/{owner}/{repo}/releases/latest");
    let raw = http_get_text(&api_url)?;
    let rel: GhRelease = serde_json::from_str(&raw).context("failed to parse GitHub release JSON")?;
    let latest_tag = rel.tag_name.trim().to_owned();
    if !is_newer_version(&manifest.port_version, &latest_tag) {
        return Ok(UpdateState::UpToDate { latest_tag });
    }
    let chosen = if cfg!(target_os = "linux") {
        rel.assets
            .iter()
            .find(|a| a.name.ends_with("-x86_64.AppImage"))
            .ok_or_else(|| anyhow::anyhow!("Release {latest_tag} has no Linux x86_64 AppImage asset"))?
    } else {
        rel.assets
            .iter()
            .find(|a| a.name.ends_with("-Update.zip"))
            .or_else(|| {
                rel.assets
                    .iter()
                    .find(|a| a.name.ends_with("-Portable-StandAlone.zip"))
            })
            .ok_or_else(|| {
                anyhow::anyhow!("Release {latest_tag} has no Update.zip or Portable.zip asset")
            })?
    };
    let sha256sums_url = if cfg!(target_os = "linux") {
        let appimg_sha = format!("{}.sha256", chosen.name);
        rel.assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(&appimg_sha))
            .or_else(|| {
                rel.assets
                    .iter()
                    .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
            })
            .map(|a| a.browser_download_url.clone())
    } else {
        rel.assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
            .map(|a| a.browser_download_url.clone())
    };

    Ok(UpdateState::Available(UpdateReleaseInfo {
        tag: latest_tag,
        asset_name: chosen.name.clone(),
        download_url: chosen.browser_download_url.clone(),
        size_bytes: chosen.size,
        sha256sums_url,
        html_url: rel.html_url,
    }))
}

pub fn spawn_check_update(manifest: TitleManifest, state: SharedUpdateState) {
    if let Ok(mut s) = state.lock() {
        if matches!(*s, UpdateState::Checking | UpdateState::Downloading { .. }) {
            return;
        }
        *s = UpdateState::Checking;
    }
    thread::spawn(move || {
        let res = check_latest_release(&manifest);
        if let Ok(mut s) = state.lock() {
            *s = match res {
                Ok(next) => next,
                Err(e) => UpdateState::Error(format!("{e:#}")),
            };
        }
    });
}

/// Returns true if a relative archive path belongs to user-owned data that an update must NEVER overwrite.
pub fn is_protected_user_path(rel_posix: &str, game_exe_name: &str) -> bool {
    let low = rel_posix.trim_start_matches('/').to_ascii_lowercase();
    if low.is_empty() {
        return true;
    }
    let first = low.split('/').next().unwrap_or("");
    if matches!(
        first,
        "profile"
            | "saves"
            | "save"
            | "exefs"
            | "romfs"
            | "romfs_packed"
            | "generated"
            | "logs"
            | "shader-cache"
            | "mods"
            | "work"
    ) {
        return true;
    }
    if low.ends_with(".ini") {
        return true;
    }
    if low == game_exe_name.to_ascii_lowercase()
        || matches!(
            low.as_str(),
            "romfs-index.bin"
                | "pipeline-cache.bin"
                | "pipeline-keys.bin"
                | "shader-programs.bin"
                | "shader-answers.bin"
                | "shader-prepared.bin"
                | "seed-programs.bin"
                | "seed-answers.bin"
                | ".st-build-stamp"
        )
    {
        return true;
    }
    false
}

/// Validates and extracts an update archive into `stage_dir`, stripping a common single top-level folder
/// (e.g. `DKB/`, `StarFox/`, `YATMB/`, `Orbitals/`) and skipping all user-owned paths.
pub fn stage_update_archive(
    zip_path: &Path,
    stage_dir: &Path,
    launcher_exe_name: &str,
    game_exe_name: &str,
) -> Result<usize> {
    if stage_dir.exists() {
        fs::remove_dir_all(stage_dir)?;
    }
    fs::create_dir_all(stage_dir)?;

    let f = fs::File::open(zip_path).with_context(|| format!("open {}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(f).context("invalid update ZIP archive")?;

    // Determine if all entries share a single top-level directory prefix (e.g. "StarFox/").
    let mut common_top: Option<String> = None;
    let mut all_share_top = true;
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        let name = entry.name().replace('\\', "/");
        if name.trim_matches('/').is_empty() {
            continue;
        }
        let mut parts = name.split('/');
        let Some(first) = parts.next() else {
            all_share_top = false;
            break;
        };
        if parts.next().is_none() && !entry.is_dir() {
            all_share_top = false;
            break;
        }
        match &common_top {
            None => common_top = Some(first.to_owned()),
            Some(prev) if prev == first => {}
            Some(_) => {
                all_share_top = false;
                break;
            }
        }
    }
    let strip_prefix = if all_share_top {
        common_top.map(|t| format!("{t}/"))
    } else {
        None
    };

    let mut extracted = 0usize;
    let mut found_launcher_size = 0u64;
    let launcher_low = launcher_exe_name.to_ascii_lowercase();

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let raw_name = entry.name().replace('\\', "/");
        let rel_str = match &strip_prefix {
            Some(pfx) => raw_name.strip_prefix(pfx).unwrap_or(&raw_name),
            None => raw_name.as_str(),
        };
        let rel_path = Path::new(rel_str);
        if rel_path.is_absolute()
            || rel_path
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)))
        {
            bail!("Unsafe path in update archive: {raw_name}");
        }
        if is_protected_user_path(rel_str, game_exe_name) {
            continue;
        }
        let out_path = stage_dir.join(rel_path);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out_file = fs::File::create(&out_path)
            .with_context(|| format!("create {}", out_path.display()))?;
        let n = io::copy(&mut entry, &mut out_file)?;
        if rel_str.to_ascii_lowercase() == launcher_low {
            found_launcher_size = n;
        }
        extracted += 1;
    }

    if found_launcher_size < 1_000_000 {
        bail!(
            "Update archive validation failed: {} missing or too small ({} bytes)",
            launcher_exe_name,
            found_launcher_size
        );
    }
    Ok(extracted)
}

fn sha256_file_hex(path: &Path) -> Result<String> {
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 256 * 1024];
    loop {
        let n = io::Read::read(&mut f, &mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

pub fn spawn_download_and_apply(
    manifest: TitleManifest,
    root: PathBuf,
    info: UpdateReleaseInfo,
    state: SharedUpdateState,
) {
    if let Ok(mut s) = state.lock() {
        *s = UpdateState::Downloading {
            tag: info.tag.clone(),
            status: format!("Downloading {}...", info.asset_name),
        };
    }

    thread::spawn(move || {
        let res = apply_update_inner(&manifest, &root, &info, &state);
        if let Ok(mut s) = state.lock() {
            *s = match res {
                Ok(()) => UpdateState::ReadyToRestart {
                    tag: info.tag.clone(),
                },
                Err(e) => UpdateState::Error(format!("Update failed: {e:#}")),
            };
        }
    });
}

fn apply_update_inner(
    manifest: &TitleManifest,
    root: &Path,
    info: &UpdateReleaseInfo,
    state: &SharedUpdateState,
) -> Result<()> {
    let upd_dir = root.join("work").join("_update");
    fs::create_dir_all(&upd_dir)?;
    let zip_path = upd_dir.join(&info.asset_name);
    http_download_file(&info.download_url, &zip_path)?;

    if let Some(sums_url) = &info.sha256sums_url {
        if let Ok(mut s) = state.lock() {
            *s = UpdateState::Downloading {
                tag: info.tag.clone(),
                status: "Verifying SHA-256 checksum...".to_owned(),
            };
        }
        if let Ok(sums_txt) = http_get_text(sums_url) {
            if let Some(expected_hex) = sums_txt.lines().find_map(|line| {
                let mut parts = line.split_whitespace();
                let hash = parts.next()?;
                let name = parts.next()?;
                if name.eq_ignore_ascii_case(&info.asset_name) {
                    Some(hash.to_ascii_lowercase())
                } else {
                    None
                }
            }) {
                let actual = sha256_file_hex(&zip_path)?;
                if actual != expected_hex {
                    bail!(
                        "SHA-256 mismatch for {}: expected {}, got {}",
                        info.asset_name,
                        expected_hex,
                        actual
                    );
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    if info.asset_name.ends_with(".AppImage") {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&zip_path, fs::Permissions::from_mode(0o755))?;
        if let Some(appimg_env) = std::env::var_os("APPIMAGE").filter(|v| !v.is_empty()) {
            let target = PathBuf::from(appimg_env);
            let pid = std::process::id();
            let sh_path = upd_dir.join("apply_appimage.sh");
            let src_q = zip_path.display().to_string().replace('\'', "'\\''");
            let dst_q = target.display().to_string().replace('\'', "'\\''");
            let script = format!(
                "#!/bin/sh\n\
                 i=0\n\
                 while kill -0 {pid} 2>/dev/null && [ $i -lt 60 ]; do sleep 0.25; i=$((i+1)); done\n\
                 mv -f '{src_q}' '{dst_q}' && chmod +x '{dst_q}' && exec '{dst_q}' &\n"
            );
            fs::write(&sh_path, script.as_bytes())?;
            fs::set_permissions(&sh_path, fs::Permissions::from_mode(0o755))?;
            Command::new("/bin/sh")
                .arg(&sh_path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .context("failed to spawn AppImage update helper")?;
            return Ok(());
        }
        bail!(
            "Downloaded verified AppImage to {}. Replace your existing AppImage with this file and relaunch.",
            zip_path.display()
        );
    }

    if let Ok(mut s) = state.lock() {
        *s = UpdateState::Downloading {
            tag: info.tag.clone(),
            status: "Extracting and validating update files...".to_owned(),
        };
    }

    let cur_exe = std::env::current_exe().context("resolve current launcher exe")?;
    let launcher_name = cur_exe
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("st-launcher.exe")
        .to_owned();
    let stage_dir = upd_dir.join("staged");
    stage_update_archive(&zip_path, &stage_dir, &launcher_name, &manifest.platform_exe_name())?;

    // Spawn a detached helper to replace locked binaries after this launcher exits and relaunch it.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let pid = std::process::id();
        let ps1 = upd_dir.join("apply_update.ps1");
        let root_str = root.display().to_string().replace('\'', "''");
        let stage_str = stage_dir.display().to_string().replace('\'', "''");
        let upd_str = upd_dir.display().to_string().replace('\'', "''");
        let launcher_str = root.join(&launcher_name).display().to_string().replace('\'', "''");
        let script = format!(
            "$ErrorActionPreference = 'SilentlyContinue'\n\
             for ($i = 0; $i -lt 60; $i++) {{\n\
               if (-not (Get-Process -Id {pid} -ErrorAction SilentlyContinue)) {{ break }}\n\
               Start-Sleep -Milliseconds 250\n\
             }}\n\
             $root = '{root_str}'\n\
             $stage = '{stage_str}'\n\
             Get-ChildItem -Path $stage -Recurse -File | ForEach-Object {{\n\
               $rel = $_.FullName.Substring($stage.Length).TrimStart('\\', '/')\n\
               $dst = Join-Path $root $rel\n\
               $dstDir = Split-Path -Parent $dst\n\
               if (-not (Test-Path $dstDir)) {{ New-Item -ItemType Directory -Path $dstDir -Force | Out-Null }}\n\
               Copy-Item -LiteralPath $_.FullName -Destination $dst -Force\n\
             }}\n\
             $legacyPy = Join-Path $root 'python'\n\
             if (Test-Path $legacyPy) {{ Remove-Item -LiteralPath $legacyPy -Recurse -Force }}\n\
             foreach ($sub in @('recomp', 'tools')) {{\n\
               $d = Join-Path $root $sub\n\
               if (Test-Path $d) {{\n\
                 Get-ChildItem -LiteralPath $d -Filter '*.py' -File -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue\n\
                 Get-ChildItem -LiteralPath $d -Filter '__pycache__' -Directory -Recurse -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue\n\
               }}\n\
             }}\n\
             Start-Process -FilePath '{launcher_str}' -WorkingDirectory $root\n\
             Remove-Item -LiteralPath '{upd_str}' -Recurse -Force\n"
        );
        fs::write(&ps1, script.as_bytes())?;
        Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-File",
            ])
            .arg(&ps1)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .context("failed to launch update applier script")?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_ordering_and_alpha_upgrade() {
        assert!(is_newer_version("0.2.0", "0.3.0"));
        assert!(is_newer_version("0.1.6", "v0.3.0"));
        assert!(is_newer_version("Alpha-1g", "0.3.0"));
        assert!(!is_newer_version("0.3.0", "0.3.0"));
        assert!(!is_newer_version("0.3.0", "0.2.9"));
        assert!(is_newer_version("0.3.0", "0.3.0a"));
    }

    #[test]
    fn github_owner_repo_parsing() {
        assert_eq!(
            parse_github_owner_repo("https://github.com/STS78721/dkb-BANANAS"),
            Some(("STS78721".to_owned(), "dkb-BANANAS".to_owned()))
        );
        assert_eq!(
            parse_github_owner_repo("https://github.com/STS78721/ORBIT/"),
            Some(("STS78721".to_owned(), "ORBIT".to_owned()))
        );
    }

    #[test]
    fn user_paths_are_protected() {
        assert!(is_protected_user_path("dkb.ini", "dkb.exe"));
        assert!(is_protected_user_path("profile/save0.dat", "dkb.exe"));
        assert!(is_protected_user_path("exefs/main", "dkb.exe"));
        assert!(is_protected_user_path("romfs_packed/romfs.bin", "dkb.exe"));
        assert!(is_protected_user_path("dkb.exe", "dkb.exe"));
        assert!(!is_protected_user_path("bin/ns2_xlate.exe", "dkb.exe"));
        assert!(!is_protected_user_path("DKBLauncher.exe", "dkb.exe"));
        assert!(!is_protected_user_path("runtime/libdkbrt.a", "dkb.exe"));
    }
}
