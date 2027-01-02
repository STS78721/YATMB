<div align="center">

<img src="runtime/yatmb.png" width="128" alt="SteelTemple YATMB icon">

# 📖 SteelTemple YATMB

### Yoshi and the Mysterious Book, running natively on Windows PC, Linux & Steam Deck

*A 100% Pure-Rust static recompilation of the Nintendo Switch 2 game, not an emulator.*

[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20%7C%20Linux%20%26%20Steam%20Deck-0078D6?style=for-the-badge&logo=linux&logoColor=white)](#-requirements)
[![Toolchain](https://img.shields.io/badge/toolchain-Pure%20Rust%200.6.10-CE422B?style=for-the-badge&logo=rust&logoColor=white)](#-under-the-hood)
[![Vulkan](https://img.shields.io/badge/Vulkan-1.3%20%2F%201.4%20Auto-AC162C?style=for-the-badge&logo=vulkan&logoColor=white)](#-under-the-hood)
[![Game version](https://img.shields.io/badge/game-1.0.2-60E244?style=for-the-badge&labelColor=0C1E12)](#-quick-start)
[![Release](https://img.shields.io/badge/release-0.6.10-FFE060?style=for-the-badge&labelColor=0C1E12)](https://github.com/STS78721/YATMB/releases/tag/0.6.10)
[![License](https://img.shields.io/badge/license-GPL--3.0%2B-blue?style=for-the-badge)](#-credits--licence)

**[Quick start](#-quick-start)** · **[Upgrading](#-upgrading-from-earlier-versions)** · **[Features](#-highlights)** · **[Status](#-status-0610)** · **[How it works](#-under-the-hood)** · **[Changelog](CHANGELOG.md)** · **[Credits](#-credits--licence)**

</div>

---

> [!IMPORTANT]
> **No game files are included.** You need your own legally dumped copy of **Yoshi and the Mysterious Book (1.0.2)** (either a `.nup` container or `ExeFS` and `RomFS` dump folders). This repository contains only the recompiler, runtime, launcher, and setup tools.

> [!NOTE]
> **What's New in `0.6.10`:** Targets mid-level direct-`.nup` streaming hitches and level re-entry stalls ([#66](https://github.com/STS78721/YATMB/issues/66), [#65](https://github.com/STS78721/YATMB/issues/65), [#60](https://github.com/STS78721/YATMB/issues/60)) with a RAM-aware **Direct-`.nup` ZSTD RomFS cache** (avoiding repeated ~100 MiB `.pak` ZSTD re-decompressions during play while skipping streaming video files), **alias-page zero verification + coalesced memory thaw + host-cached 3D volume staging** for recycled large 3D textures, **Stage-wide Stereoscopic 3D cloud depth** covering Level 1 Wildwoods & Chapter 6 unlit BasePass backdrops with varying inputs ([#62](https://github.com/STS78721/YATMB/issues/62)), and **generation-counted system event handles** in `kernel.c`. Please test on your setup and share feedback on GitHub.

> [!TIP]
> **Clean Zero-Config Defaults:** SteelTemple YATMB launches on a safe, hardware-agnostic baseline (`1920x1080` windowed, Original internal resolution, `16:9 / Fit`, `hud_position = 16:9`, V-Sync `FIFO`, Storybook Meadow `F1` menu, `16x` anisotropic filtering, AMD FSR, Frame Generation Off, Reflex/Anti-Lag 2 Off, Experimental Frame Warp Off, HDR10 Off, Stereoscopic 3D Off, DLSS 5 Off, `memory = auto`, `60 FPS` limit, Auto system language & GPU) with no personal `.ini` settings bundled. Customize resolution up to native `8K (4320p)`, ultrawide `21:9` / `32:9` / `Window`, HDR10, Stereoscopic 3D, DLSS / FSR 4 / FSR 3.1 / XeSS 2 / NIS / MAKO, Frame Generation, themes, and controls anytime in **YATMBLauncher** or in-game (`F1`).

## ✨ Highlights

<table>
<tr>
<td width="50%" valign="top">

### 🦀 100% Pure-Rust Toolchain, ThinLTO + PGO & SM86 SSA Shader Compiler
Zero Python runtime, zero `.NET` / C# shader translator. All 5 ARM64 modules (`main`, `subsdk0`, `subsdk1`, `subsdk2`, `sdk`) lift natively with **`st-recomp`** (14 register locals, PLT inline caching, direct native `libm`/`libc` fast-leaf dispatch, and selective hot-chunk **ThinLTO + sample-guided PGO** with cached ~1.6 s incremental relinks), and Ampere (`SM86`) shaders compile directly to optimized Vulkan SPIR-V via **`st-sm86-spirv`** with SSA optimization (`mem2reg`, DCE, CFG folding), NVIDIA `IABS` safety rewrites, and full Wave32 & Wave64 (`subgroupSize = 64`) support for NVIDIA, AMD RADV, and Intel GPUs.

### 🎨 Multi-Vendor Upscaling, Frame Generation & Low Latency
- **Temporal Super Resolution (UE5 Engine-Native):** **NVIDIA DLSS 4/4.5** (Streamline 2.14.16, Transformer 2 M/L, K & CNN F), **AMD FSR 4 (4.1.2 ML)** & **AMD FSR 3.1 (3.1.6)** across **Windows, Linux & Steam Deck** (FP8 / INT8 / INT8 Lite), and **Intel XeSS 2 (2.0.2)** (Windows Arc XMX + DP4a).
- **Native HDR10:** The game's own HDR renderer into a 10-bit ST 2084 swapchain, with peak brightness, paper white and interface brightness sliders (F1 → Display).
- **DLSS 5 Neural Rendering (your own DLL):** Put `nvngx_dlssnr.dll` beside `yatmb.exe`, pick DLSS, FSR 3/4 or XeSS as the upscaler and turn it on in F1 → Graphics. The file is not included. Tested with DLSS; FSR 3/4 and XeSS take the same path but are untested.
- **Native stereoscopic 3D:** Unreal Engine renders the scene once per eye, for side-by-side, over/under and LeiaSR (Acer SpatialLabs) displays. Depth, convergence, interface depth and eye swap are in F1 → Display and apply at once. LeiaSR uses the display maker's installed runtime, which is not included; the window has to be in front and on the 3D display, otherwise the picture is 2D. DLSS runs per eye; FSR 3/4 and XeSS take the same path but are untested in 3D. Frame generation and frame warp stay off in 3D.
- **Spatial Scalers & Render Scale:** **AMD FSR 1.0 (EASU + RCAS)** (clean default), **NVIDIA NIS**, **MAKO Spatial Scaler**, and UE5 native render scale (`r.ScreenPercentage`).
- **Frame Generation (Tier 1 Hybrid UE5 Depth + Motion Vectors):** **NVIDIA DLSS-G / Multi-Frame Generation (`2×/3×/4×/6×`)** on RTX 40/50, **AMD Native Vulkan FSR Frame Generation (`FSR 4.0.2 ML / 3.1.6` with 3-layer HUD protection)**, **Intel XeSS-FG 3.0 (`libxess_fg.dll`)**, and **Universal GPU Compute Optical-Flow FG (`2×/3×/4×`, GPU-timestamp paced)** across all Vulkan GPUs on Windows and Linux / Steam Deck.
- **Low Latency:** **NVIDIA Reflex (`Off / On / On + Boost`)**, **AMD Anti-Lag 2 (`Off / On`)**, **Intel XeLL (`Off / On`)**, and opt-in **Frame Warp (Reflex 2 — Experimental, Off by default)** working across NVIDIA, AMD, Intel, and Steam Deck.

### ⚡ Vulkan 1.4 Fast-Path, Ultrawide, Direct `.nup` & SSE4.2/AVX2
- **Vulkan 1.4 Auto-Fallback:** Negotiates `VK_API_VERSION_1_4` (`maintenance5` inline shader modules, `maintenance6`, zero-copy `indexTypeUint8`, guarded `hostImageCopy`) with automatic fallback to Vulkan 1.3 and full ReBAR safety for discrete GPUs.
- **Native 720p–8K + Ultrawide `21:9` / `32:9` / `16:10` / `Window`:** Switch cleanly between `original`, `720p`–`2160p`, 6K (`6144x3456`), 8K (`7680x4320`), `21:9` (`3440x1440`, `5120x2160`), `32:9` (`3840x1080`, `5120x1440`, `7680x2160`), `16:10` (`1280x800` Steam Deck, `1920x1200`, `2560x1600`), and arbitrary `Window` (Hor+/Vert+ with optional HUD edge docking).
- **Direct In-Place `.nup` RomFS & Universal CPUs:** Read `.nup` RomFS directly without duplicating ~20 GB on disk; shipped `libyatmbrt.a` targets **`x86-64-v2` (SSE4.2)** (`0` unguarded AVX2/BMI instructions) while local builds auto-select `x86-64-v3` on AVX2+FMA CPUs.

</td>
<td width="50%" valign="top">

### 📖 Storybook Meadow F1 Menu & Themes
Press **F1** or **Esc** (or **Back + Y** on a controller) for the native settings overlay in the **Storybook Meadow** theme, with live switching to **Light (White)** and **Dark (Black)** themes, live telemetry (`F10`), hardware-aware options (unsupported vendor features stay hidden), and config saving to `yatmb.ini`.

### 🖥️ Native Setup Wizard, Linux / Steam Deck AppImage & 1-Click Updates
Install cleanly on Windows with **`SteelTemple-YATMB-0.6.10-Full-Setup-Wizard.exe`** or the portable archive, or run **`SteelTemple-YATMB-0.6.10-x86_64.AppImage`** directly on Linux & Steam Deck (SteamOS 3.x / glibc 2.31+, zero system compilers required). The native Rust **YATMBLauncher** verifies your `1.0.2` `.nup` or dump folders, builds `yatmb` locally with bundled LLVM & Ninja, pre-warms all 84,505 shaders directly in-process into a compact `2.0 GiB` Zstd `TKSPACK2` archive + offline GPU compute driver cache, and checks GitHub Releases for 1-click updates.

### 🕹️ Controllers, 5.1 Surround & 14 Official Locales
Supports Xbox, DualSense, Steam Deck / Steam Controller, Nintendo Switch / Switch 2 Pro controllers, and keyboard in both Docked and Handheld modes, discrete **5.1 Surround** and Stereo audio, native H.264 movies (Media Foundation on Windows; bundled LGPL FFmpeg H.264 on Linux/Steam Deck), and all **14 official game languages** (`Auto` + `en-US`, `en-GB`, `ja`, `fr`, `fr-CA`, `de`, `it`, `es`, `es-419`, `nl`, `pt-BR`, `ko`, `zh-Hans`, `zh-Hant`) with safe locale fallback.

</td>
</tr>
</table>

## 📊 Status (`0.6.10`)

| Area | State |
|---|---|
| Boot, title/opening H.264 movies & menus | ✅ Working |
| Book Hub & 3D storybook gameplay stages | ✅ Playable (locked 60 fps base; up to `2×–6×` with Tier 1 Hybrid Frame Gen) |
| Native UE5 HDR10 (`ST 2084` / `Rec. 2020`, Peak / Paper White / UI sliders) | ✅ Working (Opt-in, Off by default) |
| Native Stereoscopic 3D (Side-by-Side, Over/Under & LeiaSR / SpatialLabs) | ✅ Working (Opt-in, Off by default; per-eye temporal upscaler history) |
| NVIDIA DLSS 4/4.5 Super Resolution + DLSS-G MFG (`2×–6×`) + BYO-DLL DLSS 5 NR | ✅ Working (Tier 1 UE5 Hybrid; Streamline 2.14.16 + OLED VRR guards; DLSS 5 BYO-DLL) |
| AMD FSR 4 (4.1.2 ML) / FSR 3.1 (3.1.6) + Native Vulkan AMD FSR-FG | ✅ Working (Tier 1 Hybrid + 3-layer HUD protection; Windows, Linux & Steam Deck) |
| Intel XeSS 2 (2.0.2) + Intel XeSS-FG 3.0 + Intel XeLL | ✅ Working (Windows Vulkan: Intel Arc XMX + NVIDIA/AMD DP4a + DX12 interop) |
| Universal Spatial Scalers (FSR 1.0, NIS, MAKO) & Optical-Flow FG (`2×–4×`) | ✅ Working (NVIDIA, AMD, Intel, Steam Deck; GPU-timestamp paced) |
| NVIDIA Reflex, AMD Anti-Lag 2, Intel XeLL & Experimental Frame Warp | ✅ Working (Frame Warp opt-in / Experimental, Off by default) |
| 4–6 GB VRAM Discrete GPU Budget Guard (GTX 1650 / 1060 / RX 570) | ✅ Working (auto headroom/eviction guard + dynamic-res floor protection) |
| Native `720p–8K` + `21:9` / `32:9` / `16:10` / `Window` Hor+/Vert+ & HUD Edge Docking | ✅ Working (Direct `.nup` & loose RomFS supported) |
| Automatic Vulkan 1.4 fast-path & Universal SSE4.2 (`x86-64-v2`) / AVX2 (`v3`) | ✅ Working (`0` validation errors, `0` unguarded AVX/BMI) |
| Audio (Stereo 2.0 & Native 5.1 Surround), saves, 14 locales & controller input | ✅ Working |
| Linux & Steam Deck (`x86_64` AppImage — shadow diff-sync, UMA & Wave64 fixes) | ✅ Playable |
| Online play | ❌ Not supported, by design |

## 🚀 Quick start

### Windows

**1. Install SteelTemple YATMB `0.6.10`**

Download **`0.6.10`** from the **[Releases page](https://github.com/STS78721/YATMB/releases/tag/0.6.10)**:
- Run **`SteelTemple-YATMB-0.6.10-Full-Setup-Wizard.exe`** (no administrator rights required), or extract **`SteelTemple-YATMB-0.6.10-Portable-StandAlone.zip`**.

**2. Build `yatmb.exe` from your Yoshi and the Mysterious Book 1.0.2 dump**

Open **YATMBLauncher** → **Setup & Build**, select your **`.nup`** container or dump folder containing **`exefs/`** and **`romfs/`**, and click **RUN SETUP & BUILD GAME**.
YATMBLauncher verifies all 7 `1.0.2` ExeFS SHA-256 hashes, indexes RomFS (reading both `.nup` and unpacked loose `romfs/` folders directly in place with zero ~20 GB duplication), lifts all 5 ARM64 modules via `st-recomp`, compiles `yatmb.exe` natively (automatically matching your CPU's SSE4.2 or AVX2+FMA instruction set), and supports 1-click shader pre-warming.

**3. Play:** click **PLAY YOSHI AND THE MYSTERIOUS BOOK** (or run `yatmb.exe`).

### Linux & Steam Deck

**1. Download the self-contained AppImage**

Download **`SteelTemple-YATMB-0.6.10-x86_64.AppImage`** from the **[Releases page](https://github.com/STS78721/YATMB/releases/tag/0.6.10)** (includes bundled LLVM Clang, pruned Steam Runtime 3 `sniper` sysroot, Ninja, SDL3, FFmpeg H.264, `st-recomp`, `ns2_xlate`, and `YATMBLauncher` — zero Python, zero `.NET`, no system compilers required):

```bash
chmod +x SteelTemple-YATMB-0.6.10-x86_64.AppImage
./SteelTemple-YATMB-0.6.10-x86_64.AppImage
```

**2. Build & play (Desktop Mode on Steam Deck)**

- Open **Setup & Build** in **YATMBLauncher**, select your `1.0.2` `.nup` or `exefs/` + `romfs/` dump folder, and click **RUN SETUP & BUILD GAME**.
- All writable data (built `yatmb` binary, `romfs_packed/`, `yatmb.ini`, shader cache, and `profile/` saves) is stored cleanly under **`~/.local/share/SteelTemple-YATMB`** (override anytime with `YATMB_DATA_DIR=/path/to/dir`).
- Click **PLAY YOSHI AND THE MYSTERIOUS BOOK**, or run **`./SteelTemple-YATMB-0.6.10-x86_64.AppImage --play`** directly.

**3. SteamOS Gaming Mode (optional)**

- In Desktop Mode, right-click `SteelTemple-YATMB-0.6.10-x86_64.AppImage` → **Add to Steam** (or add `~/.local/share/SteelTemple-YATMB/yatmb` directly after first-time build).
- Under **Properties → Launch Options**, add `--play` on the AppImage entry to jump straight into the game from Gaming Mode, and set **Compatibility** OFF (it runs natively on Linux Vulkan without Proton).
- If FUSE is unavailable on your distro, run with `APPIMAGE_EXTRACT_AND_RUN=1 ./SteelTemple-YATMB-0.6.10-x86_64.AppImage`.

## 🔄 Upgrading from earlier versions

- **From `0.3.0+` / `0.5.x` / `0.6.x` (Windows & Linux):** Click **Check Updates** right inside **YATMBLauncher** for 1-click in-app updates, then click **Update & Relink v0.6.10** to link the updated `0.6.10` runtime into your existing built game (your saves, `yatmb.ini`, dumps, and mods are preserved). Upgrading from `0.6.9 → 0.6.10` skips ARM64 re-lifting and relinks cleanly in ~2 seconds using the ThinLTO cache.
- **From `0.1.x` / `0.2.0` (Windows):** Run **`SteelTemple-YATMB-0.6.10-Full-Setup-Wizard.exe`** over your existing folder (or extract **`SteelTemple-YATMB-0.6.10-Update.zip`**). Legacy Python files are cleaned automatically while preserving `profile/`, `yatmb.ini`, `exefs/`, `romfs_packed/`, and `mods/`.

## 🖥️ Requirements

| | Minimum | Recommended |
|---|---|---|
| OS | Windows 10 64-bit, or Linux `x86_64` / SteamOS 3.x (glibc 2.31+) | Windows 11, Steam Deck (SteamOS 3.x), or modern Linux `x86_64` |
| CPU | x86-64 with SSE4.2 (`x86-64-v2`; older Core / Xeon / FX supported) | 8 cores or more with AVX2 (`x86-64-v3`, auto-enabled) or Steam Deck Zen 2 APU |
| GPU | Vulkan 1.3, 6 GB VRAM (or Steam Deck RDNA 2 / Mesa RADV) | Vulkan 1.4-capable NVIDIA RTX 30/40/50, AMD RX 6000/7000/9000, Intel Arc, or Steam Deck |
| RAM | 16 GB | 32 GB (16 GB unified on Steam Deck) |
| Disk | ~25 GB free during setup | NVMe SSD |

## ⚙️ Settings

Press **F1** / **Esc** in game or configure before launch inside **YATMBLauncher**. Settings save cleanly to `yatmb.ini` next to `yatmb.exe`, and any option can also be overridden with `YATMB_` / `NS2_` / `TOTK_` environment variables (for example `TOTK_VK14=0` to force Vulkan 1.3, or `ST_CPU_ARCH=v2` to force SSE4.2 codegen).

## 🔧 Under the hood

```mermaid
flowchart LR
    A["Your 1.0.2 dump<br/>.nup or ExeFS + RomFS"] --> B["st-recomp (Pure Rust)<br/>SHA-256 verify + ARM64 → C lifter"]
    B --> C["Generated C<br/>5 modules (main, subsdk0..2, sdk)"]
    C --> D["Bundled LLVM Clang + Ninja<br/>Auto x86-64-v2 / v3 local build"]
    E["runtime/<br/>NVN 2 on Vulkan 1.4 / 1.3 Auto,<br/>Horizon OS, Storybook F1 menu"] --> F["yatmb.exe / yatmb 📖"]
    D --> F
    A --> G["st-recomp romfs<br/>Direct .nup (TOTKRFS2) or packed RomFS"] --> F
    H["st-sm86-spirv (Pure Rust)<br/>SM86 → SPIR-V + SSA Optimizer (Wave32/64)"] --> F
```

- **CPU:** *Yoshi and the Mysterious Book*'s five ARM64 modules (`main`, `subsdk0`, `subsdk1`, `subsdk2`, `sdk`) are statically lifted to portable C by **`st-recomp`** and compiled natively for the host CPU (`x86-64-v2` SSE4.2 or `x86-64-v3` AVX2+FMA automatically); [`runtime/`](runtime/) supplies the Horizon OS kernel, load-order symbol resolution, H.264 decoding, memory management, audio, input, and the Storybook Meadow settings UI.
- **GPU:** Switch 2 NVN 2 commands execute on **Vulkan 1.4** (automatically negotiating `maintenance5` inline shader modules, `maintenance6`, `indexTypeUint8`, and ReBAR-safe `hostImageCopy`, with clean automatic fallback to **Vulkan 1.3**), Graphics Pipeline Libraries, **`st-sm86-spirv`** native Ampere SM86 → SPIR-V shader compilation + SSA optimization (Wave32 & Wave64), engine-native **NVIDIA Streamline 2.14.16 DLSS 4/4.5 + DLSS-G MFG**, **Universal GPU Optical-Flow Frame Generation**, **AMD FSR 1.0 / NVIDIA NIS / MAKO**, **NVIDIA Reflex / AMD Anti-Lag 2 / Experimental Frame Warp**, byte-exact 3-way shadow diff sync, and 128-bit coalesced GPU compute mirror diff write-back.
- **Launcher & Packaging:** **`YATMBLauncher`** (native Rust / egui), the Windows MSVC SDL3/ImGui Setup Wizard, and the self-contained Linux / Steam Deck **`x86_64` AppImage** (built against Steam Runtime 3 `sniper` glibc 2.31) ship with zero Python and zero `.NET` dependencies.

## 🙏 Credits & licence

Part of the SteelTemple recomp family alongside **[SkywardTears](https://github.com/STS78721/SkywardTears)**, **[WildWinds](https://github.com/STS78721/WildWinds)**, **[MKW-THWOMP](https://github.com/STS78721/MKW-THWOMP)**, **[MTF-ShadowRacket](https://github.com/STS78721/MTF-ShadowRacket)**, **[SlowSeparation](https://github.com/STS78721/SlowSeparation)**, **[OOT-MASTERSWORD](https://github.com/STS78721/OOT-MASTERSWORD)**, **[dkb-BANANAS](https://github.com/STS78721/dkb-BANANAS)**, **[ORBIT](https://github.com/STS78721/ORBIT)**, **[SUNHOUND](https://github.com/STS78721/SUNHOUND)**, **[SMBWONDERBLOOM](https://github.com/STS78721/SMBWONDERBLOOM)**, **[BYEGUIDE](https://github.com/STS78721/BYEGUIDE)**, **[SteelTempleSanctum](https://github.com/STS78721/SteelTempleSanctum)**, and **[totk-pc-recomp-SteelTempleBuild](https://github.com/STS78721/totk-pc-recomp-SteelTempleBuild)**. Built on **SteelTemple-RS** (`st-recomp`, `st-sm86-spirv`, `st-launcher`), **Universal NS2 to PC**, **Eglantine** (Ampere SM86 shader lowering), **Ryujinx**, **RetroArch** (NGX loader interface), **SDL3**, **Dear ImGui**, **Vulkan Memory Allocator (VMA)**, **NVIDIA Streamline SDK**, **AMD FidelityFX SDK 2.4.0** (FSR 4 / 3.1 / FSR-FG & `ffx-vk-linux`), **Intel XeSS SDK** (XeSS / XeSS-FG / XeLL), **MAKO Spatial Scaler**, **FFmpeg (LGPL)**, **libopus**, **libvpx**, **dav1d**, and **zstd**.

Special thanks to community contributors **[@victoria4dx](https://github.com/victoria4dx)** (Native UE5 HDR10, 6K/8K resolutions, 32:9 Super Ultrawide, opt-in BYO-DLL DLSS 5 Neural Rendering, and Native Stereoscopic 3D / LeiaSR), **[@simonwjackson](https://github.com/simonwjackson)** (`aspect = window` Hor+/Vert+ projection, HUD edge docking & 16:9 movie preservation, and `plat_mem_readable` wraparound tests), and **[@Snyderen](https://github.com/Snyderen)** (RecompLauncher manifest `Section/Key` INI support & headless `--prepare` workflow).

Licensed under the **GNU GPL v3 or later** (see [`LICENSE`](LICENSE)); permissive and third-party notices are preserved in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).

---

<div align="center">

<sub>Yoshi and the Mysterious Book is a trademark of Nintendo. This is an unofficial non-commercial fan research project, not affiliated with or endorsed by Nintendo. Please support the official release.</sub>

</div>
