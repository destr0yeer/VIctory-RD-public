# O2 · SDK output and native presentation fences

Set `VICTORY_RD_OUTPUT_TRACE=1` to append output events to the runtime's JSONL file in its working directory. This is a separate opt-in from the one-second window metrics. Use a disposable working directory for experiments with the CLI.

| Event | Evidence |
| --- | --- |
| `sdk_output_inputs` | DLSS evaluation ID, actual render/output/motion extents, jitter and motion scale passed to Streamline, near/far, history reset and reactive-mask status. The game route also records the host serials of color, depth and motion. The synthetic probe has no title serials. |
| `sdk_output_recorded` | SDK evaluation ID, host texture serial and SDK result. An error after entering evaluate can invalidate a previous match for the same texture. |
| `sdk_output_submitted` | The same evaluation on an executed host list, with its native D3D12 fence signal if the queue accepted it. Replaying a recording retains the evaluation ID and gets another fence. |
| `output_texture_write` | A tracked texture received a copy of an earlier candidate, or an observed write displaced a candidate. The row carries the destination, write kind, the source of a compatible copy, and both evaluation IDs when available. |
| `present_source` | Texture read by the native presentation copy or compositor, the earlier SDK match known at submission, the copy's signal fence, the actual Present result, and a sampled completed fence. |
| `shader_trace_config` | Requested shader hash, the early-depth setting and whether `LEAVE_OUT` excludes this shader. |
| `shader_work_submitted` | Submitted work with that pixel or compute shader. The row carries graphics target serials when applicable, known table SRV/UAV texture serials, the indirect command limit when applicable and the native submission fence. |

`candidate_sdk_source` identifies the original SDK texture. `candidate_copies` counts compatible full copies and `candidate_write_fence` identifies the most recent write in that chain. The completion fields sample the original SDK fence, most recent texture write and final Present copy separately. An unobservable fence is `null`, including the device-removed sentinel.

The trace follows the same-format, same-shape `CopyResource` path and full copies of single-subresource color textures in supported presentation formats. Observed partial and differently shaped copies, clears, resolves, uploads, alias transfers and prepared shader writes end a candidate on the destination. A transfer keeps the version that existed when the copy was submitted, even if a newer evaluation overwrites the original texture. `composed` describes the host compositor. The game's shader passes and whether their output reaches the displayed frame still need a game capture. The unique fresh-frame metrics remain unavailable.

## Synthetic hardware check

With an existing local Streamline installation configured, use these switches in PowerShell.

```powershell
$env:VICTORY_DLSS_MODE = 'quality'
$env:VICTORY_STREAMLINE_PRESENT = '1'
$env:VICTORY_RD_OUTPUT_TRACE = '1'
$env:VICTORY_LATE_WAIT = '0'
& .\victory.exe upscaler-check --device --present
```

Repeat with `VICTORY_LATE_WAIT=3` for the copy sent ahead. The probe presents the prior evaluation's synthetic output between evaluations and emits explicit completion samples. It uses no title assets.

Add `VICTORY_RD_OUTPUT_COPY=1` to insert a native copy through a separate intermediate texture before Present. In that run, look for a different `source` and `candidate_sdk_source`, with `candidate_copies=1`.

On an RTX 4070 Ti, each mode submitted 120 evaluations and had 119 accepted Presents with a matching SDK output and a completed producer fence. At the Present samples, the synchronous path had 119 completed copy fences and the copy-ahead path had 51. Later samples confirmed all 119 copy fences in both modes. These observations cover the synthetic direct-output route.

With the intermediate copy enabled, both modes matched all 119 accepted Presents to an earlier DLSS evaluation and a completed intermediate write. At the Present samples, the final copy had completed for 119 synchronous and 113 copy-ahead Presents. Later samples confirmed all 119 in both modes. PIX 2611.19 saved a GPU capture of the synthetic intermediate-copy run.

## PIX game capture

Launch the RD008 executable in PIX using **Launch for GPU Capture** and an isolated working directory. Use the same DLSS Quality profile as the selected game run and add `VICTORY_RD_OUTPUT_TRACE=1`. Once in the game scene, press **Print Screen** to capture the GPU frame. Keep the `.wpix` and accompanying log local. Compare the SDK output, writes into intermediate textures, compositor input and final backbuffer in event order. [Microsoft PIX capture instructions](https://devblogs.microsoft.com/pix/taking-a-capture/).

## Camera-turn smearing

The 1440p Quality test used Frame Generation off, ray tracing off and the title's 30 fps target. A timing capture measured 569 intervals between Present calls, averaging 41.7 ms and reaching 233.6 ms. A separate game JSONL trace had 943 accepted Presents between its first and last DLSS submissions. None matched a direct or full-copy candidate. The GPU capture contains one gameplay image, so identifying a temporal artifact requires a moving sequence or a repeatable camera turn.

The reported head smear also occurred with DLSS disabled at night. Daytime has yet to be checked. The launcher log confirmed a native 2560×1440 run with early depth enabled and the heat-haze shader excluded. The renderer logged indirect calls to `731a39171b568298` that were dropped under that exclusion. It also dropped the projected-decal resolve compute shader `e4a9f58e3acfcf7b` because translation rejected a lane-mask exchange under partial wave execution. Its relationship to the visual symptom remains open.

For a native 1440p comparison, select **DLSS Off**, clear any `FSR_PATH=1` override and restart. The shipping FidelityFX comparison is available separately in **1080p Series S** with Quality. RD008 maps DLAA to Quality on Series S and rejects incompatible FidelityFX profiles before loading the title.

To trace the heat-haze pass in a profile with the effect enabled, add both lines under **Further switches** and restart.

```text
RD_OUTPUT_TRACE=1
RD_TRACE_SHADER=731a39171b568298
```

The translator has an existing hypothesis for smearing over hair. An early depth test can stop glass behind the character from contributing its depth and motion to the foreground silhouette. Check `shader_trace_config` first. The launcher baseline requests early depth and excludes `731a39171b568298`. The isolated recovery-derived PIX launch profile uses a different shader configuration.

On a profile where the shader runs, compare the night camera turn before and after adding `731a39171b568298` to the existing comma-separated `LEAVE_OUT` value. Keep early depth and other shader settings fixed. Match the submission fence and texture serials to surrounding events. The trace covers direct and indirect work and statically resolved table textures. An indirect command limit can exceed the executed count. The trace records bindings and submissions without inspecting texture pixels or resolving dynamic heap accesses.

The GPU regression test submitted two held indirect groups of three and two commands, recorded both groups against their native fence and checked that every command ran once. This validates the submission trace with synthetic bindings.
