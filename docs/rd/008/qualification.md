# RD008 gameplay qualification

Run the same route, title, Series X 1440p profile and save seed with each runtime. Supply `-Baseline` to compare with a previous build in the same batch. The runner starts Native (DLSS and FG off), Quality (FG off) and QualityFG with separate writable copies of the input seed. Use `-Modes Native` for a native-only check. Optionally supply `-CacheSeed` to start each run with the same warm cache. Use `-PrepareOnly` to check the launcher export and create the isolated directories without starting the title.

Use `-Modes Native,Dlaa,BalancedFG` to compare native rendering with DLAA without frame generation and DLSS Balanced with frame generation. Add `-IncludeIntegratedProfile` to run a third variant with the candidate's existing Combined profile, FoxHound sender, residency, shared pressure and shadow experiments together.

```powershell
.\qualify-rd008.ps1 -Launcher .\VIctory-RD.exe -Candidate .\victory.exe `
  -Baseline D:\previous\victory.exe -Title D:\Game\game.exe `
  -DataSeed D:\qualified-save\data -BcpackTables D:\local\bcpack-tables.bin `
  -Streamline D:\local\streamline -Route D:\qualified-save\route.json
```

The route file gives the startup inputs to reach the saved scene and the timed camera and player movement to execute there. Adapt the startup times to the chosen save. The example uses `L` and `J` for right-stick movement on the emulated controller. Disconnect a physical controller when using these bindings.

```json
{
  "startup_keys": "15-16:Enter,25-26:Enter,35-36:Enter",
  "duration_seconds": 20,
  "min_draws_per_present": 150,
  "actions": [
    { "at": 1, "key": "L", "hold": 1.5 },
    { "at": 5, "key": "W", "hold": 3 },
    { "at": 10, "key": "J", "hold": 1.5 }
  ]
}
```

Choose a threshold above the menu workload. The route starts after the candidate meets it for three telemetry windows at the requested output size and gameplay input is available. Pending startup presses are discarded at the transition. `qualification.json` records per-run status, artifact hashes and available metrics. It also reports descriptor refusals and recorded draws without an accepted Present before the route. Each run keeps its logs and raw telemetry. Check the route landmarks and inspect the same camera movement and materials in the candidate and baseline. The draw threshold alone cannot identify the scene. The report leaves visual acceptance and fresh base-frame counts unset. Present rate, Streamline evaluations and plugin-reported FG counts answer different questions.
