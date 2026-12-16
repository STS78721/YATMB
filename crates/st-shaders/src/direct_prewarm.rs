//! Direct in-process Rayon shader prewarmer writing Zstd-compressed `TKSPACK2` packs.
//!
//! Compiles lowered Maxwell shaders directly via `st_sm86_spirv::compile_shader()` across all CPU
//! cores in memory—eliminating `ns2_xlate.exe` child processes, JSON IPC, and hundreds of
//! thousands of loose NTFS files—while matching `runtime/gfx_shader.c` cache keys, use masks,
//! `.in` records, and `shader-prepared.bin` (`TOTKSPRP`) 100% byte-for-byte.

use crate::formats::totksprg::{
    CONTROL_SIZE, GFX_GEOMETRY_PASSTHROUGH_VERSION, GFX_GEOMETRY_VERSION, GfxShaderAnswers,
    GfxStage, NVN_GEOMETRY_CONTROL_OFFSET, PreparedRecord, ProgramRecord, SeedAnswerRecord,
    write_prepared_file,
};
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use st_sm86_spirv::compile_shader;
use st_sm86_spirv::protocol::{AttrType, JobConfig, Nvn2C0, Stage};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

pub const SHADER_PACK_MAGIC_V2: &[u8; 8] = b"TKSPACK2";
const CODE_SKIP: usize = 0x30;
const NVN2_C0_LAYOUT: usize = 0x860;
const KEY_VERSION: u32 = 5;
const IN_VERSION: u32 = 1;
const GS_IN_VERSION: u32 = 2;
const USE_MAGIC: u32 = 0x4d55_4b54; // "TKUM"
const USE_VERSION: u32 = 2;
const IN_MAGIC: u32 = 0x4953_4b54; // "TKSI"
const LEGACY_ANS_SIZE: u32 = 152;
const GS_ANS_PACKED: u32 = 148;
const ZSTD_MIN_BYTES: usize = 128;
const ZSTD_LEVEL: i32 = 1;
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];

const PACK_SPV: u32 = 1;
const PACK_RES: u32 = 2;
const PACK_USE: u32 = 3;
const PACK_IN: u32 = 4;

const TEX_NAMES: &[&str] = &[
    "",
    "1d",
    "1darray",
    "buffer",
    "2d",
    "2darray",
    "2dms",
    "2dmsarray",
    "3d",
    "cube",
    "cubearray",
];

const FMT_NAMES: &[&str] = &[
    "",
    "R8Unorm",
    "R8Snorm",
    "R8Uint",
    "R8Sint",
    "R16Float",
    "R16Unorm",
    "R16Snorm",
    "R16Uint",
    "R16Sint",
    "R32Float",
    "R32Uint",
    "R32Sint",
    "R8G8Unorm",
    "R8G8Snorm",
    "R8G8Uint",
    "R8G8Sint",
    "R16G16Float",
    "R16G16Unorm",
    "R16G16Snorm",
    "R16G16Uint",
    "R16G16Sint",
    "R32G32Float",
    "R32G32Uint",
    "R32G32Sint",
    "R8G8B8A8Unorm",
    "R8G8B8A8Snorm",
    "R8G8B8A8Uint",
    "R8G8B8A8Sint",
    "R16G16B16A16Float",
    "R16G16B16A16Unorm",
    "R16G16B16A16Snorm",
    "R16G16B16A16Uint",
    "R16G16B16A16Sint",
    "R32G32B32A32Float",
    "R32G32B32A32Uint",
    "R32G32B32A32Sint",
    "R10G10B10A2Unorm",
    "R10G10B10A2Uint",
    "R11G11B10Float",
];

const GEOM_NAMES: &[&str] = &[
    "",
    "points",
    "lines",
    "lines_adjacency",
    "triangles",
    "triangles_adjacency",
];

thread_local! {
    static ZSTD_COMP: RefCell<zstd::bulk::Compressor<'static>> =
        RefCell::new(zstd::bulk::Compressor::new(ZSTD_LEVEL).expect("init zstd compressor"));
}

/// Host capability + translator identity JSON emitted by `<game>.exe --print-shader-host`.
#[derive(Debug, Clone, Deserialize)]
pub struct ShaderHostInfo {
    pub xlate_id: String,
    pub f64: i32,
    pub sbuf: u32,
    pub sg: [u32; 3],
    pub gs_sg: u32,
    pub gather: u32,
    pub key_version: u32,
    pub in_version: u32,
    pub use_version: u32,
}

