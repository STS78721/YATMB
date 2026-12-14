//! Thread-safe random-access RomFS reader supporting both packed (`index.json` + `romfs.bin`)
//! and loose RomFS directories.

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Deserialize)]
pub struct RomfsManifest {
    pub romfs_size: u64,
    pub files: Vec<RomfsFileEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RomfsFileEntry {
    pub path: String,
    pub offset: u64,
    pub size: u64,
}

/// Lock-free positional read helper (`seek_read` on Windows, `read_at` on Unix).
pub fn read_exact_at(file: &File, mut offset: u64, mut buf: &mut [u8]) -> Result<()> {
    while !buf.is_empty() {
        #[cfg(windows)]
        let n = {
            use std::os::windows::fs::FileExt;
            file.seek_read(buf, offset)
                .with_context(|| format!("seek_read at offset {offset}"))?
        };
        #[cfg(unix)]
        let n = {
            use std::os::unix::fs::FileExt;
            file.read_at(buf, offset)
                .with_context(|| format!("read_at at offset {offset}"))?
        };
        if n == 0 {
            bail!("unexpected EOF at offset {offset} ({} bytes remaining)", buf.len());
        }
        offset += n as u64;
        buf = &mut buf[n..];
    }
    Ok(())
}

/// A read-only slice of bytes backed by a file range (`[base_offset .. base_offset + len)`).
pub struct FileRegion<'a> {
    pub file: &'a File,
    pub base_offset: u64,
    pub len: u64,
}

impl<'a> FileRegion<'a> {
    pub fn read_exact_at(&self, rel_offset: u64, buf: &mut [u8]) -> Result<()> {
        let end = rel_offset
            .checked_add(buf.len() as u64)
            .ok_or_else(|| anyhow::anyhow!("region offset overflow"))?;
        if end > self.len {
            bail!(
                "region read out of bounds: {rel_offset}+{} > {}",
                buf.len(),
                self.len
            );
        }
        read_exact_at(self.file, self.base_offset + rel_offset, buf)
    }

    pub fn read_vec_at(&self, rel_offset: u64, len: usize) -> Result<Vec<u8>> {
        let mut buf = vec![0u8; len];
        self.read_exact_at(rel_offset, &mut buf)?;
        Ok(buf)
    }
}

#[derive(Debug, Clone)]
pub struct DirectNupEntry {
    pub path: String,
    pub offset: u64,
    pub size: u64,
    pub stored_size: u64,
    pub codec: u8,
}

/// Abstraction over a packed (`romfs.bin` + `index.json`), direct-NUP (`TOTKRFS2`), or loose RomFS directory.
pub enum RomfsSource {
    Packed {
        dir: PathBuf,
        image: File,
        manifest: RomfsManifest,
    },
    DirectNup {
        nup_path: PathBuf,
        image: File,
        entries: Vec<DirectNupEntry>,
    },
    Loose {
        dir: PathBuf,
        files: Vec<(String, PathBuf, u64)>,
    },
}

fn try_open_totkrfs1(index_path: &Path, bin_path: &Path) -> Result<Option<RomfsSource>> {
    if !index_path.is_file() || !bin_path.is_file() {
        return Ok(None);
    }
    let bytes = match fs::read(index_path) {
        Ok(b) => b,
        Err(_) => return Ok(None),
    };
    if bytes.len() < 24 || &bytes[0..8] != b"TOTKRFS1" {
        return Ok(None);
    }
    let count = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let str_off = u32::from_le_bytes(bytes[16..20].try_into().unwrap()) as usize;
    let table_end = match count.checked_mul(24).and_then(|n| n.checked_add(24)) {
        Some(end) if end <= str_off && str_off <= bytes.len() => end,
        _ => bail!("invalid TOTKRFS1 index layout in {}", index_path.display()),
    };
    let _ = table_end;
    let mut files = Vec::with_capacity(count);
    for i in 0..count {
        let row = 24 + i * 24;
        let offset = u64::from_le_bytes(bytes[row..row + 8].try_into().unwrap());
        let size = u64::from_le_bytes(bytes[row + 8..row + 16].try_into().unwrap());
        let name_off = u32::from_le_bytes(bytes[row + 16..row + 20].try_into().unwrap()) as usize;
        let name_len = u32::from_le_bytes(bytes[row + 20..row + 24].try_into().unwrap()) as usize;
        let start = str_off.saturating_add(name_off);
        let end = start.saturating_add(name_len);
        if end > bytes.len() {
            bail!("TOTKRFS1 entry {i} name out of bounds in {}", index_path.display());
        }
        let raw_name = &bytes[start..end];
        let trimmed = raw_name
            .strip_suffix(&[0])
            .unwrap_or(raw_name);
        let path = String::from_utf8_lossy(trimmed).trim().to_owned();
        if !path.is_empty() {
            files.push(RomfsFileEntry { path, offset, size });
        }
    }
    let image = File::open(bin_path).with_context(|| format!("open {}", bin_path.display()))?;
    let romfs_size = image.metadata().map(|m| m.len()).unwrap_or(0);
    let dir = index_path
        .parent()
        .unwrap_or(Path::new("."))
        .to_path_buf();
    Ok(Some(RomfsSource::Packed {
        dir,
        image,
        manifest: RomfsManifest { romfs_size, files },
    }))
}

