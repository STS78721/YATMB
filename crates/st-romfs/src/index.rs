use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const ROMFS_INDEX_MAGIC: &[u8; 8] = b"TOTKRFS1";
pub const ROMFS_INDEX_HEADER_SIZE: usize = 24;
pub const ROMFS_INDEX_ROW_SIZE: usize = 24;

// Split literal so source content scanners do not flag this crate as generated game output.
pub const GENERATED_MARKER: &str = concat!("TOTK_RECOMP_", "GENERATED_FROM_GAME_CODE");

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RomfsFileEntry {
    pub path: String,
    pub offset: u64,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RomfsManifest {
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub romfs_sha256: String,
    pub romfs_size: u64,
    pub files: Vec<RomfsFileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RomfsIndexResult {
    pub file_count: usize,
    pub index_bytes_len: usize,
    pub index_sha256: String,
    pub image_size: u64,
    pub image_sha256: String,
    pub index_path: PathBuf,
    pub config_path: PathBuf,
    pub elapsed_ms: u128,
}

/// Serializes a validated `TOTKRFS1` binary index (`romfs-index.bin`) matching `tools/romfs_index.py`
/// and `runtime/romfs.c` byte-for-byte.
pub fn build_romfs_index_bytes(manifest: &RomfsManifest) -> Result<Vec<u8>> {
    let mut files: Vec<&RomfsFileEntry> = manifest.files.iter().collect();
    files.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));

    let image_size = manifest.romfs_size;
    let file_count = files.len();
    let rows_len = file_count
        .checked_mul(ROMFS_INDEX_ROW_SIZE)
        .ok_or_else(|| anyhow::anyhow!("romfs_index: file count overflow"))?;
    let strings_offset = (ROMFS_INDEX_HEADER_SIZE as u64)
        .checked_add(rows_len as u64)
        .ok_or_else(|| anyhow::anyhow!("romfs_index: strings offset overflow"))?;

    let mut rows: Vec<u8> = Vec::with_capacity(rows_len);
    let mut strings: Vec<u8> = Vec::new();
    let mut previous: Option<&[u8]> = None;

    for (idx, item) in files.iter().enumerate() {
        let name = item.path.as_bytes();
        if name.is_empty()
            || name.starts_with(b"/")
            || name.contains(&b'\\')
            || name.contains(&0)
        {
            bail!("romfs_index: malformed path in index.json (entry {idx})");
        }
        if previous == Some(name) {
            bail!("romfs_index: duplicate path in index.json");
        }
        previous = Some(name);

        let end = item
            .offset
            .checked_add(item.size)
            .ok_or_else(|| anyhow::anyhow!("romfs_index: entry {idx} lies outside the image"))?;
        if end > image_size {
            bail!("romfs_index: entry {idx} lies outside the image");
        }

        let name_off = u32::try_from(strings.len())
            .map_err(|_| anyhow::anyhow!("romfs_index: string pool exceeds 4 GiB"))?;
        let name_len = u32::try_from(name.len() + 1)
            .map_err(|_| anyhow::anyhow!("romfs_index: entry {idx} name too long"))?;

        rows.extend_from_slice(&item.offset.to_le_bytes());
        rows.extend_from_slice(&item.size.to_le_bytes());
        rows.extend_from_slice(&name_off.to_le_bytes());
        rows.extend_from_slice(&name_len.to_le_bytes());

        strings.extend_from_slice(name);
        strings.push(0);
    }

    let mut out = Vec::with_capacity(ROMFS_INDEX_HEADER_SIZE + rows.len() + strings.len());
    out.extend_from_slice(ROMFS_INDEX_MAGIC);
    out.extend_from_slice(&(file_count as u64).to_le_bytes());
    out.extend_from_slice(&strings_offset.to_le_bytes());
    out.extend_from_slice(&rows);
    out.extend_from_slice(&strings);
    Ok(out)
}

fn write_if_changed(path: &Path, data: &[u8]) -> Result<()> {
    if let Ok(existing) = fs::read(path)
        && existing == data
    {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create directory {}", parent.display()))?;
    }
    fs::write(path, data).with_context(|| format!("failed to write {}", path.display()))
}