#[derive(Debug, Clone)]
pub struct ResolvedHost {
    pub xlate_id: [u8; 32],
    pub f64: bool,
    pub sbuf: u32,
    pub sg: [u32; 3],
    pub gs_sg: u32,
    pub gather: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UseMask {
    pub slots: u32,
    pub attrs: u32,
    pub fouts: u32,
}

/// Summary returned by [`run_direct_prewarm`].
#[derive(Debug, Clone)]
pub struct DirectPrewarmOutcome {
    pub prepared_variants: usize,
    pub compiled_new: usize,
    pub reused_cached: usize,
    pub failed: usize,
    pub pack_entries: usize,
    pub pack_bytes: u64,
    pub raw_payload_bytes: u64,
    pub elapsed_ms: u64,
}

/// Queries `<exe> --print-shader-host` to obtain the exact Vulkan device host options and
/// translator identity hash (`xlate_id` with `TKHO` / `TKHG` mixed in). Returns `Ok(None)` if
/// the executable does not support `--print-shader-host` or reports an incompatible schema.
pub fn query_shader_host(exe: &Path, build_dir: &Path) -> Result<Option<ResolvedHost>> {
    let out = Command::new(exe)
        .arg("--print-shader-host")
        .current_dir(build_dir)
        .env("TOTK_UPSCALER", "off")
        .env("NS2_UPSCALER", "off")
        .env("TOTK_FG_MODE", "off")
        .env("NS2_FG_MODE", "off")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .with_context(|| format!("run {} --print-shader-host", exe.display()))?;
    if !out.status.success() {
        return Ok(None);
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let Some(line) = stdout.lines().rev().find(|l| l.trim_start().starts_with('{')) else {
        return Ok(None);
    };
    let Ok(info) = serde_json::from_str::<ShaderHostInfo>(line.trim()) else {
        return Ok(None);
    };
    if info.key_version != KEY_VERSION
        || info.in_version != IN_VERSION
        || info.use_version != USE_VERSION
    {
        return Ok(None);
    }
    let Ok(id_bytes) = hex::decode(info.xlate_id.trim()) else {
        return Ok(None);
    };
    if id_bytes.len() != 32 {
        return Ok(None);
    }
    let mut xlate_id = [0u8; 32];
    xlate_id.copy_from_slice(&id_bytes);
    Ok(Some(ResolvedHost {
        xlate_id,
        f64: info.f64 != 0,
        sbuf: info.sbuf,
        sg: info.sg,
        gs_sg: if info.gs_sg != 0 { info.gs_sg } else { 32 },
        gather: info.gather,
    }))
}

/// Compresses a payload with Zstd level 1 if `kind != PACK_USE`, `data.len() >= ZSTD_MIN_BYTES`,
/// and the compressed output is strictly smaller than the raw payload.
pub fn maybe_compress_pack_payload(kind: u32, data: Vec<u8>) -> Vec<u8> {
    if kind == PACK_USE || data.len() < ZSTD_MIN_BYTES {
        return data;
    }
    if data.len() >= 4 && data[0..4] == ZSTD_MAGIC {
        return data;
    }
    ZSTD_COMP.with(|cell| {
        let mut comp = cell.borrow_mut();
        match comp.compress(&data) {
            Ok(c) if !c.is_empty() && c.len() < data.len() => c,
            _ => data,
        }
    })
}

fn nvn2_shared(control: &[u8; CONTROL_SIZE]) -> u32 {
    if &control[NVN2_C0_LAYOUT..NVN2_C0_LAYOUT + 4] == b"DKC1" {
        u32::from_le_bytes(control[NVN2_C0_LAYOUT + 8..NVN2_C0_LAYOUT + 12].try_into().unwrap())
    } else {
        0
    }
}

/// Computes `use_name = sha256("TKSU" || xlate_id || code_hash)` matching `gfx_shader.c:use_name`.
pub fn compute_use_name(xlate_id: &[u8; 32], code_hash: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"TKSU");
    h.update(xlate_id);
    h.update(code_hash);
    h.finalize().into()
}

/// Serializes the 20-byte raw `.use` payload matching `gfx_shader.c:use_store`.
pub fn encode_use_mask(m: UseMask) -> [u8; 20] {
    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&USE_MAGIC.to_le_bytes());
    out[4..8].copy_from_slice(&USE_VERSION.to_le_bytes());
    out[8..12].copy_from_slice(&m.slots.to_le_bytes());
    out[12..16].copy_from_slice(&m.attrs.to_le_bytes());
    out[16..20].copy_from_slice(&m.fouts.to_le_bytes());
    out
}

/// Decodes a 20-byte `.use` payload.
pub fn decode_use_mask(raw: &[u8]) -> Option<UseMask> {
    if raw.len() != 20 {
        return None;
    }
    let magic = u32::from_le_bytes(raw[0..4].try_into().unwrap());
    let ver = u32::from_le_bytes(raw[4..8].try_into().unwrap());
    if magic != USE_MAGIC || ver != USE_VERSION {
        return None;
    }
    Some(UseMask {
        slots: u32::from_le_bytes(raw[8..12].try_into().unwrap()),
        attrs: u32::from_le_bytes(raw[12..16].try_into().unwrap()),
        fouts: u32::from_le_bytes(raw[16..20].try_into().unwrap()),
    })
}

/// Masks answers outside `m` matching `gfx_shader.c:mask_answers` (note: zeroes `depth_minus_w`).
pub fn mask_answers(a: &GfxShaderAnswers, m: UseMask) -> GfxShaderAnswers {
    let mut o = GfxShaderAnswers::default();
    for i in 0..32 {
        if ((m.slots >> i) & 1) != 0 {
            o.tex_type[i] = a.tex_type[i];
            o.img_type[i] = a.img_type[i];
            o.img_format[i] = a.img_format[i];
        }
        if ((m.attrs >> i) & 1) != 0 {
            o.attr_type[i] = a.attr_type[i];
        }
    }
    for i in 0..8 {
        if ((m.fouts >> i) & 1) != 0 {
            o.frag_out_type[i] = a.frag_out_type[i];
        }
    }
    o.local = a.local;
    o.shared_bytes = a.shared_bytes;
    o
}

