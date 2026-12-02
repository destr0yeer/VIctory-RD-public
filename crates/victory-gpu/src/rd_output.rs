//! Opt-in RD008 output provenance. A matching texture provides a candidate
//! from SDK writes and presentation copies.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};

use crate::rd_telemetry::{self, JsonNumber, Present};
use crate::streamline::{abi, plan::Camera};

const RECENT_SOURCES: usize = 64;

/// Reserved for the standalone Streamline diagnostic, which has no title texture.
pub(crate) const SYNTHETIC_SOURCE: u64 = u64::MAX;
pub(crate) const SYNTHETIC_COPY: u64 = u64::MAX - 1;

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("VICTORY_RD_OUTPUT_TRACE").is_some_and(|v| v == "1"))
}

pub(crate) fn traced_shader() -> Option<&'static str> {
    static SHADER: OnceLock<Option<String>> = OnceLock::new();
    SHADER
        .get_or_init(|| {
            let hash = std::env::var("VICTORY_RD_TRACE_SHADER").ok()?;
            let hash = hash.trim();
            if hash.is_empty() {
                return None;
            }
            if hash.len() != 16 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                tracing::warn!("VICTORY_RD_TRACE_SHADER must be a 16-digit shader hash");
                return None;
            }
            let hash = hash.to_ascii_lowercase();
            row(
                "shader_trace_config",
                format_args!(
                    ",\"shader\":{hash:?},\"early_depth\":{},\"excluded_by_leave_out\":{}",
                    victory_shader::emit::early_depth(),
                    crate::pipeline::shader_left_out(&hash),
                ),
            );
            Some(hash)
        })
        .as_deref()
}

#[derive(Clone)]
pub(crate) struct ShaderWork {
    pub shader: &'static str,
    pub stage: &'static str,
    pub targets: Vec<u64>,
    pub depth: Option<u64>,
    pub table_srvs: Vec<u64>,
    pub table_uavs: Vec<u64>,
}

