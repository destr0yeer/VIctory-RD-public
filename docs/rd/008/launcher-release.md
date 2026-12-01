# VIctory-RD · Experimental pre-release RD008 Hotfix 2

- **BCPack tables** in Settings selects your authorized local table file. The runtime validates it before starting the supported title.
- **Test profile** in Overview sets up Series X at 1440p as Native or DLSS Quality. Each mode offers a Reference run and a Combined run. Both turn Frame Generation off, clear shader exclusions and write telemetry. The default launcher also leaves the two previously excluded shaders enabled.
- Constant-buffer tables binding the same address and size within a command recording can share a dynamic slot. This reduces descriptor demand on those recordings.
- NVIDIA Wave32 devices can opt into `HOST_FLOAT=23`. The RTX 4070 Ti matched the portable lowering on 1,859 test inputs. The console's `0x218` compute PSO method has an opt-in implementation through `DESERIALIZE_COMPUTE=1`.
- The launcher retains incremental startup warm-up and can prepare up to 256 recorded PSOs on request. F1 opens settings and F3 toggles the performance panel.

The Series S startup fix from Hotfix 1 keeps the 1080p output and a 1280×720 internal scene when DLAA is selected. Series X keeps its selected mode.

## Validation

The six rendering switches were enabled together for a 507-test GPU suite and three RTX hardware checks. Series X launch checks reached the menu at 2560×1440 with DLSS Quality. The open-world route, texture artifacts, sustained fresh-frame rate, and the 30 FPS target remain unverified. Graphics PSO method `0x1c8` and the saved Wave32 decal compute pass are still open. [RD008 checkpoints](https://github.com/destr0yeer/VIctory-RD-public/blob/rd008-hotfix.2/PROGRESS.md)

## Requirements

Use Windows x64, an x86-64-v3 CPU, Direct3D 12 with Shader Model 6.6 and your authorized copy of the supported title and its compatible local BCPack tables. The title expects native AMD CLZERO, MONITORX and MWAITX. NVIDIA options require a compatible local Streamline installation.

The ZIP includes the unsigned launcher and runtime, license, credits, dependency notices, and a build manifest with the source SHA and per-file hashes. Its SHA-256 is available as a separate asset. Supply title files, BCPack tables and SDK binaries separately. [Project credits](https://github.com/destr0yeer/VIctory-RD-public/blob/rd008-hotfix.2/CREDITS.md)