/// Computes `(iid, key)` matching `gfx_shader.c:build_key` & `key_of_input`.
pub fn compute_iid_and_key(
    xlate_id: &[u8; 32],
    code_hash: &[u8; 32],
    a: &GfxShaderAnswers,
    m: UseMask,
) -> ([u8; 32], [u8; 32]) {
    let masked = mask_answers(a, m);
    let packed = masked.pack_v1();
    let mut h_in = Sha256::new();
    h_in.update(b"TKSI");
    h_in.update(IN_VERSION.to_le_bytes());
    h_in.update(code_hash);
    h_in.update(packed);
    let iid: [u8; 32] = h_in.finalize().into();

    let mut h_key = Sha256::new();
    h_key.update(b"TKSK");
    h_key.update(KEY_VERSION.to_le_bytes());
    h_key.update(xlate_id);
    h_key.update(iid);
    let key: [u8; 32] = h_key.finalize().into();
    (iid, key)
}

/// Encodes `<iid>.in` bytes matching `gfx_shader.c:in_store`.
pub fn encode_in_record(
    stage: GfxStage,
    control: &[u8; CONTROL_SIZE],
    code: &[u8],
    c1: &[u8],
    a: &GfxShaderAnswers,
) -> Vec<u8> {
    let gs = stage == GfxStage::Gs;
    let ver = if gs { GS_IN_VERSION } else { IN_VERSION };
    let ans_sz = if gs { GS_ANS_PACKED } else { LEGACY_ANS_SIZE };
    let total = 24 + (ans_sz as usize) + CONTROL_SIZE + code.len() + c1.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&IN_MAGIC.to_le_bytes());
    out.extend_from_slice(&ver.to_le_bytes());
    out.extend_from_slice(&(stage as u32).to_le_bytes());
    out.extend_from_slice(&(code.len() as u32).to_le_bytes());
    out.extend_from_slice(&(c1.len() as u32).to_le_bytes());
    out.extend_from_slice(&ans_sz.to_le_bytes());
    if gs {
        out.extend_from_slice(&a.pack_v2());
    } else {
        let p = a.pack_v1();
        let mut legacy = [0u8; LEGACY_ANS_SIZE as usize];
        legacy[0..142].copy_from_slice(&p[0..142]);
        legacy[144..148].copy_from_slice(&p[142..146]);
        legacy[148] = p[146];
        out.extend_from_slice(&legacy);
    }
    out.extend_from_slice(control);
    out.extend_from_slice(code);
    out.extend_from_slice(c1);
    out
}

