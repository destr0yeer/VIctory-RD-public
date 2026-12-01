# VIctory-RD · Experimental pre-release RD008 Hotfix 1

- Windows launcher with Overview, Settings and Logs. F1 opens in-game settings. F3 toggles Present, frame pacing and memory diagnostics.
- The default launch processes up to 48 previously used native PSOs. Warm used pipelines can process up to 256 on request. The runtime can reuse matching PSOs from the local cache and a compatible D3D12 library.
- The Windows x64 bundle includes the launcher, runtime, credits, dependency notices and a build manifest. Verify the archive using its SHA-256 file. The GitHub tag contains the corresponding source.

## Startup fix

The Series S profile now uses DLSS Quality when DLAA is selected. This keeps the 1080p output and a 1280×720 internal scene within the title's render-target pool. Series X can still use DLAA. Existing saved settings are reused, and the launcher shows the effective mode in Overview. The CLI applies the same limit to direct launches and FidelityFX comparisons.

This bundle includes the RD008 experimental CPU refresh, memory, descriptor, PSO and rendering changes. Each can be enabled separately as described in `PROGRESS.md`. The saved Wave32 decal pass still needs a working translation. [RD008 checkpoints](https://github.com/destr0yeer/VIctory-RD-public/blob/rd008-hotfix.1/PROGRESS.md)

## Requirements and limits

Use Windows x64, an x86-64-v3 CPU, Direct3D 12 with Shader Model 6.6 and your own authorized copy of the supported title. Optional NVIDIA features require a compatible local Streamline installation.

Title execution targets AMD Zen 2 or newer with native CLZERO, MONITORX and MWAITX. The XCL-derived emulation is excluded. On CPUs missing those instructions, including Intel, the title may stop with an illegal instruction.

BCPack-compressed textures require compatible tables that you are authorized to use. Supply the path through `VICTORY_BCPACK_TABLES` or set `BCPACK_TABLES=…` in the launcher's **Further switches**. The pre-release carries the decoder. Without usable tables, BCPack reads fail and affected textures can be missing. Place user data and caches outside the source checkout.

The package excludes game assets, BCPack tables, SDK binaries, driver libraries and user caches. The executables are unsigned. Gameplay and sustained fresh-frame measurements are still in qualification.

[Project credits](https://github.com/destr0yeer/VIctory-RD-public/blob/rd008-hotfix.1/CREDITS.md)
