<div align="center">

<img src="runtime/yatmb.png" width="128" alt="SteelTemple YATMB icon">

# 📖 SteelTemple YATMB

### Yoshi and the Mysterious Book, running natively on Windows PC

*A 100% Pure-Rust static recompilation of the Nintendo Switch 2 game, not an emulator.*

[![Platform](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D6?style=for-the-badge&logo=windows&logoColor=white)](#-requirements)
[![Toolchain](https://img.shields.io/badge/toolchain-Pure%20Rust%200.3.3-CE422B?style=for-the-badge&logo=rust&logoColor=white)](#-under-the-hood)
[![Vulkan](https://img.shields.io/badge/Vulkan-1.3-AC162C?style=for-the-badge&logo=vulkan&logoColor=white)](#-under-the-hood)
[![Game version](https://img.shields.io/badge/game-1.0.2-60E244?style=for-the-badge&labelColor=0C1E12)](#-quick-start)
[![Release](https://img.shields.io/badge/release-0.3.3-FFE060?style=for-the-badge&labelColor=0C1E12)](https://github.com/STS78721/YATMB/releases/tag/0.3.3)
[![License](https://img.shields.io/badge/license-GPL--3.0%2B-blue?style=for-the-badge)](#-credits--licence)

**[Quick start](#-quick-start)** · **[Upgrading](#-upgrading-from-01x--020)** · **[Features](#-highlights)** · **[Status](#-status-033)** · **[How it works](#-under-the-hood)** · **[Changelog](CHANGELOG.md)** · **[Credits](#-credits--licence)**

</div>

---

> [!IMPORTANT]
> **No game files are included.** You need your own legally dumped copy of **Yoshi and the Mysterious Book (1.0.2)** (either a `.nup` container or `ExeFS` and `RomFS` dump folders). This repository contains only the recompiler, runtime, launcher, and setup tools.

> [!NOTE]
> **Clean Zero-Config Defaults:** SteelTemple YATMB launches on a safe, hardware-agnostic baseline (`1920x1080` windowed, Original internal resolution, Storybook Meadow `F1` menu, `16x` anisotropic filtering, AMD FSR, Frame Generation Off, `60 FPS` limit, Auto system language & GPU) with no personal `.ini` settings bundled. Adjust resolution up to native `4K (2160p)`, upscaling, themes, and controls anytime in **YATMBLauncher** or in-game (`F1`).

## ✨ Highlights

<table>
<tr>
<td width="50%" valign="top">

### 🦀 100% Pure-Rust Toolchain & SM86 Shader Compiler
Zero Python runtime, zero `.NET` / C# shader translator. All 5 ARM64 modules (`main`, `subsdk0`, `subsdk1`, `subsdk2`, `sdk`) lift natively with **`st-recomp`**, and Ampere (`SM86`) shaders compile directly to Vulkan 1.3 SPIR-V via **`st-sm86-spirv`** for significantly faster shader translation and smooth gameplay.

### 🖼️ Native 720p–4K UE5 Resolution & Crisp UI
Switch cleanly between **Original**, **720p**, **900p**, **1080p**, **1440p**, and **native 4K (2160p)** internal resolutions with linear UI DPI scaling, AMD FSR 1.0, Bilinear scaling, and colour presets.

### 🎨 Vulkan 1.3 Renderer, AMD/Intel Stability & H.264 Movies
Translates Switch 2 NVN 2 commands onto **Vulkan 1.3** with GPU compute mirror diff write-back, per-level GPU texture ownership, Graphics Pipeline Libraries, host H.264 movie decoding via Windows Media Foundation, and UE5 hang-watchdog protection for AMD and Intel GPUs.

</td>
<td width="50%" valign="top">

### 📖 Storybook Meadow F1 Menu & Themes
Press **F1** or **Esc** (or **Back + Y** on a controller) for the native settings overlay in the **Storybook Meadow** theme, with live switching to **Light (White)** and **Dark (Black)** themes, live telemetry (`F10`), and config saving to `yatmb.ini`.

### 🖥️ Native Setup Wizard, YATMBLauncher & 1-Click Updates
Install cleanly with **`SteelTemple-YATMB-0.3.3-Full-Setup-Wizard.exe`** or the portable archive. The native Rust **YATMBLauncher** verifies your `1.0.2` `.nup` or dump folders, builds `yatmb.exe` locally with bundled LLVM & Ninja, pre-warms shaders, and checks GitHub Releases for 1-click updates.

### 🕹️ Controllers, 14 Official Locales & Safe Locale Fallback
Supports Xbox, DualSense, Nintendo Switch / Switch 2 Pro controllers, and keyboard out of the box, plus all **14 official game languages** (`Auto` + `en-US`, `en-GB`, `ja`, `fr`, `fr-CA`, `de`, `it`, `es`, `es-419`, `nl`, `pt-BR`, `ko`, `zh-Hans`, `zh-Hant`) with safe locale fallback on unsupported OS locales.

</td>
</tr>
</table>

## 📊 Status (`0.3.3`)

| Area | State |
|---|---|
| Boot, title/opening H.264 movies & menus | ✅ Working |
| Book Hub & 3D storybook gameplay stages | ✅ Playable (60 fps target) |
| Pure-Rust `st-sm86-spirv` SM86 shader pipeline | ✅ Working (zero validation errors, graphics glitches resolved) |
| Native internal resolution (`original` – `2160p` 4K) | ✅ Working |
| Audio (Stereo 2.0 & Native 5.1 Surround), saves, 14 locales & controller input | ✅ Working |
| Online play | ❌ Not supported, by design |

## 🚀 Quick start

**1. Install SteelTemple YATMB `0.3.3`**

Download **`0.3.3`** from the **[Releases page](https://github.com/STS78721/YATMB/releases/tag/0.3.3)**:
- Run **`SteelTemple-YATMB-0.3.3-Full-Setup-Wizard.exe`** (no administrator rights required), or extract **`SteelTemple-YATMB-0.3.3-Portable-StandAlone.zip`**.

**2. Build `yatmb.exe` from your Yoshi and the Mysterious Book 1.0.2 dump**

Open **YATMBLauncher** → **Setup & Build**, select your **`.nup`** container or dump folder containing **`exefs/`** and **`romfs/`**, and click **RUN SETUP & BUILD GAME**.
YATMBLauncher verifies all 7 `1.0.2` ExeFS SHA-256 hashes, packs RomFS, lifts all 5 ARM64 modules via `st-recomp`, compiles `yatmb.exe` natively, and supports 1-click shader pre-warming.

**3. Play:** click **PLAY YOSHI AND THE MYSTERIOUS BOOK** (or run `yatmb.exe`).

## 🔄 Upgrading from `0.1.x` / `0.2.0`

- **From `0.1.x`:** Use the built-in updater in `YATMBLauncher` or run **`SteelTemple-YATMB-0.3.3-Full-Setup-Wizard.exe`** over your existing folder. Legacy Python files are cleaned automatically while preserving `profile/`, `yatmb.ini`, `exefs/`, `romfs_packed/`, and `mods/`.
- **From `0.2.0`:** Run **`SteelTemple-YATMB-0.3.3-Full-Setup-Wizard.exe`** over your existing folder (or extract **`SteelTemple-YATMB-0.3.3-Update.zip`**). On first launch, **YATMBLauncher** automatically syncs the Pure-Rust `ns2_xlate` shader compiler, clears stale pipeline caches, and offers **Update & Relink v0.3.3** in one click.
- **From `0.3.0+`:** Click **Check Updates** right inside **YATMBLauncher** for 1-click in-app updates.

## 🖥️ Requirements

| | Minimum | Recommended |
|---|---|---|
| OS | Windows 10 64-bit | Windows 11 |
| CPU | x86-64 with AVX2 | 8 cores or more |
| GPU | Vulkan 1.3, 6 GB VRAM | NVIDIA RTX 30/40/50, AMD RX 6000/7000/9000, or Intel Arc (8+ GB VRAM) |
| RAM | 16 GB | 32 GB |
| Disk | ~25 GB free during setup | NVMe SSD |

## ⚙️ Settings

Press **F1** / **Esc** in game or configure before launch inside **YATMBLauncher**. Settings save cleanly to `yatmb.ini` next to `yatmb.exe`, and any option can also be overridden with `YATMB_` / `NS2_` environment variables.

## 🔧 Under the hood

```mermaid
flowchart LR
    A["Your 1.0.2 dump<br/>.nup or ExeFS + RomFS"] --> B["st-recomp (Pure Rust)<br/>SHA-256 verify + ARM64 → C lifter"]
    B --> C["Generated C<br/>5 modules (main, subsdk0..2, sdk)"]
    C --> D["Bundled LLVM Clang + Ninja<br/>links locally on your PC"]
    E["runtime/<br/>NVN 2 on Vulkan 1.3,<br/>Horizon OS, Storybook F1 menu"] --> F["yatmb.exe 📖"]
    D --> F
    A --> G["st-recomp pack-romfs<br/>16-byte aligned RomFS"] --> F
    H["st-sm86-spirv (Pure Rust)<br/>Ampere SM86 → Vulkan 1.3 SPIR-V"] --> F
```

- **CPU:** *Yoshi and the Mysterious Book*'s five ARM64 modules (`main`, `subsdk0`, `subsdk1`, `subsdk2`, `sdk`) are statically lifted to portable C by **`st-recomp`**; [`runtime/`](runtime/) supplies the Horizon OS kernel, load-order symbol resolution, H.264 decoding, memory management, audio, input, and the Storybook Meadow settings UI.
- **GPU:** Switch 2 NVN 2 commands execute on **Vulkan 1.3** with Graphics Pipeline Libraries, **`st-sm86-spirv`** native Ampere SM86 → SPIR-V shader compilation, 128-bit coalesced GPU compute mirror diff write-back, AMD FSR 1.0, and frame pacing.
- **Launcher & Packaging:** **`YATMBLauncher.exe`** (native Rust / egui) and the native MSVC SDL3/ImGui Setup Wizard ship with zero Python and zero `.NET` dependencies.

## 🙏 Credits & licence

Built with **SteelTemple-RS** (`st-recomp`, `st-sm86-spirv`, `st-launcher`), **SDL3**, **Dear ImGui**, **Vulkan Memory Allocator (VMA)**, **libopus**, **libvpx**, **dav1d**, **zstd**, and **FidelityFX FSR**.

Licensed under the **GNU GPL v3 or later** (see [`LICENSE`](LICENSE)); permissive and third-party notices are preserved in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).

---

<div align="center">

<sub>Yoshi and the Mysterious Book is a trademark of Nintendo. This is an unofficial non-commercial fan research project, not affiliated with or endorsed by Nintendo. Please support the official release.</sub>

</div>
