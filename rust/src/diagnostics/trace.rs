use std::time::Instant;
use tracelogging as etw;

etw::define_provider!(PROVIDER, "InterestingMouse.Rust");
const KEYWORD: u64 = 1;

pub(super) fn register() {
    // The provider is static and lives until the executable exits.
    unsafe { PROVIDER.register() };
}

/// One sample per successfully presented tip relocation. Only durations leave
/// the presenter, and only when the local ETW provider has a listener.
#[cfg(feature = "full")]
pub(crate) fn pointer_move(
    interval: Option<std::time::Duration>,
    age: Option<std::time::Duration>,
) {
    if PROVIDER.enabled(etw::Level::Informational, KEYWORD) {
        let micros = |duration: Option<std::time::Duration>| {
            duration.map_or(-1, |d| d.as_micros().min(i64::MAX as u128) as i64)
        };
        etw::write_event!(
            PROVIDER,
            "PointerMove",
            level(Informational),
            keyword(KEYWORD),
            i64("IntervalUs", &micros(interval)),
            i64("AgeUs", &micros(age)),
        );
    }
}

struct Activity {
    id: etw::Guid,
    started: Instant,
    operation: &'static str,
    outcome: &'static str,
}

pub(crate) struct TraceSpan(Option<Activity>);

impl TraceSpan {
    pub(crate) fn start(operation: &'static str) -> Self {
        Self::begin(operation, "completed")
    }

    pub(crate) fn capture_request() -> Self {
        Self::begin("capture_request", "canceled")
    }

    fn begin(operation: &'static str, outcome: &'static str) -> Self {
        Self(
            PROVIDER
                .enabled(etw::Level::Informational, KEYWORD)
                .then(|| {
                    let id = etw::Provider::create_activity_id();
                    let started = Instant::now();
                    etw::write_event!(
                        PROVIDER,
                        "Operation",
                        level(Informational),
                        keyword(KEYWORD),
                        opcode(Start),
                        activity_id(&id),
                        str8("Operation", operation),
                    );
                    Activity {
                        id,
                        started,
                        operation,
                        outcome,
                    }
                }),
        )
    }

    pub(crate) fn finish(mut self, outcome: &'static str) {
        if let Some(activity) = &mut self.0 {
            activity.outcome = outcome;
        }
    }
}

impl Drop for TraceSpan {
    fn drop(&mut self) {
        if let Some(activity) = &self.0 {
            etw::write_event!(
                PROVIDER,
                "Operation",
                level(Informational),
                keyword(KEYWORD),
                opcode(Stop),
                activity_id(&activity.id),
                str8("Operation", activity.operation),
                str8("Outcome", activity.outcome),
                u64(
                    "ElapsedUs",
                    &(activity.started.elapsed().as_micros().min(u64::MAX as u128) as u64)
                ),
            );
        }
    }
}
