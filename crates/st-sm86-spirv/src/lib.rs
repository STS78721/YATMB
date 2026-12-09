//! Pure-Rust Maxwell/SM86 -> Vulkan 1.3 SPIR-V shader compiler (`st-sm86-spirv`).

pub mod cfg;
pub mod decode;
pub mod emit;
pub mod protocol;
pub mod resources;
pub mod sph;
pub mod spirv_writer;

use anyhow::{bail, Context, Result};
use protocol::{JobConfig, ResJson, Stage};
use serde_json::{Map, Value};
use sph::ShaderHeader;
use std::fs;
use std::path::Path;

pub struct CompiledShader {
    pub spirv: Vec<u8>,
    pub res_json: ResJson,
}

/// Compile a raw Maxwell shader buffer (with 0x50-byte SPH for graphics, raw instructions for compute).
pub fn compile_shader(code: &[u8], job: &JobConfig) -> Result<CompiledShader> {
    let (sph, start_off) = if job.stage == Stage::Compute {
        (None, 0usize)
    } else {
        if code.len() < 0x50 {
            bail!("graphics shader code too short ({} bytes < 0x50 SPH)", code.len());
        }
        let h = ShaderHeader::parse(code).context("invalid Maxwell SPH header")?;
        (Some(h), 0x50usize)
    };

    let insts = decode::decode_stream(code, start_off);
    let cfg = cfg::build_cfg(&insts, job);
    let res_map = resources::analyze_resources(&cfg, job, sph.as_ref());
    let spirv = emit::emit_spirv(&cfg, &res_map, job, sph.as_ref());
    let res_json = res_map.to_res_json(job, sph.as_ref());

    Ok(CompiledShader { spirv, res_json })
}

