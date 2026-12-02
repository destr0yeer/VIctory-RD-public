# R&D-008

- RD008 introduces a Windows launcher, recorded PSO warm-up and the Release F3 diagnostics panel. See the [pre-release notes](docs/rd/008/launcher-release.md).
- O1 compared eight existing float-lowering forms on RTX 4070 Ti. Seven matched the control for all 169 inputs each. Native `fract` differed in 13 cases and remains outside the experimental profile. [O1 results](docs/rd/008/o1-host-float.md)
- The next runtime investigation follows [ADR 008-04](docs/adr/008-04-execution-completion-output.md). Track SDK evaluate, resource state restore, submit, fence completion and the accepted Present that consumed the output.

## O2 · Restore bindings after SDK evaluation

- The external callback now requests title binding replay after any call to the SDK evaluator, even if the SDK returns an error. This uses the shared playback path for immediate and THIN command lists.
- SDK failure is recorded separately from successful output publication. Only success marks the texture host-written and commits the last successful DLSS dimensions. A setup failure before calling the SDK leaves the bindings alone.
- The next qualification step is to tie the output version to the submitted list, completed GPU fence and the accepted Present that consumed it. The experimental release tag remains the control.

## O2 · Correlate SDK output with Present

- The opt-in JSONL trace identifies the host texture, recorded SDK evaluation, actual D3D12 signal and accepted Present. It samples GPU completion without waiting.
- Both synthetic hardware runs matched 119 accepted Presents to completed producer fences. At the Present sample, 119 synchronous copy fences and 51 copy-ahead fences had completed. [Trace fields and reproduction](docs/rd/008/output-trace.md)
- Tracking texture writes and composition on a game route is the next step before reporting unique fresh frames.

## O2 · Trace intermediate texture copies

- The same output trace now carries SDK candidates across compatible full copies in actual submission order. Observed writes that may replace the content end the candidate. A Present row exposes both the original SDK fence and the last texture write fence.
- The intermediate-copy test matched all 119 accepted Presents in each queue mode on RTX 4070 Ti. PIX 2611.19 saved a GPU capture of that path. Game shader composition and unique fresh-frame qualification remain open. [Trace and capture instructions](docs/rd/008/output-trace.md)

## O2 · Inspect the first game captures

