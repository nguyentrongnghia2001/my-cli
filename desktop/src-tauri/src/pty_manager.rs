use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::AppHandle;

use crate::error::{DesktopError, Result};
use crate::launcher::LaunchRequest;
use crate::pty_process::PtyProcess;

#[derive(Clone, Default)]
pub struct PtyManager {
    processes: Arc<Mutex<HashMap<String, Arc<PtyProcess>>>>,
    exit_confirmed: Arc<AtomicBool>,
}

fn normalize_workspace(p: &str) -> String {
    p.trim()
        .trim_start_matches(r"\\?\")
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

impl PtyManager {
    pub fn new() -> Self {
        Self {
            processes: Arc::new(Mutex::new(HashMap::new())),
            exit_confirmed: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn confirm_exit(&self) {
        self.exit_confirmed.store(true, Ordering::SeqCst);
    }

    pub fn is_exit_confirmed(&self) -> bool {
        self.exit_confirmed.load(Ordering::SeqCst)
    }

    pub fn running_count(&self) -> usize {
        let mut map = self.processes.lock();
        map.retain(|_, proc| proc.is_alive());
        map.len()
    }

    pub fn create_pane(
        &self,
        app_handle: AppHandle,
        pane_id: String,
        generation: u32,
        workspace: String,
        launch: LaunchRequest,
        cols: u16,
        rows: u16,
    ) -> Result<()> {
        if self.is_exit_confirmed() {
            return Err(DesktopError::InvalidLaunch(
                "Ứng dụng đang thoát, không thể tạo terminal mới.".to_string(),
            ));
        }

        let old_proc = {
            let mut map = self.processes.lock();

            // Prune dead processes first
            map.retain(|_, proc| proc.is_alive());

            // If the same pane_id is already present (e.g. restart or retry), take and terminate
            let old = map.remove(&pane_id);

            // Enforce maximum 4 panes per workspace
            let norm_ws = normalize_workspace(&workspace);
            let workspace_pane_count = map
                .values()
                .filter(|p| normalize_workspace(&p.workspace) == norm_ws)
                .count();

            if workspace_pane_count >= 4 {
                if let Some(old) = old {
                    map.insert(pane_id, old);
                }
                return Err(DesktopError::InvalidLaunch(
                    "Mỗi workspace chỉ được mở tối đa 4 terminal pane.".to_string(),
                ));
            }

            // Cap total concurrent PTY processes across all workspace sessions to 16
            if map.len() >= 16 {
                if let Some(old) = old {
                    map.insert(pane_id, old);
                }
                return Err(DesktopError::InvalidLaunch(
                    "Đã đạt giới hạn tối đa 16 terminal đồng thời trên toàn hệ thống.".to_string(),
                ));
            }
            old
        };

        if let Some(old) = old_proc {
            old.terminate(800)?;
        }

        let process = Arc::new(PtyProcess::spawn(
            app_handle,
            pane_id.clone(),
            generation,
            workspace,
            launch,
            cols,
            rows,
        )?);

        let mut map = self.processes.lock();
        map.insert(pane_id, process);
        Ok(())
    }

    pub fn write_pane(&self, pane_id: &str, generation: u32, bytes: &[u8]) -> Result<()> {
        let proc = {
            let map = self.processes.lock();
            let proc = map
                .get(pane_id)
                .ok_or_else(|| DesktopError::StaleGeneration)?;

            if proc.generation != generation {
                return Err(DesktopError::StaleGeneration);
            }
            proc.clone()
        };

        proc.write(bytes)
    }

    pub fn resize_pane(&self, pane_id: &str, generation: u32, cols: u16, rows: u16) -> Result<()> {
        let proc = {
            let map = self.processes.lock();
            let proc = map
                .get(pane_id)
                .ok_or_else(|| DesktopError::StaleGeneration)?;

            if proc.generation != generation {
                return Err(DesktopError::StaleGeneration);
            }
            proc.clone()
        };

        proc.resize(cols, rows)
    }

    pub fn close_pane(&self, pane_id: &str, generation: u32) -> Result<()> {
        let proc = {
            let mut map = self.processes.lock();
            if let Some(proc) = map.get(pane_id) {
                if proc.generation != generation {
                    return Ok(()); // Stale generation or already closed
                }
                map.remove(pane_id)
            } else {
                None
            }
        };

        if let Some(proc) = proc {
            // Terminate outside the registry lock to keep lock narrow
            proc.terminate(800)?;
        }
        Ok(())
    }

    pub fn close_all(&self) {
        let procs: Vec<Arc<PtyProcess>> = {
            let mut map = self.processes.lock();
            map.drain().map(|(_, p)| p).collect()
        };

        if procs.is_empty() {
            return;
        }

        std::thread::scope(|s| {
            for proc in &procs {
                s.spawn(move || {
                    let _ = proc.terminate(800);
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_workspace_variants() {
        assert_eq!(
            normalize_workspace(r"\\?\C:\Projects\MyApp\"),
            normalize_workspace("c:/projects/myapp")
        );
        assert_ne!(
            normalize_workspace(r"C:\Projects\App1"),
            normalize_workspace(r"C:\Projects\App2")
        );
    }

    #[test]
    fn test_exit_confirmation_flag() {
        let manager = PtyManager::new();
        assert!(!manager.is_exit_confirmed());
        assert_eq!(manager.running_count(), 0);
        manager.confirm_exit();
        assert!(manager.is_exit_confirmed());
    }
}
