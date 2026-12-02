# VIctory-RD · RD008 integration candidate 3

Launcher version 0.8.0.5. See the bundled changelog for the changes since Hotfix 2.

- Submission ranges are merged in place. Mesh dispatch reuses the native command-list interface across resets. Set `VICTORY_JOIN_RANGES_IN_PLACE=0` or `VICTORY_CACHE_LIST6=0` to compare with the previous implementation.
- Root-indexed descriptor selections can snapshot slots above the host limit. Failed CBV snapshots return unpublished slots. Deferred texture uploads preserve their descriptor key, and replaced aliases receive current copy layouts and contents.
- Typed integer UAV stores preserve packed temporal colour. Idle texture and upload heaps are bounded, and concurrent frame waits take distinct event ticks.
- The FoxHound sender, disabled-BVH shadow fallback, shared-pressure policy and additional residency changes remain opt-in for scene qualification.
- DLSS-only swap chains now forward Present to Streamline by default. `VICTORY_STREAMLINE_PRESENT=0` permits a diagnostic comparison. Frame Generation holds the interface-free texture through Present and accepts inputs matching the output size.
- The standard launcher uses normal copyback and synchronized reads for ordinary texture refreshes. Mapping notifications bypass the fallback polling interval for partly mapped textures.

- **BCPack tables** in Settings selects your authorized local table file. The runtime validates it before starting the supported title.
- **Test profile** in Overview sets up Series X at 1440p as Native or DLSS Quality. Each mode offers a Reference run and a Combined run. Both turn Frame Generation off, clear shader exclusions and write telemetry. The default launcher also leaves the two previously excluded shaders enabled.
- Identical constant-buffer table snapshots can share a dynamic allocation within a command recording. This reduces descriptor demand on those recordings.
- Direct guest float Texture2D accesses use the bound heap's static limit. High guest slots still need a general remapping path.
- NVIDIA Wave32 devices can opt into `HOST_FLOAT=23`. The RTX 4070 Ti matched the portable lowering on 1,859 test inputs. The console's `0x218` compute PSO method has an opt-in implementation through `DESERIALIZE_COMPUTE=1`.
- The launcher retains incremental startup warm-up and can prepare up to 256 recorded PSOs on request. F1 opens settings and F3 toggles the performance panel.
- The package includes `qualify-rd008.ps1` and `QUALIFICATION.md` for running a single route across a baseline, the candidate and the integrated test profile.

The Series S startup fix from Hotfix 1 keeps the 1080p output and a 1280×720 internal scene when DLAA is selected. Series X keeps its selected mode.

## Validation

The D3D12 suite covers descriptor snapshot reuse and copy resource lifetimes. The Streamline hardware check exercised DLAA-only presentation for 120 evaluations and Balanced with Frame Generation for 180 Present calls. Open-world visual and performance qualification, full descriptor remapping, Graphics PSO `0x1c8` and the saved Wave64/LDS decal shader remain open. [RD008 checkpoints](https://github.com/destr0yeer/VIctory-RD-public/blob/codex/rd008-o2-sdk-output/PROGRESS.md)

## Requirements

Use Windows x64, an x86-64-v3 CPU, Direct3D 12 with Shader Model 6.6 and your authorized copy of the supported title and its compatible local BCPack tables. The title expects native AMD CLZERO, MONITORX and MWAITX. NVIDIA options require a compatible local Streamline installation.

The ZIP includes the unsigned launcher and runtime, license, credits, dependency notices, and a build manifest with the source SHA and per-file hashes. Its SHA-256 is available as a separate asset. Supply title files, BCPack tables and SDK binaries separately. [Project credits](https://github.com/destr0yeer/VIctory-RD-public/blob/rd008-hotfix.2/CREDITS.md)
