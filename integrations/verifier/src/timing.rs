use super::{Deserialize, Evidence, Plan, Result, distinct, pin, records, require};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields, rename_all_fields = "camelCase")]
pub(super) enum Limits {
    Current {
        schema: String,
        batch_minutes: u32,
    },
    Legacy {
        milestone: String,
        batch_start: u64,
        batch_deadline: u64,
        first_dispatch: u64,
        deadline_utc: u64,
        investigate_minutes: u32,
        checkpoint_minutes: u32,
    },
}
impl Limits {
    pub fn legacy(&self) -> bool {
        matches!(self, Self::Legacy { .. })
    }
    pub fn version(&self) -> &str {
        if self.legacy() { "v2.6" } else { "v2.7" }
    }
    pub fn hash(&self) -> &str {
        if self.legacy() {
            "7538ed4cae7f7eb5ec0008b5e63cd1fad638a09340a22f2787022d30bf2756d2"
        } else {
            "504629cbd03c3731c1af1a1f04c2d78f4de33a139636ded9eda277fa31b5dd74"
        }
    }
    pub fn origin(&self) -> u64 {
        match self {
            Self::Legacy { first_dispatch, .. } => *first_dispatch,
            _ => 0,
        }
    }
    pub fn batch(&self) -> (u64, u64) {
        match self {
            Self::Legacy {
                batch_start,
                batch_deadline,
                ..
            } => (*batch_start, *batch_deadline),
            Self::Current { batch_minutes, .. } => (0, u64::from(*batch_minutes) * 60),
        }
    }
}
impl Plan {
    pub(super) fn validate_limits(&self, now: u64) -> Result<()> {
        let justified = !self.justification.trim().is_empty();
        let w = self.work_minutes;
        require(
            self.attempts == 1 && w > 0 && (w <= 30 || justified),
            "budget",
        )?;
        match &self.limits {
            Limits::Current {
                schema,
                batch_minutes,
            } => require(schema == "v2.7" && w <= 45 && *batch_minutes >= w, "budget"),
            Limits::Legacy {
                milestone,
                batch_start,
                batch_deadline,
                first_dispatch,
                deadline_utc,
                investigate_minutes: i,
                checkpoint_minutes: c,
            } => require(
                !milestone.trim().is_empty()
                    && *batch_start > 0
                    && batch_start <= first_dispatch
                    && *first_dispatch <= now
                    && now < *deadline_utc
                    && deadline_utc <= batch_deadline
                    && deadline_utc - first_dispatch <= u64::from(w) * 60
                    && *i > 0
                    && *c > 0
                    && *i.max(c) <= w
                    && ((*i <= 8 && *c <= 10) || justified),
                "budget",
            ),
        }
    }
    fn cutoff(&self, start: u64, dispatch: u64) -> u64 {
        (start + self.limits.batch().1).min(dispatch + u64::from(self.work_minutes) * 60)
    }
    pub(super) fn check_time(&self, e: &Evidence, start: u64, now: u64) -> Result<u64> {
        require(e.finished <= now, "clock")?;
        match &self.limits {
            Limits::Current { .. } => {
                let dispatch = e.dispatched.ok_or("dispatch")?;
                require(
                    e.progress.is_none()
                        && e.outcome.as_ref().is_some_and(|s| !s.trim().is_empty()),
                    "outcome",
                )?;
                require(
                    start <= dispatch
                        && dispatch <= e.finished
                        && dispatch < start + self.limits.batch().1
                        && e.finished <= self.cutoff(start, dispatch),
                    "expired",
                )?;
                Ok(dispatch)
            }
            Limits::Legacy {
                first_dispatch,
                deadline_utc,
                milestone,
                investigate_minutes,
                checkpoint_minutes,
                ..
            } => {
                let progress = e.progress.as_ref().ok_or("progress")?;
                require(
                    e.dispatched.is_none()
                        && e.outcome.is_none()
                        && e.finished <= *deadline_utc
                        && progress.first().is_some_and(|x| &x.1 == milestone),
                    "milestone",
                )?;
                let mut last = *first_dispatch;
                let mut interval = *investigate_minutes;
                for (time, fact) in progress {
                    require(
                        !fact.trim().is_empty()
                            && *time >= last
                            && time - last <= u64::from(interval) * 60,
                        "progress",
                    )?;
                    last = *time;
                    interval = *checkpoint_minutes;
                }
                require(
                    e.finished >= last
                        && e.finished - last <= u64::from(interval) * 60
                        && distinct(progress.iter().map(|x| &x.1)),
                    "progress",
                )?;
                Ok(*first_dispatch)
            }
        }
    }
}
pub fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "clock")?
        .as_secs())
}
pub fn issued(id: &str, now: u64) -> Result<u64> {
    let start = id
        .split('.')
        .next()
        .ok_or("ticket")?
        .parse()
        .map_err(|_| "ticket")?;
    require(start > 0 && start <= now, "clock")?;
    Ok(start)
}
// The snapshot stays opaque during budget queries. Recheck it only at settlement.
pub fn ticket(start: u64, bytes: &[u8], snapshot: &str) -> Result<String> {
    let digest =
        pin(&serde_json::to_vec(&("v2.7", start, pin(bytes)?, snapshot)).map_err(|_| "encoding")?)?;
    Ok(format!("{start}.{snapshot}.{digest}"))
}
pub fn budget(args: &[String]) -> Result<serde_json::Value> {
    let bytes = std::fs::read(&args[1]).map_err(|_| "input")?;
    let plans: Vec<Plan> = records(&bytes, "assignment-json")?;
    let now = now()?;
    let start = issued(&args[2], now)?;
    let snapshot = args[2].split('.').nth(1).ok_or("ticket")?;
    require(ticket(start, &bytes, snapshot)? == args[2], "ticket")?;
    let p = plans
        .iter()
        .find(|p| p.reference == args[3])
        .ok_or("reference")?;
    require(!p.limits.legacy(), "schema")?;
    p.validate_limits(now)?;
    let dispatch = match args.get(4) {
        None => start,
        Some(t) => t.parse().map_err(|_| "clock")?,
    };
    require(start <= dispatch && dispatch <= now, "clock")?;
    let deadline = p.cutoff(start, dispatch);
    let remaining = deadline.saturating_sub(now);
    Ok(
        serde_json::json!({"ok":remaining>0,"state":if remaining==0{"expired"}else{"healthy"},"elapsedSeconds":now-dispatch,"remainingSeconds":remaining,"deadlineUtc":deadline,"conservative":args.len()==4}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn late_wake_never_extends_work_or_batch() {
        let plan: Plan = serde_json::from_value(json!({
            "schema":"v2.7","batchMinutes":60,"workMinutes":30,"attempts":1,"justification":"",
            "reference":"B/T/1","role":"developer","route":"modelrelay/developer","skillHash":"",
            "baseline":"","operations":[],"protected":[],"inputs":[],"needs":[],"dependencies":[],
            "deliverables":[],"checks":[]
        }))
        .unwrap();
        let mut evidence: Evidence=serde_json::from_value(json!({
            "plan":"","nativeId":"","childId":"","events":[],"settled":true,"pending":0,"conflict":false,
            "attempt":1,"dispatched":1200,"finished":3000,"outcome":"verified",
            "predicates":[],"delivered":[],"checks":[],"changes":[],"minorDeviations":[]
        })).unwrap();
        assert_eq!(plan.check_time(&evidence, 1000, 8000), Ok(1200));
        evidence.finished += 1;
        assert_eq!(plan.check_time(&evidence, 1000, 8000), Err("expired"));
        evidence.dispatched = Some(4000);
        evidence.finished = 4600;
        assert_eq!(plan.check_time(&evidence, 1000, 8000), Ok(4000));
        evidence.finished += 1;
        assert_eq!(plan.check_time(&evidence, 1000, 8000), Err("expired"));
    }
}
