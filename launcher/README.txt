VIctory-RD · R&D-009
=====================

On Windows x64 with an x86-64-v3 CPU and a Direct3D 12 GPU with Shader Model
6.6, extract the bundle and open VIctory-RD.exe beside victory.exe. Select
the folder of your authorized title in Overview. Press Play to start.

Settings
--------
Settings includes graphics, a save profile, log detail, cache location
and the startup warm-up mode. Select an existing cache folder to keep its
compatible shaders and pipelines. For DLSS, point the launcher to your
separately installed Streamline SDK. The bundle contains no title assets,
user caches, BCPack tables or NVIDIA SDK files.

Series S uses Quality when DLAA is selected. The output stays at 1080p.
The Overview page shows the effective mode.

Test profiles in Overview run Series X at 1440p in Native or DLSS Quality.
Each has a Reference and a Combined run. Combined enables GUARD_BATCH,
CARD_BATCH, UNDER_EXACT, ENHANCED_GLOBAL, KEPT_RAW and DYNAMIC_BEST_FIT.
Both use the title frame target, turn Frame Generation off, clear shader
exclusions and write one-second telemetry beside the launcher.

Choose your authorized local table file using Settings > BCPack tables.
VICTORY_BCPACK_TABLES and BCPACK_TABLES in Further switches remain supported.
The runtime checks the file at launch before the title requests textures.

Incremental prepares up to 48 used native pipelines before Play. On demand
starts immediately. Warm used pipelines in Overview prepares up to 256
without launching the title. A new cache grows as you play.

While playing, F1 opens settings and labels which changes need a restart.
F3 toggles the performance panel. Its Present rate measures successful
presents. The GPU figure is an estimate. Streamline reports generated
frames where the runtime has enough samples. F2 captures a frame only with
the separate diagnostics build.

Logs and local files
--------------------
The Logs page opens the directory, packs a zip bundle (Zip logs / `victory zip-logs`),
and shows the tail of each selected log. Use prepare.log for cache checks, matches,
refusals and deferred recipes.

Compatibility switches in Settings expose optional GPU/memory paths (range lock,
GPU detile, fenced stream retire), startup/movie controls (skip Bink, skip start,
movie FrameGen gate), screen-effect toggles, and DualSense HID/triggers/haptics.

Settings: %LOCALAPPDATA%\foxhound\launcher.ini
Logs:     %LOCALAPPDATA%\foxhound\logs
Cache:    %LOCALAPPDATA%\victory\cache (unless selected elsewhere)

The executables are unsigned. The SHA-256 file verifies the ZIP and the
manifest identifies the source commit and hashes of the packaged files.
See RELEASE-NOTES.md for qualification and distribution status.