impl ShaderWork {
    fn submitted(&self, max_indirect_commands: Option<u32>, fence: Option<u64>) {
        row(
            "shader_work_submitted",
            format_args!(
                concat!(
                    ",\"shader\":{:?},\"stage\":{:?},\"targets\":{:?},\"depth\":{},",
                    "\"table_srvs\":{:?},\"table_uavs\":{:?},\"max_indirect_commands\":{},\"signal_fence\":{}"
                ),
                self.shader,
                self.stage,
                self.targets,
                JsonNumber(self.depth),
                self.table_srvs,
                self.table_uavs,
                JsonNumber(max_indirect_commands),
                JsonNumber(fence),
            ),
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Evaluation {
    pub id: u64,
    pub source: u64,
    pub succeeded: bool,
}

impl Evaluation {
    pub(crate) fn recorded(self) {
        row(
            "sdk_output_recorded",
            format_args!(
                ",\"evaluation\":{},\"source\":{},\"succeeded\":{}",
                self.id, self.source, self.succeeded
            ),
        );
    }
}

pub(super) fn sdk_inputs(
    evaluation: u64,
    camera: &Camera,
    constants: &abi::Constants,
    reactive: bool,
    textures: [Option<u64>; 3],
) {
    let number = |n: f32| JsonNumber(n.is_finite().then_some(n));
    let [jx, jy] = constants.jitter_offset.map(number);
    let [mx, my] = constants.mvec_scale.map(number);
    let [colour, depth, motion] = textures.map(JsonNumber);
    row(
        "sdk_output_inputs",
        format_args!(
            concat!(
                ",\"evaluation\":{},\"render\":{:?},\"output\":{:?},\"motion_size\":{:?},",
                "\"jitter_px\":[{},{}],\"motion_scale\":[{},{}],\"camera_near\":{},\"camera_far\":{},",
                "\"depth_inverted\":{},\"motion_jittered\":{},\"reset\":{},\"reactive_mask\":{},",
                "\"early_depth\":{},\"colour\":{},\"depth\":{},\"motion\":{}"
            ),
            evaluation,
            camera.render,
            camera.output,
            camera.motion_size(),
            jx,
            jy,
            mx,
            my,
            number(constants.camera_near),
            number(constants.camera_far),
            constants.depth_inverted == abi::TRUE,
            constants.motion_vectors_jittered == abi::TRUE,
            constants.reset == abi::TRUE,
            reactive,
            victory_shader::emit::early_depth(),
            colour,
            depth,
            motion,
        ),
    );
}

#[derive(Clone, Copy)]
pub(crate) enum WriteKind {
    Copy,
    Resolve,
    Clear,
    Upload,
    Prelude,
    Alias,
    RenderTarget,
    UnorderedAccess,
}

impl WriteKind {
    fn label(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Resolve => "resolve",
            Self::Clear => "clear",
            Self::Upload => "upload",
            Self::Prelude => "prelude",
            Self::Alias => "alias",
            Self::RenderTarget => "render_target",
            Self::UnorderedAccess => "unordered_access",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Producer {
    evaluation: u64,
    sdk_source: u64,
    sdk_fence: u64,
    texture: u64,
    write_fence: u64,
    copies: u64,
}

#[derive(Clone)]
pub(super) enum Work {
    Evaluate(Evaluation),
    Shader {
        work: Box<ShaderWork>,
        max_indirect_commands: Option<u32>,
    },
    Write {
        texture: u64,
        from: Option<u64>,
        kind: WriteKind,
    },
}

#[derive(Default)]
pub(super) struct History {
    latest: VecDeque<Producer>,
}

impl History {
    /// Apply one execution of recorded work in actual native queue order.
    fn apply(&mut self, work: Evaluation, fence: Option<u64>) {
        self.replace(
            work.source,
            fence.filter(|_| work.succeeded).map(|fence| Producer {
                evaluation: work.id,
                sdk_source: work.source,
                sdk_fence: fence,
                texture: work.source,
                write_fence: fence,
                copies: 0,
            }),
        );
    }

    fn replace(&mut self, texture: u64, producer: Option<Producer>) -> Option<Producer> {
        let previous = self
            .latest
            .iter()
            .position(|p| p.texture == texture)
            .and_then(|index| self.latest.remove(index));
        if let Some(producer) = producer {
            if self.latest.len() == RECENT_SOURCES {
                self.latest.pop_front();
            }
            self.latest.push_back(producer);
        }
        previous
    }

    fn write(
        &mut self,
        texture: u64,
        from: Option<u64>,
        fence: Option<u64>,
    ) -> (Option<Producer>, Option<Producer>) {
        let producer = from.zip(fence).and_then(|(source, fence)| {
            self.latest
                .iter()
                .find(|p| p.texture == source && p.write_fence <= fence)
                .map(|&p| Producer {
                    texture,
                    write_fence: fence,
                    copies: p.copies + 1,
                    ..p
                })
        });
        (self.replace(texture, producer), producer)
    }

    pub(super) fn submitted(&mut self, work: &Work, fence: Option<u64>) {
        let work = match *work {
            Work::Evaluate(work) => work,
            Work::Shader {
                ref work,
                max_indirect_commands,
            } => {
                work.submitted(max_indirect_commands, fence);
                return;
            }
            Work::Write {
                texture,
                from,
                kind,
            } => {
                let (previous, copied) = self.write(texture, from, fence);
                if previous.is_some() || copied.is_some() {
                    row(
                        "output_texture_write",
                        format_args!(
                            concat!(
                                ",\"texture\":{},\"write_kind\":{:?},\"copied_from\":{},\"signal_fence\":{},",
                                "\"previous_evaluation\":{},\"candidate_evaluation\":{}"
                            ),
                            texture,
                            kind.label(),
                            JsonNumber(from),
                            JsonNumber(fence),
                            JsonNumber(previous.map(|p| p.evaluation)),
                            JsonNumber(copied.map(|p| p.evaluation)),
                        ),
                    );
                }
                return;
            }
        };
        self.apply(work, fence);
        row(
            "sdk_output_submitted",
            format_args!(
                ",\"evaluation\":{},\"source\":{},\"succeeded\":{},\"signal_fence\":{}",
                work.id,
                work.source,
                work.succeeded,
                JsonNumber(fence),
            ),
        );
    }

    fn source_copy(&self, source: u64, fence: Option<u64>) -> Copy {
        let producer = fence.and_then(|copy| {
            self.latest
                .iter()
                .copied()
                .find(|p| p.texture == source && p.write_fence < copy)
        });
        Copy { fence, producer }
    }
}

#[derive(Clone, Copy, Default)]
struct Copy {
    fence: Option<u64>,
    producer: Option<Producer>,
}

/// Shared by the actual command-list submission and the caller of Present.
/// The matching producer is captured under the submission lock, before
/// another submission can change which producer precedes the copy.
#[derive(Clone)]
pub(super) struct Probe {
    source: u64,
    copied: Arc<Mutex<Copy>>,
}

impl Probe {
    pub(super) fn new(source: u64) -> Self {
        Self {
            source,
            copied: Arc::default(),
        }
    }

    pub(super) fn submitted(&self, history: &History, fence: Option<u64>) {
        *self.copied.lock().unwrap_or_else(|e| e.into_inner()) =
            history.source_copy(self.source, fence);
    }

    pub(super) fn presented(&self, frame: u64, present: Present, completed: u64, composed: bool) {
        let copy = *self.copied.lock().unwrap_or_else(|e| e.into_inner());
        let hresult = match present {
            Present::Held => None,
            Present::Called { hresult, .. } => Some(hresult),
        };
        let observed = (completed != u64::MAX).then_some(completed);
        row(
            "present_source",
            format_args!(
                concat!(
                    ",\"frame\":{},\"source\":{},\"composed\":{},\"accepted\":{},\"hresult\":{},",
                    "\"copy_signal_fence\":{},\"candidate_evaluation\":{},\"candidate_signal_fence\":{},",
                    "\"candidate_sdk_source\":{},\"candidate_copies\":{},\"candidate_write_fence\":{},",
                    "\"completed_fence_sample\":{},\"candidate_gpu_complete\":{},",
                    "\"candidate_write_gpu_complete\":{},\"copy_gpu_complete\":{}"
                ),
                frame,
                self.source,
                composed,
                present.accepted(),
                JsonNumber(hresult),
                JsonNumber(copy.fence),
                JsonNumber(copy.producer.map(|p| p.evaluation)),
                JsonNumber(copy.producer.map(|p| p.sdk_fence)),
                JsonNumber(copy.producer.map(|p| p.sdk_source)),
                JsonNumber(copy.producer.map(|p| p.copies)),
                JsonNumber(copy.producer.map(|p| p.write_fence)),
                JsonNumber(observed),
                JsonNumber(reached(copy.producer.map(|p| p.sdk_fence), observed)),
                JsonNumber(reached(copy.producer.map(|p| p.write_fence), observed)),
                JsonNumber(reached(copy.fence, observed)),
            ),
        );
    }
}

/// A separate sample for headless SDK validation. A removed device returns
/// the fence sentinel rather than a completion.
pub(crate) fn sample_completed(completed: u64) {
    row(
        "output_fence_sample",
        format_args!(
            ",\"completed_fence_sample\":{}",
            JsonNumber((completed != u64::MAX).then_some(completed))
        ),
    );
}

fn row(event: &'static str, fields: std::fmt::Arguments<'_>) {
    rd_telemetry::write_row(format_args!(
        "{{\"schema_version\":1,\"event\":{event:?},\"pid\":{},\"sample_qpc\":{}{fields}}}",
        std::process::id(),
        JsonNumber(crate::rd_residency::qpc()),
    ));
}

fn reached(fence: Option<u64>, completed: Option<u64>) -> Option<bool> {
    fence
        .zip(completed)
        .map(|(fence, completed)| fence <= completed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work(id: u64, source: u64) -> Evaluation {
        Evaluation {
            id,
            source,
            succeeded: true,
        }
    }

    #[test]
    fn snapshot_uses_queue_order_and_does_not_change_after_a_reexecution() {
        let mut history = History::default();
        let recording = work(20, 1);
        history.apply(recording, Some(40));
        let probe = Probe::new(1);
        probe.submitted(&history, Some(41));
        history.apply(work(21, 1), Some(42));
        history.apply(recording, Some(43));
        assert_eq!(probe.copied.lock().unwrap().producer.unwrap().sdk_fence, 40);
        assert_eq!(
            history.source_copy(1, Some(44)).producer.unwrap(),
            Producer {
                evaluation: 20,
                sdk_source: 1,
                sdk_fence: 43,
                texture: 1,
                write_fence: 43,
                copies: 0,
            }
        );
        assert!(history.source_copy(1, Some(43)).producer.is_none());
    }

    #[test]
    fn failed_evaluation_and_failed_signals_invalidate_the_source() {
        let mut history = History::default();
        history.apply(work(1, 90), Some(1));
        history.apply(work(2, 91), Some(2));
        history.apply(
            Evaluation {
                succeeded: false,
                ..work(3, 90)
            },
            Some(3),
        );
        assert!(history.source_copy(90, Some(4)).producer.is_none());
        assert!(history.source_copy(91, None).producer.is_none());
        history.apply(work(4, 91), None);
        assert!(history.source_copy(91, Some(4)).producer.is_none());
    }

    #[test]
    fn keeps_only_a_bounded_history_of_stable_sources() {
        let mut history = History::default();
        for id in 1..=RECENT_SOURCES as u64 + 1 {
            history.apply(work(id, id), Some(id));
        }
        assert_eq!(history.latest.len(), RECENT_SOURCES);
        assert!(history.source_copy(1, Some(100)).producer.is_none());
        assert!(history.source_copy(2, Some(100)).producer.is_some());
        assert!(history.source_copy(500, Some(100)).producer.is_none());
    }

    #[test]
    fn copies_keep_the_version_at_the_time_of_the_write() {
        let mut history = History::default();
        history.apply(work(1, 10), Some(5));
        history.write(11, Some(10), Some(5));
        history.apply(work(2, 10), Some(6));
        history.write(12, Some(11), Some(7));
        let copied = history.source_copy(12, Some(8)).producer.unwrap();
        assert_eq!(
            (copied.evaluation, copied.sdk_source, copied.sdk_fence),
            (1, 10, 5)
        );
        assert_eq!(
            (copied.texture, copied.write_fence, copied.copies),
            (12, 7, 2)
        );
        assert!(history.source_copy(12, Some(7)).producer.is_none());
    }

    #[test]
    fn unknown_and_unsignaled_writes_end_the_candidate() {
        let mut history = History::default();
        history.apply(work(1, 10), Some(5));
        history.write(11, Some(10), Some(6));
        assert!(history.write(11, None, Some(7)).0.is_some());
        assert!(history.source_copy(11, Some(8)).producer.is_none());
        history.write(11, Some(10), Some(8));
        history.write(11, Some(99), Some(9));
        assert!(history.source_copy(11, Some(10)).producer.is_none());
        history.write(11, Some(10), Some(10));
        history.write(11, Some(10), None);
        assert!(history.source_copy(11, Some(11)).producer.is_none());
        assert!(history.source_copy(10, Some(11)).producer.is_some());
    }

    #[test]
    fn a_fence_can_still_be_pending_or_unobservable() {
        assert_eq!(reached(Some(7), Some(6)), Some(false));
        assert_eq!(reached(Some(7), Some(7)), Some(true));
        assert_eq!(reached(Some(7), None), None);
        assert_eq!(reached(None, Some(99)), None);
    }
}
