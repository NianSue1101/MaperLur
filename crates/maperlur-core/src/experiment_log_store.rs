use std::{fs, path::PathBuf};

use directories::ProjectDirs;

use crate::IsolationExperimentLog;

pub fn default_experiment_log_dir() -> PathBuf {
    ProjectDirs::from("org", "MaperLur", "MaperLur")
        .map(|dirs| dirs.data_local_dir().join("experiments"))
        .unwrap_or_else(|| PathBuf::from("maperlur-experiments"))
}

pub fn default_experiment_log_path(log: &IsolationExperimentLog) -> PathBuf {
    let seats = if log.seat_ids.is_empty() {
        "no-seats".to_string()
    } else {
        log.seat_ids.join("-")
    };
    let filename = format!("{}-{}.json", log.track.as_str(), sanitize_filename(&seats));
    default_experiment_log_dir().join(filename)
}

pub fn load_isolation_experiment_log(path: &PathBuf) -> anyhow::Result<IsolationExperimentLog> {
    let data = fs::read_to_string(path)?;
    Ok(serde_json::from_str(&data)?)
}

pub fn save_isolation_experiment_log(
    path: &PathBuf,
    log: &IsolationExperimentLog,
) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let data = serde_json::to_string_pretty(log)?;
    fs::write(path, data)?;
    Ok(())
}

fn sanitize_filename(value: &str) -> String {
    value
        .chars()
        .map(|character| match character {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' => character,
            _ => '-',
        })
        .collect()
}
