<div align="center">

# VIctory-RD

Windows x64 compatibility layer for a supported Xbox Series title.

[Quick start](#quick-start) · [Pipeline cache](#pipeline-cache) · [Settings](#settings) · [Research](#research) · [Credits](CREDITS.md) · [Changelog](CHANGELOG.md)

</div>

VIctory-RD runs from files you supply and translates graphics work to Direct3D 12. It is based on [VIctory](https://github.com/Marvisak/VIctory) and [FoxHound](https://github.com/readmet3xt-lab/foxhound). R&D-008 focuses on rendering correctness, frame pacing, and memory use.

## Quick start

1. Extract the [RD008 Windows x64 launcher bundle](https://github.com/destr0yeer/VIctory-RD-public/releases/tag/rd008) and keep **VIctory-RD.exe** beside **victory.exe**.
2. In **Overview**, select the directory containing your own authorized title executable.
3. In **Settings**, choose a save profile and graphics options. For DLSS, select your separately installed Streamline SDK.
4. Select **Play**. **F1** opens in-game settings. **F3** toggles the performance panel. **Logs** shows preparation and runtime output.

The bundle requires an x86-64-v3 CPU, Windows x64, a Direct3D 12 GPU with Shader Model 6.6 and current drivers. The reference PC uses a Ryzen 7 9800X3D, RTX 4070 Ti 12 GiB, 32 GiB RAM and an SSD. See the [launcher release notes](docs/rd/008/launcher-release.md).

BCPack-compressed textures require a compatible local table file you are authorized to use. Set `VICTORY_BCPACK_TABLES`, or enter `BCPACK_TABLES=…` in **Settings → Further switches**. BCPack reads fail without usable tables. The publication includes the decoder source.

The public CPU support target is AMD Zen 2 or newer with native CLZERO, MONITORX and MWAITX. The title may stop on Intel or other CPUs that lack those instructions.

### Build from source

Install the pinned Rust MSVC toolchain, Visual C++ Build Tools and Windows SDK. The launcher uses the Windows .NET Framework compiler.

```powershell
cargo build --locked --release -p victory
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\scripts\build-launcher.ps1
Copy-Item .\target\release\victory.exe .\target\launcher\victory.exe
```

Run **VIctory-RD.exe** in `target\launcher`. To package a committed checkout, pass `-Package` to the build script. The ZIP and SHA-256 are written to `target\packages` by default. [Configuration example](victory.example.toml)

## Pipeline cache

**Incremental** startup checks recorded used pipelines and processes at most 48 new native PSOs per launch. **On demand** goes straight to the title. **Warm used pipelines** processes up to 256 without starting the title. A fresh cache fills as the title draws scenes.

Keep the runtime at a stable path to reuse the vendor's driver cache. In **Settings**, select an existing cache directory to reuse its compatible translated shaders, Pipeline Book and D3D12 library. The default cache is `%LOCALAPPDATA%\victory\cache`. Warm-up reports reuse, duplicate native PSOs, failures and deferred recipes in **Logs**.

Full Book warm-up and a separate shader scan are available from the CLI.

```powershell
.\victory.exe warm --startup
.\victory.exe warm --jobs 2
.\victory.exe shaders 'C:\Games\MyTitle' --jobs 4
```



## Settings

| Control | Applies | What it changes |
| --- | --- | --- |
| F1 → Resolution and display | On restart | Console profile, output size and window mode |
| F1 → DLSS and Frame Generation | On restart | NVIDIA upscaling and interpolation on supported hardware |
| F1 → Ray tracing | On restart | Experimental BVH and resolve paths. Off in the reference profile |
| F1 → Textures, VRAM limit, indirect light | On restart | Texture loading, local memory target and lighting approximation |
| F1 → Title FPS limit | On restart | Title frame interval. 40 and 60 FPS are experimental settings |
| F1 → Process priority | Immediately | Priority of the running title process |
| F3 | Immediately | Toggles the performance panel |

F3 plots successful Present intervals and their 1% low over the latest 120 samples. The GPU time is an estimate from queue-idle measurements. Generated FPS is reported from Streamline when a sample window is complete. Fresh base-frame FPS remains unavailable pending verified output and fence tracking.

## Research

See [Architecture](docs/architecture.md) and [R&D-008 progress](PROGRESS.md).

Use the [RD008 tag](https://github.com/destr0yeer/VIctory-RD-public/tree/rd008) as the reproduction baseline. The [O2 research branch](https://github.com/destr0yeer/VIctory-RD-public/tree/codex/rd008-o2-sdk-output) tracks Streamline output, command-list bindings and where the frame is presented. Include the release tag or exact commit when comparing results.

The reference profile uses Series X at 2560×1440 output, DLSS Quality, and frame generation off. On the reference machine, the RD0 executable evaluated DLSS Quality three times on synthetic textures at 1706×960 input. That smoke test does not measure game performance. The previous RD007 Release harness reported 1,125 passed, zero failed, and 53 ignored.

The available gameplay runs cover limited scenes. Cold pipeline compilation can stall rendering or leave required work incomplete. Late DLSS failures may retain earlier output. Ray tracing and texture residency remain under investigation. A repeatable warmed route, comparable external baseline, and fresh base-frame measurements are still required to evaluate the 30 FPS target.

## Roadmap

1. Validate vendor-gated float lowering against a GPU oracle.
2. Resolve output ownership and ordering at SDK, copy, and Present boundaries.
3. Qualify descriptor pressure, resource residency, and frame pacing on a warmed route.
4. Qualify the experimental release on a repeatable gameplay route.

## License and attribution

VIctory-RD uses [GPL-3.0-or-later](LICENSE). The public source starts from an audited RD008 snapshot. See the upstream projects for original commit histories and authorship. [Credits](CREDITS.md) · [Asset policy](docs/asset-policy.md) · [Changelog](CHANGELOG.md)
