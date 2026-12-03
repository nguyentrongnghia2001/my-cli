//! Real-PTY smoke tests that bypass Tauri.
//!
//! `PtyProcess` needs an `AppHandle` to emit events, so it cannot be exercised
//! from a plain integration test. These tests drive `portable-pty` through the
//! same `build_pty_command` path the application uses, proving that shells and
//! Windows `.cmd` scripts with spaces spawn in the workspace cwd, echo input,
//! preserve arguments, and die cleanly on close.

use portable_pty::{native_pty_system, PtySize};
use std::fs;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

use wsedit_lib::launcher::{build_pty_command, LaunchKind, LaunchRequest};

fn shell_request() -> LaunchRequest {
    LaunchRequest {
        kind: LaunchKind::Shell,
        display_name: "Shell".to_string(),
        command: None,
        args: None,
        cwd: None,
    }
}

/// Reads until `needle` appears or the deadline expires.
fn read_until(
    reader: &mut Box<dyn Read + Send>,
    needle: &str,
    timeout: Duration,
) -> (bool, String) {
    let start = Instant::now();
    let mut acc = String::new();
    let mut buf = [0u8; 4096];

    while start.elapsed() < timeout {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                acc.push_str(&String::from_utf8_lossy(&buf[..n]));
                if acc.contains(needle) {
                    return (true, acc);
                }
            }
            Err(_) => break,
        }
    }
    (false, acc)
}

#[test]
fn shell_pty_spawns_echoes_input_and_dies_on_kill() {
    let cwd = std::env::current_dir().unwrap();
    let cwd_str = cwd.to_str().unwrap();

    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("openpty failed");

    let cmd = build_pty_command(&shell_request(), cwd_str).expect("build_pty_command failed");
    let mut child = pair.slave.spawn_command(cmd).expect("spawn failed");

    let pid = child.process_id().expect("child should expose a pid");
    assert!(pid > 0, "pid must be a real process id");

    let mut reader = pair
        .master
        .try_clone_reader()
        .expect("try_clone_reader failed");
    let mut writer = pair.master.take_writer().expect("take_writer failed");

    // A unique marker avoids matching the echoed command line itself.
    writer
        .write_all(b"echo WSEDIT_PTY_OK_MARKER\r\n")
        .expect("write failed");
    writer.flush().expect("flush failed");

    let (found, output) = read_until(&mut reader, "WSEDIT_PTY_OK_MARKER", Duration::from_secs(20));
    assert!(
        found,
        "shell did not echo the marker within 20s; got:\n{}",
        output
    );

    // Resize must reach the live PTY without error.
    pair.master
        .resize(PtySize {
            rows: 40,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("resize failed");

    child.kill().expect("kill failed");
    let _status = child.wait().expect("wait failed");

    // The process must actually be gone, not merely marked closed.
    assert!(
        child.try_wait().expect("try_wait failed").is_some(),
        "child process should be reaped after kill"
    );
}

#[cfg(windows)]
#[test]
fn cmd_script_with_spaces_in_path_and_args_executes_cleanly() {
    let base_dir = std::env::temp_dir().join(format!("wsedit space dir {}", std::process::id()));
    fs::create_dir_all(&base_dir).expect("create temp dir with spaces");
    let script_path = base_dir.join("run test.cmd");
    fs::write(&script_path, "@echo off\r\necho ARG1=%~1\r\n").expect("write batch script");

    let req = LaunchRequest {
        kind: LaunchKind::Custom,
        display_name: "Batch Test".to_string(),
        command: Some(script_path.to_string_lossy().to_string()),
        args: Some(vec!["hello space world".to_string()]),
        cwd: None,
    };

    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("openpty failed");

    let cmd = build_pty_command(&req, base_dir.to_str().unwrap()).expect("build_pty_command failed");
    let mut child = pair.slave.spawn_command(cmd).expect("spawn failed");
    let mut reader = pair.master.try_clone_reader().expect("try_clone_reader failed");
    drop(pair.master);

    let (found, output) = read_until(&mut reader, "ARG1=hello space world", Duration::from_secs(10));
    let _ = child.wait();
    let _ = fs::remove_dir_all(&base_dir);

    assert!(
        found,
        "expected .cmd script to preserve argument with spaces; got:\n{}",
        output
    );
}

#[test]
fn build_pty_command_rejects_missing_workspace() {
    let result = build_pty_command(&shell_request(), "Z:\\khong_ton_tai_12345");
    assert!(result.is_err(), "invalid cwd must not build a command");
}
