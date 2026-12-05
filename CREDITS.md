# Credits

VIctory-RD builds on the work of the VIctory community. Original notices and attributions remain with the source. The upstream links below point to project histories and their contributors.

## Upstream and code lineage

- [VIctory](https://github.com/Marvisak/VIctory) by Marvisak and contributors provided the loader, runtime services, D3D12 backend and shader recompiler.
- lucaseddd's [Series S render-scale investigation](https://github.com/Marvisak/VIctory/issues/3901) and trustno1-coder's [VIctory-NVIDIA crash reference](https://github.com/trustno1-coder/VIctory-NVIDIA/blob/5fabb46eaf6ed8771321787f8871051abde69b9b/docs/crash-addresses.md) informed the RD008 startup fix.
- [FoxHound](https://github.com/readmet3xt-lab/foxhound) and its contributors provided the integration base, original Windows launcher, diagnostics, shader warm-up and renderer work.
- Grein's [FoxHound GUARD_BATCH change](https://github.com/readmet3xt-lab/foxhound/commit/8ecf5ab5114958ad44f59dcdba6631436e4abe55) informed RD008's batched refresh guards. GPL-3.0-or-later.
- readmet3xt-lab's [FoxHound CARD_COMPARE_BATCH change](https://github.com/readmet3xt-lab/foxhound/commit/40b7f157b4f2acdd199cb7d676712b110e81cd4e) provided the GPU job table design for per-resource compare and rehash. GPL-3.0-or-later.
- readmet3xt-lab and trustno1-coder's [FoxHound capped descriptor heap change](https://github.com/readmet3xt-lab/foxhound/commit/13f9b2a3bce80a3a3fc2c39b764c4a30013f2dc6) identified dynamic slot pressure. RD008 keeps the title slot boundary and adapts allocation to preserve longer free runs. GPL-3.0-or-later.
- readmet3xt-lab's [FoxHound texture pool change](https://github.com/readmet3xt-lab/foxhound/commit/47bd47b773a7825e4f4ec51a62571e7add7bf2e0) informed tight-fit placement and available VRAM accounting. GPL-3.0-or-later.
- JokerAttack's [FoxHound PSO wait change](https://github.com/readmet3xt-lab/foxhound/commit/effe3e380b100bbddf49beafafa7c345ea6ae21f) informed per-pipeline completion. GPL-3.0-or-later.
- readmet3xt-lab's [FoxHound DLSS mode fallback](https://github.com/readmet3xt-lab/foxhound/commit/974d1fc74cff054f1fe442a9f20ed204423157bf) informed fallback selection by render ratio. GPL-3.0-or-later.
- David Valor's [FoxHound range union change](https://github.com/readmet3xt-lab/foxhound/commit/c4a74c188b85e6c5a4b9362c0fbccdfdc6470d10) informed in-place flight range merging. GPL-3.0-or-later.
- voidopcode's [Vilocity torn-frame investigation](https://github.com/voidopcode/vilocity/commit/ccb27fd648325b54ca28d40a966ced392ecdb763) isolated card-copy merges. RD008 retains merging and sends only the bytes the CPU changed. Vilocity native engine, GPL-3.0-or-later.
- voidopcode's [Vilocity split-loop analysis](https://github.com/voidopcode/vilocity/commit/c8c9e804eca96a02b9f577fe836b4fbab28bec2b), based on zmasi's [Mandy PR #2662](https://github.com/ProjectLeonida/mandy/pull/2662), informed partial wave execution analysis. GPL-3.0 compatible.
- voidopcode's [Vilocity lane-broadcast change](https://github.com/voidopcode/vilocity/commit/c91dff271383b4ccd11e17aebac7bb177881c617), after zmasi's Mandy PR #2662, informed preservation of the source lane in whole-wave sections. Vilocity native engine, GPL-3.0-or-later.
- justadudeinbulgaria's [Hydra PR #19](https://github.com/ToLIManl/VIctory-Hydra/pull/19), commit d71b26bc75e606e8b637a497541336473c65de21, informed the Enhanced Global Barriers path. GPL-3.0-or-later.
- justadudeinbulgaria's [Hydra PR #21](https://github.com/ToLIManl/VIctory-Hydra/pull/21), commit 45c0c6dff1c3f46dd9da4fa5bc572efe0344585e, informed the striped Shadow merge locks and completion-driven `wide_each`. GPL-3.0-or-later.
- justadudeinbulgaria's [Hydra PR #23](https://github.com/ToLIManl/VIctory-Hydra/pull/23), commit 01d93eaa18d4061df41878dae9e35fcd1d83eeba, informed the dynamic descriptor owner mirror, packed ListViews keys and shared placed-texture reads. GPL-3.0-or-later.
- justadudeinbulgaria's [Hydra PR #20](https://github.com/ToLIManl/VIctory-Hydra/pull/20), commit 46cd53e379378e2cd7c6c63d24ab7d0f674626f4, informed the per-list mesh interface cache. GPL-3.0-or-later.
- skornuta's [victory-stas scratch trim change](https://github.com/skornuta/victory-stas/commit/67b633319ad6ea6cdcacbb2223b48458e07b0f4c) informed retention of recently used scratch under memory pressure. GPL-3.0-or-later.
- illuminatedfellow's [victory-stas physical page number fix](https://github.com/skornuta/victory-stas/commit/6db90b6cf6d1c7569952322e0acd1e41f56b1c46) informed reuse before the 21-bit limit. GPL-3.0-or-later.
- ImTaneax's [VIctory-RTX3050-4gb RELAY_EACH change](https://github.com/ImTaneax/VIctory-RTX3050-4gb/commit/bd79bb1825dc030d536ad88cc4002bc1d3073b87) informed RD008's relay signal boundaries. GPL-3.0-or-later.
- ImTaneax's [VIctory-RTX3050-4gb MAP_HELD change](https://github.com/ImTaneax/VIctory-RTX3050-4gb/commit/038981b717e86e880656faf88203265444b218e4) informed RD008's sequential mapping lock scope. GPL-3.0-or-later.
- [fxceless/victory-fork](https://github.com/fxceless/victory-fork), [VIctory-7900XTX](https://github.com/avatarmanz/VIctory-7900XTX) and [cool_fox](https://github.com/codec-d/cool_fox) contributed upstream runtime, memory and graphics work.
- [VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA) and contributors provided ports in the upstream lineage and the reference for RD008 native PSO identity and incremental warm-up. The RD008 reference is [v2026.11.30.03](https://github.com/trustno1-coder/VIctory-NVIDIA/tree/e1251c3199465565147711887351d80359162bb0).
- [TrustNo1/Darner](https://git.gtahub.st/TrustNo1/Darner) (`v2026.12.04.01`) informed RD009 shader lowering fixes, `victory-simd`, range-locked memory watches, sharded page retirement, GPU compute texture detiling, streaming retire ledger, screen-effect toggles, Bink/movie gate/`zip-logs` helpers, and PS5 DualSense HID, adaptive triggers and audio haptics support. GPL-3.0-or-later.
- [DexNom/VIctory](https://github.com/DexNom/VIctory) contributed native 1440p output, FidelityFX for Series X and ray-tracing fixes. [VIctory-Belobug-AMD](https://github.com/Belobug/VIctory-Belobug-AMD) contributed lighting, renderer, texture upload and frame-rate work.
- [victory-amd](https://github.com/myokex/victory-amd) contributed memory-page guard and read-beside fixes. Thanks to myokex, Spexivus, joroyt, tightfall and Joshua Odom.
- Thanks to [ZJOU-VICTORY](https://github.com/FQY55kai/ZJOU-VICTORY), [victory-8gb](https://github.com/CuteBooty/victory-8gb), lichenlang89, Ahyildiz, LucaruluDev, Geckomacabre and cxy0072019-sketch for work credited upstream.
- Thanks to the contributors credited in FoxHound's NVIDIA ports, including Yve, qlfu, Ethan Anderson, Wiktorxd-1, 0xkn0wh3r3, harrisotiropoulos-jpg, mint17, BE29ZZ, ToolxMaster, Miquella135, adrianmjim, Robotniq, Capt-Speed, henriazz10 and shawn.

## Formats and tooling

- [FFmpeg](https://ffmpeg.org/) provided WMA Pro decoder and table references for the Rust XMA2 implementation. Credit to Baptiste Coudurier, Benjamin Larsson, Ulion, Sascha Sommer and the FFmpeg contributors. The source attributes and documents its LGPL-2.1-or-later origin.
- AMD texture-addressing source and Valve's Mesa ACO opcode tables retain their MIT notices in the corresponding modules.

## Research references

Thanks to the teams behind [ScarlettPort](https://github.com/ZigZagBoi1/ScarlettPort), [VIctory-TUFF](https://github.com/GamingCommunityCC/VIctory-TUFF), [VIctory-Drumroll](https://github.com/liam-mcelhaney122/VIctory-Drumroll), [Victory-4080Super](https://github.com/jzvgrow-dot/Victory-4080Super), [VIctory-Slipstream](https://github.com/PaperboyNZ/VIctory-Slipstream) and [VIctory-NVIDIA-Azter](https://github.com/azterisx/VIctory-NVIDIA-Azter) for implementations studied during research. [XCL](https://github.com/ivall/xcl) by ivall and contributors served as a behavioral reference. VIctory-RD thanks everyone who reported regressions, shared measurements or reviewed upstream patches.

NVIDIA Streamline, DLSS and Reflex are NVIDIA technologies. FidelityFX is an AMD technology. VIctory-RD is an independent project. Product names and trademarks belong to their owners.

VIctory-RD modifications are distributed under [GPL-3.0-or-later](LICENSE). The Windows bundle includes third-party dependency notices.
