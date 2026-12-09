//! Guest address layout of loaded modules, byte-exact parity with `recomp/layout.py`.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::nso::Nso;

pub const FIRST_BASE: u64 = 0x70_0000_0000;
pub const ALIGN: u64 = 0x20_0000;
pub const ADDRESS_LIMIT: u64 = 1u64 << 39;

pub const ORDER: [&str; 12] = [
    "main", "subsdk0", "subsdk1", "subsdk2", "subsdk3", "subsdk4", "subsdk5", "subsdk6", "subsdk7",
    "subsdk8", "subsdk9", "sdk",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleLayout {
    pub name: String,
    pub base: u64,
    pub size: u64,
}

#[inline]
pub const fn align_up(v: u64, a: u64) -> u64 {
    (v + a - 1) & !(a - 1)
}

/// Compute `[(name, base, size)]` for the modules present in `exefs`, in Horizon load order.
pub fn layout(exefs: &Path) -> Result<Vec<ModuleLayout>> {
    let mut out = Vec::new();
    let mut base = FIRST_BASE;
    for name in ORDER {
        let path = exefs.join(name);
        if !path.exists() {
            continue;
        }
        let size = Nso::image_size(&path)?;
        out.push(ModuleLayout {
            name: name.to_string(),
            base,
            size,
        });
        base = align_up(base + size, ALIGN);
    }
    if base > ADDRESS_LIMIT {
        bail!("modules end at {base:#x}, above 2^39");
    }
    Ok(out)
}

#[derive(Serialize, Deserialize)]
struct LayoutJsonEntry {
    name: String,
    base: String,
    size: String,
}

/// Format `layout.json` matching Python's `json.dumps(..., indent=1) + '\n'`.
pub fn format_layout_json(mods: &[ModuleLayout]) -> String {
    let mut out = String::from("[\n");
    for (idx, m) in mods.iter().enumerate() {
        out.push_str(" {\n");
        out.push_str(&format!("  \"name\": \"{}\",\n", m.name));
        out.push_str(&format!("  \"base\": \"{:#x}\",\n", m.base));
        out.push_str(&format!("  \"size\": \"{:#x}\"\n", m.size));
        if idx + 1 < mods.len() {
            out.push_str(" },\n");
        } else {
            out.push_str(" }\n");
        }
    }
    out.push_str("]\n");
    out
}

/// Format `layout.h` byte-exact with `recomp/layout.py`.
pub fn format_layout_h(mods: &[ModuleLayout]) -> String {
    let mut lines: Vec<String> = vec![
        "// Module layout chosen by recomp/layout.py. Generated; do not edit.".to_string(),
        "#pragma once".to_string(),
        String::new(),
    ];
    for m in mods {
        let up = m.name.to_uppercase();
        lines.push(format!("#define MOD_{up}_BASE {:#x}ull", m.base));
        lines.push(format!("#define MOD_{up}_SIZE {:#x}ull", m.size));
    }
    lines.push(String::new());
    lines.push(format!("#define MOD_COUNT {}", mods.len()));
    let list = mods
        .iter()
        .map(|m| format!("X({}, {})", m.name, m.name.to_uppercase()))
        .collect::<Vec<_>>()
        .join(" ");
    lines.push(format!("#define MOD_LIST(X) {list}"));
    lines.push(String::new());
    lines.join("\n")
}

/// Write `layout.json` and `layout.h` into `outdir` (only rewriting if changed).
pub fn write(mods: &[ModuleLayout], outdir: &Path) -> Result<()> {
    fs::create_dir_all(outdir).with_context(|| format!("create {}", outdir.display()))?;
    crate::emit::write_if_changed(&outdir.join("layout.json"), &format_layout_json(mods))?;
    crate::emit::write_if_changed(&outdir.join("layout.h"), &format_layout_h(mods))?;
    Ok(())
}

/// Read `layout.json` back into `Vec<ModuleLayout>`.
pub fn read(outdir: &Path) -> Result<Vec<ModuleLayout>> {
    let p = outdir.join("layout.json");
    let raw = fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?;
    let entries: Vec<LayoutJsonEntry> =
        serde_json::from_str(&raw).with_context(|| format!("parse {}", p.display()))?;
    let mut out = Vec::with_capacity(entries.len());
    for e in entries {
        let base = u64::from_str_radix(e.base.trim_start_matches("0x"), 16)
            .with_context(|| format!("invalid hex base {}", e.base))?;
        let size = u64::from_str_radix(e.size.trim_start_matches("0x"), 16)
            .with_context(|| format!("invalid hex size {}", e.size))?;
        out.push(ModuleLayout {
            name: e.name,
            base,
            size,
        });
    }
    Ok(out)
}