/// Scans SPIR-V interface variables for Input / Output Location masks, matching
/// `runtime/gfx_shader.c:reflect_spirv` (including array spans and GS outer array unwrapping).
pub fn reflect_spirv_io_masks(spv: &[u8], stage: GfxStage) -> (u32, u32) {
    if spv.len() < 20 || (spv.len() % 4) != 0 {
        return (0, 0);
    }
    let n = spv.len() / 4;
    let word = |i: usize| -> u32 {
        u32::from_le_bytes(spv[i * 4..i * 4 + 4].try_into().unwrap())
    };
    let bound = (word(3) as usize).min(1usize << 20);
    if bound == 0 {
        return (0, 0);
    }

    let mut loc = vec![0i32; bound];
    let mut ttype = vec![0u8; bound]; // 0=float, 1=sint, 2=uint
    let mut tcomps = vec![0u8; bound];
    let mut width = vec![0u8; bound];
    let mut span = vec![0u8; bound];
    let mut length = vec![0u8; bound];
    let mut array_element_span = vec![0u8; bound];
    let mut pointee = vec![0u32; bound];

    let mut in_mask = 0u32;
    let mut out_mask = 0u32;

    let mut i = 5usize;
    while i < n {
        let head = word(i);
        let op = head & 0xffff;
        let len = (head >> 16) as usize;
        if len == 0 || i + len > n {
            break;
        }
        let id = if len > 1 { word(i + 1) as usize } else { 0 };
        match op {
            71 if len >= 4 && id < bound => {
                // OpDecorate
                if word(i + 2) == 30 {
                    // Location
                    let l = word(i + 3);
                    loc[id] = if l < 32 { (l as i32) + 1 } else { 0 };
                }
            }
            21 if len >= 4 && id < bound => {
                // OpTypeInt
                let w = word(i + 2);
                let signed = word(i + 3);
                ttype[id] = if signed != 0 { 1 } else { 2 };
                tcomps[id] = 1;
                width[id] = if w <= 255 { w as u8 } else { 0 };
                span[id] = 1;
            }
            22 if len >= 3 && id < bound => {
                // OpTypeFloat
                let w = word(i + 2);
                ttype[id] = 0;
                tcomps[id] = 1;
                width[id] = if w <= 255 { w as u8 } else { 0 };
                span[id] = 1;
            }
            23 if len >= 4 && id < bound => {
                // OpTypeVector
                let elem = word(i + 2) as usize;
                let comps = word(i + 3);
                if elem < bound {
                    ttype[id] = ttype[elem];
                    tcomps[id] = comps as u8;
                    width[id] = width[elem];
                    span[id] = if span[elem] != 0 && (2..=4).contains(&comps) {
                        1
                    } else {
                        0
                    };
                }
            }
            43 if len >= 4 => {
                // OpConstant
                let ty = word(i + 1) as usize;
                let res = word(i + 2) as usize;
                let value = word(i + 3);
                if ty < bound && res < bound && ttype[ty] != 0 && tcomps[ty] == 1 {
                    let ok32 = width[ty] == 32
                        && len == 4
                        && value != 0
                        && (ttype[ty] == 2 || (value >> 31) == 0);
                    let ok64 = width[ty] == 64
                        && len == 5
                        && (value != 0 || word(i + 4) != 0)
                        && (ttype[ty] == 2 || (word(i + 4) >> 31) == 0);
                    if ok32 || ok64 {
                        let hi = if width[ty] == 64 { word(i + 4) } else { 0 };
                        length[res] = if hi != 0 || value > 32 {
                            32
                        } else {
                            value as u8
                        };
                    }
                }
            }
            28 if len >= 4 && id < bound => {
                // OpTypeArray
                let elem = word(i + 2) as usize;
                let len_id = word(i + 3) as usize;
                if elem < bound {
                    ttype[id] = ttype[elem];
                    tcomps[id] = tcomps[elem];
                    width[id] = width[elem];
                    if width[id] == 32 && len_id < bound {
                        array_element_span[id] = span[elem];
                        let slots = (span[elem] as u32) * (length[len_id] as u32);
                        span[id] = slots.min(32) as u8;
                    }
                }
            }
            32 if len >= 4 && id < bound => {
                // OpTypePointer
                pointee[id] = word(i + 3);
            }
            59 if len >= 4 => {
                // OpVariable
                let ty = word(i + 1) as usize;
                let var = word(i + 2) as usize;
                let sc = word(i + 3);
                if (sc == 1 || sc == 3)
                    && var < bound
                    && ty < bound
                    && loc[var] > 0
                    && loc[var] <= 32
                {
                    let l = (loc[var] - 1) as u32;
                    let t = {
                        let p = pointee[ty] as usize;
                        if p < bound { p } else { 0 }
                    };
                    let mut slots = span[t] as u32;
                    if sc == 1 && stage == GfxStage::Gs && slots != 0 && array_element_span[t] != 0 {
                        slots = array_element_span[t] as u32;
                    }
                    for j in 0..slots {
                        if l + j < 32 {
                            if sc == 1 {
                                in_mask |= 1u32 << (l + j);
                            } else {
                                out_mask |= 1u32 << (l + j);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        i += len;
    }
    (in_mask, out_mask)
}

fn build_job_config(
    prog: &ProgramRecord,
    ans: &GfxShaderAnswers,
    host: &ResolvedHost,
    code_slice: &[u8],
    c1_slice: &[u8],
) -> Result<JobConfig> {
    let stage = prog.stage;
    let control = &prog.control;

    if stage == GfxStage::Gs {
        // Build the exact JSON contract so JobConfig::parse validates GS SPH & passthrough rules identically.
        let mut obj = Map::new();
        obj.insert("key".into(), Value::String(String::new()));
        obj.insert("stage".into(), Value::String("gs".into()));
        obj.insert("c1".into(), Value::String(hex::encode(c1_slice)));
        let is_pass =
            &control[NVN_GEOMETRY_CONTROL_OFFSET..NVN_GEOMETRY_CONTROL_OFFSET + 8] == b"TKGSMETA";
        let gv = if is_pass {
            GFX_GEOMETRY_PASSTHROUGH_VERSION
        } else {
            GFX_GEOMETRY_VERSION
        };
        obj.insert("geometry_version".into(), Value::from(gv));
        let gi = ans.geometry_input as usize;
        if gi == 0 || gi >= GEOM_NAMES.len() {
            bail!("invalid GS geometry_input {gi}");
        }
        obj.insert("gs_input".into(), Value::String(GEOM_NAMES[gi].into()));
        if is_pass {
            let mut skip = Vec::with_capacity(8);
            for i in 0..8 {
                let off = NVN_GEOMETRY_CONTROL_OFFSET + 24 + 4 * i;
                let v = u32::from_le_bytes(control[off..off + 4].try_into().unwrap());
                skip.push(Value::from(v));
            }
            obj.insert("gs_passthrough_skip".into(), Value::Array(skip));
        }
        let mut tex_obj = Map::new();
        for i in 0..32 {
            let raw = ans.tex_type[i];
            let base = (raw & 0x1f) as usize;
            let num = raw & 0x60;
            if base > 0 && base < TEX_NAMES.len() {
                let sfx = if num == 0x40 {
                    "_uint"
                } else if num == 0x20 {
                    "_sint"
                } else {
                    ""
                };
                tex_obj.insert(i.to_string(), Value::String(format!("{}{}", TEX_NAMES[base], sfx)));
            }
        }
        obj.insert("tex".into(), Value::Object(tex_obj));
        let mut img_obj = Map::new();
        for i in 0..32 {
            let base = (ans.img_type[i] & 0x1f) as usize;
            if base > 0 && base < TEX_NAMES.len() {
                let fi = ans.img_format[i] as usize;
                let fmt = if fi > 0 && fi < FMT_NAMES.len() {
                    FMT_NAMES[fi]
                } else {
                    "R8G8B8A8Unorm"
                };
                let mut e = Map::new();
                e.insert("type".into(), Value::String(TEX_NAMES[base].into()));
                e.insert("fmt".into(), Value::String(fmt.into()));
                img_obj.insert(i.to_string(), Value::Object(e));
            }
        }
        obj.insert("img".into(), Value::Object(img_obj));
        obj.insert(
            "shared".into(),
            Value::from(ans.shared_bytes.max(nvn2_shared(control))),
        );
        if !host.f64 {
            obj.insert("softfloat64".into(), Value::Bool(true));
        }
        if host.sbuf != 0 {
            obj.insert("sbuf_align".into(), Value::from(host.sbuf));
        }
        if host.gs_sg != 32 {
            obj.insert("subgroup".into(), Value::from(host.gs_sg));
        }
        if host.gather != 0 {
            obj.insert("gather_bias".into(), Value::from(host.gather));
        }
        return JobConfig::parse(&obj, code_slice);
    }

    let spv_stage = match stage {
        GfxStage::Vs => Stage::Vertex,
        GfxStage::Fs => Stage::Fragment,
        GfxStage::Cs => Stage::Compute,
        _ => bail!("unsupported stage {stage:?}"),
    };

    let mut tex = BTreeMap::new();
    for i in 0..32 {
        let raw = ans.tex_type[i];
        let base = (raw & 0x1f) as usize;
        let num = raw & 0x60;
        if base > 0 && base < TEX_NAMES.len() {
            let sfx = if num == 0x40 {
                "_uint"
            } else if num == 0x20 {
                "_sint"
            } else {
                ""
            };
            tex.insert(i as i32, (format!("{}{}", TEX_NAMES[base], sfx), false));
        }
    }

    let mut img = BTreeMap::new();
    for i in 0..32 {
        let base = (ans.img_type[i] & 0x1f) as usize;
        if base > 0 && base < TEX_NAMES.len() {
            let fi = ans.img_format[i] as usize;
            let fmt = if fi > 0 && fi < FMT_NAMES.len() {
                FMT_NAMES[fi]
            } else {
                "R8G8B8A8Unorm"
            };
            img.insert(i as i32, (TEX_NAMES[base].to_string(), fmt.to_string()));
        }
    }

    let mut attr = [AttrType::Float; 32];
    for i in 0..32 {
        attr[i] = match ans.attr_type[i] {
            1 => AttrType::Sint,
            2 => AttrType::Uint,
            _ => AttrType::Float,
        };
    }

    let mut fout = [AttrType::Float; 8];
    for i in 0..8 {
        fout[i] = match ans.frag_out_type[i] {
            1 => AttrType::Sint,
            2 => AttrType::Uint,
            _ => AttrType::Float,
        };
    }

    let mut local = [1u32; 3];
    let mut storage_candidates_version = 0u32;
    let mut c0 = None;
    if stage == GfxStage::Cs {
        if (ans.local[0] | ans.local[1] | ans.local[2]) != 0 {
            local = [
                (ans.local[0] as u32).max(1),
                (ans.local[1] as u32).max(1),
                (ans.local[2] as u32).max(1),
            ];
        } else {
            for i in 0..3 {
                let off = 0x748 + i * 4;
                let v = u32::from_le_bytes(control[off..off + 4].try_into().unwrap());
                local[i] = v.max(1);
            }
        }
        if &control[NVN2_C0_LAYOUT..NVN2_C0_LAYOUT + 4] == b"DKC1" {
            let counts = [
                control[NVN2_C0_LAYOUT + 4] as u32,
                control[NVN2_C0_LAYOUT + 5] as u32,
                control[NVN2_C0_LAYOUT + 6] as u32,
                control[NVN2_C0_LAYOUT + 7] as u32,
            ];
            let mut roots = [0u32; 8];
            let mut root_bytes: i32 = 0;
            for i in 0..8 {
                let w = control[NVN2_C0_LAYOUT + 12 + i] as u32;
                if w > 64 {
                    bail!("NVN 2 root table exceeds 64 words");
                }
                roots[i] = w;
                root_bytes += (((w as i32) + 3) & !3) * 4;
            }
            if counts[0] > 32
                || counts[1] > 16
                || counts[2] > 16
                || counts[3] > 128
                || 16
                    + root_bytes
                    + 16 * (counts[1] as i32 + counts[2] as i32)
                    + 8 * (counts[0] as i32 + counts[3] as i32)
                    > 0x800
            {
                bail!("NVN 2 compute parameter block exceeds host layout");
            }
            storage_candidates_version = 1;
            c0 = Some(Nvn2C0 {
                counts,
                roots,
                root_bytes,
            });
        }
    }

    let early_fragment_tests = stage == GfxStage::Fs && (control[0x718] & 1) != 0;
    let subgroup = match stage {
        GfxStage::Vs => host.sg[0],
        GfxStage::Cs => host.sg[2],
        _ => host.sg[1],
    };

    Ok(JobConfig {
        key: String::new(),
        stage: spv_stage,
        code_path: String::new(),
        c1: c1_slice.to_vec(),
        tex,
        img,
        attr,
        fout,
        local,
        shared_bytes: ans.shared_bytes.max(nvn2_shared(control)),
        early_fragment_tests,
        softfloat64: !host.f64,
        reduced: false,
        sbuf_align: (host.sbuf != 0).then_some(host.sbuf),
        subgroup,
        gather_bias: host.gather,
        storage_candidates_version,
        c0,
        gs: None,
        mkw_mode: false,
        mesh_as_compute: false,
        brx_remap: Vec::new(),
    })
}

struct CompiledPackItems {
    stage: GfxStage,
    priority: u8,
    iid: [u8; 32],
    key: [u8; 32],
    use_name: [u8; 32],
    use_bytes: [u8; 20],
    spv_comp: Vec<u8>,
    res_comp: Vec<u8>,
    in_comp: Vec<u8>,
    raw_bytes: u64,
}

fn compile_one_variant(
    prog: &ProgramRecord,
    ans: &SeedAnswerRecord,
    host: &ResolvedHost,
) -> Result<CompiledPackItems> {
    let stage = prog.stage;
    let c1_off = u32::from_le_bytes(prog.control[0x700..0x704].try_into().unwrap()) as usize;
    let r_length = u32::from_le_bytes(prog.control[0x704..0x708].try_into().unwrap()) as usize;
    let skip = if stage == GfxStage::Cs { 0 } else { CODE_SKIP };
    if r_length > prog.code.len() || c1_off > r_length || skip >= r_length {
        bail!("bad control section lengths (c1_off={c1_off}, len={r_length}, code={})", prog.code.len());
    }
    let code_for_xlate = &prog.code[skip..r_length];
    let c1_len = r_length - c1_off;
    let c1_slice: &[u8] = if prog.c1.len() == c1_len {
        &prog.c1
    } else {
        &prog.code[c1_off..r_length]
    };

    let job = build_job_config(prog, &ans.answers, host, code_for_xlate, c1_slice)?;
    let mut compiled = compile_shader(code_for_xlate, &job)?;

    // Compute exact UseMask matching runtime/gfx_shader.c:use_of()
    let mut slots = 0u32;
    for &s in &compiled.res_json.tex_queried {
        if (0..32).contains(&s) {
            slots |= 1u32 << (s as u32);
        }
    }
    for &s in &compiled.res_json.img_queried {
        if (0..32).contains(&s) {
            slots |= 1u32 << (s as u32);
        }
    }
    let (in_mask, out_mask) = reflect_spirv_io_masks(&compiled.spirv, stage);
    let mask = UseMask {
        slots,
        attrs: if stage == GfxStage::Vs { in_mask } else { 0 },
        fouts: if stage == GfxStage::Fs { out_mask & 0xff } else { 0 },
    };

    let use_name = compute_use_name(&host.xlate_id, &prog.code_hash);
    let (iid, key) = compute_iid_and_key(&host.xlate_id, &prog.code_hash, &ans.answers, mask);
    compiled.res_json.key = hex::encode(key);

    let res_raw = serde_json::to_vec(&compiled.res_json)?;
    let in_raw = encode_in_record(stage, &prog.control, &prog.code[..r_length], c1_slice, &ans.answers);
    let raw_bytes = 20u64 + (compiled.spirv.len() as u64) + (res_raw.len() as u64) + (in_raw.len() as u64);

    let spv_comp = maybe_compress_pack_payload(PACK_SPV, compiled.spirv);
    let res_comp = maybe_compress_pack_payload(PACK_RES, res_raw);
    let in_comp = maybe_compress_pack_payload(PACK_IN, in_raw);

    Ok(CompiledPackItems {
        stage,
        priority: ans.priority.min(2),
        iid,
        key,
        use_name,
        use_bytes: encode_use_mask(mask),
        spv_comp,
        res_comp,
        in_comp,
        raw_bytes,
    })
}

struct PackEntryMeta {
    kind: u32,
    name: [u8; 32],
    size: u32,
    data_offset: u64,
}

fn read_pack_index_any(path: &Path) -> BTreeMap<(u32, [u8; 32]), (u64, u32)> {
    let mut out = BTreeMap::new();
    let Ok(mut f) = File::open(path) else {
        return out;
    };
    let Ok(meta) = f.metadata() else {
        return out;
    };
    let file_size = meta.len();
    let mut head = [0u8; 16];
    if f.read_exact(&mut head).is_err()
        || (&head[0..8] != b"TKSPACK1" && &head[0..8] != SHADER_PACK_MAGIC_V2)
    {
        return out;
    }
    let count = u32::from_le_bytes(head[8..12].try_into().unwrap()) as usize;
    let index_bytes = match count.checked_mul(48) {
        Some(n) if (n as u64) + 16 <= file_size => n,
        _ => return out,
    };
    let mut raw = vec![0u8; index_bytes];
    if f.read_exact(&mut raw).is_err() {
        return out;
    }
    for i in 0..count {
        let ent = &raw[i * 48..(i + 1) * 48];
        let mut name = [0u8; 32];
        name.copy_from_slice(&ent[0..32]);
        let kind = u32::from_le_bytes(ent[32..36].try_into().unwrap());
        let len = u32::from_le_bytes(ent[36..40].try_into().unwrap());
        let off = u64::from_le_bytes(ent[40..48].try_into().unwrap());
        if off.checked_add(len as u64).is_some_and(|end| end <= file_size) {
            out.insert((kind, name), (off, len));
        }
    }
    out
}

/// Compiles all variants in `ans` directly in-process via Rayon + `st_sm86_spirv`, Zstd-compresses
/// payloads in parallel, streams them to a temporary data file (keeping peak RAM < ~300 MB even
/// for 85,000+ UE5 shaders), writes `shader-cache/shader-cache.pack` (`TKSPACK2`) and
/// `shader-prepared.bin` (`TOTKSPRP`), and returns summary metrics.
pub fn run_direct_prewarm(
    build_dir: &Path,
    progs: &[ProgramRecord],
    ans: &[SeedAnswerRecord],
    host: &ResolvedHost,
    verbose: bool,
) -> Result<DirectPrewarmOutcome> {
    let t0 = Instant::now();
    let cache_dir = build_dir.join("shader-cache");
    fs::create_dir_all(&cache_dir)
        .with_context(|| format!("create {}", cache_dir.display()))?;
    let pack_path = cache_dir.join("shader-cache.pack");
    let user_pack_path = cache_dir.join("shader-cache-user.pack");
    let prp_path = build_dir.join("shader-prepared.bin");

    let prog_map: HashMap<[u8; 32], &ProgramRecord> =
        progs.iter().map(|p| (p.code_hash, p)).collect();

    // Load existing pack index (if any) so incremental re-runs skip already-compiled variants.
    let existing_base = read_pack_index_any(&pack_path);
    let existing_user = read_pack_index_any(&user_pack_path);
    let mut existing_use_masks: HashMap<[u8; 32], UseMask> = HashMap::new();
    for (p, idx) in [(&pack_path, &existing_base), (&user_pack_path, &existing_user)] {
        if idx.is_empty() {
            continue;
        }
        if let Ok(mut f) = File::open(p) {
            let mut raw20 = [0u8; 20];
            for (&(kind, name), &(off, len)) in idx {
                if kind == PACK_USE
                    && len == 20
                    && f.seek(SeekFrom::Start(off)).is_ok()
                    && f.read_exact(&mut raw20).is_ok()
                    && let Some(m) = decode_use_mask(&raw20)
                {
                    existing_use_masks.insert(name, m);
                }
            }
        }
    }

    let existing_has = |kind: u32, name: [u8; 32]| -> bool {
        existing_base.contains_key(&(kind, name)) || existing_user.contains_key(&(kind, name))
    };

    let data_tmp_path = cache_dir.join("shader-cache.pack.data.tmp");
    let pack_tmp_path = cache_dir.join("shader-cache.pack.tmp");

    let mut entries: Vec<PackEntryMeta> = Vec::with_capacity(ans.len() * 4 + existing_base.len());
    let mut written_keys: HashSet<(u32, [u8; 32])> =
        HashSet::with_capacity(ans.len() * 4 + existing_base.len());
    let mut prepared_recs: Vec<PreparedRecord> = Vec::with_capacity(ans.len());
    let mut seen_iids: HashSet<[u8; 32]> = HashSet::with_capacity(ans.len());

    let mut data_offset = 0u64;
    let mut compiled_new = 0usize;
    let mut reused_cached = 0usize;
    let mut failed = 0usize;
    let mut raw_payload_bytes = 0u64;

    {
        let data_file = File::create(&data_tmp_path)
            .with_context(|| format!("create {}", data_tmp_path.display()))?;
        let mut data_writer = BufWriter::with_capacity(8 << 20, data_file);

        // Preserve any existing pack entries first (compressing raw TKSPACK1 entries if needed).
        for (p, idx) in [(&user_pack_path, &existing_user), (&pack_path, &existing_base)] {
            if idx.is_empty() {
                continue;
            }
            if let Ok(mut f) = File::open(p) {
                for (&(kind, name), &(off, len)) in idx {
                    if len == 0 || !written_keys.insert((kind, name)) {
                        continue;
                    }
                    if f.seek(SeekFrom::Start(off)).is_ok() {
                        let mut buf = vec![0u8; len as usize];
                        if f.read_exact(&mut buf).is_ok() {
                            let payload = maybe_compress_pack_payload(kind, buf);
                            if !payload.is_empty()
                                && let Ok(sz) = u32::try_from(payload.len())
                            {
                                data_writer.write_all(&payload)?;
                                entries.push(PackEntryMeta {
                                    kind,
                                    name,
                                    size: sz,
                                    data_offset,
                                });
                                data_offset += payload.len() as u64;
                            }
                        }
                    }
                }
            }
        }

        let mut push_entry = |kind: u32, name: [u8; 32], bytes: &[u8]| -> Result<()> {
            if bytes.is_empty() || !written_keys.insert((kind, name)) {
                return Ok(());
            }
            let sz = u32::try_from(bytes.len()).context("shader pack entry exceeds 4 GiB")?;
            data_writer.write_all(bytes)?;
            entries.push(PackEntryMeta {
                kind,
                name,
                size: sz,
                data_offset,
            });
            data_offset += bytes.len() as u64;
            Ok(())
        };

        // Partition variants into already-cached vs needs-compile.
        let mut to_compile: Vec<&SeedAnswerRecord> = Vec::with_capacity(ans.len());
        for a in ans {
            let uname = compute_use_name(&host.xlate_id, &a.code_hash);
            if let Some(&mask) = existing_use_masks.get(&uname) {
                let (iid, key) = compute_iid_and_key(&host.xlate_id, &a.code_hash, &a.answers, mask);
                if existing_has(PACK_SPV, key)
                    && existing_has(PACK_RES, key)
                    && existing_has(PACK_IN, iid)
                {
                    if seen_iids.insert(iid) {
                        prepared_recs.push(PreparedRecord {
                            stage: a.stage as u8,
                            priority: a.priority.min(2),
                            input_id: iid,
                        });
                    }
                    reused_cached += 1;
                    continue;
                }
            }
            to_compile.push(a);
        }

        if verbose {
            eprintln!(
                "Direct in-process Rayon prewarm (TKSPACK2 Zstd): {} to compile, {} already cached...",
                to_compile.len(),
                reused_cached
            );
        }

        const CHUNK: usize = 4096;
        let done_counter = AtomicUsize::new(0);
        let total_to_compile = to_compile.len();

        for chunk in to_compile.chunks(CHUNK) {
            let results: Vec<Option<CompiledPackItems>> = chunk
                .par_iter()
                .map(|a| {
                    let prog = prog_map.get(&a.code_hash)?;
                    let res = compile_one_variant(prog, a, host).ok();
                    let d = done_counter.fetch_add(1, Ordering::Relaxed) + 1;
                    if verbose && d % 10_000 == 0 {
                        eprintln!(
                            "  direct prewarm: {d}/{total_to_compile} compiled ({:.1}s)...",
                            t0.elapsed().as_secs_f64()
                        );
                    }
                    res
                })
                .collect();

            for item in results {
                match item {
                    Some(c) => {
                        compiled_new += 1;
                        raw_payload_bytes += c.raw_bytes;
                        push_entry(PACK_USE, c.use_name, &c.use_bytes)?;
                        push_entry(PACK_SPV, c.key, &c.spv_comp)?;
                        push_entry(PACK_RES, c.key, &c.res_comp)?;
                        push_entry(PACK_IN, c.iid, &c.in_comp)?;
                        if seen_iids.insert(c.iid) {
                            prepared_recs.push(PreparedRecord {
                                stage: c.stage as u8,
                                priority: c.priority,
                                input_id: c.iid,
                            });
                        }
                    }
                    None => {
                        failed += 1;
                    }
                }
            }
        }

        data_writer.flush()?;
    }

    // Sort index strictly by (kind, name) matching runtime/gfx_shader.c:pack_cmp.
    entries.sort_unstable_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.name.cmp(&b.name)));
    let header_and_index_len = 16u64 + 48u64 * (entries.len() as u64);
    let pack_bytes = header_and_index_len + data_offset;

    {
        let out_file = File::create(&pack_tmp_path)
            .with_context(|| format!("create {}", pack_tmp_path.display()))?;
        let mut out_w = BufWriter::with_capacity(8 << 20, out_file);
        let mut head = [0u8; 16];
        head[0..8].copy_from_slice(SHADER_PACK_MAGIC_V2);
        head[8..12].copy_from_slice(&(entries.len() as u32).to_le_bytes());
        out_w.write_all(&head)?;
        for e in &entries {
            let mut raw = [0u8; 48];
            raw[0..32].copy_from_slice(&e.name);
            raw[32..36].copy_from_slice(&e.kind.to_le_bytes());
            raw[36..40].copy_from_slice(&e.size.to_le_bytes());
            raw[40..48].copy_from_slice(&(header_and_index_len + e.data_offset).to_le_bytes());
            out_w.write_all(&raw)?;
        }
        let mut data_r = File::open(&data_tmp_path)
            .with_context(|| format!("open {}", data_tmp_path.display()))?;
        std::io::copy(&mut data_r, &mut out_w)?;
        out_w.flush()?;
        out_w.into_inner()?.sync_all()?;
    }
    let _ = fs::remove_file(&data_tmp_path);

    if let Err(first_err) = fs::rename(&pack_tmp_path, &pack_path) {
        if pack_path.exists() {
            let _ = fs::remove_file(&pack_path);
            fs::rename(&pack_tmp_path, &pack_path).with_context(|| {
                format!(
                    "replace {} with {} (initial error: {first_err})",
                    pack_path.display(),
                    pack_tmp_path.display()
                )
            })?;
        } else {
            return Err(first_err.into());
        }
    }
    let _ = fs::remove_file(&user_pack_path);

    prepared_recs.sort_by(|a, b| a.priority.cmp(&b.priority));
    write_prepared_file(&prp_path, &prepared_recs)?;

    let elapsed_ms = t0.elapsed().as_millis() as u64;
    if verbose {
        let ratio = if pack_bytes > 0 && raw_payload_bytes > 0 {
            raw_payload_bytes as f64 / pack_bytes as f64
        } else {
            1.0
        };
        eprintln!(
            "Direct prewarm done: {} prepared variants ({} compiled, {} cached, {} failed) -> {} ({} entries, {:.1} MiB, {:.2}x Zstd) in {:.2}s",
            prepared_recs.len(),
            compiled_new,
            reused_cached,
            failed,
            pack_path.display(),
            entries.len(),
            pack_bytes as f64 / (1024.0 * 1024.0),
            ratio,
            elapsed_ms as f64 / 1000.0,
        );
    }

    Ok(DirectPrewarmOutcome {
        prepared_variants: prepared_recs.len(),
        compiled_new,
        reused_cached,
        failed,
        pack_entries: entries.len(),
        pack_bytes,
        raw_payload_bytes,
        elapsed_ms,
    })
}
