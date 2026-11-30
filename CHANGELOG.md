# Changelog

## RD008 · Experimental pre-release

- Add the VIctory-RD Windows launcher with separate Overview, Settings and Logs pages and a versioned release bundle.
- Warm recorded PSOs in bounded batches. Reuse matching native pipeline names and the compatible D3D12 library, and keep successful work across restarts.
- Extend the inherited F1 launcher menu with experimental ray tracing, hardware-aware frame generation, accessible option names, and immediate or restart labels.
- Make F3 available in Release builds. Show accepted Present rate, 1% low, frame intervals, memory, CPU submission, GPU estimates, and SDK-generated frame rate when available.
- Publish a clean source snapshot and a Windows launcher bundle. BCPack tables are supplied locally.

## RD007 Recovery · RD0 baseline

- Carry forward Recovery descriptor lifetimes, texture readback checks, and exact Wave64 lowering.
- The Windows CLI prerelease is tagged at the exact source used for its executable. It includes an integrity manifest and scoped headless DLSS and CLI evidence.