- The game timing capture showed uneven Present intervals. In a separate game trace the copy tracker found no direct DLSS candidate on the presented textures. F3's unique fresh-frame metric remains unavailable.
- The trace now records the effective DLSS input parameters and the type of write that displaced an output candidate. The camera-turn test compares DLSS with FidelityFX at the same scale. [Game capture findings and reproduction](docs/rd/008/output-trace.md#camera-turn-smearing)

## O2 · Trace rendering shared by the native and DLSS paths

- The night scene can show the head smear at native 1440p with the heat-haze shader already excluded. The opt-in trace follows direct and indirect work for a selected pixel or compute shader, records bindings and associates the work with its submission fence.
- Startup rejects an explicit FidelityFX comparison outside the title's supported 1080p Series S settings. The native 1440p reproduction and the heat-haze check are recorded in the [camera-turn test](docs/rd/008/output-trace.md#camera-turn-smearing).

## CPU refresh · Reuse submission scratch

- Parallel buffer refresh, texture refresh, and upload fills return their scratch storage to the submission batch. Workers share a single allocation for their callback state. The scratch regression checks the same allocation and every processed item over repeated batches, including empty and single-item batches.

## Memory and descriptors · Release former slot owners

- Returning a dynamic descriptor after a recording reset now detaches its former resource owner before the slot can be reused. GPU-completed detached lists use the same path. Resource retirement happens outside the heap registry and slot locks.
- The D3D12 regressions verify that a returned slot stops holding its former owner, static slots and stale generations survive, and concurrent recordings keep their descriptor buffers through their GPU reads.

## HOST_FLOAT · Qualify the NVIDIA opt-in

- `VICTORY_HOST_FLOAT=7` enables the selected float forms on NVIDIA Wave32 devices. The effective mask participates in the translation cache key. The RTX 4070 Ti hardware test matched the portable lowering on 1,183 inputs across seven forms. The requested mask cannot enable the divergent `fract` form. [Hardware results](docs/rd/008/o1-host-float.md)

## DLSS and Frame Generation · Reject failed frame inputs

- With DLSS and Frame Generation combined, success publishes depth and motion for the frame. A failed evaluation supersedes older inputs even if they had not been used yet. Frame Generation also switches off when Streamline rejects the frame constants or its resource tags.
- A regression test covers an older success arriving after a failure and recovery on the next success. On the RTX 4070 Ti the synthetic DLSS run matched all 119 accepted Presents and the Frame Generation run reported 360 displayed frames for 180 Presents with status `0x0`.

## GUARD_BATCH · Batch view protection during CPU refresh

- `VICTORY_GUARD_BATCH=1` batches known refresh ranges after any required GPU copyback. It uses the existing guard and write journal, with the per-range path for unknown mappings. Concurrent tests cover aliased views, remaps, and lock-free faults.
- Game A/B pending against `b0b0fce`. Use the same native Series X 2560×1440 route and warmed cache with DLSS and FG off. Compare median FPS, P95/P99 frame times, dropped draws, peak RAM/VRAM, and visual output. Toggle only `VICTORY_GUARD_BATCH`.

## CARD_COMPARE_BATCH · Group compare and rehash dispatches

- `VICTORY_CARD_BATCH=1` groups disjoint piece spans for the same buffer and hash mode. Job slots stay reserved until their plans retire. The optional job buffer is 2 MiB. Overlapping spans, full job storage and frame recording use the scalar path.
- WARP and hardware tests matched hash flags and rehash behavior on reordered GPU jobs. Game A/B pending. Toggle only `VICTORY_CARD_BATCH` with `VICTORY_GUARD_BATCH=0`. Use the same native 1440p route and warmed cache. Compare median FPS, P95/P99 frame times, dropped draws, peak RAM/VRAM and visual output.

## Enhanced Global Barriers · Preserve compute access scopes

- Set VICTORY_ENHANCED_GLOBAL=1 to forward compute-only global UAV dependencies on supported D3D12 devices. Mixed groups, other scopes and frame recording keep the existing legacy UAV barrier.
- Scope validation and the hardware D3D12 dispatch-to-dispatch readback passed.
- Game A/B pending. Toggle only VICTORY_ENHANCED_GLOBAL on the same native 1440p route with a warmed cache. Compare median FPS, P95/P99 frame times, dropped draws, peak RAM/VRAM and visual output.

## Scratch pool · Retain recently returned buffers under pressure

- `VICTORY_SCRATCH_TRIM_IDLE=1` retains spare chunks for two seconds after return during ordinary pressure. The existing byte limits and full trim on critical commit or explicit idle-pool release still apply.
- Synthetic pressure sweeps retained a chunk used every frame, freed a cold chunk, enforced the cap and drained the remainder on critical trim. Game A/B pending against `282b075`. Toggle only `VICTORY_SCRATCH_TRIM_IDLE` and compare the scratch allocation count, median FPS, P95/P99 frame times, dropped draws, peak RAM/VRAM and visual output on the warmed native 1440p route.

## RELAY_EACH · Land up to the first ready title fence

- `VICTORY_RELAY_EACH=1` lets the relay publish a title fence before processing later completed submissions. The relay preserves the GPU fence check, queue order and the full batch when writes on opposite sides share a 64 KiB piece.
- Completed-prefix and readback-overlap tests passed. Game A/B pending against `f5d6cae`. Toggle only `VICTORY_RELAY_EACH` with the relay active. Compare title fence wait time, median FPS, P95/P99 frame times, dropped draws, peak RAM/VRAM and visual output on the warmed native 1440p route.

## MAP_HELD · Share the lock for sequential page aliases

- `VICTORY_MAP_HELD=1` holds the mapping and XMem locks once across the sequential batch. The same range logic handles aliases, runs, lazy views and early failure. The parallel path is unchanged.
- XMem tests covered both lock modes, dependent aliases, a missing source and a concurrent reader. Game A/B pending against `6105dda`. Compare with `VICTORY_MAP_THREADS=1` in both runs and only `VICTORY_MAP_HELD` toggled. Measure mapping time, median FPS, P95/P99 frame times, dropped draws, peak RAM/VRAM and visual output on the warmed native 1440p route.

## Shadow · Stripe merge locks by title page

- `VICTORY_SHADOW_STRIPES=1` lets disjoint 64 KiB title pages of a Shadow use different locks. Overlapping pages keep mutual exclusion and all paths acquire stripes in ascending order before the snapshot lock.
- Lock isolation and Shadow tests covered both modes. Game A/B pending against `a3d952c`. Toggle only `VICTORY_SHADOW_STRIPES` and compare landing lock time, median FPS, P95/P99 frame times, dropped draws, peak RAM/VRAM and visual output on the warmed native 1440p route.

## CPU refresh · Return scratch as soon as the work completes

- `VICTORY_WIDE_EARLY=1` waits for claimed work to finish and releases the input without waiting for queued helpers that claimed nothing. The caller gets its original allocation back.
- Shadow tests covered repeated reuse with no duplicate or missed items. Game A/B pending against `07faf24`. Toggle only `VICTORY_WIDE_EARLY` and compare CPU refresh time, median FPS, P95/P99 frame times, dropped draws, peak RAM/VRAM and visual output on the warmed native 1440p route.

## Descriptors · Avoid the owner lock for a repeated dynamic bind

- `VICTORY_KEPT_RAW=1` mirrors COM identity for exclusively owned dynamic slots. Retirement clears the identity before the allocator can publish a replacement generation. The old token cannot clear the new owner, even at the same slot number.
- The descriptor suite covered same-slot and same-COM-pointer reuse. Game A/B pending against `5797748`. Toggle only `VICTORY_KEPT_RAW` and compare recording time, median FPS, P95/P99 frame times, dropped draws, peak RAM/VRAM and visual output on the warmed native 1440p route.

## Descriptors · Pack ListViews keys without dropping generation

- `VICTORY_LIST_VIEW_KEYS=1` stores the validated record's two variable words in a `u64`. The full generation, kind and current recording remain part of the match.
- Descriptor tests covered cache hits, generation misses, foreign recordings and invalid tags. Game A/B pending against `55f55bd`. Toggle only `VICTORY_LIST_VIEW_KEYS` and compare recording time, median FPS, P95/P99 frame times, dropped draws, peak RAM/VRAM and visual output on the warmed native 1440p route.

## Textures · Read the placed cache concurrently

- `VICTORY_PLACED_READS=1` lets already-published placed textures be found under a shared lock. Creation and publication are exclusive, with a second lookup after a shared lookup misses.
- Concurrent requests for the same key returned one resource. The resource tests also covered mip growth and view lookup. Game A/B pending against `398fe01`. Toggle only `VICTORY_PLACED_READS` and compare recording time, median FPS, P95/P99 frame times, dropped draws, peak RAM/VRAM and visual output on the warmed native 1440p route.

## Recording · Cache the mesh dispatch interface

- `VICTORY_CACHE_LIST6=1` queries CommandList6 on the first mesh dispatch for each HostList and reuses the result across allocator resets. An unsupported interface follows the existing draw refusal path.
- The D3D12 test checked interface identity before and after a list reset. Game A/B pending against `96e9c8d`. Toggle only `VICTORY_CACHE_LIST6` and compare recording time, median FPS, P95/P99 frame times, dropped draws, peak RAM/VRAM and visual output on the warmed native 1440p route.

## Descriptors · Preserve longer runs without moving title slots

- Local RD007 logs showed both a fragmented refusal for 11 slots with 4,910 free and refusals with zero free. The capped host had 1,000,000 slots and the title requested 1,245,184. The existing RD baseline records title indices around 720,000, so a donor layout that leaves 606,783 title slots was not adopted. A complete current title index census remains open.
- `VICTORY_DYNAMIC_BEST_FIT=1` allocates from the smallest sufficient run and coalesces on retirement. The test reproduces a fragmented failure with first-fit and succeeds at the same capacity with best-fit. True capacity exhaustion remains possible. Game A/B pending against `72b9cdb`. Toggle only `VICTORY_DYNAMIC_BEST_FIT` and compare refusals, dropped draws, median FPS, P95/P99 frame times, peak RAM/VRAM and visual output on the warmed native 1440p route.

## VRAM · Preserve larger holes and count only reusable bytes

- `VICTORY_TEXTURE_TIGHT_FIT=1` takes the smallest aligned hole in the selected texture block and counts only free ranges that the allocator can use now. Retired pieces still wait out their reuse delay. Existing inter-block packing remains available.
- A synthetic allocation sequence succeeded with tight fit and failed with first fit in the same block. Pool tests covered the resting delay and concurrent reservations. Game A/B pending against `d974bc3`. Toggle only `VICTORY_TEXTURE_TIGHT_FIT` and compare the largest free range, texture fallbacks, median FPS, P95/P99 frame times, dropped draws, peak RAM/VRAM and visual output.

## PSO · Wake only waiters for the published pipeline

- `VICTORY_PSO_TARGETED_WAKE=1` gives each PSO its own completion signal. A compiler failure is published too, so it wakes its own waiters. The budget and queue ordering are unchanged.
- Pipeline tests covered unrelated completion, duplicate compilation requests and wake-up on a result. Game A/B pending against `c0f495c`. Toggle only `VICTORY_PSO_TARGETED_WAKE` and compare PSO wait time, dropped draws, median FPS, P95/P99 frame times, peak RAM/VRAM and visual output.

## CPU refresh · Merge flight ranges in place

- `VICTORY_JOIN_RANGES_IN_PLACE=1` sorts and coalesces overlapping and adjacent ranges in the caller's vector. With enough reserved space it performs the same union without allocating an output vector.
- Range and relay tests covered the same union and stable allocation identity. Game A/B pending against `f242d87`. Toggle only `VICTORY_JOIN_RANGES_IN_PLACE` and compare CPU refresh time, median FPS, P95/P99 frame times, dropped draws, peak RAM/VRAM and visual output.

## Rendering · Preserve neighboring GPU bytes during CPU merge

- `VICTORY_UNDER_EXACT=1` keeps exact CPU byte deltas in `Shadow::merge_under_writes` and batches short runs as masked word updates. The previous whole-word update could restore a neighboring GPU byte to an older value. Disjoint masks within one word can execute together. A buffer tail without room for a full word uses a byte-range copy.
- The upload test checks that two CPU byte changes preserve the neighboring bytes. Game A/B pending against `5866076`. Toggle only `VICTORY_UNDER_EXACT` and compare the night camera turn, frame times, dropped draws and peak RAM/VRAM with a warmed native 1440p run. The reported smear remains unverified.

## Wave64 · Account for lanes leaving a loop at different iterations

- `VICTORY_WAVE_SPLIT_LOOPS=1` marks loop blocks as partially executed when a per-lane branch splits iterations. The regression also checks ordinary in-loop reconvergence. The flag participates in shader cache identity.
- The saved `e4a9f58e3acfcf7b` shader was checked offline with Wave32 forced. Both modes still refuse the mask exchange at `0x1efc`, and folded lowering still rejects a multi-condition descriptor at `0x5288`. Game A/B pending against `4fb651f`. Use a warm cache for each setting and toggle only `VICTORY_WAVE_SPLIT_LOOPS`.

## XMem · Reuse encodable physical page numbers

- At the title's 21-bit limit XMem finds a contiguous free run, and stops issuing fresh numbers from the old bump range once reuse begins. Live IDs remain excluded. Passed 167 HLE tests plus the isolated remapping race subprocess.

## DLSS · Fall back to the launcher's render ratios

- `VICTORY_DLSS_SCALE_FALLBACK=1` tries the five launcher modes when Streamline supplies no usable render size. Plugin sizes still take priority. GPU suite passed 505 tests including valid and invalid fallback dimensions. An actual driver override still needs an in-game check.

## Wave64 · Preserve the source of a whole-wave broadcast

- `VICTORY_WAVE_LANE_VALUE=1` distinguishes a VGPR's own lane from a broadcast. Cross-half reads use the existing LDS exchange only where the lanes can meet. Symbolic cases cover lanes 0, 19, 32 and 63, and the widening test passes in both loop modes. The remaining paired/LDS work and an accepted decal PSO are pending.

- The RTX 4070 Ti HOST_FLOAT oracle passed 1,183 comparisons for the implemented forms. Bit 16 remains undefined in both checked NVIDIA revisions. The test verifies that requesting it leaves emitted DXIL unchanged, including `fract`.

## RD008 Hotfix 1 · Series S startup

- Five Series S starts with DLAA hit the title's render-target pool limit at Game Init (`0x2219650`). The launcher and runtime map this combination to Quality, which keeps the 1080p output and the 720p internal scene. Series X keeps its selected mode.


## RD008 Hotfix 2 · First Hotfix 1 follow-up

- Native and DLSS Quality launcher profiles compare the six switches as a group at Series X 1440p with FG off. GUARD_BATCH, CARD_BATCH, UNDER_EXACT, ENHANCED_GLOBAL, KEPT_RAW and DYNAMIC_BEST_FIT are enabled in Combined. The supported title validates the user-selected BCPack table file before loading. Missing and truncated files stop with an explicit error. The test PC's structurally valid local tables let both runs reach the menu.
- On RTX 4070 Ti driver 621.14, the combined configuration passed 507 GPU tests with 45 ignored. The test of concurrent CPU writes, GPU-style writes, copyback and refresh ran for 2,000 rounds. Its first exact-mode run exposed a fake D3D12 pointer in the unbacked test buffer, now given the correct test width. The three separately selected GPU tests for card rehash, enhanced UAV ordering and masked upload also passed under the combined configuration. Reference and Combined each averaged about 30 successful Presents/s in the last ten menu windows. There were no descriptor-allocation refusals there. Local memory was roughly 17% of the budget and the menu did not run DLSS evaluations. These runs do not exercise the city route or the exhaustion condition.
- Matching single-entry CBV tables now share by host heap identity, exact guest address and size within a recording. The regression binds identical descriptors at two guest slots, a different size and a separate heap, then resets the recording. This reduces actual slot demand without moving title indices. The exhausted-heap condition in dense gameplay remains open.
- The startup logs again reached at least 2,048 calls for 0x218 and 16,384 for 0x1c8. The 0x218 opt-in path validates the four FSPX parts, makes a platform PSO before reporting success, and allows the title's existing fallback on refusal. A D3D12 test exercised successful creation and malformed descriptions. 0x1c8 still needs its graphics register packet and stage metadata decoded.
- The historical RD007 outdoor window is the upper-load evidence currently available. It recorded 34.27 ms of CPU submission work per successful Present, with upload and copyback measurements that overlap. DXGI local memory reached 11.32 GiB against 10.80–10.94 GiB of budget and nonlocal memory reached 6.98 GiB. DLSS returned code 39 2,418 times. The independent RD008 PIX capture yielded 569 Present intervals averaging 41.7 ms and up to 233.6 ms. These observations prioritize reducing submission work and local memory pressure. Neither dataset proves the current bottleneck on the reported 10 FPS route.
- The CPU sender ports, paired Wave64 plus LDS and decal work, Whiplash-NVIDIA residency, Hydra Stage 16 and sustained fresh-frame measurement remain pending. The launcher removes its prior default shader exclusions to keep the visual comparison representative.

## RD008 integration candidate

- The standard profile merges flight ranges in place and reuses the D3D12 mesh-list interface. The regressions check the exact range union, reuse of its allocation and COM interface identity across Reset. Each optimization accepts a `=0` rollback.
- The descriptor snapshot path refuses invalid mappings and allocation failure before using the table. Scratch failure stops publication. The remaining limitation is contiguous capacity on a capped shader-visible heap, especially while recordings and flights still hold slots.
- Deferred texture flips use the identity captured with the upload, following NVIDIA PR #3840. Alias copies validate both host layouts and track the source and destination used by each recording, following #3776.
- The NVIDIA 29.02 to 29.03 history shows that a warm cache masked the Wave64 foliage regression. The 30.02 lineage also carried partial copyback and texture ownership changes. The diagnostic ports of #4003 and #3874 exercise packed temporal colour and disabled-builder shadows on D3D12. Camera smearing at native resolution still needs a scene capture that traces motion vectors, depth, jitter and history to their consumers.
- The FoxHound sender keeps copyback snapshots in preparation order and records output only after the native queue signal. `SUBMIT_SPLIT` and `ASK_FIRST` ran in the native 1440p menu. Dense traffic through `OFF_LINE` still needs its own check.
- Hydra Stage 16 contributes hysteresis for shared GPU memory pressure. NVIDIA #4005 contributes an absolute local-memory reserve for speculative texture admission and idle reclaim. Both are opt-in. The remaining Stage 16 pacing work and the Whiplash-NVIDIA sparse buffer and residency manager still need integration and flight-lifetime validation.
- This branch keeps the experimental `0x218` fast path with the title fallback. The `0x1c8` graphics register and stage records and the remaining Wave64/LDS cases still need implementation. The current RD008 sweep relies on ownership counts, so the existing NVIDIA slot-eviction patches #3750 and #3272 need an equivalent ownership design before porting. `VICTORY_PLACED_READS` currently gates both the placed cache and card-copy reads. Keep it off in the standard profile until these callers can be measured independently.

## RD008 integration candidate 2

- Root-constant-indexed descriptor tables now resolve their selected slots before binding. A capped native D3D12 heap covers snapshots above the physical title-slot ceiling, backwards wrap and invalid selections. Failed CBV snapshots defer no upload into a recycled slot. The regression injects allocation failure after one CBV, reclaims the entire capacity and retries successfully.
- Packed temporal color uses the typed `R32_UINT` UAV path only when the actual host texture view and shader data flow both match. A D3D12 readback verifies that NaN-shaped packed words survive and a distinct float view keeps its RGBA values. Motion, depth, jitter and history still need a city-scene comparison.
- The idle block budget limits spare texture and staging heaps. A D3D12 test verifies that trimming preserves a leased sparse tile and releases the heap once it becomes idle. The full sparse mapping check on the RTX was skipped because the D3D12 debug layer is unavailable. Sparse buffer residency and savings under sustained scene load remain open.
- Concurrent waiters now consume distinct frame-event ticks and share the original timeout budget across retries. The GPU suite passed 516 tests with 45 ignored.
- The qualification script ran under Windows PowerShell 5.1 and PowerShell 7. A native smoke test completed the runner's baseline, candidate and integrated variants at 2560×1440 with about 30 successful Presents/s in the menu and zero descriptor refusals. Quality and QualityFG reached the menu. Reflex reported success in QualityFG. The menu did not exercise DLSS evaluations or generated frames. The higher workload threshold expired before qualification. These runs do not establish native scene frame rate or clean visuals. See [the qualification procedure](docs/rd/008/qualification.md).
- A longer startup with one-second confirmation presses reached the initial 3D scene on the RTX 4070 Ti. The diagnostic runtime reproduced exhaustion on a request for 4,096 contiguous slots. With the packaged runtime and the same warmed seed, the measured standard run recorded 3.63 accepted Presents/s, 347 ms P95 and 16,242 descriptor refusals in 18.75 s. The combined profile recorded 3.59 accepted Presents/s, 377 ms P95 and zero refusals in its 18.92 s measurement window. The same combined run recorded 956 refusals after that window. Shared memory peaked at 6.57 GiB and 5.86 GiB respectively during measurement. These runs identify continuing capacity and throughput problems and do not qualify the combined profile for default use.
- The updated Windows PowerShell run stopped startup inputs when the action schedule began. Its 18.79 s native measurement recorded 3.62 accepted Presents/s, 387 ms P95 and 47,084 descriptor refusals after 2,376 startup refusals. The run did not report a GPU error. The variation in refusals across runs requires a longer repeatable scene comparison before promotion.

## RD008 integration candidate 3

- The December 2 DLAA log reports the missing Streamline `presentCommon()` callback. The Balanced+FG log shows a capped 1,000,000-entry host heap for 1,245,184 guest slots, descriptor refusals and SDK out-of-order warnings. Both reports describe visual defects in gameplay.
- The runtime enables the Streamline swap-chain hook by default and uses the DLSS hook if the alternate FG creation path fails. The hardware smoke completed 120 DLAA evaluations and 180 Balanced+FG Presents with `slShutdown` succeeding in both cases. The FG colour pool keeps the source identity and gives in-flight recordings distinct destinations.
- Partly mapped textures refresh when mapping changes are reported. The launcher leaves `WC_NO_BACK` and `TEXTURE_NO_WAIT` out of its standard environment so normal copyback and mapping synchronization apply. The test runner exports the same profile and has explicit DLAA and Balanced+FG modes.
- Exact multi-entry CBV snapshots can share a lease for the life of a command recording. This reduces duplicate allocations. The native qualification still reproduced exhaustion and fell below the performance target.
- The three-mode run before the guest texture index guard measured 3.51 accepted Presents/s and 42,850 descriptor refusals in Native. DLAA measured 3.77 accepted Presents/s, 6,273 refusals, 74 successful SDK evaluations and no `presentCommon()` warning. Balanced+FG measured 9.54 accepted Presents/s and 252 SDK-reported frames. It logged two out-of-order warnings and 12,744 descriptor refusals before its measured window. Reflex enabled successfully during that run. None of these metrics certifies a visual fix.
- The direct guest float Texture2D path now checks the bound heap's static limit before it can read a physical slot. The hardware regression places different texels in the guest and host snapshot ranges and checks the guest and null results. Out-of-range views still need general remapping and typed null descriptors for other resource kinds.
- A separate title startup with `VICTORY_DESERIALIZE_COMPUTE=1` reached 256 accepted `0x218` creates and at least 1,024 refusals. The fallback stays available and the decoder remains opt-in.