fn try_open_totkrfs2(index_path: &Path) -> Result<Option<RomfsSource>> {
    let bytes = match fs::read(index_path) {
        Ok(b) => b,
        Err(_) => return Ok(None),
    };
    if bytes.len() < 72 || &bytes[0..8] != b"TOTKRFS2" {
        return Ok(None);
    }
    let file_count = u64::from_le_bytes(bytes[8..16].try_into().unwrap()) as usize;
    let strings_offset = u64::from_le_bytes(bytes[16..24].try_into().unwrap()) as usize;
    let nup_path_len = u32::from_le_bytes(bytes[64..68].try_into().unwrap()) as usize;
    if strings_offset != 72 + file_count * 32 || strings_offset + nup_path_len > bytes.len() {
        bail!("invalid TOTKRFS2 index layout in {}", index_path.display());
    }
    if nup_path_len <= 1 {
        bail!("TOTKRFS2 index {} has no embedded .nup path", index_path.display());
    }
    let nup_str = std::str::from_utf8(&bytes[strings_offset..strings_offset + nup_path_len - 1])
        .context("non-UTF8 NUP path in TOTKRFS2 index")?;
    let nup_path = PathBuf::from(nup_str);
    let image = File::open(&nup_path)
        .with_context(|| format!("open direct-NUP target {}", nup_path.display()))?;
    let mut entries = Vec::with_capacity(file_count);
    for i in 0..file_count {
        let row = 72 + i * 32;
        let offset = u64::from_le_bytes(bytes[row..row + 8].try_into().unwrap());
        let size = u64::from_le_bytes(bytes[row + 8..row + 16].try_into().unwrap());
        let stored_size = u64::from_le_bytes(bytes[row + 16..row + 24].try_into().unwrap());
        let name_off = u32::from_le_bytes(bytes[row + 24..row + 28].try_into().unwrap()) as usize;
        let name_len = u16::from_le_bytes(bytes[row + 28..row + 30].try_into().unwrap()) as usize;
        let codec = bytes[row + 30];
        if name_len <= 1 || strings_offset + name_off + name_len > bytes.len() {
            bail!("TOTKRFS2 entry {i} name out of bounds");
        }
        let path = std::str::from_utf8(
            &bytes[strings_offset + name_off..strings_offset + name_off + name_len - 1],
        )
        .context("non-UTF8 path in TOTKRFS2")?
        .to_owned();
        entries.push(DirectNupEntry {
            path,
            offset,
            size,
            stored_size,
            codec,
        });
    }
    Ok(Some(RomfsSource::DirectNup {
        nup_path,
        image,
        entries,
    }))
}

impl RomfsSource {
    pub fn open(path: &Path) -> Result<Self> {
        if path.is_file() {
            if let Some(src) = try_open_totkrfs2(path)? {
                return Ok(src);
            }
            // Single file input (e.g., direct data.zip, .pak, .bfsha, etc.)
            let meta = fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
            let name = path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "input".to_string());
            return Ok(Self::Loose {
                dir: path.parent().unwrap_or(Path::new(".")).to_path_buf(),
                files: vec![(name, path.to_path_buf(), meta.len())],
            });
        }

        let idx_path = path.join("index.json");
        let bin_path = path.join("romfs.bin");
        if idx_path.is_file() && bin_path.is_file() {
            let text = fs::read_to_string(&idx_path)
                .with_context(|| format!("read {}", idx_path.display()))?;
            let manifest: RomfsManifest = serde_json::from_str(&text)
                .with_context(|| format!("parse {}", idx_path.display()))?;
            let image =
                File::open(&bin_path).with_context(|| format!("open {}", bin_path.display()))?;
            return Ok(Self::Packed {
                dir: path.to_path_buf(),
                image,
                manifest,
            });
        }

        // Binary TOTKRFS1 archive (e.g., Switch 2 Upgrade Pack / DLC `aoc-3/aoc-index.bin` + `romfs.bin`)
        for bin_idx in ["aoc-index.bin", "romfs-index.bin"] {
            let p = path.join(bin_idx);
            if p.is_file()
                && bin_path.is_file()
                && let Some(src) = try_open_totkrfs1(&p, &bin_path)?
            {
                return Ok(src);
            }
        }

        let v2_idx = path.join("romfs-index.bin");
        if v2_idx.is_file()
            && let Some(src) = try_open_totkrfs2(&v2_idx)?
        {
            return Ok(src);
        }

