use std::{fs, path::PathBuf};

use directories::ProjectDirs;

use crate::ProjectConfig;

pub fn default_config_path() -> PathBuf {
    ProjectDirs::from("org", "MaperLur", "MaperLur")
        .map(|dirs| dirs.config_dir().join("seats.json"))
        .unwrap_or_else(|| PathBuf::from("maperlur-seats.json"))
}

pub fn load_project_config(path: &PathBuf) -> anyhow::Result<ProjectConfig> {
    let data = fs::read_to_string(path)?;
    let mut config = serde_json::from_str::<ProjectConfig>(&data)?;
    config.ensure_non_empty();
    Ok(config)
}

pub fn save_project_config(path: &PathBuf, config: &ProjectConfig) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let data = serde_json::to_string_pretty(config)?;
    fs::write(path, data)?;
    Ok(())
}
