//! Offline shader seed writer and `<game>.exe --prepare-shaders` prewarm orchestrator.
//!
//! Features:
//! - Concurrent background `stdout` & `stderr` pipe draining (never deadlocks on full Windows pipe buffers)
//! - Dual hard watchdog:
//!   1. **Per-batch idle watchdog** (default `45s` without new stdout/stderr output or `shader-cache/` growth)
//!   2. **Per-batch hard wall-clock timeout** (default `180s`)
//! - **Clean process-tree termination** (`taskkill /F /T /PID <pid>` on Windows, `kill -KILL` on Unix)
//!   so orphaned `<game>.exe` and `ns2_xlate.exe` worker trees can never remain resident in RAM
//! - Batched prewarm (`batch_size`) that frees Vulkan driver compiler memory between batches
//!   (safe for 16 GB RAM end-user machines) and merges all `shader-prepared.bin` (`TOTKSPRP`)
//!   records in priority order
//! - Optional `max_code_bytes` cap to skip pathological multi-MB SPIR-V engine megakernels

use crate::formats::nvn2::LoweredShader;
use crate::formats::totksprg::{
    GfxShaderAnswers, GfxStage, PreparedRecord, ProgramRecord, SeedAnswerRecord, read_answers_file,
    read_prepared_file, read_programs_file, write_answers_file, write_prepared_file,
    write_programs_file,
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub const DEFAULT_IDLE_TIMEOUT_SECS: u64 = 45;
pub const DEFAULT_BATCH_TIMEOUT_SECS: u64 = 180;

/// Options for writing `seed-programs.bin` + `seed-answers.bin` and running `--prepare-shaders`.
#[derive(Debug, Clone)]
pub struct PrewarmOptions {
    /// Directory containing `<game>.exe`, `ns2_xlate.exe`, `ns2_xlate.id`, DLLs, etc.
    pub build_dir: PathBuf,
    /// Optional explicit executable path (auto-detected inside `build_dir` if `None`).
    pub exe_path: Option<PathBuf>,
    /// Optional path to an existing `shader-programs.bin` to merge alongside scanned shaders.
    pub merge_programs: Option<PathBuf>,
    /// Optional path to an existing `shader-answers.bin` to merge alongside default answers.
    pub merge_answers: Option<PathBuf>,
    /// If true, skips invoking `<game>.exe --prepare-shaders` (writes seed files only).
    pub no_run: bool,
    /// Priority byte assigned to offline-scanned shaders (`0=title, 1=warm, 2=rest`).
    pub default_priority: u8,
    /// Optional limit on the number of scanned shaders written to the seed.
    pub max_shaders: Option<usize>,
    /// Optional upper bound on lowered Maxwell `code.len()` in bytes for scanned shaders
    /// (e.g., `Some(16384)` or `Some(65536)` skips unused UE5 Nanite/Lumen megakernels whose
    /// SPIR-V exceeds 2-4 MB and can OOM/stall GPU drivers during 24-thread compilation).
    pub max_code_bytes: Option<usize>,
    /// Number of shader variants per `<game>.exe --prepare-shaders` batch (`None` = single run).
    /// Batching resets the Vulkan driver's compiler arena between chunks so 16 GB RAM PCs don't OOM.
    pub batch_size: Option<usize>,
    /// Parallel translator process count (`TOTK_PREWARM_XLATE`).
    pub xlate_procs: Option<usize>,
    /// Per-batch idle watchdog timeout in seconds (0 = disabled; default 45s without new
    /// stdout/stderr output or `shader-cache/` growth).
    pub idle_timeout_secs: u64,
    /// Per-batch hard wall-clock timeout in seconds (0 = disabled; default 180s).
    pub batch_timeout_secs: u64,
    /// When true, a batch that trips the watchdog is cleanly killed, recorded in
    /// `PrewarmReport.watchdog_trips`, and skipped so remaining batches can continue.
    /// When false (default), a watchdog trip cleans up the process tree and returns an error.
    pub skip_stalled_batches: bool,
    /// When true, streams child progress lines to stderr as they arrive.
    pub verbose_progress: bool,
}

/// Alias matching workspace naming conventions (`PrewarmConfig` / `PrewarmOptions`).
pub type PrewarmConfig = PrewarmOptions;

impl PrewarmOptions {
    pub fn for_build_dir(build_dir: impl Into<PathBuf>) -> Self {
        Self {
            build_dir: build_dir.into(),
            exe_path: None,
            merge_programs: None,
            merge_answers: None,
            no_run: false,
            default_priority: 2,
            max_shaders: None,
            max_code_bytes: None,
            batch_size: Some(1000),
            xlate_procs: None,
            idle_timeout_secs: DEFAULT_IDLE_TIMEOUT_SECS,
            batch_timeout_secs: DEFAULT_BATCH_TIMEOUT_SECS,
            skip_stalled_batches: false,
            verbose_progress: true,
        }
    }
}

/// Why the prewarm watchdog terminated a child process tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WatchdogReason {
    IdleTimeout,
    HardBatchTimeout,
}

