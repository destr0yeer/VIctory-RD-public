//! Opt-in RD008 output provenance. A matching texture provides a candidate
//! from SDK writes and presentation copies.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};

use crate::rd_telemetry::{self, JsonNumber, Present};

const RECENT_SOURCES: usize = 64;

/// Reserved for the standalone Streamline diagnostic, which has no title texture.
pub(crate) const SYNTHETIC_SOURCE: u64 = u64::MAX;

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("VICTORY_RD_OUTPUT_TRACE").is_some_and(|v| v == "1"))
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Producer {
    evaluation: u64,
    source: u64,
    fence: u64,
}

#[derive(Default)]
pub(super) struct History {
    latest: VecDeque<Producer>,
}

impl History {
    /// Apply one execution of recorded work in actual native queue order.
    fn apply(&mut self, work: Evaluation, fence: Option<u64>) {
        self.latest.retain(|entry| entry.source != work.source);
        if work.succeeded
            && let Some(fence) = fence
        {
            if self.latest.len() == RECENT_SOURCES {
                self.latest.pop_front();
            }
            self.latest.push_back(Producer {
                evaluation: work.id,
                source: work.source,
                fence,
            });
        }
    }

    pub(super) fn submitted(&mut self, work: Evaluation, fence: Option<u64>) {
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
                .find(|p| p.source == source && p.fence < copy)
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
                    "\"completed_fence_sample\":{},\"candidate_gpu_complete\":{},\"copy_gpu_complete\":{}"
                ),
                frame,
                self.source,
                composed,
                present.accepted(),
                JsonNumber(hresult),
                JsonNumber(copy.fence),
                JsonNumber(copy.producer.map(|p| p.evaluation)),
                JsonNumber(copy.producer.map(|p| p.fence)),
                JsonNumber(observed),
                JsonNumber(reached(copy.producer.map(|p| p.fence), observed)),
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
        assert_eq!(probe.copied.lock().unwrap().producer.unwrap().fence, 40);
        assert_eq!(
            history.source_copy(1, Some(44)).producer.unwrap(),
            Producer {
                evaluation: 20,
                source: 1,
                fence: 43,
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
    fn a_fence_can_still_be_pending_or_unobservable() {
        assert_eq!(reached(Some(7), Some(6)), Some(false));
        assert_eq!(reached(Some(7), Some(7)), Some(true));
        assert_eq!(reached(Some(7), None), None);
        assert_eq!(reached(None, Some(99)), None);
    }
}
