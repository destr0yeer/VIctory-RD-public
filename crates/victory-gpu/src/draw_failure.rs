//! Exactly one classified outcome for each draw or dispatch dropped by
//! the host command encoder, with bounded context logging.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reason {
    PsoPending,
    PsoCreationFailed,
    UnsupportedShader,
    UnsupportedPipelineState,
    InvalidResource,
    DescriptorAllocationFailure,
    DescriptorMappingFailure,
    ResourceNotReady,
    InvalidCommand,
    DiagnosticPassDisabled,
    RayTracingDisabled,
    IndirectPreparationFailed,
}

const NAMES: [&str; 12] = [
    "pso_pending",
    "pso_creation_failed",
    "unsupported_shader",
    "unsupported_pipeline_state",
    "invalid_resource",
    "descriptor_allocation_failure",
    "descriptor_mapping_failure",
    "resource_not_ready",
    "invalid_command",
    "diagnostic_pass_disabled",
    "ray_tracing_disabled",
    "indirect_preparation_failed",
];
static TOTAL: [AtomicU64; NAMES.len()] = [const { AtomicU64::new(0) }; NAMES.len()];

pub(crate) fn note(
    reason: Reason,
    operation: &'static str,
    dimensions: [u32; 4],
    pipeline: crate::object::This,
) {
    let n = TOTAL[reason as usize].fetch_add(1, Relaxed) + 1;
    if n.is_power_of_two() {
        let shaders = crate::pipeline::command_shaders(pipeline);
        let pending = crate::pipeline::making();
        tracing::warn!(
            reason = NAMES[reason as usize],
            operation,
            ?dimensions,
            shaders,
            pending,
            count = n,
            "host rendering command dropped"
        );
    }
}

pub(crate) struct Snapshot([u64; NAMES.len()]);

impl Snapshot {
    pub(crate) fn now() -> Self {
        Self(TOTAL.each_ref().map(|counter| counter.load(Relaxed)))
    }

    pub(crate) fn delta(&mut self) -> impl std::fmt::Display {
        let before = std::mem::replace(self, Self::now());
        CountDelta(std::array::from_fn(|i| self.0[i] - before.0[i]))
    }
}

struct CountDelta([u64; NAMES.len()]);

impl std::fmt::Display for CountDelta {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("{")?;
        for (i, (name, count)) in NAMES.iter().zip(self.0).enumerate() {
            if i != 0 {
                f.write_str(",")?;
            }
            write!(f, "\"{name}\":{count}")?;
        }
        f.write_str("}")
    }
}