/// Diagnostic record captured whenever the watchdog kills a stalled batch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchdogTrip {
    pub batch_index: usize,
    pub batch_total: usize,
    pub shader_count: usize,
    pub reason: WatchdogReason,
    pub elapsed_ms: u64,
    pub pid: u32,
    pub message: String,
}

/// Summary report returned by `write_seed_files` and `run_prewarm`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrewarmReport {
    pub seed_programs_path: PathBuf,
    pub seed_answers_path: PathBuf,
    pub seed_programs_count: usize,
    pub seed_answers_count: usize,
    pub seed_programs_bytes: usize,
    pub seed_answers_bytes: usize,
    pub skipped_oversize: usize,
    pub merged_existing_programs: usize,
    pub merged_existing_answers: usize,
    pub batches_run: usize,
    pub batches_stalled: usize,
    pub watchdog_trips: Vec<WatchdogTrip>,
    pub exe_path: Option<PathBuf>,
    pub exit_code: Option<i32>,
    pub prepared_variants_count: Option<usize>,
    pub shader_cache_files: Option<usize>,
    pub seed_write_ms: u64,
    pub prepare_ms: u64,
    pub stdout_lines: Vec<String>,
    pub stderr_lines: Vec<String>,
}

/// Outcome of a single watchdog-monitored child process run.
#[derive(Debug)]
pub struct MonitoredRunOutcome {
    pub exit_code: Option<i32>,
    pub tripped: Option<WatchdogTrip>,
    pub elapsed_ms: u64,
    pub stdout_lines: Vec<String>,
    pub stderr_lines: Vec<String>,
}

struct SeedSet {
    progs: Vec<ProgramRecord>,
    ans: Vec<SeedAnswerRecord>,
    skipped_oversize: usize,
    merged_existing_programs: usize,
    merged_existing_answers: usize,
}

fn build_seed_set(scanned: &[LoweredShader], opts: &PrewarmOptions) -> Result<SeedSet> {
    let mut progs_by_hash: HashMap<[u8; 32], ProgramRecord> = HashMap::new();
    let mut ans_list: Vec<SeedAnswerRecord> = Vec::new();
    let mut seen_ans: HashSet<([u8; 32], [u8; 148])> = HashSet::new();

    let mut merged_existing_programs = 0usize;
    let mut merged_existing_answers = 0usize;
    let mut skipped_oversize = 0usize;

    if let Some(prg_path) = &opts.merge_programs
        && prg_path.is_file()
    {
        for p in read_programs_file(prg_path)? {
            if progs_by_hash.insert(p.code_hash, p).is_none() {
                merged_existing_programs += 1;
            }
        }
    }
    if let Some(ans_path) = &opts.merge_answers
        && ans_path.is_file()
    {
        for mut a in read_answers_file(ans_path)? {
            if !progs_by_hash.contains_key(&a.code_hash) {
                continue;
            }
            let packed = a.answers.pack_v2();
            if seen_ans.insert((a.code_hash, packed)) {
                a.input_id = [0u8; 32];
                ans_list.push(a);
                merged_existing_answers += 1;
            }
        }
    }

    let mut added_scanned = 0usize;
    for sh in scanned {
        if let Some(limit) = opts.max_shaders
            && added_scanned >= limit
        {
            break;
        }
        let stage = sh.program.stage;
        if !matches!(stage, GfxStage::Vs | GfxStage::Fs | GfxStage::Cs | GfxStage::Gs) {
            continue;
        }
        if stage == GfxStage::Gs && sh.is_passthrough_gs {
            continue;
        }
        if let Some(max_bytes) = opts.max_code_bytes
            && sh.program.code.len() > max_bytes
        {
            skipped_oversize += 1;
            continue;
        }
        let chash = sh.program.code_hash;
        progs_by_hash
            .entry(chash)
            .or_insert_with(|| sh.program.clone());
        let ans = GfxShaderAnswers::default_for_stage(stage, &sh.program.control, sh.geometry_input);
        let packed = ans.pack_v2();
        if seen_ans.insert((chash, packed)) {
            ans_list.push(SeedAnswerRecord {
                stage,
                code_hash: chash,
                input_id: [0u8; 32],
                answers: ans,
                priority: opts.default_priority.min(2),
            });
            added_scanned += 1;
        }
    }

    ans_list.sort_by(|a, b| a.priority.cmp(&b.priority).then(a.code_hash.cmp(&b.code_hash)));

    let mut progs: Vec<ProgramRecord> = progs_by_hash.into_values().collect();
    progs.sort_by(|a, b| a.code_hash.cmp(&b.code_hash));

    Ok(SeedSet {
        progs,
        ans: ans_list,
        skipped_oversize,
        merged_existing_programs,
        merged_existing_answers,
    })
}

