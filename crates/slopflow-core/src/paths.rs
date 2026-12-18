//! SlopFlow directory layout (frozen). Resolved from environment variables so it is
//! testable on any OS; the Tauri glue calls [`SlopFlowPaths::from_env`].
//!
//! Windows:
//! * `%APPDATA%\SlopFlow`      — roaming config (`slopflow.json`, Handy's `settings_store.json`).
//! * `%LOCALAPPDATA%\SlopFlow` — models, history.db, `slopflow.db` (learning store), `clips\`,
//!   `llm\` (llama-server binaries), `trainer\` (isolated Python venv, never needed at runtime),
//!   `logs\`.

use std::path::{Path, PathBuf};

pub const APP_DIR_NAME: &str = "SlopFlow";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlopFlowPaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
}

impl SlopFlowPaths {
    /// Portable mode: everything under one directory (Handy's `Data\` next to the exe).
    pub fn portable(data_dir: &Path) -> Self {
        SlopFlowPaths {
            config_dir: data_dir.to_path_buf(),
            data_dir: data_dir.to_path_buf(),
        }
    }

    /// Resolve from `APPDATA`/`LOCALAPPDATA` (Windows) or `XDG_CONFIG_HOME`/`XDG_DATA_HOME`/`HOME`
    /// (dev on other OSes). Returns `None` if no base directory can be found.
    pub fn from_env(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let non_empty = |k: &str| get(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let (config_base, data_base) = match (non_empty("APPDATA"), non_empty("LOCALAPPDATA")) {
            (Some(c), Some(d)) => (c, d),
            _ => {
                let home = non_empty("HOME");
                let config = non_empty("XDG_CONFIG_HOME")
                    .or_else(|| home.as_ref().map(|h| h.join(".config")))?;
                let data = non_empty("XDG_DATA_HOME")
                    .or_else(|| home.as_ref().map(|h| h.join(".local/share")))?;
                (config, data)
            }
        };
        Some(SlopFlowPaths {
            config_dir: config_base.join(APP_DIR_NAME),
            data_dir: data_base.join(APP_DIR_NAME),
        })
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config_dir.join("slopflow.json")
    }
    pub fn learning_db(&self) -> PathBuf {
        self.data_dir.join("slopflow.db")
    }
    pub fn clips_dir(&self) -> PathBuf {
        self.data_dir.join("clips")
    }
    pub fn llm_dir(&self) -> PathBuf {
        self.data_dir.join("llm")
    }
    pub fn trainer_dir(&self) -> PathBuf {
        self.data_dir.join("trainer")
    }
    pub fn logs_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn windows_layout_splits_roaming_and_local() {
        let env: HashMap<&str, &str> = [
            ("APPDATA", r"C:\Users\me\AppData\Roaming"),
            ("LOCALAPPDATA", r"C:\Users\me\AppData\Local"),
        ]
        .into();
        let p = SlopFlowPaths::from_env(|k| env.get(k).map(|v| v.to_string())).unwrap();
        assert!(
            p.config_dir.ends_with("SlopFlow")
                && p.config_dir.starts_with(r"C:\Users\me\AppData\Roaming")
        );
        assert!(p.learning_db().starts_with(r"C:\Users\me\AppData\Local"));
    }

    #[test]
    fn falls_back_to_xdg_home() {
        let p = SlopFlowPaths::from_env(|k| (k == "HOME").then(|| "/home/me".to_string())).unwrap();
        assert_eq!(p.config_dir, PathBuf::from("/home/me/.config/SlopFlow"));
        assert_eq!(p.data_dir, PathBuf::from("/home/me/.local/share/SlopFlow"));
    }

    #[test]
    fn none_without_any_base() {
        assert!(SlopFlowPaths::from_env(|_| None).is_none());
    }
}