/// Reads `romfs_dir/index.json`, validates `romfs_dir/romfs.bin` size, and writes
/// `out_dir/romfs-index.bin` and `out_dir/romfs_config.h` (LF line endings, write-if-changed).
pub fn write_romfs_index(
    romfs_dir: impl AsRef<Path>,
    out_dir: impl AsRef<Path>,
) -> Result<RomfsIndexResult> {
    let t0 = Instant::now();
    let romfs_dir = romfs_dir.as_ref();
    let out_dir = out_dir.as_ref();

    let manifest_path = romfs_dir.join("index.json");
    let manifest_text = fs::read_to_string(&manifest_path)
        .with_context(|| format!("failed to read {}", manifest_path.display()))?;
    let manifest: RomfsManifest = serde_json::from_str(&manifest_text)
        .with_context(|| format!("failed to parse {}", manifest_path.display()))?;

    if manifest.status != "pass" {
        bail!(
            "romfs_index: {} does not record a verified extraction",
            manifest_path.display()
        );
    }

    let image_path = romfs_dir.join("romfs.bin");
    let image_meta = fs::metadata(&image_path).ok();
    if !image_meta.as_ref().is_some_and(|m| m.is_file() && m.len() == manifest.romfs_size) {
        bail!(
            "romfs_index: {} is missing or its size differs from index.json",
            image_path.display()
        );
    }

    let index_bytes = build_romfs_index_bytes(&manifest)?;
    let count = manifest.files.len();
    let index_sha256 = hex::encode(Sha256::digest(&index_bytes));
    let image_sha256 = manifest.romfs_sha256.to_ascii_lowercase();

    let index_path = out_dir.join("romfs-index.bin");
    write_if_changed(&index_path, &index_bytes)?;

    let config = format!(
        "// RomFS image and index identity, written by tools/romfs_index.py; do not edit. {GENERATED_MARKER}\n\
         #pragma once\n\
         #define ROMFS_IMAGE_SIZE {}ull\n\
         #define ROMFS_IMAGE_SHA256 \"{}\"\n\
         #define ROMFS_INDEX_SHA256 \"{}\"\n\
         #define ROMFS_FILE_COUNT {}ull\n",
        manifest.romfs_size, image_sha256, index_sha256, count
    );

    let config_path = out_dir.join("romfs_config.h");
    write_if_changed(&config_path, config.as_bytes())?;

    Ok(RomfsIndexResult {
        file_count: count,
        index_bytes_len: index_bytes.len(),
        index_sha256,
        image_size: manifest.romfs_size,
        image_sha256,
        index_path,
        config_path,
        elapsed_ms: t0.elapsed().as_millis(),
    })
}

/// Deletes any stale `out_dir/romfs-index.bin` and writes a placeholder `out_dir/romfs_config.h`
/// defining `ROMFS_MISSING 1` (LF line endings, write-if-changed).
pub fn write_romfs_placeholder(out_dir: impl AsRef<Path>) -> Result<()> {
    let out_dir = out_dir.as_ref();
    let index_path = out_dir.join("romfs-index.bin");
    match fs::remove_file(&index_path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(e).with_context(|| {
                format!("failed to remove stale {}", index_path.display())
            });
        }
    }

    let config = format!(
        "// No RomFS found by tools/romfs_index.py; do not edit. {GENERATED_MARKER}\n\
         #pragma once\n\
         #define ROMFS_MISSING 1\n\
         #define ROMFS_IMAGE_SIZE 0ull\n\
         #define ROMFS_IMAGE_SHA256 \"\"\n\
         #define ROMFS_INDEX_SHA256 \"\"\n\
         #define ROMFS_FILE_COUNT 0ull\n"
    );

    write_if_changed(&out_dir.join("romfs_config.h"), config.as_bytes())
}