/// Writes `seed-programs.bin` (`TOTKSPRG` v1) and `seed-answers.bin` (`TOTKSANS` v2) into
/// `opts.build_dir`.
pub fn write_seed_files(
    scanned: &[LoweredShader],
    opts: &PrewarmOptions,
) -> Result<PrewarmReport> {
    let t0 = Instant::now();
    std::fs::create_dir_all(&opts.build_dir)
        .with_context(|| format!("create build dir {}", opts.build_dir.display()))?;

    let set = build_seed_set(scanned, opts)?;
    let seed_programs_path = opts.build_dir.join("seed-programs.bin");
    let seed_answers_path = opts.build_dir.join("seed-answers.bin");
    let seed_programs_bytes = write_programs_file(&seed_programs_path, &set.progs)?;
    let seed_answers_bytes = write_answers_file(&seed_answers_path, &set.ans)?;

    Ok(PrewarmReport {
        seed_programs_path,
        seed_answers_path,
        seed_programs_count: set.progs.len(),
        seed_answers_count: set.ans.len(),
        seed_programs_bytes,
        seed_answers_bytes,
        skipped_oversize: set.skipped_oversize,
        merged_existing_programs: set.merged_existing_programs,
        merged_existing_answers: set.merged_existing_answers,
        batches_run: 0,
        batches_stalled: 0,
        watchdog_trips: Vec::new(),
        exe_path: None,
        exit_code: None,
        prepared_variants_count: None,
        shader_cache_files: None,
        seed_write_ms: t0.elapsed().as_millis() as u64,
        prepare_ms: 0,
        stdout_lines: Vec::new(),
        stderr_lines: Vec::new(),
    })
}

