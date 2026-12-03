use parking_lot::{Condvar, Mutex};
use portable_pty::{native_pty_system, ChildKiller, MasterPty, PtySize};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::error::{DesktopError, Result};
use crate::events::PaneEvent;
use crate::launcher::{build_pty_command, LaunchRequest};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct PtyProcess {
    pub pane_id: String,
    pub generation: u32,
    pub workspace: String,
    master: Arc<Mutex<Option<Box<dyn MasterPty + Send>>>>,
    writer: Arc<Mutex<Option<Box<dyn Write + Send>>>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    child_pid: Option<u32>,
    is_alive: Arc<AtomicBool>,
    is_closing: Arc<AtomicBool>,
    exit_signal: Arc<(Mutex<bool>, Condvar)>,
}

impl PtyProcess {
    pub fn spawn(
        app_handle: AppHandle,
        pane_id: String,
        generation: u32,
        workspace: String,
        request: LaunchRequest,
        cols: u16,
        rows: u16,
    ) -> Result<Self> {
        let pty_system = native_pty_system();
        let size = PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        };

        let pair = pty_system
            .openpty(size)
            .map_err(|e| DesktopError::PtyCreateFailed(e.to_string()))?;

        let cmd = build_pty_command(&request, &workspace)?;
        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| DesktopError::SpawnFailed(e.to_string()))?;

        let pid = child.process_id();
        let killer = child.clone_killer();
        let master = pair.master;
        let reader = master
            .try_clone_reader()
            .map_err(|e| DesktopError::PtyCreateFailed(e.to_string()))?;
        let writer = master
            .take_writer()
            .map_err(|e| DesktopError::PtyCreateFailed(e.to_string()))?;

        let master = Arc::new(Mutex::new(Some(master)));
        let writer = Arc::new(Mutex::new(Some(writer)));
        let is_alive = Arc::new(AtomicBool::new(true));
        let is_closing = Arc::new(AtomicBool::new(false));
        let exit_signal = Arc::new((Mutex::new(false), Condvar::new()));

        // Start reader thread for PTY output with streaming UTF-8 handling
        let pane_id_clone = pane_id.clone();
        let is_alive_reader = is_alive.clone();
        let app_handle_reader = app_handle.clone();
        thread::spawn(move || {
            let mut buf = [0u8; 8192];
            let mut leftover: Vec<u8> = Vec::new();
            let mut reader = reader;
            while is_alive_reader.load(Ordering::Relaxed) {
                match reader.read(&mut buf) {
                    Ok(0) => break, // EOF
                    Ok(n) => {
                        let combined = if leftover.is_empty() {
                            &buf[..n]
                        } else {
                            leftover.extend_from_slice(&buf[..n]);
                            &leftover[..]
                        };

                        match std::str::from_utf8(combined) {
                            Ok(valid_str) => {
                                let event = PaneEvent::Output {
                                    pane_id: pane_id_clone.clone(),
                                    generation,
                                    data: valid_str.to_string(),
                                };
                                let _ = app_handle_reader.emit("pane-event", event);
                                leftover.clear();
                            }
                            Err(e) => {
                                let valid_up_to = e.valid_up_to();
                                if valid_up_to > 0 {
                                    if let Ok(valid_str) =
                                        std::str::from_utf8(&combined[..valid_up_to])
                                    {
                                        let event = PaneEvent::Output {
                                            pane_id: pane_id_clone.clone(),
                                            generation,
                                            data: valid_str.to_string(),
                                        };
                                        let _ = app_handle_reader.emit("pane-event", event);
                                    }
                                }

                                if e.error_len().is_none() {
                                    // Incomplete UTF-8 sequence split across buffer boundary
                                    leftover = combined[valid_up_to..].to_vec();
                                } else {
                                    // Lossy conversion for genuine invalid bytes
                                    let text =
                                        String::from_utf8_lossy(&combined[valid_up_to..]).to_string();
                                    let event = PaneEvent::Output {
                                        pane_id: pane_id_clone.clone(),
                                        generation,
                                        data: text,
                                    };
                                    let _ = app_handle_reader.emit("pane-event", event);
                                    leftover.clear();
                                }
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            if !leftover.is_empty() {
                let text = String::from_utf8_lossy(&leftover).to_string();
                let event = PaneEvent::Output {
                    pane_id: pane_id_clone,
                    generation,
                    data: text,
                };
                let _ = app_handle_reader.emit("pane-event", event);
            }
            is_alive_reader.store(false, Ordering::SeqCst);
        });

        // Start exit monitoring thread. Keep `child_process` alive until `exit_signal` is
        // updated so the OS process handle is not released (preventing PID reuse races).
        let pane_id_exit = pane_id.clone();
        let is_alive_exit = is_alive.clone();
        let exit_signal_clone = exit_signal.clone();
        let app_handle_exit = app_handle.clone();
        let mut child_process = child;
        thread::spawn(move || {
            let exit_status = child_process.wait();
            is_alive_exit.store(false, Ordering::SeqCst);

            {
                let (lock, cvar) = &*exit_signal_clone;
                let mut exited = lock.lock();
                *exited = true;
                cvar.notify_all();
            }

            drop(child_process);

            let code = match exit_status {
                Ok(status) => status.exit_code() as i32,
                Err(_) => -1,
            };

            let event = PaneEvent::Exited {
                pane_id: pane_id_exit,
                generation,
                exit_code: code,
            };
            let _ = app_handle_exit.emit("pane-event", event);
        });

        // Emit Started event
        let _ = app_handle.emit(
            "pane-event",
            PaneEvent::Started {
                pane_id: pane_id.clone(),
                generation,
            },
        );

        Ok(Self {
            pane_id,
            generation,
            workspace,
            master,
            writer,
            killer: Mutex::new(killer),
            child_pid: pid,
            is_alive,
            is_closing,
            exit_signal,
        })
    }

    pub fn write(&self, data: &[u8]) -> Result<()> {
        if self.is_closing.load(Ordering::SeqCst) || !self.is_alive.load(Ordering::SeqCst) {
            return Err(DesktopError::WriteFailed("PTY đã đóng hoặc đã thoát.".to_string()));
        }

        let mut guard = self.writer.lock();
        let w = guard
            .as_mut()
            .ok_or_else(|| DesktopError::WriteFailed("PTY writer đã đóng.".to_string()))?;
        w.write_all(data)
            .map_err(|e| DesktopError::WriteFailed(e.to_string()))?;
        w.flush()
            .map_err(|e| DesktopError::WriteFailed(e.to_string()))?;
        Ok(())
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        if cols == 0 || rows == 0 {
            return Err(DesktopError::ResizeFailed(
                "Kích thước terminal không hợp lệ (>= 1).".to_string(),
            ));
        }

        let size = PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        };

        let guard = self.master.lock();
        let master = guard
            .as_ref()
            .ok_or_else(|| DesktopError::ResizeFailed("PTY master đã đóng.".to_string()))?;
        master
            .resize(size)
            .map_err(|e| DesktopError::ResizeFailed(e.to_string()))?;
        Ok(())
    }

    pub fn is_alive(&self) -> bool {
        self.is_alive.load(Ordering::SeqCst)
    }

    pub fn terminate(&self, timeout_ms: u64) -> Result<()> {
        self.is_closing.store(true, Ordering::SeqCst);

        // Fast-path: process has already exited
        {
            let (lock, _) = &*self.exit_signal;
            if *lock.lock() {
                self.is_alive.store(false, Ordering::SeqCst);
                return Ok(());
            }
        }

        // On Windows, terminate the entire descendant process tree without flashing a console window
        #[cfg(windows)]
        if let Some(pid) = self.child_pid {
            let _ = std::process::Command::new("taskkill")
                .args(["/F", "/T", "/PID", &pid.to_string()])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }

        // Direct process-handle termination fallback (and primary mechanism on non-Windows)
        let _ = self.killer.lock().kill();

        // Wait via Condvar until child_process.wait() finishes or timeout elapses
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let exited = {
            let (lock, cvar) = &*self.exit_signal;
            let mut exited_guard = lock.lock();
            while !*exited_guard {
                let res = cvar.wait_until(&mut exited_guard, deadline);
                if res.timed_out() {
                    break;
                }
            }
            *exited_guard
        };

        // Release writer/master handles so any blocked reader sees EOF
        {
            *self.writer.lock() = None;
            *self.master.lock() = None;
        }
        self.is_alive.store(false, Ordering::SeqCst);

        if !exited {
            return Err(DesktopError::TerminationTimeout);
        }

        Ok(())
    }
}
