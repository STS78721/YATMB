# Changelog

## SteelTemple YATMB 0.6.10 — Direct-`.nup` ZSTD RomFS RAM Cache, Recycled Volume Zero Verification, Coalesced Memory Thaw, Stage-Wide Stereo 3D Clouds & Kernel Handle Safety

Runtime stability, frame-pacing, and Stereoscopic 3D update integrating hardened fixes for direct-`.nup` mid-level ZSTD re-decompression hitches and level re-entry stalls ([#66](https://github.com/STS78721/YATMB/issues/66), [#65](https://github.com/STS78721/YATMB/issues/65), [#60](https://github.com/STS78721/YATMB/issues/60) — huge thanks to `@Lexyana82` for detailed frame-time profiling and patch contributions), Level 1 & stage-wide Stereoscopic 3D cloud depth ([#62](https://github.com/STS78721/YATMB/issues/62) — thanks to `@guitarlickz` for Level 1 photos and settings), and generation-counted kernel system-event handle safety. Because different setups and `.nup` vs loose dumps behave differently, please test `0.6.10` on your setup and share feedback on GitHub.

### Changes & Measured Improvements

- **Direct-`.nup` (`TOTKRFS2`) ZSTD RomFS RAM Cache ([#66](https://github.com/STS78721/YATMB/issues/66), [#65](https://github.com/STS78721/YATMB/issues/65), [#60](https://github.com/STS78721/YATMB/issues/60), `runtime/romfs.c`, `runtime/cfg.c`):**
  - Pre-decompresses eligible `TOTKRFS2` ZSTD entries once at startup into immutable read-only RAM buffers so repeated `romfs_open()` calls on ~100 MiB `.pak` archives serve directly from memory instead of re-decompressing for `93–122 ms` mid-level and freeing on `romfs_close()`.
  - Automatically skips streaming video extensions (`.mp4`, `.usm`, `.webm`, `.bk2`, `.bik`, `.ivf`, `.m4v`), enforces RAM-aware memory budgets (`128 MiB` on `<12 GiB` RAM, `256 MiB` on `12–20 GiB` / Steam Deck, `512 MiB` on `>=20 GiB`, overridable via `romfs_cache_mb` / `YATMB_ROMFS_CACHE_MB` or disabled via `YATMB_RAM_WARM=0`), falls back cleanly to on-demand decode if an entry exceeds budget or allocation fails, and supports explicit byte-for-byte startup verification (`YATMB_RAM_VERIFY=1`).
- **Alias-Page Zero Verification, Coalesced Memory Thaw & Cached 3D Volume Staging ([#66](https://github.com/STS78721/YATMB/issues/66), `runtime/vk_memory.c`, `runtime/vk_texture.c`, `runtime/memory.c`, `runtime/main.c`):**
  - Tracks physical alias commit/unmap transitions alongside page generations so recycled large non-linear textures (`8–512 MiB`, such as 256 MiB R8 3D volumes on level re-entry) whose touched pages (up to 8 MiB scan budget) are confirmed all-zero with zero pending OS write-watch pages take the fast GPU clear path (`"remap checked"`) instead of staging a 256 MiB CPU upload. Verified by synthetic `check_volume_pages()` tests in `--selftest`.
  - Coalesces contiguous frozen 2 MiB runs in `thaw_range_locked()` (`runtime/memory.c`) into a single `plat_mem_protect()` call (cutting 64 TLB shootdowns to 1 for a 128 MiB thaw while keeping default `freeze_idle = 60`), and uses host-cached system-RAM staging (`volume_staging_cached()`) when large `>= 64 MiB` 3D volumes contain real non-zero data.
- **Stage-Wide Stereoscopic 3D Cloud Depth ([#62](https://github.com/STS78721/YATMB/issues/62), `runtime/gfx_shader.c`, `runtime/vk_exec_draw.c`):**
  - Extended SPIR-V reflection (`gfx_shader_stereo_backdrop()`) to detect **all** unlit UE5 BasePass screen-space sky/cloud backdrop shaders (`Location 0` non-zero emissive, `Locations 1–3` constant-zero GBuffer, reading `gl_FragCoord` + `c4[135]`/`c4[136]`), covering Level 1 Wildwoods (`ins=[1, 3]`), Chapter 6 (`ins=[2]`), and Book Hub / Goonie (`ins=[]`) with zero false positives on lit 3D terrain shaders.
  - Added a split-half viewport guard (`view_h <= 0.6 * pass_h` in Over/Under, `view_w <= 0.6 * pass_w` in Side-by-Side/Leia) so mono render-to-texture portals and thumbnails are never shifted.
  - Verified on Level 1 Wildwoods (`Top-Bottom, depth=100, convergence=70, ui_depth=50, 1080p`): top-left white clouds moved from **`+0 px`** (flat at screen depth) to **`+91 px`** (true infinity behind the `+76 px` green hill and `+87 px` yellow tree) with `0 px` change on Yoshi, terrain, or HUD.
  - *(Note on egg-aiming line in `#62`: verified via frame-pass capture that the green aiming dots and reticle are standard UE5 3D translucent meshes placed by the game in the foreground so grass does not occlude them; lowering Stereo Depth or adjusting Convergence reduces foreground pop-out.)*
- **Generation-Counted System Event Handles (`runtime/kernel.c`):**
  - Added monotonic handle generations (`g_h[i].gen`) checked on `kern_bind_system_event()` / `kern_signal_system_event()` so a stale host-service event binding can never close or signal a recycled live thread or object handle.

---

## SteelTemple YATMB 0.6.9 — CPU Codegen & Runtime Acceleration Stack, Faster Boot & Stage Transitions, Faster Quit

CPU codegen, runtime hot-path, and shutdown responsiveness update targeting level-transition hitch duration ([#60](https://github.com/STS78721/YATMB/issues/60)) and slow Quit Game exits ([#41](https://github.com/STS78721/YATMB/issues/41)). In local headless benchmarks, boot spikes dropped by 46%, UE5 garbage-collection pauses dropped up to 6.3×, stage-entry transition spikes dropped by 38% (from ~1,749 ms to ~1,086 ms across the two-frame transition pair — single-threaded UE5 transition GC/streaming work is still present, so please test on your setup and share feedback), and **Quit Game** hid the window in ~5.5 ms with ~333 ms process exit.

### Changes & Measured Improvements

- **Recompiled CPU Acceleration Stack (`st-recomp 0.4.0`, `runtime/cpu.h`, `runtime/dispatch.c`, `runtime/hostfn.c`, `runtime/nvn_api_core.c`):**
  - **Extended Register Promotion (`LOCALS=14`) & PLT Inline-Caching:** Promoted up to 14 hot ARM64 registers per function into native C locals (using a call-reload cost model across callee-saved and hot caller-saved registers), removed redundant `volatile` qualifiers on lifted `LD`/`ST` helpers (preserving strict-aliasing safety), compiled out profiling hooks (`FN_ENTER`) in release builds, and emitted 4-instruction AArch64 PLT inline caches so cross-module calls execute in a single cached branch.
  - **Selective Hot-Chunk ThinLTO + Sample-Guided PGO (`yatmb.afdo`):** Added cached ThinLTO (`-flto=thin` + `/lldltocache` / `--thinlto-cache-dir`) with profile-guided optimization (`-fprofile-sample-use=tools/data/yatmb.afdo`, 1,963 profiled hot functions) and front-of-`.text` hot-object ordering on the 29 hottest lifted chunks, plus universal backward-branch compiler barriers for safe ThinLTO spin-loop optimization and dual-region async preemption tracking (`runtime/kernel.c`) so virtual cores remain preemptible inside ThinLTO hot chunks.
  - **Direct Native `libm` & `libc` Fast-Leaf Dispatch:** Added O(1) fast host-slot dispatch (`dispatch_slow`) and direct leaf registration for 56 native x86-64 `libc` memory/string routines (including `ov_memcpy` NULL-source fallback safety) and `libm` math functions (`sin`/`cos`/`tan`/`exp`/`log`/`pow`/`sqrt`/`fma`, etc.).
  - **Same-TU Inlined Hot Wrapper (`same_tu_wraps`):** Cached the `ov_handheld()` configuration read and inlined the hot `f_7003a276a0` wrapper directly into its lifted chunk.
  - **Local Benchmark Results ([#60](https://github.com/STS78721/YATMB/issues/60)):** Boot frame 4 dropped from `2,276 ms → 1,226 ms` (−46%), boot UE5 GC frame 67 dropped from `384.4 ms → 61.3 ms` (`6.3×` faster), stage-entry spike pair dropped from `1,749 ms → 1,085.5 ms` (−38%, with ~526 + 560 ms of UE5 transition GC/streaming remaining), and active 3D stage gameplay measured `59.7 fps` mean (`50.0 fps` 1% low, `0` frames > 50 ms). Upgrading from `0.6.8 → 0.6.9` runs a single automatic ~4.5 s re-lift to pick up the new codegen; future `0.6.9 → 0.6.10+` runtime updates skip re-lifting and relink in ~1.6–1.9 s using the ThinLTO cache.
- **Reduced Texture-Upload Stalls, GPU-Only Pool Hash Skip & Faster Occlusion-Query Sync ([#60](https://github.com/STS78721/YATMB/issues/60), `runtime/vk_texture.c`, `runtime/vk_memory.c`, `runtime/vk_exec_xfer.c`):**
  - Switched non-critical texture uploads and `WriteTexels` transfers to asynchronous flushing (`vk_upload_flush(0)`), and guarded `upload_all_zero()` against CPU page-fault scans on large (>64 MiB) touched regions using a 64-point spaced probe — reducing local stage-entry upload peaks from `137–261 ms` down to `1.1–16.8 ms`.
  - Skipped redundant CPU page hashing on `CPU_NO_ACCESS` GPU-only memory pools (~445 MiB) and widened `page_hash64()` to an 8-way SIMD-vectorizable loop.
  - Added atomic max-fence tracking (`pending_unknown_max_fence` / `pending_any_max_fence`) with early-break exits in occlusion-query and counter sync scans.
- **Immediate Window Hide & Non-Blocking Pipeline-Cache Exit ([#41](https://github.com/STS78721/YATMB/issues/41), `runtime/gfx_window_win.c`, `runtime/gfx_window_sdl.c`, `runtime/vk_pipeline.c`):**
  - Immediately hides the game window and releases cursor clip on close (`~5.5 ms` measured hide time), skips rewriting unchanged `pipeline-cache.bin` files on exit, and uses non-blocking `trylock` cache saves (`~333 ms` measured process exit).

---

## SteelTemple YATMB 0.6.8 — Stereoscopic 3D Cloud Depth Fix, Instant Zero-Texture GPU Clear, Audio EOS Continuity, Clean Exit & Controller Trigger/Menu Settings

Bundled weekly fix release putting clouds at true infinity depth in Native Stereoscopic 3D ([#62](https://github.com/STS78721/YATMB/issues/62)), eliminating multi-megabyte untouched zero-texture upload spikes ([#60](https://github.com/STS78721/YATMB/issues/60), [#51](https://github.com/STS78721/YATMB/issues/51)), removing 64-frame audio voice end-of-stream gaps, hardening clean shutdown ([#41](https://github.com/STS78721/YATMB/issues/41)) and non-ReBAR PCIe BAR memory safety ([#64](https://github.com/STS78721/YATMB/issues/64)), and adding live trigger deadzone & controller menu shortcut controls ([#59](https://github.com/STS78721/YATMB/issues/59), [#57](https://github.com/STS78721/YATMB/issues/57)).

### Fixes & Improvements

- **Stereoscopic 3D Cloud Depth Fixed ([#62](https://github.com/STS78721/YATMB/issues/62)):**
  - Detected UE5 BasePass screen-space sky/cloud backdrop shaders (`gfx_shader_stereo_backdrop()` in `runtime/gfx_shader.c`) and applied a per-eye horizontal `View.ViewRectMin.x` shift (`+0.5 * shear * view_w`) on a scratch copy of `c4` in `runtime/vk_exec_draw.c`.
  - Painted sky and clouds now render at true infinity stereo disparity (`+46–49 px` at `depth=50, 1080p`) behind the farthest 3D islands (`+40–42 px`) instead of flat at screen depth (`0 px`) across Over/Under, Side-by-Side, and LeiaSR modes, with zero overhead or change in 2D mono mode.
- **Untouched Zero-Page GPU Clear Fast Path ([#60](https://github.com/STS78721/YATMB/issues/60), [#51](https://github.com/STS78721/YATMB/issues/51)):**
  - Updated `upload_all_zero()` in `runtime/vk_texture.c` to pass OS write-watch (`vk_mem_changed(..., since=0)`) untouched-page state from `make_fresh()` / `make_fresh_snap()`.
  - Untouched zero render targets and 3D textures `>= 256 KiB` (including 4K `31–63 MiB` targets) now clear directly on the GPU in `~0.005–0.014 ms` without CPU page-fault scans or staging deswizzle stalls (boot upload reduced from `67.1 ms` to `1.4–2.2 ms`; stage-transition upload reduced from `66.0 ms` to `14.5 ms`).
- **Audio 64-Frame End-of-Stream Gap Fix (`runtime/audren.c`, `runtime/audio_mixer.c`):**
  - Fixed voice buffer advance on `end_of_stream` when the next wave buffer is already queued, eliminating silent 64-frame audio drop clicks (`0` gaps across `2.72M` active stereo PCM frames verified in headless capture).
- **Guaranteed Clean Shutdown ([#41](https://github.com/STS78721/YATMB/issues/41), `runtime/gfx_present.c`, `runtime/vk_backend.c`):**
  - Switched exit-time replay-log flushing to a non-blocking `plat_mutex_trylock` and added a 4-second post-save-flush exit watchdog so closing the game never hangs after `frametime: exit`.
- **Non-ReBAR PCIe BAR & Storage-Image Safety ([#64](https://github.com/STS78721/YATMB/issues/64), [#56](https://github.com/STS78721/YATMB/issues/56)):**
  - Kept `vk_usnap` arenas, `vram_headroom` anchor blocks, and `scratch_aligned` buffers out of small `<= 256 MiB` non-ReBAR PCIe BAR heaps (`rebar_mib < 512`) so GPUs such as GTX 1080 Ti / non-ReBAR RTX cards never saturate heap 2.
  - Validated `VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT` before creating fallback `storage_dummy()` views and increased `RS_PTRS` from `32` to `64`.
- **Live Trigger Activation & Controller Menu Shortcut Settings ([#59](https://github.com/STS78721/YATMB/issues/59), [#57](https://github.com/STS78721/YATMB/issues/57)):**
  - Added **Trigger activation** (`trigger_deadzone = 15`, range `1..99%`) to prevent accidental `ZL`/`ZR` presses on sensitive analog triggers.
  - Added **Controller menu shortcut** (`menu_shortcut = auto | combo | touchpad | guide | f1`) in `F1 → Controls` and `yatmb.ini` so players can pick Back+Y, PlayStation touchpad, Guide/Home, or keyboard-only `F1`.
- **Pure-Rust Toolchain, Launcher & Linux Polish:**
  - Updated bundled Pure-Rust toolchain (`st-recomp`, `st-sm86-spirv`, and `st-launcher`), improved prewarm progress reporting granularity ([#55](https://github.com/STS78721/YATMB/issues/55)), added priority-first time-bounded offline compute driver warming (`pipeline-cache.bin` saved cleanly within budget instead of stalling at 99%) + `.st-prewarm-stamp` fast-skip for ~2 s RecompLauncher updates, added `TOTKRFS2` direct-NUP AOC support (`runtime/aoc_romfs.c`), and added `StartupWMClass=yatmb-launcher` + `recomplauncher.json` bundling to Linux AppImages.

---

## SteelTemple YATMB 0.6.7 — Zero-Stutter Async UE5 Particle/Effect GPL, `TOTKRFS3` Update & Relink & Guaranteed Relinking

Focused smoothness and updater release eliminating the remaining `32–150 ms` UE5 Niagara particle & scene-effect pipeline stutters ([#41](https://github.com/STS78721/YATMB/issues/41), [#51](https://github.com/STS78721/YATMB/issues/51)), fixing **Update & Relink** on external loose `romfs/` (`TOTKRFS3`) installs ([#41](https://github.com/STS78721/YATMB/issues/41)), and ensuring updates always relink `yatmb.exe` regardless of archive timestamps ([#54](https://github.com/STS78721/YATMB/pull/54)).

### Fixes & Improvements

- **Async GPL for UE5 Depth-Backed Particle & Effect Quads ([#41](https://github.com/STS78721/YATMB/issues/41), [#51](https://github.com/STS78721/YATMB/issues/51)):**
  - Expanded `scene_3d_mesh` in `runtime/vk_exec_draw.c` to include depth-backed `>= 256×256` color+depth scene passes (`ex->depth.image && ex->pass_w >= 256 && ex->pass_h >= 256 && (count > 6 || ex->color[0].image != VK_NULL_HANDLE)`).
  - UE5 Niagara instanced particle sprite quads (`6`-vertex draws into `1920×1080`, `1280×720`, `960×540`, and `512×512` `RGBA16F` + `D32S8` targets) now build asynchronously on GPL workers (`0 ms` main-thread stall instead of `32–150 ms` synchronous `one-shot` waits), while tiny (`4×4`, `32×32`) and color-only LUT/bake passes remain protected as `one-shot`.
- **`TOTKRFS3` Loose-Folder `Update & Relink` Fix ([#41](https://github.com/STS78721/YATMB/issues/41)):**
  - Added `inspect_totkrfs3_dir_path()` resolution to `run_setup_pipeline_inner()` (`crates/st-launcher/src/pipeline.rs`), so clicking **Update & Relink** (or running RecompLauncher `--prepare`) automatically locates external loose `romfs/` folders via `romfs-index.bin` instead of prompting to re-select your dump.
- **Guaranteed Relink on Update ([#54](https://github.com/STS78721/YATMB/pull/54) by `@Snyderen`):**
  - SETUP / BUILD GAME, UPDATE & RELINK, and RecompLauncher's `--prepare` step now delete the previous build in `work/build/` before linking, preventing Ninja from skipping relinking when an extracted update preserves older archive timestamps (lifted `.o` objects stay cached for a ~1.3 s relink).

---

## SteelTemple YATMB 0.6.6 — Zero-Contention Offline Driver-Cache Prewarm, Instant Quit, Full RecompLauncher Support & Launcher UX Polish

Follow-up release removing in-gameplay `VkPipelineCache` lock contention from `0.6.5` ([#41](https://github.com/STS78721/YATMB/issues/41), [#50](https://github.com/STS78721/YATMB/issues/50), [#51](https://github.com/STS78721/YATMB/issues/51)), moving GPU compute driver-cache warming offline into the Launcher's Pre-warm pass, shipping full RecompLauncher build/settings/launch support ([#45](https://github.com/STS78721/YATMB/issues/45), [#53](https://github.com/STS78721/YATMB/pull/53)), and adding live Launcher UX refreshes & startup crash hardening ([#49](https://github.com/STS78721/YATMB/issues/49)).

### Fixes & Improvements

- **Zero-Contention Offline GPU Compute Driver-Cache Prewarm & Instant Quit ([#41](https://github.com/STS78721/YATMB/issues/41), [#50](https://github.com/STS78721/YATMB/issues/50), [#51](https://github.com/STS78721/YATMB/issues/51)):**
  - Disabled in-gameplay `cs_warm_worker` by default (`runtime/vk_pipeline.c`; opt-in only via `TOTK_CS_BG_WARM=1`), eliminating the `0.6.5` `VkPipelineCache` lock contention that caused 3–4 s gameplay freezes (such as hitting the first-level `"!"` tree button), 10 s GPL library stalls, and multi-second Quit Game waits (verified ~`565 ms` clean `WM_CLOSE` exit).
  - Upgraded `yatmb.exe --warm-shaders` (`TOTK_WARM_COMPUTE_ONLY=1`) to compile across up to 16 threads using **per-thread temporary `VkPipelineCache` handles** (zero cross-thread driver lock contention), merge once via `vkMergePipelineCaches()`, persist `pipeline-cache.bin` to disk, and stamp `cs-warm.stamp` for instant skip on subsequent runs.
  - Wired `YATMBLauncher`'s **Pre-warm Shaders** button to automatically run offline GPU compute driver-cache warming right after `shader-cache.pack` completes.
- **Full RecompLauncher Integration ([#45](https://github.com/STS78721/YATMB/issues/45), [#53](https://github.com/STS78721/YATMB/pull/53) by `@Snyderen`):**
  - Play in RecompLauncher now starts `yatmb.exe` directly on Windows instead of opening `YATMBLauncher`.
  - Added headless `YATMBLauncher.exe --prepare --game <copy>` (with automatic `sync_runtime_assets()` and relink fallback when a copy moved) and wired it into `recomplauncher.json`'s `prepare` step.
  - Fixed `recomplauncher.json` INI keys to RecompLauncher's `Section/Key` format (`display/upscaler`, `frame rate/fps_limit`, `graphics/resolution`, etc.) and migrated deprecated `game` to `inputs` (accepting `.nup` or dump folder).
- **YATMBLauncher UX Polish & Startup Hardening ([#49](https://github.com/STS78721/YATMB/issues/49)):**
  - **Live status refresh:** `ExeFS`, `RomFS`, `Game Built`, and `Shaders` pills and the **Play** button now refresh automatically the instant Setup, Relink, or Pre-warm completes (while preserving Build Console Output), with high-contrast progress bar text and a completion **Play** shortcut in Setup.
  - **Copy Console button:** Added a **Copy** button (with `Copied!` feedback) next to **Clear** in Build Console Output.
  - **Auto-reload `yatmb.ini` on game exit:** Changes saved from the in-game `F1` menu now automatically appear in `YATMBLauncher` as soon as the game closes.
  - **Isolated Vulkan GPU probe & crash diagnostics:** Moved `vulkan-1.dll` adapter probing into a short-lived `--probe-gpus` subprocess (never loading/unloading `vulkan-1.dll` inside the OpenGL GUI process), added Windows SEH crash logging (`logs/launcher.log`), and added automatic safe-OpenGL retry (`vsync=off, msaa=0`) if a prior launch died before Frame 1.

---

## SteelTemple YATMB 0.6.5 — Zero-Copy Loose RomFS (`TOTKRFS3`), Instant Clean Exit, Zero-RAM Compute Cache Warming & RecompLauncher Support

Bundled weekly fix release adding zero-copy loose-folder (`romfs/`) support ([#49](https://github.com/STS78721/YATMB/issues/49)), fixing process exit hangs after closing the window ([#50](https://github.com/STS78721/YATMB/issues/50)), eliminating new-effect compute and shadow-atlas gameplay stutters ([#41](https://github.com/STS78721/YATMB/issues/41), [#51](https://github.com/STS78721/YATMB/issues/51)), adding RecompLauncher manifest support ([#45](https://github.com/STS78721/YATMB/issues/45)), and hardening video decoder queue/teardown stability.

### Fixes & Improvements

- **Zero-Copy Direct Loose-Folder (`romfs/`) Reading — `TOTKRFS3` ([#49](https://github.com/STS78721/YATMB/issues/49)):**
  - Added full `TOTKRFS3` support in `runtime/romfs.c` and `YATMBLauncher` status detection (`crates/st-launcher/src/pipeline.rs`), eliminating `FATAL: RomFS: index format` when indexing unpacked `romfs/` dump folders and letting loose-folder players run directly in-place without duplicating ~20 GB on disk (alongside `TOTKRFS2` direct `.nup` and `TOTKRFS1` packed `romfs.bin` compatibility).
- **Instant Clean Process Exit ([#50](https://github.com/STS78721/YATMB/issues/50)):**
  - Fixed `gfx_shader_fold_user_pack()` scanning and re-compressing leftover pre-`0.6.3` loose shader files on window close even when zero loose shaders were created or read during the session.
  - Added immediate early-return when no loose shaders were written/loaded, skipped files already present in `shader-cache.pack`, enforced a hard `2.5 s` exit budget, and added a one-shot `closing` guard + `vk_pipeline_stop_background()` in `gfx_window_closed()` (verified ~500 ms `WM_CLOSE` exit).
- **Zero-RAM Background Compute Cache Warming & Shadow-Atlas Stutter Fix ([#41](https://github.com/STS78721/YATMB/issues/41), [#51](https://github.com/STS78721/YATMB/issues/51)):**
  - Expanded `scene_3d_mesh` in `runtime/vk_exec_draw.c` so depth-only UE5 shadow atlases (`2048×2048`, `6144×2048`, `8192×2048` `D32_SFLOAT`) and `512×512` 3D mesh draws build asynchronously on GPL workers instead of stalling the replay thread for `60–156 ms` as `one-shot` draws (keeping `<= 6`-vertex LUT quads protected).
  - Added a one-time, zero-RAM background compute driver-cache warmer (`cs_warm_worker` on `1–4` idle-priority threads + `cs-warm.stamp`) in `runtime/vk_pipeline.c` that warms all `prio > 0` prewarmed compute shaders (including Niagara particle/effect shaders) into `pipeline-cache.bin` with ~0 MB permanent RAM retention and zero boot delay, then skips cleanly on subsequent launches.
- **RecompLauncher Manifest ([#45](https://github.com/STS78721/YATMB/issues/45)):**
  - Added `recomplauncher.json` in the repository root and release packages exposing YATMB's settings, saves, logs, and launcher entrypoints.
- **Video Decoder Hardening (`runtime/ov_codec.c`):**
  - Expanded decoder input queue (`QUEUED = 64`, high watermark `4`) with mutex-serialized `SubmissionReadyEvent` signal/clear (`ready_mu`), sync-point waiter signalling on decoder teardown/re-init (`dec_free_collect`), and `256`-slot `event_tab` capacity.

---

## SteelTemple YATMB 0.6.4 — Chapter 6 White Background Fix, Creature Naming Keyboard Dialog & External-Updater DLSS Safety

Bundled weekly fix release resolving the Chapter 6 Jam Guy Habitat white-background rendering bug ([#46](https://github.com/STS78721/YATMB/issues/46)), fixing keyboard text entry for naming creatures in the book on Windows and Linux / Steam Deck ([#47](https://github.com/STS78721/YATMB/issues/47)), hardening Streamline DLSS discovery after external launcher updates ([#48](https://github.com/STS78721/YATMB/issues/48)), and improving compressed texture format compatibility.

### Fixes & Improvements

- **Chapter 6 Jam Guy Habitat White Textures Fixed ([#46](https://github.com/STS78721/YATMB/issues/46)):**
  - Fixed `spirv_fmz()` in `runtime/vk_pipeline.c` failing to propagate `OpDecorate NoContraction` to the newly allocated inner `OpFMul` / `Fma` helper result inside `OpSelect`.
  - Without `NoContraction`, driver constant folding in `pass 0053` collapsed `(-finite) * (-inf)` from `+inf` (`1.0`) down to `0.0`, turning dark-blue shrine walls and background props paper-white under both default NVIDIA and AMD `fmz = graphics` modes.
  - Verified 1:1 in the Chapter 6 Jam Guy Habitat shrine room against the reported bug screenshot (`0` shader/pipeline errors, `0` non-Streamline validation errors, no shader-cache rebuild required).
- **Creature Naming Keyboard Input — Windows & Linux / Bazzite ([#47](https://github.com/STS78721/YATMB/issues/47)):**
  - Fixed `nn::swkbd::ShowKeyboard` reading `ShowKeyboardArg`'s work buffer from the pre-20.5 offset (`0x4d0` → `0x518`) via `GAME_QUIRK_SWKBD_SDK205` in `runtime/game_profile.c` / `swkbd.c`.
  - Updated the Windows text-entry dialog (`swkbd_win.c`) with `WS_EX_TOPMOST`, `ClipCursor(NULL)`, and `BringWindowToTop` so it never opens behind fullscreen/borderless windows or traps the cursor.
  - Added `kdialog` and `zenity` text-entry dialog support for Linux / Steam Deck / Bazzite (`swkbd_sdl.c`) using direct `fork`/`execvp` with safe fallback to the default name if neither dialog helper is installed.
- **Streamline DLSS `bin\` Fallback & Stale-Executable Warning ([#48](https://github.com/STS78721/YATMB/issues/48)):**
  - Updated `sl_shim_init()` (`runtime/sl_shim.cpp`) to fall back to `bin\sl.interposer.dll` (and load all Streamline plugins consistently from `bin\`) if an external updater extracts `Update.zip` without running root DLL sync.
  - Added a startup version mismatch warning in `runtime/main.c` that logs clearly if `yatmb.exe` is older than the `VERSION` file beside it, reminding players to run **Update & Relink** in `YATMBLauncher`.
- **Compressed Texture Format Compatibility (`vk_exec_draw.c`):**
  - Added `vk_fmt_compressed_compat()` helper and `vf.astc_bw` handling to prevent format mismatches on compressed texture draws.

---

## SteelTemple YATMB 0.6.3 — Direct In-Process Rayon Prewarm (5.5× Faster), Zstd `TKSPACK2` Shader Packs (3.5× Smaller), 99.5% First-Boot Cache Hits, Chapter 6 Ampere Opcodes & Win11 DWM-Safe Borderless

Major performance, storage, shader-compiler, and display stability update resolving offline prewarm speed/bloat and gameplay shader stalls ([#41](https://github.com/STS78721/YATMB/issues/41)), unlocking missing Chapter 6 Ampere compute opcodes ([#43](https://github.com/STS78721/YATMB/issues/43)), and bringing full Windows 11 DWM-safe fullscreen and Linux fiber-stack stability parity.

### Highlights & Verified Improvements

- **Direct In-Process Rayon Prewarm & Zstd `TKSPACK2` Shader Packs (`#41`):**
  - `st-recomp prewarm-shaders` now compiles all 84,505 UE5 shaders directly in-process across all CPU cores using `st-sm86-spirv`, compresses `.spv` / `.res.json` / `.in` payloads with Zstd level 1 in parallel (keeping 20-byte `.use` masks raw for fast startup preloading), and streams directly into `shader-cache/shader-cache.pack` (`TKSPACK2`) with **zero loose NTFS files** and **zero child-process IPC overhead**.
  - **Measured end-to-end prewarm speedup:** Drops full 84,505-shader prewarm from **`~11.2 min` (`0.6.2`) → `2.03 min` (`121.8 s` total; `63.25 s` pure compile + pack)** on a 24-thread CPU, with **`0` failures** and **`+0.00 MiB` NVIDIA `GLCache` overflow** (previously `+4.10 GiB` eviction churn). Incremental re-prewarms reuse cached entries in **`~9.7 s`** (`0` recompiles).
  - **Measured disk savings:** Shrinks `shader-cache.pack` from **`7.04 GiB` → `2.005 GiB` (`3.48×` Zstd compression, saving ~5.0 GiB on disk)**. `runtime/gfx_shader.c` reads both `TKSPACK2` and legacy `TKSPACK1` packs seamlessly and folds new runtime shaders into Zstd `shader-cache-user.pack` on clean exit (`~4 ms`).
- **99.5% First-Boot Shader Pack Hit Rate & Stutter Elimination (`#41`):**
  - Added UE5 Maxwell SPH `ImapGenericVector` vertex-attribute type inference (`attr[3/13/14/16]`) during offline prewarm and raised the lowered shader size cap from `32 KiB` → `128 KiB` (`+6,035` large UE5 shaders prewarmed), lifting first-run in-level shader pack hit rate from **`70.3%` (`455/647`) → `99.5%` (`644/647`, only 3 dynamic misses)** and cutting first-run pre-rasterization GPL build averages from `59.0 ms` → **`2.25 ms`**.
  - Fixed multi-buffer/ping-pong render target classification (`tfr_recent()` window `<= 4` frames) and excluded large `>= 640×360` depth+stencil 3D scene mesh draws (`count > 6`) from synchronous `one-shot` pipeline stalls.
  - Replaced `8` hardware `FlushFileBuffers` / `fsync` barriers per newly translated shader with non-sync cache writes (retaining full atomic `fsync` on saves and configs), raised runtime translator parallelism (`clamp(cpus/2, 2, 12)`), and gated verbose `FMZ rewrite` log spam behind `TOTK_TRACE=gfx`.
- **Instant Warm-Boot Compute Prewarm (`23.4 s / 6.1 GB` → `32 ms`):**
  - Caps UE5 boot compute prebuilding (`> 512` compute shaders) to recorded gameplay compute variants (`prio == 0`) and builds compact recorded sets synchronously across up to 24 normal-priority threads right inside `vk_pipeline_prewarm()` — cutting warm-boot compute prebuild from **`23,357 ms` / `6,066 MB` RAM → `32 ms`** (`103/103` recorded compute pipelines ready before frame 1, **`647/647 = 100%`** warm-boot pack hits).
- **Chapter 6 Ampere Opcodes & Failed-Shader Negative Caching (addresses [#43](https://github.com/STS78721/YATMB/issues/43)):**
  - Implemented Ampere SM86 lowering for `0x8a5` (`UIMAD.WIDE.U32` immediate), `0x499` (`USHF.L.U32.HI` immediate), and `0x3c4` (`REDUX.AND` / `REDUX.XOR`) in both Eglantine (`lower_to_maxwell.h`) and Pure-Rust `st-sm86` (`lower_alu.rs`), verified against all 5 failing instructions from `#43`'s log and unlocking **`+31` previously failing UE5 compute shaders** (`5,848 → 5,879 CS`, `0` failures).
  - Cached failed `NULL` shader lookups in `vk_exec_draw.c` so any unsupported shader logs once instead of stalling frames with thousands of repeated error writes.
- **Windows 11 DWM-Safe 3-Mode Fullscreen & Virtual Display Guard:**
  - Added true 3-mode `FULLSCREEN` (`0 = Windowed`, `1 = Fullscreen`, `2 = Borderless (DWM-Safe)`) across `cfg.c`, `gfx_present.c`, `gfx_window_win.c`, `gfx_window_sdl.c`, and the `F1` Display menu, plus `DWM_SAFE_FULLSCREEN=auto|0|1` (default `auto`).
  - Automatically detects Windows 11 indirect/virtual display drivers (`ParsecVDA`, `IddCx`, `VDD`, `Spacedesk`, etc.) via `monitor_is_virtual_idd()` and engages pixel-exact `WS_EX_LAYERED` + `LWA_ALPHA = 255` before `WS_POPUP` to prevent `dwmcore.dll` (`0x889800d3`) focus crash loops without breaking swapchain resolution.
- **Linux / Steam Deck x86-64 Fiber Stack Alignment Fix:**
  - Fixed `plat_fiber_new()` stack alignment in `runtime/platform/linux.c` (`top - 10` → `top - 11`) so every Linux guest fiber enters x86-64 SysV ABI-compliant (`%rsp % 16 == 8`), preventing `#GP` / `SIGSEGV` faults on `vmovaps` / `movaps`.

---

## SteelTemple YATMB 0.6.2 — Fast Incremental Per-Batch Shader Prewarm Packing & Zero-Timeout Watchdog

Resolves the `PREWARM SHADERS` step 10/10 timeout and massive loose-file buildup reported in [#41](https://github.com/STS78721/YATMB/issues/41).

### Fixes & Improvements

- **Incremental Per-Batch Shader Prewarm Packing (`#41`):**
  - `st-recomp prewarm-shaders` now folds each completed batch's loose `.spv`, `.res.json`, `.use`, and `in/*.in` files immediately into a lightweight temporary batch archive (`.batch-XXXX.pack`) and deletes the loose files before starting the next batch — cutting peak loose files on disk by ~20× (from ~314,000 down to ≤16,000) so Windows NTFS and antivirus scanners never stall late batches.
  - Final `shader-cache.pack` assembly merges all temporary batch packs in a single sequential pass while streaming live entry progress to the launcher and automatically deleting temporary batch packs on completion.
- **O(1) Prewarm Watchdog & Tuned UE5 Batch Sizing (`#41`):**
  - Replaced the 2-second recursive directory file walk (`count_files_recursive`) during prewarm with an O(1) directory timestamp check, preventing filesystem scan stalls.
  - Tuned YATMB's prewarm defaults to `batch_size = 4000`, `idle_timeout_secs = 90`, `batch_timeout_secs = 600` (with continuous progress resets during packing) so prewarming completes reliably without false watchdog timeouts.

---

## SteelTemple YATMB 0.6.1 — Pascal / GTX 10-Series CTA Register Guard, Resilient GPU Picker, Compute Breadcrumbs & Delta Shader User-Pack

Targeted stability, compatibility, and storage patch resolving Pascal/GTX 10-series compute hangs, hybrid-GPU `gpu_name` vs `gpu_index` startup mismatches, and loose runtime shader-cache clutter alongside `shader-cache.pack`.

### Fixes & Improvements

- **Pascal / Pre-Turing NVIDIA CTA Register Budget Guard (addresses [#40](https://github.com/STS78721/YATMB/issues/40)):**
  - Pre-Turing NVIDIA GPUs (Pascal GTX 10-series / Maxwell GTX 9-series, `deviceID < 0x1e00`) lack Turing+'s `UR0..UR63` uniform register file, allowing lifted `> 256`-thread UE5 compute shaders (such as `local=(512,1,1)` shader `11df27190d1e6e9b`, which sits at 127 regs/thread even on RTX 50-series) to exceed the 65,536-register CTA hardware limit and trigger `NVRM: Xid 13 (SKEDCHECK19_CTA_REGISTER_CONSUMPTION)`.
  - Automatically enables `VK_KHR_pipeline_executable_properties` on pre-Turing NVIDIA GPUs (configurable via `TOTK_PASCAL_CTA_GUARD=0|1`), verifies warp-aligned CTA register consumption for `> 256`-thread compute shaders before dispatch (keeping driver optimization enabled), and safely guards any `> 65,536`-register compute pipeline instead of hanging the GPU.
- **Always-On Lightweight Compute Dispatch Breadcrumbs & Clean `svcBreak` Diagnostics ([#40](https://github.com/STS78721/YATMB/issues/40)):**
  - Adds a zero-overhead 64-entry compute dispatch ring in `vk_crumbs.c` so any GPU hang or abort logs the exact compute shader hash, NVN 2 origin, `LocalSize`, thread count, and dispatch grid for the hung submission without needing heavy diagnostic checkpoints.
  - Cleans up `svcBreak (0x26)` crash output to print full guest backtrace and GPU diagnostics clearly instead of the misleading `svc #0x26 unknown is not implemented` message.
- **Resilient `gpu_name` Priority & Fallback GPU Selection ([#40](https://github.com/STS78721/YATMB/issues/40)):**
  - Fixes startup failures when both `gpu_name` and a stale `gpu_index` are saved in `yatmb.ini` and Vulkan device order changes between direct launch, Lutris, Steam, or PRIME (`0 = iGPU, 1 = dGPU` vs `0 = dGPU`). `gpu_name` now matches across all enumerated GPUs first, the F1 → Display GPU selector binds directly to `gpu_name`, and any unmatched/unusable saved override falls back cleanly to the best discrete GPU.
- **Clean-Exit Delta Shader User-Pack (`shader-cache-user.pack`) (addresses [#41](https://github.com/STS78721/YATMB/issues/41)):**
  - Adds dual-pack shader cache support in `runtime/gfx_shader.c`: `shader-cache.pack` (the large offline prewarm archive) remains strictly read-only, while newly translated runtime shader variants are automatically folded on clean exit into a compact `shader-cache-user.pack` delta archive (deleting loose `.spv`, `.res.json`, `.use`, and `in/*.in` files without rewriting the multi-GB base pack).
  - Logs a clear pack/loose/newly-translated cache summary on exit, and updates `st-recomp pack-shader-cache` and `YATMBLauncher` stale-cache cleanup to fold/clear `shader-cache-user.pack` cleanly.
- **Vulkan Validation Polish:**
  - Added `VK_IMAGE_USAGE_TRANSFER_SRC_BIT` to the present-stage depth proxy in `runtime/vk_temporal.c` to eliminate Streamline depth-copy validation warnings.

---

## SteelTemple YATMB 0.6.0 — Native HDR10, Stereoscopic 3D (SBS / OU / LeiaSR), 6K & 8K, 32:9 & Window Hor+/Vert+ HUD Docking, and Opt-In DLSS 5 Neural Rendering

Major visual and display expansion bringing native Unreal Engine 5 HDR10 output, true dual-view stereoscopic 3D, 6K/8K resolutions, full ultrawide & arbitrary window Hor+/Vert+ projection with HUD edge docking, and opt-in BYO-DLL DLSS 5 Neural Rendering — all keeping clean zero-config defaults (`resolution = original`, `aspect = fit`, `hud_position = 16:9`, `hdr = off`, `dlss5 = off`, `stereo = off`).

### Highlights

- **Native UE5 HDR10 Output (`#30`, by `@victoria4dx`):**
  - Drives Unreal Engine 5's native ACES ST 2084 / Rec. 2020 HDR renderer directly into 10-bit window textures and a Vulkan HDR10 swapchain (`hdr = on`, off by default), with live **Peak Brightness** (`400–4000 nits`), **Paper White** (`80–500 nits`), and **Interface Brightness** (`80–500 nits`) sliders in F1 → Display and YATMBLauncher.
  - Colour grading, spatial scalers (FSR 1.0, NIS, MAKO), Optical-Flow FG, Frame Warp, F1 menu overlay, and PNG screenshots all handle PQ / ST 2084 values natively; `hdr_frame_is_pq()` ensures 10-bit temporal targets stay active even at `10000 nits`.
- **Native Stereoscopic 3D — Side-by-Side, Over/Under & LeiaSR (`#39`, by `@victoria4dx`):**
  - Renders true dual-eye views natively in Unreal Engine 5 (`stereo = sbs | ou | leia`, off by default), with live **Depth**, **Convergence**, **Interface Depth**, and **Eye Swap** controls in F1 → Display and YATMBLauncher.
  - **LeiaSR / Acer SpatialLabs:** Interleaves directly via Vulkan–D3D11 shared textures and timeline fences using the display maker's installed runtime (with HDR10 passthrough when HDR is active).
  - Per-eye temporal upscaler history across **DLSS**, **AMD FSR 4 / 3.1** (including right-eye colour, depth, and motion-vector cropping), and **Intel XeSS**, plus the `nvnDlssNetworkBuilderGetStorageSize` fix so live output-size changes resize the upscaler cleanly without right-edge clipping.
- **Native 6K (`6144x3456`) & 8K (`7680x4320`) Internal Resolutions (`#31`, by `@victoria4dx`):**
  - Adds `3456p (6K)` and `4320p (8K)` internal resolution tiers for Unreal Engine 5 (`NS2_RESOLUTION`) and output sizes in F1 → Display and YATMBLauncher.
  - Dynamically grows the UE5 application pool from 9 GiB to 22 GiB (or 26 GiB on 32 GB+ GPUs via `vk_vram_bytes_early()`) whenever the frame exceeds `3840x2160` pixels.
- **32:9 Super Ultrawide, `aspect = window` (Hor+/Vert+), and HUD Edge Docking (`#33` by `@victoria4dx`, `#37` by `@simonwjackson`):**
  - Adds `32:9` Super Ultrawide (`3840x1080`, `5120x1440`, `7680x2160`), fullscreen `auto` monitor-aspect detection before window creation, and an 8K total-pixel cap (`7680x4320`) for wide shapes.
  - Adds `aspect = window` so arbitrary wide, ultrawide, narrow, or tall windows render natively with unified Hor+ / Vert+ camera projection (`f_7002424940`) across `window`, `21:9`, `32:9`, `16:10`, and `auto` (eliminating 16:9 camera pillarboxing in levels).
  - Adds **HUD Position** (`hud_position = 16:9 | edges`) in F1 → Graphics and YATMBLauncher: keeps UI crisp on narrow windows via `hud_plan`, optionally docks UMG HUD elements to screen edges/corners (`f_7000793340`) while keeping off-screen hidden counters off-screen, and preserves 16:9 aspect ratio on full-window title movies.
- **Opt-In BYO-DLL DLSS 5 Neural Rendering (`#32`, by `@victoria4dx`):**
  - Runs NVIDIA's DLSS 5 Neural Rendering model over temporal upscaler output (`dlss5 = on`, off by default) when the player places their own `nvngx_dlssnr.dll` next to `yatmb.exe`, sharing Streamline's NGX session safely with Style, Model Preset, Intensity, Local Structure, and Local Tone controls. No proprietary DLLs are bundled or downloaded.
- **Memory-Readability Wraparound Test Suite (`#38`, by `@simonwjackson`):**
  - Adds `tests/mem_readable_check.{c,py}` validating `plat_mem_readable()` across mapped, unmapped, partially mapped, and `2^64`-wrapping ranges at `-O0` and `-O2`, plus `tests/hud_plan_test.{c,py}` and `tools/hud_plan_render.py`.

### Community Contributors

Huge thanks to **`@victoria4dx`** (`#30`, `#31`, `#32`, `#33`, `#39`) and **`@simonwjackson`** (`#37`, `#38`) for these major display, ultrawide, HDR10, 3D, and testing contributions!

---

## SteelTemple YATMB 0.5.1 — Direct-`.nup` Zstd Shader Prewarming Fix (#36), Cutscene Decode & Runtime Hardening

Targeted stability & tooling patch fixing direct-`.nup` shader prewarming and hardening runtime memory/sampler/video paths across Windows, Linux, and Steam Deck.

### Fixes

- **Fixed Direct-`.nup` Shader Prewarming Error (`with_region requires uncompressed RAW entry (got zstd)`) (fixes [#36](https://github.com/STS78721/YATMB/issues/36)):**
  - Updated `st-recomp prewarm-shaders` (`crates/st-shaders/src/containers/romfs.rs`) to stream-decompress zstd-compressed containers (such as `PJ045/Content/Paks/PJ045-Sage.pak`) inside `TOTKRFS2` direct-`.nup` dumps into an auto-cleaned temporary file for lock-free random-access scanning with constant memory usage (~512 KB), and added `TOTKRFS3` loose-folder index support.
- **Hardened Memory-Readability Range Checks (`runtime/platform/win32.c`, `runtime/platform/linux.c`):**
  - Guarded `plat_mem_readable(addr, n)` against 64-bit address wraparound past `2^64` on both Windows and Linux.
- **Vulkan Sampler Compare-Mode Compliance (`runtime/vk_texture.c`):**
  - Cached non-compare (`compareEnable = VK_FALSE`) sampler variants for ordinary color lookups and guarded `NVN_COMPARE_FUNC_NEVER` fallbacks on auto-compare shadow samplers.
- **Optimized Host VP9 Cutscene Decoding (`runtime/ov_codec.c`):**
  - Added SSE2-vectorized NV12 UV interleaving (`x86-64-v2` safe), `O(1)` frame buffer swaps, non-blocking decode overlap off the consumer mutex, and capped `libvpx` tile threads so audio and render threads stay unstarved.

---

## SteelTemple YATMB 0.5.0 — Tier 1 UE5 Hybrid Frame Generation, All-Vendor FG/Low-Latency Parity, FSR 3.1 Crash Fix & 4–6 GB VRAM Guard

Major graphics, stability, and hardware-compatibility release fixing all reported `0.4.0` gameplay issues (`#27`, `#28`, `#29`) and bringing *Yoshi and the Mysterious Book* to complete all-vendor Tier 1 Hybrid Frame Generation parity.

### Highlights

- **Fixed Wobbly / Distorted Frame Generation & Added Complete All-Vendor FG / Low-Latency Stack (fixes [#27](https://github.com/STS78721/YATMB/issues/27)):**
  - **Tier 1 UE5 Hybrid Depth + Motion Vectors:** Routes *Yoshi and the Mysterious Book*'s native UE5 NVN2 `EvaluateDlss` depth and motion vectors directly into **NVIDIA DLSS-G 2×–6× MFG** and **AMD Native Vulkan FSR Frame Generation**, eliminating optical-flow wobble across storybook pages and fast motion.
  - **AMD Native Vulkan FSR Frame Generation (`vk_fsr_fg.cpp` + `fsr_fg_hud_gate.comp`):** Added FidelityFX SDK 2.4.0 native Vulkan FSR FG (`FSR 4.0.2 ML / 3.1.6`) with 4-slot committed Tier 1 frame ring, exact viewport `generationRect`, F1 menu pause, pre-ImGui `HUDLessColor` overlay snapshot, and a render-res 2D HUD gate shader (`~0.04 ms`).
  - **Intel XeSS-FG 3.0 & Intel XeLL (`vk_xefg.cpp`):** Added Intel XeSS Frame Generation and Xe Low Latency via zero-dependency Windows Vulkan→DX12 shared timeline-fence interop.
  - **Upgraded Universal Present-Stage Optical Flow (`temporal_mv.comp` v2) & GPU-Timestamp Pacing:** Upgraded fallback optical flow to 4×4 tile search (`±32 px`), 5-tap median smoothing, periodic-grid ambiguity detection, and DLSS 4 Secondary AI OFA `65504.0` handoff, plus GPU-timestamp-compensated `8.333 ms` half-frame pacing for Optical-Flow FG.
  - **OLED VRR Flicker Guards & Cross-Vendor Swapchain Safety:** Disabled NGX `useAutoExposure` on SDR frames, gated the Reflex VRR-ceiling cap cleanly under `FIFO`, eliminated Streamline `presentCommon()` conflicts when pairing `DLSS` with `AMD FSR-FG` / `Intel XeSS-FG`, added fullscreen startup swapchain guards, and hardened clean Windows exit (`TerminateProcess` preventing `0xc0000005` Streamline teardown crashes).
- **Fixed FSR 3.1 Instant / Mid-Cutscene Crashes (fixes [#28](https://github.com/STS78721/YATMB/issues/28)):**
  - Added atomic `nvn2_ever` + `vk_present_drain()` permanent replay-thread ownership handoff across `vk_fsr4.cpp`, `vk_xess.cpp`, and `vk_dlss.c` so H.264 cutscenes pausing UE5 `EvaluateDlss` never let the present thread destroy/recreate the active upscaler context out from under the replay thread.
  - Moved `rec_drain()` directly before native upscaler dispatch, guarded `vkDeviceWaitIdle` with `vk_queue_lock()`, copied `VkTexImage` descriptors by value with format/handle validation, and auto-recreated the FSR context whenever dynamic render resolution exceeds `maxRenderSize`.
- **Fixed Half-FPS Drops & Low-Res Blur on 4–6 GB VRAM GPUs After Level Transitions (fixes [#29](https://github.com/STS78721/YATMB/issues/29)):**
  - Automatically disables `256 MiB` background VMA headroom pre-allocation on `<= 4.5 GiB` discrete GPUs (and shrinks large VMA blocks to `64 MiB` on `<= 6 GiB` GPUs) so 4 GB cards like the GTX 1650 stay below Windows DWM's ~3.2 GiB VRAM ceiling instead of spilling permanently to PCIe System RAM.
  - Excluded `<= 256 MiB` BAR heaps from main VRAM accounting, lowered released-texture & cold-mirror eviction thresholds to `75%` of real `VK_EXT_memory_budget` `heapBudget` on `<= 6 GiB` GPUs (`mirror_evict_cold()` + 180-submit cooldown), and locked/clamped UE5 `r.DynamicRes.MinScreenPercentage` (`75%` stock floor, exact lock when user sets explicit resolution) to eliminate `640×360` blurriness.
- **Universal `x86-64-v2` Runtime & Full Cross-Platform Parity:**
  - Verified `0` unguarded AVX/AVX2/BMI/FMA instructions in `libyatmbrt.a`, clean `fifo`/`fsr`/`fg=off`/`framewarp=0` fresh-install defaults, updated **YATMBLauncher** with Intel XeLL and all 4 FG modes, and full **Linux / Steam Deck `x86_64` AppImage** parity.

---

## SteelTemple YATMB 0.4.0 — Multi-Vendor Upscaling, Frame Generation, Low-Latency Parity, Ultrawide & Direct `.nup` RomFS

Major feature, graphics, and performance milestone delivering full multi-vendor upscaling, frame generation, low-latency, ultrawide, and direct in-place `.nup` storage alongside proven runtime stability and discrete-GPU fixes.

### Highlights

- **Multi-Vendor Temporal & Spatial Upscaling Suite (#21):**
  - **NVIDIA DLSS 4 / 4.5 Super Resolution (Streamline 2.14.16):** Hooks directly into *Yoshi and the Mysterious Book*'s native UE5 `nvnCommandBufferEvaluateDlss` pass with real HDR color, reverse-Z depth, motion vectors, and jitter (`Native AA / DLAA`, `Ultra Quality`, `Quality`, `Balanced`, `Performance`, `Ultra Performance`) plus selectable AI model presets (**Auto**, **Transformer 2 M/L**, **Transformer K**, **CNN F**). Works on RTX 20/30/40/50 GPUs on Windows.
  - **AMD FSR 4 (4.1.2 ML) & AMD FSR 3.1 (3.1.6) — Windows, Linux & Steam Deck:** Powered by AMD FidelityFX SDK 2.4.0 (`amd_fidelityfx_loader_vk.dll` + `amd_fidelityfx_upscaler_vk.dll` on Windows; native Linux `.so` and bundled MIT `libffx_vk_linux.so` PE bridge on Linux / Steam Deck with zero Wine/Proton required). Automatically selects FP8 (RDNA 4), Full INT8 (RDNA 3), Navi 2 INT8 (RX 6000), or INT8 Lite (Steam Deck Van Gogh / handhelds / non-AMD Vulkan GPUs), with automatic fallback to FSR 3.1.6 and adjustable RCAS sharpness.
  - **Intel XeSS 2 (2.0.2):** Native Vulkan temporal upscaling (`libxess.dll` 2.0.2.68) hooked directly into the UE5 temporal pass on Windows across Intel Arc (XMX), NVIDIA, and AMD (DP4a) GPUs.
  - **AMD FSR 1.0 (EASU + RCAS), NVIDIA NIS & MAKO Spatial Scaler:** Universal pure-Vulkan compute spatial scalers working across all GPUs (Windows & Linux / Steam Deck), with **AMD FSR 1.0** as the clean zero-config default.
  - **UE5 Native Render Scale (`r.ScreenPercentage`):** Fine-grained native UE5 TSR resolution scaling alongside `original`–`2160p` (4K) presets.
- **Multi-Vendor Frame Generation (#22):**
  - **NVIDIA DLSS Frame Generation & Multi-Frame Generation (`2×` / `3×` / `4×` / `6×` MFG):** Powered by Streamline 2.14.16 (`sl.dlss_g.dll` + `nvngx_dlssg.dll`) on RTX 40/50 GPUs with automatic pause while menus are open.
  - **Universal GPU Compute Optical-Flow Frame Generation (`2×` / `3×` / `4×`):** Pure-Vulkan compute optical-flow frame interpolation (`vk_fg.c`) working on **all Vulkan GPUs** (NVIDIA RTX 20/30/40/50, AMD Radeon, Intel Arc, Steam Deck & Linux) with zero external DLLs.
- **Low-Latency & Experimental Reflex 2 Frame Warp:**
  - **NVIDIA Reflex (`Off` / `On` / `On + Boost`):** Native `VK_NV_low_latency2` and Streamline Reflex/PCL markers with 3×+ MFG pacing protection.
  - **AMD Anti-Lag 2 (`Off` / `On`):** Native `VK_AMD_anti_lag` hardware pacing for AMD Radeon GPUs and Steam Deck.
  - **Frame Warp (Reflex 2 — Experimental, Off by Default):** Pure-Vulkan late camera reprojection (~0.09 ms at 4K) working across NVIDIA, AMD, Intel, and Steam Deck. Explicitly marked **Experimental** in both the F1 menu and YATMBLauncher and strictly **Off by default** on clean installs.
- **Native Ultrawide & 16:10 Display Support (#17):**
  - Added native **21:9 Ultrawide** (`2560x1080`, `3440x1440`, `5120x2160`), **16:10** (`1280x800` Steam Deck, `1920x1200`, `2560x1600`), and **Auto (Display)** aspect/resolution options in both the F1 menu and YATMBLauncher.
- **Direct In-Place `.nup` RomFS & Setup Safety (#18, #23):**
  - Added `TOTKRFS2` direct container indexing so players using a `.nup` dump can read RomFS in place without duplicating ~20 GB of extracted files on disk (100% backward compatible with existing `romfs_packed/` installations).
  - Added a setup guard in `st-recomp pack-romfs` that immediately catches standalone `romfs.bin` folders missing their companion `index.json` with a clear error message.
- **Single-File `shader-cache.pack` (`TKSPACK1`) & Faster Shader Prewarm (#25):**
  - Added Pure-Rust `pack_shader_cache` directly inside `st-recomp prewarm-shaders` (and standalone `st-recomp pack-shader-cache --dir <shader-cache>`), automatically folding hundreds of thousands of loose `.spv`/`.res.json`/`.use`/`in/*.in` files into a **single binary `shader-cache/shader-cache.pack` file** — eliminating NTFS cluster bloat and speeding up startup shader loading.
  - Raised shader prewarm batch size from `2000` to `8000` (`4×` fewer Vulkan/translator restarts during prewarm).
- **Critical Stability & Discrete GPU Performance Fixes (#20, #24, #26):**
  - **Fixed Screen Tearing with V-Sync & DLSS Frame Generation on VRR / Fixed-Refresh Displays:** Switched the default presentation mode to tear-free **`fifo` (V-Sync)**, stopped overriding `FIFO` to `MAILBOX` when Streamline DLSS-G is active, and added NVIDIA's official G-SYNC / VRR ceiling cap (`Hz − Hz²/3600`, e.g., `116 fps` at `120 Hz`, `138 fps` at `144 Hz`, `224 fps` at `240 Hz`) via Streamline Reflex `frameLimitUs` while DLSS-G is generating so presented frames stay cleanly inside the display's VRR window without tearing.
  - **Fixed Long-Session Render Target View Crash (`format 44`) (#26):** Strictly restricts attachment `VkImageViewUsageCreateInfo` to attachment-only usage bits, automatically evicts released textures and collects deferred views on `VK_ERROR_OUT_OF_DEVICE_MEMORY` / `HOST_MEMORY` before retrying `vkCreateImageView`, and degrades gracefully instead of aborting multi-hour sessions (e.g., Chapter 3 Bowser Jr fight).
  - **Fixed RTX 3080 / NVIDIA `610.88+` `VK_ERROR_DEVICE_LOST` (#24):** Rewrites NVIDIA `IABS` SPIR-V patterns cleanly in `st-sm86-spirv` and invalidates stale shader caches automatically via `ns2_xlate.id`.
  - **Fixed Non-ReBAR Discrete GPU Low FPS (`8–16 FPS`) (#20):** Guards Vulkan 1.4 `host_image_copy` (`VK_IMAGE_USAGE_HOST_TRANSFER_BIT`) on discrete GPUs unless `identicalMemoryTypeRequirements == VK_TRUE` and full ReBAR (`>= 512 MiB`) are present and Streamline is not interposing, and auto-repairs accidental `memory = import` configs back to `auto` (`mirror` on discrete GPUs, `import` on UMA/iGPUs).
  - **Runtime Smoothness & Stutter Reduction:** Piggybacked async fence readbacks (`wb_at_fence`), fence-tracked pool teardown (`pool_fini` + `vk_present_drain_range`), async save commits, VRAM-aware ASTC BC1 auto-compression, 256 MiB reusable staging pool, and verified `x86-64-v2` (SSE4.2) runtime archive (`0` unguarded AVX/AVX2/BMI instructions).
- **Clean Hardware-Agnostic Defaults:**
  - Fresh installs default cleanly to `1920x1080` windowed, `resolution = original`, `aspect = fit`, `vk_present = fifo` (V-Sync), `upscaler = fsr`, `fg_mode = off`, `reflex = off`, `antilag2 = off`, `framewarp = 0` (Off), `memory = auto`, `fps_limit = 60`, and Storybook Meadow F1 menu theme.

### Install & Update

- **From `0.3.0+` (Windows & Linux):** Click **Check Updates** in **YATMBLauncher**, then **Update & Relink v0.4.0**. Saves, `yatmb.ini`, dumps, and mods are kept.
- **New install (Windows):** Run `SteelTemple-YATMB-0.4.0-Full-Setup-Wizard.exe` or extract `SteelTemple-YATMB-0.4.0-Portable-StandAlone.zip`.
- **Linux & Steam Deck:** Download `SteelTemple-YATMB-0.4.0-x86_64.AppImage`, `chmod +x` it, and run it.

---

## SteelTemple YATMB 0.3.6 — Discrete GPU Performance Hotfix

Quick hotfix for the Vulkan 1.4 fast path introduced in `0.3.5`.

### Fixes

- **Fixed possible frame-rate drops on discrete graphics cards:** The direct VRAM-to-CPU texture readback path (`vkCopyImageToMemory`) reads video memory over PCIe at uncached speed. On desktop NVIDIA, AMD and Intel Arc cards this could stall rendering when the game reads larger textures back. On discrete GPUs these readbacks now go through the GPU's copy engine again; integrated GPUs and Steam Deck (shared memory) keep the direct path.
- **All other Vulkan 1.4 gains stay active:** direct CPU-to-VRAM texture uploads (`hostImageCopy`), inline shader modules (`maintenance5`), `maintenance6` and zero-copy byte index buffers (`indexTypeUint8`).
- Override for testing: `TOTK_VK14_HOST_READBACK=1` (force on) or `=0` (force off).

### Install & Update

- **From `0.3.0+` (Windows & Linux):** Click **Check Updates** in **YATMBLauncher**, then **Update & Relink v0.3.6**. Saves, `yatmb.ini`, dumps and mods are kept.
- **New install (Windows):** Run `SteelTemple-YATMB-0.3.6-Full-Setup-Wizard.exe` or extract `SteelTemple-YATMB-0.3.6-Portable-StandAlone.zip`.
- **Linux & Steam Deck:** Download `SteelTemple-YATMB-0.3.6-x86_64.AppImage`, `chmod +x` it and run it.

---

## SteelTemple YATMB 0.3.5 — Automatic Vulkan 1.4 Fast-Path & Universal SSE4.2 CPU Support

Performance, hardware-reach, and rendering efficiency update introducing an automatic **Vulkan 1.4 fast-path** (with seamless fallback to Vulkan 1.3) alongside **universal SSE4.2 (`x86-64-v2`) & auto-AVX2 (`x86-64-v3`) CPU compatibility** for older processors.

### Highlights

- **Automatic Vulkan 1.4 Fast-Path (Auto-Fallback to Vulkan 1.3):**
  - Automatically negotiates `VK_API_VERSION_1_4` when both the system loader and GPU driver support Vulkan 1.4, and falls back cleanly to Vulkan 1.3 on older GPUs or drivers (disable anytime with `TOTK_VK14=0`).
  - **`hostImageCopy` Direct CPU-to-VRAM Texture Uploads:** Streams uncompressed and BCn/ASTC textures directly from CPU memory into GPU-tiled VRAM (`vkCopyMemoryToImage`) with zero-submit host layout transitions (`vkTransitionImageLayout`), bypassing staging buffer copies and queue submits.
  - **`hostImageCopy` Zero-Submit VRAM-to-CPU Readbacks:** Performs direct host-side texture readbacks (`vkCopyImageToMemory`) whenever a texture's GPU write fence has already completed, eliminating staging buffers and extra command submissions.
  - **`maintenance5` Inline Shader Modules & `maintenance6`:** Chains `VkShaderModuleCreateInfo` directly onto graphics, Graphics Pipeline Library, and compute pipeline creation, eliminating `vkCreateShaderModule`/`vkDestroyShaderModule` churn during shader loading and warmup.
  - **Zero-Copy `indexTypeUint8` Byte Index Buffers:** Feeds 8-bit guest index buffers natively to Vulkan via `VK_INDEX_TYPE_UINT8`, skipping CPU-side 8-to-16-bit widening copies.
  - Verified with **0 Vulkan validation errors** under `TOTK_VK_VALIDATION=1` on cold pipeline caches (`mean 59.6 fps`, `1% low 55.6 fps`).
- **Universal SSE4.2 (`x86-64-v2`) & Auto-AVX2 (`x86-64-v3`) CPU Support (#16):**
  - Shipped prebuilt runtime libraries (`libyatmbrt.a`) now target **`x86-64-v2` (SSE4.2)** (`0` AVX2/FMA/BMI2 instructions), resolving `STATUS_ILLEGAL_INSTRUCTION` (`0xC000001D`) crashes on older non-AVX2 CPUs (e.g., Intel Core i7-3xxx / Xeon / AMD FX).
  - Both `st-recomp` (Windows Pure-Rust pipeline) and `tools/build_game.py` (Linux/Steam Deck AppImage & source builds) automatically detect AVX2+FMA+BMI2+F16C at build time: modern CPUs compile lifted game code at full `x86-64-v3` speed while older CPUs automatically target `x86-64-v2` (overrideable via `ST_CPU_ARCH=v2|v3`).
- **Clean Zero-Config Defaults:** No personal `.ini` settings, saves, shader caches, or game files are bundled.

### Install & Update

- **From `0.3.0+` (Windows & Linux):** Click **Check Updates** inside **YATMBLauncher** for 1-click in-app updates, then click **Update & Relink v0.3.5** to link the updated Vulkan 1.4 & SSE4.2 runtime into your existing built game (your saves, `yatmb.ini`, dumps, and mods are preserved).
- **New Install (Windows):** Run `SteelTemple-YATMB-0.3.5-Full-Setup-Wizard.exe` (no admin required) or extract `SteelTemple-YATMB-0.3.5-Portable-StandAlone.zip`.
- **Linux & Steam Deck:** Download `SteelTemple-YATMB-0.3.5-x86_64.AppImage`, make it executable (`chmod +x`), and launch directly (no Proton or system compilers required).

## SteelTemple YATMB 0.3.4 — Linux / Steam Deck GPU Hang Fix, Wave64 Shaders, SSA Shader Optimizer & UMA Memory Fix

- **Fixed Linux / Steam Deck / AMD RADV 3D GPU Hang (`VK_ERROR_DEVICE_LOST -4`) (#6):**
  - Fixed shadow-storage CPU/GPU synchronization in `runtime/vk_memory.c`, `runtime/vk_exec_draw.c`, and `runtime/vk_exec_xfer.c`: recording a GPU write into a transient pool no longer self-blocks `vk_mem_shadow_sync()` from syncing CPU-initialized indirect draw arguments into the shadow buffer before submission.
  - Added byte-exact 3-way CPU/GPU shadow diff tracking (`r->sbase`) and extended `runtime/shaders/mirror_diff_wb.comp` with a 1-bit-per-4 KiB-page dirty bitmask so guarded unbounded storage-buffer writes sync cleanly back to guest memory in both `mirror` and `import` modes without clobbering adjacent CPU bytes on shared 4 KiB pages.
  - Re-enabled lazy shadow pool allocation (`TOTK_POOL_LAZY`) under shadow storage, reducing active shadow RAM footprint by over **1 GiB** (`1,292 MiB → 243.6 MiB`).
- **Reduced Integrated / UMA GPU Memory Overhead (Steam Deck, Radeon 890M, Handhelds & Laptops):**
  - Automatically disables background 256 MiB spare VMA headroom blocks on integrated / unified-memory (`UMA`) GPUs in `runtime/vk_headroom.c` (saving up to ~4.75 GiB of shared system RAM on Steam Deck and AMD/Intel iGPUs while keeping discrete GPUs unaffected; overrideable with `TOTK_VRAM_HEADROOM=1`).
- **Pure-Rust SM86 Shader Compiler SSA Optimizer & Wave64 (`subgroup > 32`) Fixes:**
  - Added the SPIR-V SSA optimization pass (`opt.rs`) and `uvec4[4096]` UBO constant-buffer lowering to `bin/ns2_xlate` (`st-sm86-spirv`), improving runtime shader efficiency across Windows and Linux.
  - Fixed all four Wave64 (`subgroupSize = 64`) subgroup instructions for Mesa RADV vertex/fragment/geometry stages (`SR_LANEID` 32-lane warp masking, `SR_LANEMASK_*` `.x`/`.y` half-warp word selection, half-warp ballot `VOTE`, and 32-lane `ClusteredReduce` for `REDUX`).
  - Automatic shader-cache invalidation via updated `ns2_xlate.id` ensures existing installations transparently recompile shaders on first launch.

## SteelTemple YATMB 0.3.3 — Intel Arc Crash Fix, Handheld Controls Fix & Native 5.1 Surround Sound

- **Fixed Intel Arc Crash on Launch / Vulkan Pipeline Cache Race (#14):**
  - Added a reader-writer lock (`cache_rw`) around `VkPipelineCache` creation and serialization in `runtime/vk_pipeline.c` so background GPL/compute prebuild threads never race `vkGetPipelineCacheData()`.
  - Fixed `autosave_once()` so the first disk pipeline cache save waits a full 20 seconds instead of firing ~500 ms after window creation during boot prebuild.
  - Automatically skips `vkGetPipelineCacheData()` disk serialization on Intel Vulkan drivers (relying on Intel's native driver shader cache) to eliminate `igvk64.dll` `0xc0000005` crashes on Intel Arc GPUs, and added `pipeline_cache = off` (`YATMB_PIPELINE_CACHE=off`) opt-out support.
  - Suppressed false `AMD Anti-Lag 2 -> ON (DRIVER_PACING)` logging/activation on non-AMD GPUs in `runtime/gfx_present.c`.
- **Fixed Gamepad & Keyboard Lockout in Handheld Mode (#11):**
  - Updated `runtime/ov_input.c` to track supported Npad IDs via a bitmask and keep Player 1 (`NpadId::No1` / full-key controller) connected when `operation_mode = handheld` is selected on UE5 titles, keeping gamepads and keyboards responsive in both Docked and Handheld modes (including live mode switches).
- **Added Native 5.1 Surround Sound Support (#13):**
  - Implemented true 6-channel discrete 5.1 LPCM output (`FL, FR, C, LFE, RL, RR` matching SDL3's 6-channel layout 1:1 with zero artificial upmixing of stereo BGM) across both `audren:u` (`runtime/audio_mixer.c`) and UE5 `NintendoAudioMixer` (`runtime/audout.c`, including 6-channel `OpenAudioOut` and exact-rational Catmull-Rom `nn::audio::*Resampler*` processing).
  - Configurable via **YATMBLauncher -> Settings -> Audio Channels**, in-game **F1 -> Sound -> Audio channel format**, or `audio_channels = stereo | 5.1 | auto` in `yatmb.ini` (defaults cleanly to `stereo` on fresh installs).
- **Initial Linux & Steam Deck Release (`x86_64` AppImage) (#6):**
  - Added a self-contained 100% Pure-Rust **`SteelTemple-YATMB-0.3.3-x86_64.AppImage`** built against Steam Runtime 3 (`sniper` glibc 2.31) with zero Python and zero `.NET` dependencies.
  - Bundles `YATMBLauncher`, `st-recomp`, `ns2_xlate` (`st-sm86-spirv`), `libyatmbrt.a` (with bundled LGPL FFmpeg H.264 movie decoding), SDL3, Ninja, LLVM Clang/lld, and a pruned Steam Runtime 3 sysroot so Linux and Steam Deck users can lift and link `yatmb` natively without installing system compilers.
  - Separates the read-only AppImage bundle from writable per-user data (`~/.local/share/SteelTemple-YATMB`, overridable via `YATMB_DATA_DIR`), supports `--play` for SteamOS Gaming Mode launch shortcuts, and includes built-in AppImage 1-click self-updates.

## SteelTemple YATMB 0.3.2 — Slow-Drive RomFS Packing & Extended UE5 Shader Prewarm Coverage

- **Fixed 300 s Watchdog Timeout When Packing Large RomFS Files on HDD / External Drives (#12):**
  - Added throttled `stderr` progress heartbeats (every `256 MiB` or `3 s`) to `st-recomp.exe pack-romfs` and `extract-nup` so multi-gigabyte UE5 containers (such as the 5+ GB `PJ045-Sage.ucas`) continually report live progress on slower mechanical HDDs and USB drives without tripping the launcher's idle watchdog.
- **Expanded UE5 IoStore Prewarm Coverage to 32 KiB Shaders (#9):**
  - Raised the UE5 IoStore shader prewarm size cap from `16 KiB` (`16384`) to `32 KiB` (`32768`), expanding **Prewarm Shaders** coverage from ~62,000 shaders to **78,470 / 84,505 IoStore shaders (`92.9%` overall, `99.3%` of vertex shaders)** so heavier late-stage/material shaders warm upfront rather than during gameplay.

## SteelTemple YATMB 0.3.1 — Shader Prewarm, 2.4GHz Controller, DualSense Menu & Logging Fixes

- **Fixed UE5 Shader Prewarm Stutters & Enabled UE5 IoStore Prewarm:**
  - Fixed a depth-clip state mismatch in `vk_pipeline.c` (`depth -w..w 0` vs `1`) that caused vertex stage libraries warmed by `--prepare-shaders` to miss the Vulkan driver cache during gameplay.
  - Enabled full UE5 IoStore (`.utoc/.ucas`) shader scanning during **Prewarm Shaders** (`batch_size = 2000`, `max_code_bytes = 16384`, covering 62,000+ material, Niagara, and global shaders instead of `.pak`-only shaders).
  - Updated the bundled Pure-Rust SM86 → SPIR-V shader compiler (`bin/ns2_xlate.exe`) with direct `OpReturn` emission, dead-branch elimination, and texture LOD query fixes for dramatically faster Vulkan pipeline compilation.
- **2.4GHz Wireless Controller Dongle & Multi-Gamepad Fix:**
  - Added multi-gamepad tracking (up to 8 simultaneously connected SDL gamepads) with automatic active-input promotion so secondary/companion HID interfaces on 2.4GHz dongles (such as GameSir Cyclone 2) never shadow the real XInput controller.
  - Added **`Controller backend`** (`pad_backend = auto | xinput | all`) in `yatmb.ini` and **F1 → Controls** (XInput-only mode disables RawInput, HIDAPI, WGI, DirectInput, and GameInput when needed on Windows 11).
- **DualSense Controls in F1 Menu:** Exposed native Sony DualSense toggles (**DualSense**, **Haptics**, and **Adaptive Triggers**) directly under **F1 → Controls** (`dualsense = 1` in `yatmb.ini`).
- **Always Write `logs/yatmb.log`:** Fixed `runtime/main.c` skipping `logs/yatmb.log` whenever a launcher (such as RecompLauncher) redirects `stderr`, ensuring players always have a gameplay log ready to attach for bug reports.

## SteelTemple YATMB 0.3.0 — 100% Pure-Rust Pipeline & SM86 Shader Compiler

- **100% Pure-Rust SM86 Shader Compiler (`st-sm86-spirv`):** Replaced the legacy C#/.NET shader translator with a native Rust Ampere SM86 → Vulkan 1.3 SPIR-V compiler (`bin/ns2_xlate.exe`), fixing storybook rendering glitches, eliminating `.NET` dependencies, and dramatically speeding up shader compilation and frame pacing.
- **Built-In 1-Click GitHub Auto-Updater:** Added in-app update checking, SHA-256 verification, and rollback-safe upgrade installation to `YATMBLauncher.exe` (preserving saves, `yatmb.ini`, dumps, and mods).
- **Automatic Translator Sync & 1-Click Relink:** Upgrading from `0.1.x` or `0.2.0` automatically syncs `ns2_xlate.exe`/`ns2_xlate.id`, clears stale pipeline caches, removes obsolete legacy `python/` directories, and exposes a 1-click **Update & Relink v0.3.0** button.
- **F1 Menu Theme Selector in Launcher:** Added direct F1 Menu Theme selection (**Storybook Emerald Forest**, **Light (White)**, **Dark (Black)**) in `YATMBLauncher.exe` → **Settings**.

## SteelTemple YATMB 0.2.0 — Pure-Rust Toolchain & Native Rust Launcher

- Replaced the embedded Python toolchain and launcher with native Rust `st-recomp.exe` and `YATMBLauncher.exe` (zero Python runtime) and native MSVC SDL3/ImGui Setup Wizard.

---

## SteelTemple YATMB 0.1.2 — Language & Locale Hotfix

Hotfix preventing unexpected Japanese fallback on Russian and Portuguese Windows locales, and adding a Game Language selector to **YATMBLauncher** and the in-game `F1` menu.

■ Fixes & Improvements

- **Fixed Unexpected Japanese Fallback on Russian & Portuguese Windows Systems:** *Yoshi and the Mysterious Book* (`1.0.2`) ships 14 locales (excluding Russian `ru` and plain European Portuguese `pt`) and defaults to Japanese (`ja`) whenever the OS returns an unsupported language code. The `yatmb` profile now automatically maps Russian locales to English (`en-US`) and maps all Portuguese locales (`pt-BR`, `pt-PT`, and explicit `lang = pt`) to Brazilian Portuguese (`pt-BR`).
- **Game Language Selector in YATMBLauncher & F1 Menu:** Added a **Game Language** dropdown (`auto` + all 14 supported game languages) to **YATMBLauncher** → **Graphics & Input**, added **Português (Brasil)** (`pt-BR`) to the in-game `F1` → **System** → **Game language** list, and hid unsupported `Русский` from the in-game selector.
- **Startup Language Diagnostics:** Logs the resolved game language and detected system locale once on startup (`oe: desired language ...`) for easier troubleshooting, and treats explicit `lang = auto` in `yatmb.ini` cleanly as automatic detection.

---

## SteelTemple YATMB 0.1.1 — Stability & AMD Hotfix

Hotfix resolving reproducible first-boot crashes (`access violation writing address 0x3`) on AMD integrated/discrete GPUs and slower systems during initial shader compilation.

■ Fixes & Improvements

- **Fixed First-Boot Hang Detector Crash (`0xc0000005` writing `0x3`):** Disabled Unreal Engine 5's console thread hang watchdog (`FThreadHeartBeat`) on PC builds so cold shader translation and pipeline compilation on AMD GPUs, integrated graphics (e.g. Radeon 890M), and handhelds never trigger false 25-second crash kills during startup or shader pre-warming.
- **Faster Compute Shader Compilation on AMD (Graphics-Only `.FMZ` Default):** Scoped fused-multiply-zero (`FMZ`) SPIR-V rewriting to graphics stages (vertex, tessellation, geometry, and fragment) by default instead of inflating large UE5 compute shaders for AMD's LLPC compiler, preserving all Stage 1 terrain visual fixes while cutting first-run compute pipeline build times.
- **Removed Pipeline Lock Stalls During Compute Compiles:** Released the global pipeline table mutex while `vkCreateComputePipelines` runs on the driver so background pipeline cache autosaves and worker threads never stall during heavy compute shader builds.
- **Dynamic Setup Wizard Versioning:** Setup Wizard PE version metadata now tracks the release version (`0.1.1`) automatically.

---

## SteelTemple YATMB 0.1.0 — Early Release

Initial early public release of **SteelTemple YATMB**, bringing *Yoshi and the Mysterious Book* (`1.0.2`) natively to Windows PC with a dedicated Setup Wizard, **YATMBLauncher**, Vulkan 1.3 renderer, and clean hardware-agnostic default settings.

> **Early Release Notice:** The game is working and playable today, but as an early `0.1.0` release there may still be rendering glitches, shader compilation stutters, or performance issues in later chapters and across different GPU/CPU setups.

■ Highlights

- **Native Windows PC Recompilation (`yatmb.exe`):** Ahead-of-time ARM64-to-C lifting and local LLVM/Ninja compilation across all 5 modules (`main`, `subsdk0`, `subsdk1`, `subsdk2`, `sdk`) with Switch 2 rtld load-order symbol resolution and safe account stubs.
- **Storybook Meadow Setup Wizard & YATMBLauncher:** Self-contained Windows installer (`SteelTemple-YATMB-0.1.0-Full-Setup-Wizard.exe`) and portable archive with bundled Python, LLVM-MinGW, Ninja, and `ns2_xlate`. Supports both `.nup` containers (combined or split base + update) and direct `ExeFS`/`RomFS` dump folders, with `7/7` SHA-256 verification, automatic shader pre-warming, save backup vault, and built-in GitHub release auto-updates.
- **Vulkan 1.3 Renderer & SM86 Shader Lowering:** Full Ampere (`SM86`) shader lowering, fragment/all-stage `.FMZ` (`0 * x = 0`) semantics, per-stage program binding, uniform-block texture/sampler handle resolution, safe AST shared-memory ordering & multi-dest texture load fixes, 128-bit coalesced GPU compute diff write-back, and per-level GPU texture ownership for streamed mips.
- **Native 720p–4K Resolution & UI Scaling:** Drive UE5 natively at `Original`, `720p`, `900p`, `1080p`, `1440p`, or `2160p (4K)` with linear UI DPI scaling, AMD FSR 1.0, `16x` anisotropic filtering, and the **Storybook Meadow** in-game `F1` menu.
- **Host H.264 Movie Playback:** Native Windows Media Foundation H.264 decoding for title, opening, and in-level movies (including decode-to-texture playback).
- **Clean Zero-Config Default Profile:** Starts cleanly at `1920x1080` Windowed, Original internal resolution, AMD FSR, `16x` Aniso, Frame Generation Off, and `60 FPS` limit with no personal `.ini` settings bundled.

■ Known Issues (Early Release)

- As an early `0.1.0` release, rendering bugs, visual artifacts, and performance dips may still occur in untested stages, later chapters, or certain GPU/driver configurations.
- First-time traversal into new scenes can cause brief shader translation stutters before the local shader cache warms up.
- Online features are not supported.

■ Install & Update

- **New install:** Run `SteelTemple-YATMB-0.1.0-Full-Setup-Wizard.exe`, open **YATMBLauncher** → **SETUP FROM DUMP**, select your *Yoshi and the Mysterious Book* `1.0.2` `.nup` container or `ExeFS`/`RomFS` folders, click **VERIFY & BUILD YATMB.EXE**, and press **PLAY YOSHI PC**.
- **Portable:** Extract `SteelTemple-YATMB-0.1.0-Portable-StandAlone.zip` anywhere and launch `YATMBLauncher.exe`.
- **Update:** Future updates apply cleanly via **YATMBLauncher**'s built-in updater or `Update.zip` without touching your dump, saves, or `yatmb.ini`.
