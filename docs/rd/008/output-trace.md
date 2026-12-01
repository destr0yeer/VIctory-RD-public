# O2 · SDK output and native presentation fences

Set `VICTORY_RD_OUTPUT_TRACE=1` to append three event types to the runtime's JSONL file in its working directory. This is a separate opt-in from the one-second window metrics. Use a disposable working directory for experiments with the CLI.

| Event | Evidence |
| --- | --- |
| `sdk_output_recorded` | SDK evaluation ID, host texture serial and SDK result. An error after entering evaluate can invalidate a previous match for the same texture. |
| `sdk_output_submitted` | The same evaluation on an executed host list, with its native D3D12 fence signal if the queue accepted it. Replaying a recording retains the evaluation ID and gets another fence. |
| `present_source` | Texture read by the native presentation copy or compositor, the earlier SDK match known at submission, the copy's signal fence, the actual Present result, and a sampled completed fence. |

`accepted` records a successful native Present. `candidate_gpu_complete` and `copy_gpu_complete` describe the fence at the later sample. An unobservable fence is `null`, including the device-removed sentinel. A texture match covers SDK evaluations on that allocation. Game composition and intervening writes still need content tracking before the window metrics can report unique fresh frames.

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

On an RTX 4070 Ti, each mode submitted 120 evaluations and had 119 accepted Presents with a matching SDK output and a completed producer fence. At the Present samples, the synchronous path had 119 completed copy fences and the copy-ahead path had 51. Later samples confirmed all 119 copy fences in both modes. These observations cover the synthetic direct-output route.
