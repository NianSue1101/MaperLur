use std::{
    fs::{self, File, OpenOptions},
    io::ErrorKind,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
    time::{SystemTime, UNIX_EPOCH},
};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceEventLog {
    pub schema_version: u32,
    pub events: Vec<ServiceEvent>,
}

impl Default for ServiceEventLog {
    fn default() -> Self {
        Self {
            schema_version: 1,
            events: Vec::new(),
        }
    }
}

impl ServiceEventLog {
    pub fn push(&mut self, event: ServiceEvent) {
        self.events.push(event);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceEvent {
    pub timestamp_unix_ms: u64,
    pub event_type: ServiceEventType,
    pub summary: String,
    pub detail: Option<String>,
    pub seat_ids: Vec<String>,
}

impl ServiceEvent {
    pub fn new(
        event_type: ServiceEventType,
        summary: impl Into<String>,
        detail: Option<String>,
        seat_ids: Vec<String>,
    ) -> Self {
        Self {
            timestamp_unix_ms: now_unix_millis(),
            event_type,
            summary: summary.into(),
            detail,
            seat_ids,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceEventType {
    RunCycle,
    PlanExport,
    HostLaunchDryRun,
    HostLaunchStarted,
    HostLaunchSkipped,
    SessionHostLaunchDryRun,
    SessionHostLaunchStarted,
    SessionHostLaunchSkipped,
    InterceptionLoopbackDryRun,
    InterceptionLoopbackStarted,
    InterceptionLoopbackCompleted,
    InterceptionLoopbackFailed,
    InterceptionRouteDryRun,
    InterceptionRouteStarted,
    InterceptionRouteCompleted,
    InterceptionRouteFailed,
}

impl ServiceEventType {
    pub fn label(self) -> &'static str {
        match self {
            Self::RunCycle => "run-cycle",
            Self::PlanExport => "plan-export",
            Self::HostLaunchDryRun => "host-launch-dry-run",
            Self::HostLaunchStarted => "host-launch-started",
            Self::HostLaunchSkipped => "host-launch-skipped",
            Self::SessionHostLaunchDryRun => "session-host-launch-dry-run",
            Self::SessionHostLaunchStarted => "session-host-launch-started",
            Self::SessionHostLaunchSkipped => "session-host-launch-skipped",
            Self::InterceptionLoopbackDryRun => "interception-loopback-dry-run",
            Self::InterceptionLoopbackStarted => "interception-loopback-started",
            Self::InterceptionLoopbackCompleted => "interception-loopback-completed",
            Self::InterceptionLoopbackFailed => "interception-loopback-failed",
            Self::InterceptionRouteDryRun => "interception-route-dry-run",
            Self::InterceptionRouteStarted => "interception-route-started",
            Self::InterceptionRouteCompleted => "interception-route-completed",
            Self::InterceptionRouteFailed => "interception-route-failed",
        }
    }
}

pub fn default_service_event_log_path() -> PathBuf {
    ProjectDirs::from("org", "MaperLur", "MaperLur")
        .map(|dirs| dirs.data_local_dir().join("service-events.json"))
        .unwrap_or_else(|| PathBuf::from("maperlur-service-events.json"))
}

pub fn load_service_event_log(path: &PathBuf) -> anyhow::Result<ServiceEventLog> {
    if !path.exists() {
        return Ok(ServiceEventLog::default());
    }

    let data = fs::read_to_string(path)?;
    Ok(serde_json::from_str(&data)?)
}

pub fn save_service_event_log(path: &PathBuf, log: &ServiceEventLog) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let data = serde_json::to_string_pretty(log)?;
    fs::write(path, data)?;
    Ok(())
}

pub fn append_service_event(path: &PathBuf, event: ServiceEvent) -> anyhow::Result<()> {
    let _lock = ServiceEventLogLock::acquire(path)?;
    let mut log = load_service_event_log(path)?;
    log.push(event);
    save_service_event_log(path, &log)
}

struct ServiceEventLogLock {
    path: PathBuf,
    _file: File,
}

impl ServiceEventLogLock {
    fn acquire(path: &PathBuf) -> anyhow::Result<Self> {
        let lock_path = path.with_extension("lock");
        if let Some(parent) = lock_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock_path)
            {
                Ok(file) => {
                    return Ok(Self {
                        path: lock_path,
                        _file: file,
                    });
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                    if Instant::now() >= deadline {
                        anyhow::bail!(
                            "timed out waiting for service event log lock {}",
                            lock_path.display()
                        );
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                Err(error) => return Err(error.into()),
            }
        }
    }
}

impl Drop for ServiceEventLogLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn now_unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{ServiceEvent, ServiceEventLog, ServiceEventType};

    #[test]
    fn event_log_keeps_pushed_events_in_order() {
        let mut log = ServiceEventLog::default();

        log.push(ServiceEvent {
            timestamp_unix_ms: 1,
            event_type: ServiceEventType::RunCycle,
            summary: "first".to_string(),
            detail: None,
            seat_ids: vec!["seat-1".to_string()],
        });
        log.push(ServiceEvent {
            timestamp_unix_ms: 2,
            event_type: ServiceEventType::HostLaunchDryRun,
            summary: "second".to_string(),
            detail: Some("detail".to_string()),
            seat_ids: Vec::new(),
        });

        assert_eq!(log.schema_version, 1);
        assert_eq!(log.events.len(), 2);
        assert_eq!(log.events[0].summary, "first");
        assert_eq!(log.events[1].event_type, ServiceEventType::HostLaunchDryRun);
    }
}
