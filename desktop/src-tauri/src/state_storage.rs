use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use crate::launcher::LaunchRequest;

static STATE_IO_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecentWorkspaceEntry {
    pub path: String,
    pub name: String,
    pub last_opened: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavedPaneEntry {
    pub title: String,
    pub launch: LaunchRequest,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppStateDto {
    pub version: u32,
    pub last_active_workspace: Option<String>,
    #[serde(default)]
    pub open_workspaces: Vec<String>,
    pub recent_workspaces: Vec<RecentWorkspaceEntry>,
    pub workspace_panes: HashMap<String, Vec<SavedPaneEntry>>,
}

pub fn get_storage_path() -> PathBuf {
    let base = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    base.join(".wsedit").join("state.json")
}

pub fn load_persisted_state_from_path(path: &PathBuf) -> AppStateDto {
    if !path.exists() {
        return AppStateDto {
            version: 1,
            last_active_workspace: None,
            open_workspaces: Vec::new(),
            recent_workspaces: Vec::new(),
            workspace_panes: HashMap::new(),
        };
    }

    match fs::read_to_string(path) {
        Ok(content) => match serde_json::from_str::<AppStateDto>(&content) {
            Ok(state) => state,
            Err(e) => {
                eprintln!("Failed to parse state.json: {:?}", e);
                AppStateDto {
                    version: 1,
                    last_active_workspace: None,
                    open_workspaces: Vec::new(),
                    recent_workspaces: Vec::new(),
                    workspace_panes: HashMap::new(),
                }
            }
        },
        Err(e) => {
            eprintln!("Failed to read state.json: {:?}", e);
            AppStateDto {
                version: 1,
                last_active_workspace: None,
                open_workspaces: Vec::new(),
                recent_workspaces: Vec::new(),
                workspace_panes: HashMap::new(),
            }
        }
    }
}

pub fn save_persisted_state_to_path(path: &PathBuf, state: &AppStateDto) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create storage directory: {}", e))?;
    }
    let json = serde_json::to_string_pretty(state)
        .map_err(|e| format!("Failed to serialize state: {}", e))?;

    let tmp_path = path.with_extension("json.tmp");
    {
        let mut file = fs::File::create(&tmp_path)
            .map_err(|e| format!("Failed to create temp state file: {}", e))?;
        file.write_all(json.as_bytes())
            .map_err(|e| format!("Failed to write temp state file: {}", e))?;
        file.sync_all()
            .map_err(|e| format!("Failed to sync temp state file: {}", e))?;
    }

    if let Err(rename_err) = fs::rename(&tmp_path, path) {
        if path.exists() {
            let _ = fs::remove_file(path);
            if let Err(retry_err) = fs::rename(&tmp_path, path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!(
                    "Failed to replace state file ({}; {})",
                    rename_err, retry_err
                ));
            }
        } else {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Failed to rename temp state file: {}", rename_err));
        }
    }
    Ok(())
}

pub fn load_persisted_state() -> AppStateDto {
    let _guard = STATE_IO_LOCK.lock();
    let path = get_storage_path();
    load_persisted_state_from_path(&path)
}

pub fn save_persisted_state(state: &AppStateDto) -> Result<(), String> {
    let _guard = STATE_IO_LOCK.lock();
    let path = get_storage_path();
    save_persisted_state_to_path(&path, state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env::temp_dir;

    #[test]
    fn test_save_and_load_persisted_state() {
        let temp_file = temp_dir().join(format!("wsedit_test_state_{}.json", std::process::id()));

        let mut panes = HashMap::new();
        panes.insert(
            "C:\\project\\foo".to_string(),
            vec![SavedPaneEntry {
                title: "Terminal 1".to_string(),
                launch: LaunchRequest {
                    kind: crate::launcher::LaunchKind::Shell,
                    display_name: "Terminal".to_string(),
                    command: None,
                    args: None,
                    cwd: None,
                },
            }],
        );

        let initial_state = AppStateDto {
            version: 1,
            last_active_workspace: Some("C:\\project\\foo".to_string()),
            open_workspaces: vec!["C:\\project\\foo".to_string()],
            recent_workspaces: vec![RecentWorkspaceEntry {
                path: "C:\\project\\foo".to_string(),
                name: "foo".to_string(),
                last_opened: 1723650000,
            }],
            workspace_panes: panes,
        };

        let save_res = save_persisted_state_to_path(&temp_file, &initial_state);
        assert!(save_res.is_ok());

        let loaded = load_persisted_state_from_path(&temp_file);
        assert_eq!(loaded, initial_state);

        let _ = fs::remove_file(&temp_file);
    }

    #[test]
    fn test_backward_compatibility_missing_open_workspaces() {
        let legacy_json = r#"{
            "version": 1,
            "lastActiveWorkspace": "C:\\project\\foo",
            "recentWorkspaces": [],
            "workspacePanes": {}
        }"#;

        let parsed: AppStateDto = serde_json::from_str(legacy_json).expect("must parse legacy json");
        assert_eq!(parsed.open_workspaces, Vec::<String>::new());
        assert_eq!(parsed.last_active_workspace, Some("C:\\project\\foo".to_string()));
    }
}
