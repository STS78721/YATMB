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

/// Abstraction over a packed (`romfs.bin` + `index.json`) or loose RomFS directory.
pub enum RomfsSource {
    Packed {
        dir: PathBuf,
        image: File,
        manifest: RomfsManifest,
    },
    Loose {
        dir: PathBuf,
        files: Vec<(String, PathBuf, u64)>,
    },
}

impl RomfsSource {
    pub fn open(path: &Path) -> Result<Self> {
        if path.is_file() {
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
