# Changelog

## RD009 Pre-release 1

- Lower mixed-width `v_mad_u32_u16` / `v_mad_i32_i16` instructions, apply shader strict flags and `f16_toward_zero` masks, add `VICTORY_MESH_COUNTS=exact`, and switch `CacheKey::from_parts` to zero-copy lookups.
- Fix page-straddling descriptor sync (`sync_record_parts`), cap `OMSetRenderTargets` at 8, track DirectStorage `alias_ranges`, add `VICTORY_AMBIENT_ALPHA`, and harden `.next` recovery for pipeline libraries.
- Add the `victory-simd` crate and accelerate GPU shadow diffs and audio DSP convolution.
- Port per-range watch locking (`VICTORY_RANGE_LOCK`), sharded `RETIRED` tracking, raw descriptor twin skipping, and `VICTORY_POOL_SMALL=auto` placement on discrete NVIDIA GPUs.
- Port GPU compute texture detiling (`VICTORY_GPU_DETILE`) and fenced streaming retirement ledger (`VICTORY_STREAM_RETIRE`).
- Port `VICTORY_SKIP_BINK`, `VICTORY_SKIP_START`, `VICTORY_MOVIE_GATE` for DLSS FrameGen, and `victory zip-logs`.
- Port PostFX shader and title binary screen-effect toggles (`VICTORY_NO_VIGNETTE`, `VICTORY_NO_AIM_VIGNETTE`, `VICTORY_NO_SCREEN_GRADIENT`, `VICTORY_NO_SCREEN_OVERLAY`, `VICTORY_NO_LENS_FLARE`, `VICTORY_NO_DOF`).
- Port PS5 DualSense HID slots, adaptive trigger effects, trigger rumble curve, and PadHaptics audio routing (`VICTORY_DUALSENSE`, `VICTORY_DS_TRIGGERS`, `VICTORY_DS_HAPTICS`).
- Update the Windows Launcher (`0.9.0.1`) with persistent compatibility toggles on the Settings page and a `Zip logs` action on the Logs page.
- Ray tracing and Intel non-AMD Zen 2 instruction emulation are omitted from this build.

## RD008 integration candidate 3

- Enable Streamline presentation by default for DLSS without frame generation and preserve the DLSS hook when the frame-generation swap chain cannot be created.
- Hold frame-generation colour copies through Present. A bounded pool reuses a copy only after its recording and tags release it.
- Reuse exact multi-entry CBV table snapshots within a recording to reduce dynamic heap demand.
- Keep direct guest float Texture2D reads out of the host's dynamic descriptor range. Table snapshots retain their physical addresses.
- Refresh partly mapped textures when the runtime reports a mapping change. Use normal copyback and locked texture refreshes in the standard launcher profile.
- Add DLAA and Balanced with Frame Generation to the qualification runner.

## RD008 integration candidate 2

- Resolve root-indexed descriptor selections across the host heap limit. Release unpublished ranges when a constant-buffer snapshot fails.
- Preserve packed temporal color bits on integer UAVs and keep float stores for float views. Set `VICTORY_PACKED_IMAGE_STORE=0` to reproduce the earlier path.
- Limit idle texture and upload heap retention. Release fully idle sparse texture heaps under memory pressure. `VICTORY_POOL_IDLE_BUDGET=0` restores the previous retention policy.
- Prevent concurrent frame waits from consuming the same event tick.
- Run Native, Quality and QualityFG with one scripted route and isolated saves. Compare a previous build and the combined opt-in profile in the same batch.

## RD008 integration candidate

- Merge submission ranges in place and cache the native mesh command-list interface by default. Each has a rollback switch.
- Reject incomplete descriptor tables before binding and retain the ownership of ranges referenced by deferred commands.
- Associate deferred texture publication with the uploaded view. Rebuild copy layouts when either host alias changes and recopy when the recording sees a different source.
- Preserve packed words in the experimental temporal resolve lowering and add a scoped shadow fallback for the profile without a BVH builder.
- Adapt the FoxHound submission sender, early write watch and deferred descriptor writes with the RD008 copyback and output tracing contracts. Add experiments for shared GPU memory pressure and local VRAM headroom.

## RD008 Hotfix 2 · Experimental pre-release

- Validate the local BCPack tables before the supported title starts and let the launcher select the file.
- Reuse identical single-entry CBV table snapshots within a command recording. Keep title shader effects enabled by default.
- Add native and DLSS Quality profiles for comparing the six RD008 rendering experiments together against their reference.
- Qualify NVIDIA HOST_FLOAT mask 23 on RTX 4070 Ti and add opt-in deserialization for console compute PSOs.

## RD008 · Experimental pre-release

- Add the VIctory-RD Windows launcher with separate Overview, Settings and Logs pages and a versioned release bundle.
- Warm recorded PSOs in bounded batches. Reuse matching native pipeline names and the compatible D3D12 library, and keep successful work across restarts.
- Extend the inherited F1 launcher menu with experimental ray tracing, hardware-aware frame generation, accessible option names, and immediate or restart labels.
- Make F3 available in Release builds. Show accepted Present rate, 1% low, frame intervals, memory, CPU submission, GPU estimates, and SDK-generated frame rate when available.
- Publish a clean source snapshot and a Windows launcher bundle. BCPack tables are supplied locally.

## RD007 Recovery · RD0 baseline

- Carry forward Recovery descriptor lifetimes, texture readback checks, and exact Wave64 lowering.
- The Windows CLI prerelease is tagged at the exact source used for its executable. It includes an integrity manifest and scoped headless DLSS and CLI evidence.
