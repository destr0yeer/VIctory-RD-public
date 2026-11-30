# R&D-008

- RD008 introduces a Windows launcher, recorded PSO warm-up and the Release F3 diagnostics panel. See the [pre-release notes](docs/rd/008/launcher-release.md).
- O1 compared eight existing float-lowering forms on RTX 4070 Ti. Seven matched the control for all 169 inputs each. Native `fract` differed in 13 cases and remains outside the experimental profile. [O1 results](docs/rd/008/o1-host-float.md)
- The next runtime investigation follows [ADR 008-04](docs/adr/008-04-execution-completion-output.md). Track SDK evaluate, resource state restore, submit, fence completion and the accepted Present that consumed the output.