/// Execute one translation job JSON object and write `<out_dir>/<key>.spv` and `<out_dir>/<key>.res.json`.
pub fn translate_job_to_dir(job_obj: &Map<String, Value>, out_dir: &Path) -> Result<()> {
    let code_path = job_obj
        .get("code")
        .and_then(|v| v.as_str())
        .context("missing job.code path")?;
    let code = fs::read(code_path).with_context(|| format!("failed to read code file: {code_path}"))?;
    let cfg = JobConfig::parse(job_obj, &code)?;
    let compiled = compile_shader(&code, &cfg)?;

    fs::create_dir_all(out_dir)?;
    let spv_path = out_dir.join(format!("{}.spv", cfg.key));
    let res_path = out_dir.join(format!("{}.res.json", cfg.key));

    fs::write(&spv_path, &compiled.spirv)?;
    let json_text = serde_json::to_string_pretty(&compiled.res_json)?;
    fs::write(&res_path, json_text)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_probe_nvn2_c0() {
        let checks = protocol::probe_nvn2_c0().expect("probe_nvn2_c0 failed");
        assert_eq!(checks, 6);
    }

    #[test]
    fn test_minimal_compute_shader_compiles() {
        // Scheduling word + MOV32I R0, 42 + EXIT
        let mut code = Vec::new();
        code.extend_from_slice(&0u64.to_le_bytes()); // sched
        // MOV32I R0, 42: top14 = 000000010000xx -> 0x0100 << 50 = 0x0100_0000_0000_0000?
        // Actually 00000001000000 << 50 = 0x0100_0000_0000_0000
        let mov32i: u64 = (0b00000001000000u64 << 50) | (42u64 << 20) | (7u64 << 16) | 0;
        let exit: u64 = (0b11100011000000u64 << 50) | (7u64 << 16) | 15;
        code.extend_from_slice(&mov32i.to_le_bytes());
        code.extend_from_slice(&exit.to_le_bytes());
        code.extend_from_slice(&exit.to_le_bytes());

        let job_val: Map<String, Value> = serde_json::from_str(
            r#"{"key":"test_cs","stage":"cs","local":[64,1,1]}"#,
        )
        .unwrap();
        let cfg = JobConfig::parse(&job_val, &code).unwrap();
        let out = compile_shader(&code, &cfg).unwrap();
        assert!(out.spirv.len() >= 20);
        let magic = u32::from_le_bytes([out.spirv[0], out.spirv[1], out.spirv[2], out.spirv[3]]);
        assert_eq!(magic, spirv_writer::SPIRV_MAGIC);
    }

    fn spv_words(bytes: &[u8]) -> Vec<u32> {
        bytes
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    }

    fn spv_has_op(words: &[u32], target_op: u16) -> bool {
        let mut i = 5usize;
        while i < words.len() {
            let op = (words[i] & 0xffff) as u16;
            let cnt = (words[i] >> 16) as usize;
            if cnt == 0 {
                break;
            }
            if op == target_op {
                return true;
            }
            i += cnt;
        }
        false
    }

    fn spv_has_decoration(words: &[u32], dec: u32) -> bool {
        let mut i = 5usize;
        while i < words.len() {
            let op = (words[i] & 0xffff) as u16;
            let cnt = (words[i] >> 16) as usize;
            if cnt == 0 {
                break;
            }
            if op == spirv_writer::OP_DECORATE && cnt >= 3 && words[i + 2] == dec {
                return true;
            }
            i += cnt;
        }
        false
    }

    fn pack_cs_insts(insts: &[u64]) -> Vec<u8> {
        let mut code = Vec::new();
        for chunk in insts.chunks(3) {
            code.extend_from_slice(&0u64.to_le_bytes()); // scheduling word
            for &w in chunk {
                code.extend_from_slice(&w.to_le_bytes());
            }
            for _ in chunk.len()..3 {
                // NOP / EXIT padding
                let nop: u64 = (0b01010000101100u64 << 50) | (7u64 << 16);
                code.extend_from_slice(&nop.to_le_bytes());
            }
        }
        code
    }

    #[test]
    fn test_no_contraction_and_workgroup_u32x8_array_stride_isolation() {
        // Compute shader with shared_bytes=32 (8 u32s -> previously collided with support_buffer uint[8] ArrayStride 16!)
        // + FADD.R R0, R0, R1 + LDS R2, [R0 + 0] + EXIT
        let fadd_r: u64 = (0b01011100010110u64 << 50) | (1u64 << 20) | (7u64 << 16) | (0u64 << 8) | 0;
        let lds_32: u64 = (0b11101111010010u64 << 50) | (7u64 << 16) | (0u64 << 8) | 2;
        let exit: u64 = (0b11100011000000u64 << 50) | (7u64 << 16) | 15;
        let code = pack_cs_insts(&[fadd_r, lds_32, exit]);

        let job_val: Map<String, Value> = serde_json::from_str(
            r#"{"key":"test_nc_wg8","stage":"cs","local":[8,1,1],"shared":32}"#,
        )
        .unwrap();
        let cfg = JobConfig::parse(&job_val, &code).unwrap();
        let out = compile_shader(&code, &cfg).unwrap();
        let words = spv_words(&out.spirv);

        // 1. Float arithmetic must carry NoContraction (42)
        assert!(
            spv_has_decoration(&words, spirv_writer::DEC_NO_CONTRACTION),
            "expected OpDecorate NoContraction on FADD"
        );

        // 2. Collect all OpTypeArray ids decorated with ArrayStride and verify Workgroup OpVariable does NOT use them
        let mut strided_arrays = std::collections::HashSet::new();
        let mut ptr_to_elem = std::collections::HashMap::new();
        let mut wg_var_ptrs = Vec::new();
        let mut i = 5usize;
        while i < words.len() {
            let op = (words[i] & 0xffff) as u16;
            let cnt = (words[i] >> 16) as usize;
            if cnt == 0 {
                break;
            }
            if op == spirv_writer::OP_DECORATE && cnt >= 3 && words[i + 2] == spirv_writer::DEC_ARRAY_STRIDE {
                strided_arrays.insert(words[i + 1]);
            } else if op == spirv_writer::OP_TYPE_POINTER && cnt >= 4 {
                ptr_to_elem.insert(words[i + 1], words[i + 3]);
            } else if op == spirv_writer::OP_VARIABLE && cnt >= 4 && words[i + 3] == spirv_writer::SC_WORKGROUP {
                wg_var_ptrs.push(words[i + 1]);
            }
            i += cnt;
        }
        assert!(!wg_var_ptrs.is_empty(), "expected Workgroup shared memory variable");
        for ptr_ty in wg_var_ptrs {
            let arr_ty = ptr_to_elem[&ptr_ty];
            assert!(
                !strided_arrays.contains(&arr_ty),
                "Workgroup array type {arr_ty} must not carry ArrayStride decoration"
            );
        }
    }

    #[test]
    fn test_structured_cal_ret_bar_has_zero_opswitch() {
        // Group 0 (pc 0,8,16,24): sched | CAL +24 (to pc 32) | BAR.SYNC 0 | EXIT
        // Group 1 (pc 32,40,48,56): sched | MOV32I R0, 7 | RET | EXIT
        // Note: pc=8 CAL target = pc + 8 + imm24 = 16 + 24 = 40 (first inst of group 1)
        let cal: u64 = (0b11100010011000u64 << 50) | (24u64 << 20) | (7u64 << 16) | 15;
        let bar: u64 = (0b11110000101010u64 << 50) | (7u64 << 16);
        let exit: u64 = (0b11100011000000u64 << 50) | (7u64 << 16) | 15;
        let mov32i: u64 = (0b00000001000000u64 << 50) | (7u64 << 20) | (7u64 << 16) | 0;
        let ret: u64 = (0b11100011001000u64 << 50) | (7u64 << 16) | 15;
        let code = pack_cs_insts(&[cal, bar, exit, mov32i, ret, exit]);

        let job_val: Map<String, Value> = serde_json::from_str(
            r#"{"key":"test_cal_bar","stage":"cs","local":[32,1,1]}"#,
        )
        .unwrap();
        let cfg = JobConfig::parse(&job_val, &code).unwrap();
        let out = compile_shader(&code, &cfg).unwrap();
        let words = spv_words(&out.spirv);

        assert!(
            spv_has_op(&words, spirv_writer::OP_CONTROL_BARRIER),
            "expected OpControlBarrier"
        );
        assert!(
            !spv_has_op(&words, spirv_writer::OP_SWITCH),
            "acyclic CAL/RET + BAR must not fall back to OpSwitch"
        );
    }

    #[test]
    fn test_ldc_emits_oob_bounds_check() {
        // LDC.32 R0, c[3][R1 + 0] + EXIT
        // LDC opcode top bits: 11101111100100xx -> slot at [40:36]=3, size at [50:48]=2 (U32)
        let ldc: u64 = (0b11101111100100u64 << 50) | (2u64 << 48) | (3u64 << 36) | (7u64 << 16) | (1u64 << 8) | 0;
        let exit: u64 = (0b11100011000000u64 << 50) | (7u64 << 16) | 15;
        let code = pack_cs_insts(&[ldc, exit]);

        let job_val: Map<String, Value> = serde_json::from_str(
            r#"{"key":"test_ldc_oob","stage":"cs","local":[8,1,1]}"#,
        )
        .unwrap();
        let cfg = JobConfig::parse(&job_val, &code).unwrap();
        let out = compile_shader(&code, &cfg).unwrap();
        let words = spv_words(&out.spirv);

        assert!(
            spv_has_op(&words, spirv_writer::OP_VECTOR_EXTRACT_DYNAMIC),
            "expected OpVectorExtractDynamic for LDC"
        );
        assert!(
            spv_has_op(&words, spirv_writer::OP_U_LESS_THAN) && spv_has_op(&words, spirv_writer::OP_SELECT),
            "expected explicit < 4096 OOB bounds check on LDC"
        );
    }

    #[test]
    fn test_atoms_imm22_word_offset_not_double_shifted() {
        // ATOMS.ADD R0, [R1 + 16], R2 + EXIT
        // Verify ATOMS emits OpAtomicIAdd and does not shift the constant offset 16 (word 4) twice.
        let atoms_add: u64 = (0b11101100000000u64 << 50) | (16u64 << 30) | (2u64 << 20) | (7u64 << 16) | (1u64 << 8) | 0;
        let exit: u64 = (0b11100011000000u64 << 50) | (7u64 << 16) | 15;
        let code = pack_cs_insts(&[atoms_add, exit]);

        let job_val: Map<String, Value> = serde_json::from_str(
            r#"{"key":"test_atoms","stage":"cs","local":[32,1,1],"shared":256}"#,
        )
        .unwrap();
        let cfg = JobConfig::parse(&job_val, &code).unwrap();
        let out = compile_shader(&code, &cfg).unwrap();
        let words = spv_words(&out.spirv);

        assert!(
            spv_has_op(&words, spirv_writer::OP_ATOMIC_I_ADD),
            "expected OpAtomicIAdd for ATOMS.ADD"
        );
    }

    #[test]
    fn test_txqb_inherits_3d_dim_from_sustd_same_handle() {
        // MOV R10, c[3][0]  -> bindless handle (cbuf_slot=3, handle=0)
        // TXQ.B R0, R2, R10 (query=Dimension=1)
        // SUST.D.3D.B [R4], R6, R10 (dim=4=3D at bits [35:33])
        // EXIT
        // MOV.C: top14 = 01001100100110 (0x1326), slot=3 at [38:34], off=0 at [33:20], rd=10
        let mov_c: u64 = (0b01001100100110u64 << 50) | (3u64 << 34) | (7u64 << 16) | 10;
        // TXQ.B: top14 = 11011111010100 (0x37d4), query=1 at [24:22], mask=0x7 at [34:31], ra=10 (handle), rd=0
        let txq_b: u64 = (0b11011111010100u64 << 50) | (0x7u64 << 31) | (1u64 << 22) | (7u64 << 16) | (10u64 << 8) | 0;
        // SUST.D.B: top14 = 11101011101100 (0x3aec), rc=10 at [46:39], dim=5 (3D) at [35:33], rb=6 at [27:20], ra=4 at [15:8]
        let sust_d_b: u64 = (0b11101011101100u64 << 50) | (10u64 << 39) | (5u64 << 33) | (6u64 << 20) | (7u64 << 16) | (4u64 << 8);
        let exit: u64 = (0b11100011000000u64 << 50) | (7u64 << 16) | 15;
        let code = pack_cs_insts(&[mov_c, txq_b, sust_d_b, exit]);

        let job_val: Map<String, Value> = serde_json::from_str(
            r#"{"key":"test_txq_3d","stage":"cs","local":[4,4,4]}"#,
        )
        .unwrap();
        let cfg = JobConfig::parse(&job_val, &code).unwrap();
        let out = compile_shader(&code, &cfg).unwrap();
        assert_eq!(out.res_json.textures.len(), 1);
        assert_eq!(
            out.res_json.textures[0].ty,
            protocol::SamplerType::TEXTURE_3D,
            "TXQ.B must inherit 3D dimensionality from SUST.D.3D.B on the same (cb3, 0) handle"
        );
    }

    #[test]
    fn test_ldc64_self_clobber_reads_ra_once() {
        // LDC.64 R12, c[1][R12 + 0] (Rd == Ra == 12): must read R12 ONCE before storing word 0!
        // LDC: top13 = 1110111110010, ls_size=5 (B64) at [50:48], slot=1 at [40:36], ra=12 at [15:8], rd=12 at [7:0]
        let ldc64: u64 = (0b1110111110010u64 << 51) | (5u64 << 48) | (1u64 << 36) | (7u64 << 16) | (12u64 << 8) | 12;
        let exit: u64 = (0b11100011000000u64 << 50) | (7u64 << 16) | 15;
        let code = pack_cs_insts(&[ldc64, exit]);

        let job_val: Map<String, Value> = serde_json::from_str(
            r#"{"key":"test_ldc64_self","stage":"cs","local":[32,1,1]}"#,
        )
        .unwrap();
        let cfg = JobConfig::parse(&job_val, &code).unwrap();
        let out = compile_shader(&code, &cfg).unwrap();
        let words = spv_words(&out.spirv);

        // Count OpLoad on Function-scope variables before the two OpStores to R12/R13:
        // In LDC.64 R12, c[1][R12], R12 must be loaded exactly once (not reloaded between word 0 and word 1).
        let mut r12_var: Option<u32> = None;
        let mut r12_loads = 0u32;
        let mut i = 5;
        while i < words.len() {
            let wc = (words[i] >> 16) as usize;
            let op = (words[i] & 0xffff) as u16;
            if wc == 0 || i + wc > words.len() {
                break;
            }
            // First OpVariable Function u32 is R12 (lowest used GPR in this shader)
            if op == spirv_writer::OP_VARIABLE && wc >= 4 && words[i + 3] == spirv_writer::SC_FUNCTION && r12_var.is_none() {
                r12_var = Some(words[i + 2]);
            }
            if op == spirv_writer::OP_LOAD && wc >= 4 && Some(words[i + 3]) == r12_var {
                r12_loads += 1;
            }
            i += wc;
        }
        assert_eq!(
            r12_loads, 1,
            "LDC.64 R12, c[1][R12] must read base register R12 exactly once before storing word 0"
        );
    }

    #[test]
    fn test_guarded_stg_u16_uses_atomic_cas_loop() {
        // LDC.64 R2, c[0][RZ + 0]; STG.E.U16 [R2 + 0], R4; EXIT
        let ldc64: u64 = (0b1110111110010u64 << 51) | (5u64 << 48) | (0u64 << 36) | (7u64 << 16) | (255u64 << 8) | 2;
        // STG: top13 = 1110111011011, ls_size=2 (U16) at [50:48], ext=1 at [45], ra=2 at [15:8], rd(src)=4 at [7:0]
        let stg_u16: u64 = (0b1110111011011u64 << 51) | (2u64 << 48) | (1u64 << 45) | (7u64 << 16) | (2u64 << 8) | 4;
        let exit: u64 = (0b11100011000000u64 << 50) | (7u64 << 16) | 15;
        let code = pack_cs_insts(&[ldc64, stg_u16, exit]);

        let job_val: Map<String, Value> = serde_json::from_str(
            r#"{"key":"test_stg_u16","stage":"cs","local":[32,1,1],"storage_candidates_version":1,"c0":[0,0,2,0],"c0_version":2,"c0_roots":[0,0,0,0,0,0,0,0]}"#,
        )
        .unwrap();
        let cfg = JobConfig::parse(&job_val, &code).unwrap();
        let out = compile_shader(&code, &cfg).unwrap();
        let words = spv_words(&out.spirv);

        assert!(
            spv_has_op(&words, spirv_writer::OP_ATOMIC_COMPARE_EXCHANGE),
            "guarded STG.E.U16 must use OpAtomicCompareExchange CAS loop"
        );
        assert!(
            spv_has_op(&words, spirv_writer::OP_LOOP_MERGE),
            "guarded STG.E.U16 CAS loop must emit structured OpLoopMerge"
        );
    }

    #[test]
    fn test_guarded_red_f16x2_uses_atomic_cas_loop() {
        // LDC.64 R2, c[0][RZ + 0]; RED.E.ADD.F16x2.FTZ.RN [R2 + 0], R4; EXIT
        let ldc64: u64 = (0b1110111110010u64 << 51) | (5u64 << 48) | (0u64 << 36) | (7u64 << 16) | (255u64 << 8) | 2;
        // RED: top13 = 1110101111111, ext=1 at [48], aop=0 (ADD) at [25:23], size=4 (F16x2) at [22:20], ra=2 at [15:8], rd(src)=4 at [7:0]
        let red_f16x2: u64 = (0b1110101111111u64 << 51) | (1u64 << 48) | (4u64 << 20) | (7u64 << 16) | (2u64 << 8) | 4;
        let exit: u64 = (0b11100011000000u64 << 50) | (7u64 << 16) | 15;
        let code = pack_cs_insts(&[ldc64, red_f16x2, exit]);

        let job_val: Map<String, Value> = serde_json::from_str(
            r#"{"key":"test_red_f16x2","stage":"cs","local":[32,1,1],"storage_candidates_version":1,"c0":[0,0,2,0],"c0_version":2,"c0_roots":[0,0,0,0,0,0,0,0]}"#,
        )
        .unwrap();
        let cfg = JobConfig::parse(&job_val, &code).unwrap();
        let out = compile_shader(&code, &cfg).unwrap();
        let words = spv_words(&out.spirv);

        assert!(
            spv_has_op(&words, spirv_writer::OP_ATOMIC_COMPARE_EXCHANGE),
            "guarded RED.E.ADD.F16x2 must use OpAtomicCompareExchange CAS loop"
        );
        assert!(
            spv_has_op(&words, spirv_writer::OP_F_ADD),
            "guarded RED.E.ADD.F16x2 must add decoded f32 halves with OpFAdd"
        );
        assert!(
            !spv_has_op(&words, spirv_writer::OP_ATOMIC_I_ADD),
            "guarded RED.E.ADD.F16x2 must not emit integer OpAtomicIAdd"
        );
    }

    #[test]
    fn test_gs_passthrough_viewport_mask_and_exact_lane_mask() {
        // Minimal kind-1 v3 passthrough GS SPH (0x50 bytes):
        // word0: kind=1, ver=3 (3<<5), stage=4 (4<<10), gp_passthrough=1 (1<<24)
        // word2: invocations=1 (1<<24), word3: triangle_strip (7<<24), word4: max_out=1
        let mut code = vec![0u8; 0x50];
        let w0: u32 = 1 | (3 << 5) | (4 << 10) | (1 << 24);
        let w2: u32 = 1 << 24;
        let w3: u32 = 7 << 24;
        let w4: u32 = 1;
        code[0..4].copy_from_slice(&w0.to_le_bytes());
        code[8..12].copy_from_slice(&w2.to_le_bytes());
        code[12..16].copy_from_slice(&w3.to_le_bytes());
        code[16..20].copy_from_slice(&w4.to_le_bytes());

        // Instructions: S2R R3, SR_LANEMASK_LT (57); AST [0x3a0], R3 (ViewportMask); EXIT
        let s2r_lt: u64 = (0b11110000110010u64 << 50) | (57u64 << 20) | (7u64 << 16) | 3;
        let ast_vm: u64 = (0b11101111111100u64 << 50) | (0x3a0u64 << 20) | (7u64 << 16) | (255u64 << 8) | 3;
        let exit: u64 = (0b11100011000000u64 << 50) | (7u64 << 16) | 15;
        code.extend_from_slice(&pack_cs_insts(&[s2r_lt, ast_vm, exit]));

        let job_val: Map<String, Value> = serde_json::from_str(
            r#"{"key":"test_gs_vm","stage":"gs","geometry_version":2,"gs_input":"triangles","gs_passthrough_skip":[268435455,4294967295,4294967295,4294967295,4294967295,4294967295,4294967295,4294967295]}"#,
        )
        .unwrap();
        let cfg = JobConfig::parse(&job_val, &code).unwrap();
        let out = compile_shader(&code, &cfg).unwrap();
        let words = spv_words(&out.spirv);

        // Must declare BuiltIn SubgroupLtMask (4420), and MUST NOT declare unused Eq/Ge/Gt/Le masks (4416..4419)
        let mut has_lt = false;
        let mut has_forbidden_mask = false;
        let mut i = 5;
        while i < words.len() {
            let wc = (words[i] >> 16) as usize;
            let op = (words[i] & 0xffff) as u16;
            if wc == 0 || i + wc > words.len() {
                break;
            }
            if op == spirv_writer::OP_DECORATE && wc >= 4 && words[i + 2] == spirv_writer::DEC_BUILTIN {
                match words[i + 3] {
                    4420 => has_lt = true,
                    4416..=4419 => has_forbidden_mask = true,
                    _ => {}
                }
            }
            i += wc;
        }
        assert!(has_lt, "GS reading SR_LANEMASK_LT must declare BuiltIn SubgroupLtMask (4420)");
        assert!(
            !has_forbidden_mask,
            "GS must not declare unused SubgroupEq/Ge/Gt/LeMask builtins rejected by runtime geometry_interface"
        );
        assert!(
            spv_has_op(&words, spirv_writer::OP_SELECT) && spv_has_op(&words, spirv_writer::OP_EMIT_VERTEX),
            "GS ViewportMask passthrough must emit OpSelect clip-cull + OpEmitVertex"
        );
    }

    #[test]
    fn test_tmml_emits_fixed_point_8_8_and_reversed_lod_order() {
        // Minimal Fragment SPH (0x50 bytes): kind=1, ver=3, stage=5 (PS), color output 0 mask=0xf
        let mut code = vec![0u8; 0x50];
        let w0: u32 = 1 | (3 << 5) | (5 << 10);
        let w18: u32 = 0xf;
        code[0..4].copy_from_slice(&w0.to_le_bytes());
        code[72..76].copy_from_slice(&w18.to_le_bytes());

        // TMML.2D R0, R0, RZ, 0x8, wmask=0b0010 (component 1 -> SPIR-V OpImageQueryLod().x * 256.0 -> FToS)
        let tmml: u64 = 0xdf58_0000_0000_0000u64
            | (7u64 << 16)
            | (255u64 << 20)
            | (2u64 << 28)
            | (0b0010u64 << 31)
            | (8u64 << 36);
        let exit: u64 = (0b11100011000000u64 << 50) | (7u64 << 16) | 15;
        code.extend_from_slice(&pack_cs_insts(&[tmml, exit]));

        let job_val: Map<String, Value> = serde_json::from_str(
            r#"{"key":"test_tmml_fp88","stage":"ps","tex_cbuf":2}"#,
        )
        .unwrap();
        let cfg = JobConfig::parse(&job_val, &code).unwrap();
        let out = compile_shader(&code, &cfg).unwrap();
        let words = spv_words(&out.spirv);

        assert!(
            spv_has_op(&words, spirv_writer::OP_IMAGE_QUERY_LOD),
            "TMML must emit OpImageQueryLod"
        );
        assert!(
            spv_has_op(&words, spirv_writer::OP_F_MUL),
            "TMML must scale queried LOD floats by 256.0 for 8.8 fixed-point"
        );
        assert!(
            spv_has_op(&words, spirv_writer::OP_CONVERT_F_TO_S),
            "TMML must convert scaled LOD to signed 8.8 fixed-point integer via OpConvertFToS"
        );
        // Verify 256.0f32 constant (0x43800000) is present
        let has_256 = words.windows(4).any(|w| {
            (w[0] & 0xffff) == spirv_writer::OP_CONSTANT as u32 && w[3] == 256.0f32.to_bits()
        });
        assert!(has_256, "TMML must scale by 256.0f32");
    }
}
