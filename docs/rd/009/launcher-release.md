# VIctory-RD · RD009 Pre-release 1

Launcher version `0.9.0.1`. See the bundled `CHANGELOG.md` for all ported fixes and switches since RD008.

## Highlights

- **Shader & Descriptor Fixes:** Lowered mixed-width `v_mad_u32_u16` / `v_mad_i32_i16`, strict shader flags & `f16_toward_zero` mask, `VICTORY_MESH_COUNTS=exact`, zero-copy `CacheKey::from_parts`, page-straddling `sync_record_parts`, `RENDER_TARGETS = 8` cap, DirectStorage `alias_ranges`, `VICTORY_AMBIENT_ALPHA`, and pipeline library `.next` recovery.
- **SIMD & GPU Memory (`victory-simd`):** Added `victory-simd` for shadow diffing and audio DSP convolution. Ported `VICTORY_RANGE_LOCK`, sharded `BTreeMap` page retirement, raw-twin descriptor gating, and `VICTORY_POOL_SMALL=auto` (enabled by default in the launcher on discrete NVIDIA GPUs).
- **GPU Detile & Streaming:** Ported compute texture detiling (`VICTORY_GPU_DETILE`) and fenced streaming retirement telemetry/ledger (`VICTORY_STREAM_RETIRE`).
- **Startup, Video & Diagnostics:** Added `VICTORY_SKIP_BINK`, `VICTORY_SKIP_START`, `VICTORY_MOVIE_GATE` (suppressing FrameGen on movie planes), and `victory zip-logs` + a **Zip logs** button in the launcher.
- **Screen Effect Toggles:** Added `VICTORY_NO_VIGNETTE`, `VICTORY_NO_AIM_VIGNETTE`, `VICTORY_NO_SCREEN_GRADIENT`, `VICTORY_NO_SCREEN_OVERLAY`, `VICTORY_NO_LENS_FLARE`, and `VICTORY_NO_DOF`.
- **DualSense Controller Support:** Ported PlayStation DualSense HID controller slot support, adaptive triggers, R2 vehicle notch / PS5 rumble patches, and PadHaptics mixer routing (`VICTORY_DUALSENSE`, `VICTORY_DS_TRIGGERS`, `VICTORY_DS_HAPTICS`).
- **Launcher (`0.9.0.1`):** Exposed all Wave 2/3 switches in the Settings page and wired `Zip logs` in the Logs page.

## Scope & Exclusions

- Ray tracing (`hwrt` / `dxr` / `xboxbvh`) is deferred.
- Intel non-AMD Zen 2 instruction emulation (`CLZERO` / `MONITORX` / `MWAITX`) is excluded (targets native AMD Zen 2+ CPUs).
- `alias_rt` and ultrawide Aspect Ratio (`VICTORY_ASPECT`) are deferred pending their prerequisite memory/compose changes.

## Validation

Full workspace test run (`cargo test --locked --release --workspace -- --test-threads=4`): 0 failures across `victory` (13 + 2), `victory-core` (13), `victory-formats` (40, 6 ignored), `victory-game` (3), `victory-gpu` (561, 46 ignored), `victory-hle` (198, 3 ignored + 1), `victory-loader` (43 + 3), `victory-pe` (36), `victory-pipeline` (8), `victory-shader` (337, 5 ignored), `victory-simd` (9), and `xtask` (6). `xtask policy` passed (323 files ok).

## Requirements

Windows x64, an x86-64-v3 CPU with native AMD `CLZERO`, `MONITORX` and `MWAITX`, Direct3D 12 with Shader Model 6.6, and your authorized copy of the supported title and its compatible local BCPack tables. NVIDIA DLSS / Frame Generation options require a compatible local Streamline SDK folder.

The ZIP includes the unsigned launcher (`VIctory-RD.exe`) and `dist`-profile runtime (`victory.exe`), license, credits, third-party notices, and `build-manifest.json` with source SHA and file hashes. Its SHA-256 is attached separately.