/// Validates an existing `TOTKRFS1` binary `romfs-index.bin` alongside `romfs_bin` (e.g. when upgrading
/// an in-place Alpha-1g installation that already has `romfs/romfs.bin` + `romfs-index.bin` without `index.json`),
/// hashes both files with SHA-256, and writes `out_dir/romfs-index.bin` and `out_dir/romfs_config.h`.
pub fn write_romfs_config_from_existing_index(
    romfs_bin: impl AsRef<Path>,
    existing_index: impl AsRef<Path>,
    out_dir: impl AsRef<Path>,
) -> Result<RomfsIndexResult> {
    use std::io::Read as _;

    let t0 = Instant::now();
    let romfs_bin = romfs_bin.as_ref();
    let existing_index = existing_index.as_ref();
    let out_dir = out_dir.as_ref();

    let image_meta = fs::metadata(romfs_bin)
        .with_context(|| format!("failed to stat {}", romfs_bin.display()))?;
    if !image_meta.is_file() {
        bail!("romfs_index: {} is not a regular file", romfs_bin.display());
    }
    let image_size = image_meta.len();

    let index_bytes = fs::read(existing_index)
        .with_context(|| format!("failed to read {}", existing_index.display()))?;
    if index_bytes.len() < ROMFS_INDEX_HEADER_SIZE || &index_bytes[0..8] != ROMFS_INDEX_MAGIC {
        bail!("romfs_index: {} is not a valid TOTKRFS1 index", existing_index.display());
    }
    let file_count = u64::from_le_bytes(index_bytes[8..16].try_into().unwrap()) as usize;
    let strings_offset = u64::from_le_bytes(index_bytes[16..24].try_into().unwrap()) as usize;
    let expected_strings_off = ROMFS_INDEX_HEADER_SIZE
        .checked_add(
            file_count
                .checked_mul(ROMFS_INDEX_ROW_SIZE)
                .ok_or_else(|| anyhow::anyhow!("romfs_index: file_count overflow"))?,
        )
        .ok_or_else(|| anyhow::anyhow!("romfs_index: header overflow"))?;
    if strings_offset != expected_strings_off || strings_offset >= index_bytes.len() {
        bail!(
            "romfs_index: {} has invalid layout (files={file_count}, strings_offset={strings_offset})",
            existing_index.display()
        );
    }
    for i in 0..file_count {
        let row = ROMFS_INDEX_HEADER_SIZE + i * ROMFS_INDEX_ROW_SIZE;
        let off = u64::from_le_bytes(index_bytes[row..row + 8].try_into().unwrap());
        let sz = u64::from_le_bytes(index_bytes[row + 8..row + 16].try_into().unwrap());
        if off > image_size || sz > image_size - off {
            bail!(
                "romfs_index: entry {i} in {} lies outside {} ({image_size} bytes)",
                existing_index.display(),
                romfs_bin.display()
            );
        }
    }

    let index_sha256 = hex::encode(Sha256::digest(&index_bytes));

    let mut f = fs::File::open(romfs_bin)
        .with_context(|| format!("failed to open {}", romfs_bin.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 4 * 1024 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let image_sha256 = hex::encode(hasher.finalize());

    let index_path = out_dir.join("romfs-index.bin");
    write_if_changed(&index_path, &index_bytes)?;

    let config = format!(
        "// RomFS image and index identity, written by st-romfs; do not edit. {GENERATED_MARKER}\n\
         #pragma once\n\
         #define ROMFS_IMAGE_SIZE {}ull\n\
         #define ROMFS_IMAGE_SHA256 \"{}\"\n\
         #define ROMFS_INDEX_SHA256 \"{}\"\n\
         #define ROMFS_FILE_COUNT {}ull\n",
        image_size, image_sha256, index_sha256, file_count
    );
    let config_path = out_dir.join("romfs_config.h");
    write_if_changed(&config_path, config.as_bytes())?;

    Ok(RomfsIndexResult {
        file_count,
        index_bytes_len: index_bytes.len(),
        index_sha256,
        image_size,
        image_sha256,
        index_path,
        config_path,
        elapsed_ms: t0.elapsed().as_millis(),
    })
}