/// Auto-detects the game executable inside `build_dir` (matching `tools/prepare_shaders.py`).
pub fn detect_game_exe(build_dir: &Path) -> Option<PathBuf> {
    const KNOWN: &[&str] = &[
        "yatmb.exe",
        "starfox.exe",
        "sunhound.exe",
        "ff.exe",
        "dkb.exe",
        "mkw.exe",
        "mtf.exe",
        "totk.exe",
        "yatmb",
        "starfox",
        "sunhound",
        "ff",
        "dkb",
        "mkw",
        "mtf",
        "totk",
    ];
    for name in KNOWN {
        let p = build_dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    let rd = std::fs::read_dir(build_dir).ok()?;
    for ent in rd.flatten() {
        let p = ent.path();
        if !p.is_file() {
            continue;
        }
        let low = ent.file_name().to_string_lossy().to_ascii_lowercase();
        if low.ends_with(".exe")
            && !low.ends_with("_xlate.exe")
            && !low.ends_with("launcher.exe")
            && low != "uninstall.exe"
        {
            return Some(p);
        }
    }
    None
}

/// Cleanly kills a process and its entire descendant process tree (e.g., `<game>.exe` + all
/// spawned `ns2_xlate.exe` worker processes) so nothing can remain resident in RAM.
pub fn kill_process_tree(pid: u32) {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-KILL", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("kill")
            .args(["-KILL", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Runs a configured `Command` under a dual hard watchdog:
/// - **Idle watchdog** (`idle_timeout`): fires if neither stdout/stderr nor optional
///   `watch_dir` (`shader-cache/`) shows any new activity within `idle_timeout`.
/// - **Hard wall-clock watchdog** (`hard_timeout`): fires unconditionally after `hard_timeout`
///   even if the child continues producing output.
///
/// Always drains `stdout` & `stderr` asynchronously on background threads, and invokes
/// `kill_process_tree(pid)` + `child.kill()` + `child.wait()` on timeout.
pub fn run_monitored_command(
    cmd: &mut Command,
    watch_dir: Option<&Path>,
    idle_timeout: Option<Duration>,
    hard_timeout: Option<Duration>,
    verbose: bool,
    batch_index: usize,
    batch_total: usize,
    shader_count: usize,
) -> Result<MonitoredRunOutcome> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn().context("spawn monitored child process")?;
    let pid = child.id();
    let start = Instant::now();
    let last_activity_ms = Arc::new(AtomicU64::new(0));
    let batch_label = format!("batch {batch_index}/{batch_total}");

    let stdout_pipe = child.stdout.take().expect("piped stdout");
    let stderr_pipe = child.stderr.take().expect("piped stderr");

    let act_out = Arc::clone(&last_activity_ms);
    let label_out = batch_label.clone();
    let t_out = std::thread::spawn(move || {
        let mut lines = Vec::new();
        let reader = BufReader::new(stdout_pipe);
        for line in reader.lines().map_while(Result::ok) {
            act_out.store(start.elapsed().as_millis() as u64, Ordering::Relaxed);
            if verbose {
                eprintln!("  [{label_out} stdout] {line}");
            }
            lines.push(line);
        }
        lines
    });

    let act_err = Arc::clone(&last_activity_ms);
    let label_err = batch_label.clone();
    let t_err = std::thread::spawn(move || {
        let mut lines = Vec::new();
        let reader = BufReader::new(stderr_pipe);
        for line in reader.lines().map_while(Result::ok) {
            act_err.store(start.elapsed().as_millis() as u64, Ordering::Relaxed);
            if verbose
                && (line.contains("prepare")
                    || line.contains("prebuild")
                    || line.contains("failed")
                    || line.contains("error"))
            {
                eprintln!("  [{label_err} stderr] {line}");
            }
            lines.push(line);
        }
        lines
    });

    let idle_ms = idle_timeout.map(|d| d.as_millis() as u64).filter(|&v| v > 0);
    let hard_ms = hard_timeout.map(|d| d.as_millis() as u64).filter(|&v| v > 0);
    let mut last_cache_check_ms = 0u64;
    let mut last_cache_files = watch_dir
        .filter(|d| d.is_dir())
        .map(count_files_recursive)
        .unwrap_or(0);

    let mut tripped: Option<WatchdogTrip> = None;
    let mut exit_code: Option<i32> = None;

    loop {
        if let Some(st) = child.try_wait()? {
            exit_code = st.code();
            break;
        }

        let now_ms = start.elapsed().as_millis() as u64;

        // Every 2 seconds, also check if `shader-cache/` grew (counts as real forward progress).
        if let Some(dir) = watch_dir
            && now_ms.saturating_sub(last_cache_check_ms) >= 2000
        {
            last_cache_check_ms = now_ms;
            if dir.is_dir() {
                let cur_files = count_files_recursive(dir);
                if cur_files > last_cache_files {
                    last_cache_files = cur_files;
                    last_activity_ms.store(now_ms, Ordering::Relaxed);
                }
            }
        }

        let hard_exceeded = hard_ms.is_some_and(|limit| now_ms >= limit);
        let idle_exceeded = idle_ms.is_some_and(|limit| {
            let last = last_activity_ms.load(Ordering::Relaxed);
            now_ms.saturating_sub(last) >= limit
        });

        if hard_exceeded || idle_exceeded {
            let reason = if hard_exceeded {
                WatchdogReason::HardBatchTimeout
            } else {
                WatchdogReason::IdleTimeout
            };
            let msg = match reason {
                WatchdogReason::IdleTimeout => format!(
                    "{batch_label} ({shader_count} shaders, pid {pid}) stalled with no output or shader-cache growth for >= {} ms; killed process tree",
                    idle_ms.unwrap_or(0)
                ),
                WatchdogReason::HardBatchTimeout => format!(
                    "{batch_label} ({shader_count} shaders, pid {pid}) exceeded hard batch wall-clock timeout ({} ms); killed process tree",
                    hard_ms.unwrap_or(0)
                ),
            };
            if verbose {
                eprintln!("  [watchdog] {msg}");
            }
            kill_process_tree(pid);
            let _ = child.kill();
            let _ = child.wait();
            tripped = Some(WatchdogTrip {
                batch_index,
                batch_total,
                shader_count,
                reason,
                elapsed_ms: start.elapsed().as_millis() as u64,
                pid,
                message: msg,
            });
            break;
        }

        std::thread::sleep(Duration::from_millis(50));
    }

    let stdout_lines = t_out.join().unwrap_or_default();
    let stderr_lines = t_err.join().unwrap_or_default();

    Ok(MonitoredRunOutcome {
        exit_code,
        tripped,
        elapsed_ms: start.elapsed().as_millis() as u64,
        stdout_lines,
        stderr_lines,
    })
}

/// Writes seed files and invokes `<game>.exe --prepare-shaders` (in bounded memory-safe batches
/// when `opts.batch_size` is set), guarded by dual idle + hard wall-clock watchdogs, then merges
/// all prepared variants into `shader-prepared.bin`.
pub fn run_prewarm(scanned: &[LoweredShader], opts: &PrewarmOptions) -> Result<PrewarmReport> {
    let t0 = Instant::now();
    std::fs::create_dir_all(&opts.build_dir)
        .with_context(|| format!("create build dir {}", opts.build_dir.display()))?;

    let set = build_seed_set(scanned, opts)?;
    let seed_programs_path = opts.build_dir.join("seed-programs.bin");
    let seed_answers_path = opts.build_dir.join("seed-answers.bin");
    let prp_path = opts.build_dir.join("shader-prepared.bin");
    let cache_dir = opts.build_dir.join("shader-cache");

    if opts.no_run {
        let seed_programs_bytes = write_programs_file(&seed_programs_path, &set.progs)?;
        let seed_answers_bytes = write_answers_file(&seed_answers_path, &set.ans)?;
        return Ok(PrewarmReport {
            seed_programs_path,
            seed_answers_path,
            seed_programs_count: set.progs.len(),
            seed_answers_count: set.ans.len(),
            seed_programs_bytes,
            seed_answers_bytes,
            skipped_oversize: set.skipped_oversize,
            merged_existing_programs: set.merged_existing_programs,
            merged_existing_answers: set.merged_existing_answers,
            batches_run: 0,
            batches_stalled: 0,
            watchdog_trips: Vec::new(),
            exe_path: None,
            exit_code: None,
            prepared_variants_count: None,
            shader_cache_files: None,
            seed_write_ms: t0.elapsed().as_millis() as u64,
            prepare_ms: 0,
            stdout_lines: Vec::new(),
            stderr_lines: Vec::new(),
        });
    }

    let exe = match &opts.exe_path {
        Some(p) => p.clone(),
        None => detect_game_exe(&opts.build_dir).ok_or_else(|| {
            anyhow::anyhow!(
                "no game executable found in {} to run --prepare-shaders",
                opts.build_dir.display()
            )
        })?,
    };
    if !exe.is_file() {
        bail!("game executable does not exist: {}", exe.display());
    }

    let prog_map: HashMap<[u8; 32], &ProgramRecord> =
        set.progs.iter().map(|p| (p.code_hash, p)).collect();

    let batch_sz = opts
        .batch_size
        .filter(|&n| n > 0)
        .unwrap_or(set.ans.len().max(1));
    let chunks: Vec<&[SeedAnswerRecord]> = if set.ans.is_empty() {
        Vec::new()
    } else {
        set.ans.chunks(batch_sz).collect()
    };

    let seed_write_ms = t0.elapsed().as_millis() as u64;
    let t_prep = Instant::now();

    let idle_timeout = (opts.idle_timeout_secs > 0).then(|| Duration::from_secs(opts.idle_timeout_secs));
    let hard_timeout = (opts.batch_timeout_secs > 0).then(|| Duration::from_secs(opts.batch_timeout_secs));

    let mut all_stdout = Vec::new();
    let mut all_stderr = Vec::new();
    let mut merged_prepared: Vec<PreparedRecord> = Vec::new();
    let mut seen_iids: HashSet<[u8; 32]> = HashSet::new();
    let mut watchdog_trips: Vec<WatchdogTrip> = Vec::new();
    let mut batches_run = 0usize;
    let mut last_code = 0i32;

    for (bi, ans_chunk) in chunks.iter().enumerate() {
        let mut batch_progs = Vec::new();
        let mut seen_ch = HashSet::new();
        for a in *ans_chunk {
            if seen_ch.insert(a.code_hash)
                && let Some(p) = prog_map.get(&a.code_hash)
            {
                batch_progs.push((*p).clone());
            }
        }
        write_programs_file(&seed_programs_path, &batch_progs)?;
        write_answers_file(&seed_answers_path, ans_chunk)?;

        if opts.verbose_progress {
            eprintln!(
                "Running {} --prepare-shaders (batch {}/{}: {} variants, idle={}s, hard={}s)...",
                exe.file_name().unwrap_or_default().to_string_lossy(),
                bi + 1,
                chunks.len(),
                ans_chunk.len(),
                opts.idle_timeout_secs,
                opts.batch_timeout_secs,
            );
        }

        let mut cmd = Command::new(&exe);
        cmd.arg("--prepare-shaders").current_dir(&opts.build_dir);
        if let Some(procs) = opts.xlate_procs {
            cmd.env("TOTK_PREWARM_XLATE", procs.to_string());
        }

        batches_run += 1;
        let outcome = run_monitored_command(
            &mut cmd,
            Some(&cache_dir),
            idle_timeout,
            hard_timeout,
            opts.verbose_progress,
            bi + 1,
            chunks.len(),
            ans_chunk.len(),
        )?;
        all_stdout.extend(outcome.stdout_lines);
        all_stderr.extend(outcome.stderr_lines);

        // Even if a batch stalled during driver GPL warm, preserve any translated variants
        // already written to shader-prepared.bin before the stall.
        if prp_path.is_file()
            && let Ok(recs) = read_prepared_file(&prp_path)
        {
            for r in recs {
                if seen_iids.insert(r.input_id) {
                    merged_prepared.push(r);
                }
            }
        }

        if let Some(trip) = outcome.tripped {
            let msg = trip.message.clone();
            watchdog_trips.push(trip);
            if !opts.skip_stalled_batches {
                // Restore combined seed & partial shader-prepared.bin before returning error.
                let _ = write_programs_file(&seed_programs_path, &set.progs);
                let _ = write_answers_file(&seed_answers_path, &set.ans);
                if !merged_prepared.is_empty() {
                    merged_prepared.sort_by(|a, b| a.priority.cmp(&b.priority));
                    let _ = write_prepared_file(&prp_path, &merged_prepared);
                }
                bail!("watchdog tripped: {msg}");
            }
            last_code = 0;
            continue;
        }

        last_code = outcome.exit_code.unwrap_or(-1);
        if last_code != 0 {
            break;
        }
    }

    let seed_programs_bytes = write_programs_file(&seed_programs_path, &set.progs)?;
    let seed_answers_bytes = write_answers_file(&seed_answers_path, &set.ans)?;
    if chunks.len() > 1 && !merged_prepared.is_empty() {
        merged_prepared.sort_by(|a, b| a.priority.cmp(&b.priority));
        write_prepared_file(&prp_path, &merged_prepared)?;
    }

    let prepared_variants_count = if prp_path.is_file() {
        read_prepared_file(&prp_path).ok().map(|v| v.len())
    } else {
        None
    };

    let shader_cache_files = if cache_dir.is_dir() {
        Some(count_files_recursive(&cache_dir))
    } else {
        None
    };

    Ok(PrewarmReport {
        seed_programs_path,
        seed_answers_path,
        seed_programs_count: set.progs.len(),
        seed_answers_count: set.ans.len(),
        seed_programs_bytes,
        seed_answers_bytes,
        skipped_oversize: set.skipped_oversize,
        merged_existing_programs: set.merged_existing_programs,
        merged_existing_answers: set.merged_existing_answers,
        batches_run,
        batches_stalled: watchdog_trips.len(),
        watchdog_trips,
        exe_path: Some(exe),
        exit_code: Some(last_code),
        prepared_variants_count,
        shader_cache_files,
        seed_write_ms,
        prepare_ms: t_prep.elapsed().as_millis() as u64,
        stdout_lines: all_stdout,
        stderr_lines: all_stderr,
    })
}

fn count_files_recursive(dir: &Path) -> usize {
    let mut total = 0usize;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() {
                total += count_files_recursive(&p);
            } else if p.is_file() {
                total += 1;
            }
        }
    }
    total
}