        if !path.is_dir() {
            bail!("RomFS path does not exist: {}", path.display());
        }

        let mut files = Vec::new();
        walk_loose(path, path, &mut files)?;
        files.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(Self::Loose {
            dir: path.to_path_buf(),
            files,
        })
    }

    pub fn file_list(&self) -> Vec<(String, u64)> {
        match self {
            Self::Packed { manifest, .. } => manifest
                .files
                .iter()
                .map(|f| (f.path.clone(), f.size))
                .collect(),
            Self::DirectNup { entries, .. } => {
                entries.iter().map(|e| (e.path.clone(), e.size)).collect()
            }
            Self::Loose { files, .. } => files.iter().map(|(p, _, sz)| (p.clone(), *sz)).collect(),
        }
    }

    pub fn find_entry(&self, rel_path: &str) -> Option<(u64, u64, Option<PathBuf>)> {
        match self {
            Self::Packed { manifest, .. } => manifest
                .files
                .iter()
                .find(|f| f.path == rel_path)
                .map(|f| (f.offset, f.size, None)),
            Self::DirectNup { entries, .. } => entries
                .iter()
                .find(|e| e.path == rel_path)
                .map(|e| (e.offset, e.size, None)),
            Self::Loose { files, .. } => files
                .iter()
                .find(|(p, _, _)| p == rel_path)
                .map(|(_, abs, sz)| (0, *sz, Some(abs.clone()))),
        }
    }

    pub fn read_file(&self, rel_path: &str) -> Result<Vec<u8>> {
        match self {
            Self::Packed {
                image, manifest, ..
            } => {
                let ent = manifest
                    .files
                    .iter()
                    .find(|f| f.path == rel_path)
                    .ok_or_else(|| anyhow::anyhow!("RomFS entry not found: {rel_path}"))?;
                let mut buf = vec![0u8; ent.size as usize];
                read_exact_at(image, ent.offset, &mut buf)?;
                Ok(buf)
            }
            Self::DirectNup { image, entries, .. } => {
                let ent = entries
                    .iter()
                    .find(|e| e.path == rel_path)
                    .ok_or_else(|| anyhow::anyhow!("direct-NUP entry not found: {rel_path}"))?;
                let mut raw = vec![0u8; ent.stored_size as usize];
                read_exact_at(image, ent.offset, &mut raw)?;
                if ent.codec == 1 {
                    Ok(zstd::stream::decode_all(&raw[..])
                        .with_context(|| format!("zstd decode direct-NUP entry {rel_path}"))?)
                } else {
                    Ok(raw)
                }
            }
            Self::Loose { files, .. } => {
                let (_, abs, _) = files
                    .iter()
                    .find(|(p, _, _)| p == rel_path)
                    .ok_or_else(|| anyhow::anyhow!("loose RomFS file not found: {rel_path}"))?;
                fs::read(abs).with_context(|| format!("read {}", abs.display()))
            }
        }
    }

    /// Executes `f` with a lock-free `FileRegion` pointing to `rel_path` (zero copy!).
    pub fn with_region<T>(&self, rel_path: &str, f: impl FnOnce(FileRegion<'_>) -> Result<T>) -> Result<T> {
        match self {
            Self::Packed {
                image, manifest, ..
            } => {
                let ent = manifest
                    .files
                    .iter()
                    .find(|e| e.path == rel_path)
                    .ok_or_else(|| anyhow::anyhow!("RomFS entry not found: {rel_path}"))?;
                f(FileRegion {
                    file: image,
                    base_offset: ent.offset,
                    len: ent.size,
                })
            }
            Self::DirectNup { image, entries, .. } => {
                let ent = entries
                    .iter()
                    .find(|e| e.path == rel_path)
                    .ok_or_else(|| anyhow::anyhow!("direct-NUP entry not found: {rel_path}"))?;
                if ent.codec != 0 {
                    bail!("with_region requires uncompressed RAW entry (got zstd for {rel_path})");
                }
                f(FileRegion {
                    file: image,
                    base_offset: ent.offset,
                    len: ent.size,
                })
            }
            Self::Loose { files, .. } => {
                let (_, abs, sz) = files
                    .iter()
                    .find(|(p, _, _)| p == rel_path)
                    .ok_or_else(|| anyhow::anyhow!("loose RomFS file not found: {rel_path}"))?;
                let file = File::open(abs).with_context(|| format!("open {}", abs.display()))?;
                f(FileRegion {
                    file: &file,
                    base_offset: 0,
                    len: *sz,
                })
            }
        }
    }
}

fn walk_loose(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf, u64)>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("read_dir {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        let ft = entry.file_type()?;
        if ft.is_dir() {
            walk_loose(root, &path, out)?;
        } else if ft.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let sz = entry.metadata()?.len();
            out.push((rel, path, sz));
        }
    }
    Ok(())
}
