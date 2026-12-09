use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const HASH_CHUNK: usize = 4 << 20;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpectedManifest {
    #[serde(rename = "_comment", default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub short_name: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub port_version: Option<String>,
    #[serde(default)]
    pub display_version: Option<String>,
    #[serde(default)]
    pub title_id: Option<String>,
    #[serde(default)]
    pub wraps: Vec<String>,
    pub exefs_sha256: BTreeMap<String, String>,
}

impl ExpectedManifest {
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let text = fs::read_to_string(path)
            .with_context(|| format!("failed to read manifest {}", path.display()))?;
        Self::from_json_str(&text)
            .with_context(|| format!("failed to parse manifest {}", path.display()))
    }

    pub fn from_json_str(json: &str) -> Result<Self> {
        serde_json::from_str(json).context("invalid expected-*.json manifest")
    }

    /// Returns static NSO module names from `exefs_sha256` (all keys except `rtld` and `main.npdm`).
    pub fn static_modules(&self) -> Vec<&str> {
        self.exefs_sha256
            .keys()
            .map(String::as_str)
            .filter(|k| *k != "rtld" && *k != "main.npdm")
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileVerifyStatus {
    Ok,
    Missing,
    Mismatch,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileVerifyEntry {
    pub name: String,
    pub expected_sha256: String,
    pub actual_sha256: Option<String>,
    pub size: Option<u64>,
    pub status: FileVerifyStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExefsVerifyReport {
    pub passed: bool,
    pub total_bytes: u64,
    pub entries: Vec<FileVerifyEntry>,
    pub elapsed_ms: u128,
}

impl ExefsVerifyReport {
    pub fn is_ok(&self) -> bool {
        self.passed
    }

    pub fn failures(&self) -> impl Iterator<Item = &FileVerifyEntry> {
        self.entries
            .iter()
            .filter(|e| e.status != FileVerifyStatus::Ok)
    }
}

fn hash_file(path: &Path) -> Result<(String, u64)> {
    let mut f = File::open(path)
        .with_context(|| format!("failed to open {} for hashing", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; HASH_CHUNK];
    let mut total: u64 = 0;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    Ok((hex::encode(hasher.finalize()), total))
}

/// Verifies every file listed in `manifest.exefs_sha256` inside `exefs_dir` in parallel via rayon.
pub fn verify_exefs(
    exefs_dir: impl AsRef<Path>,
    manifest: &ExpectedManifest,
) -> Result<ExefsVerifyReport> {
    let t0 = Instant::now();
    let exefs_dir = exefs_dir.as_ref();
    if !exefs_dir.is_dir() {
        bail!("ExeFS directory does not exist: {}", exefs_dir.display());
    }

    let items: Vec<(&String, &String)> = manifest.exefs_sha256.iter().collect();

    let entries: Vec<FileVerifyEntry> = items
        .par_iter()
        .map(|(name, expected)| -> Result<FileVerifyEntry> {
            let file_path = exefs_dir.join(name.as_str());
            if !file_path.is_file() {
                return Ok(FileVerifyEntry {
                    name: (*name).clone(),
                    expected_sha256: expected.to_ascii_lowercase(),
                    actual_sha256: None,
                    size: None,
                    status: FileVerifyStatus::Missing,
                });
            }
            let (actual, size) = hash_file(&file_path)?;
            let expected_lower = expected.to_ascii_lowercase();
            let status = if actual == expected_lower {
                FileVerifyStatus::Ok
            } else {
                FileVerifyStatus::Mismatch
            };
            Ok(FileVerifyEntry {
                name: (*name).clone(),
                expected_sha256: expected_lower,
                actual_sha256: Some(actual),
                size: Some(size),
                status,
            })
        })
        .collect::<Result<Vec<_>>>()?;

    let total_bytes: u64 = entries.iter().filter_map(|e| e.size).sum();
    let passed = entries.iter().all(|e| e.status == FileVerifyStatus::Ok);

    Ok(ExefsVerifyReport {
        passed,
        total_bytes,
        entries,
        elapsed_ms: t0.elapsed().as_millis(),
    })
}
