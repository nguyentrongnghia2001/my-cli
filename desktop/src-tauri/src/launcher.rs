use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use portable_pty::CommandBuilder;

use crate::command_detection::{find_executable, resolve_default_shell};
use crate::error::{DesktopError, Result};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LaunchKind {
    Shell,
    Codex,
    Claude,
    Gemini,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LaunchRequest {
    pub kind: LaunchKind,
    pub display_name: String,
    pub command: Option<String>,
    pub args: Option<Vec<String>>,
    #[serde(default)]
    pub cwd: Option<String>,
}

/// Split a raw command string into `(program, inline_args)` while respecting single/double quotes
/// and preserving Windows path backslashes.
pub fn split_command_line(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes: Option<char> = None;
    let mut has_token = false;
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        match in_quotes {
            Some('\'') => {
                if ch == '\'' {
                    in_quotes = None;
                } else {
                    current.push(ch);
                }
            }
            Some('"') => {
                if ch == '\\' {
                    if i + 1 < chars.len() && chars[i + 1] == '"' {
                        current.push('"');
                        i += 1;
                    } else if i + 2 < chars.len() && chars[i + 1] == '\\' && chars[i + 2] == '"' {
                        current.push('\\');
                        i += 1;
                    } else {
                        current.push(ch);
                    }
                } else if ch == '"' {
                    in_quotes = None;
                } else {
                    current.push(ch);
                }
            }
            Some(_) => {}
            None => {
                if ch.is_whitespace() {
                    if has_token {
                        tokens.push(std::mem::take(&mut current));
                        has_token = false;
                    }
                } else {
                    has_token = true;
                    if ch == '"' || ch == '\'' {
                        in_quotes = Some(ch);
                    } else {
                        current.push(ch);
                    }
                }
            }
        }
        i += 1;
    }

    if has_token {
        tokens.push(current);
    }

    tokens
}

/// Convert a `LaunchRequest` and a workspace working directory into a `CommandBuilder` for `portable-pty`.
pub fn build_pty_command(request: &LaunchRequest, workspace_cwd: &str) -> Result<CommandBuilder> {
    let effective_cwd = request
        .cwd
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(workspace_cwd);

    let cwd_path = Path::new(effective_cwd);
    if !cwd_path.exists() || !cwd_path.is_dir() {
        return Err(DesktopError::InvalidWorkspace(format!(
            "Thư mục không hợp lệ: {}",
            effective_cwd
        )));
    }

    let mut cmd_builder = match &request.kind {
        LaunchKind::Shell => {
            let shell_path = resolve_default_shell();
            CommandBuilder::new(shell_path)
        }
        LaunchKind::Codex => build_cli_command("codex")?,
        LaunchKind::Claude => build_cli_command("claude")?,
        LaunchKind::Gemini => build_cli_command("gemini")?,
        LaunchKind::Custom => {
            let raw_cmd = request.command.as_deref().unwrap_or("").trim();
            if raw_cmd.is_empty() {
                return Err(DesktopError::InvalidLaunch(
                    "Lệnh custom không được để rỗng.".to_string(),
                ));
            }
            build_custom_command(raw_cmd, request.args.as_deref())?
        }
    };

    cmd_builder.cwd(effective_cwd);

    // Set standard terminal environment variables
    cmd_builder.env("TERM", "xterm-256color");
    cmd_builder.env("COLORTERM", "truecolor");

    Ok(cmd_builder)
}

/// Helper to build command for installed AI CLIs (codex, claude, gemini).
fn build_cli_command(cli_name: &str) -> Result<CommandBuilder> {
    let exe_path = find_executable(cli_name).ok_or_else(|| {
        DesktopError::CommandNotFound(format!(
            "Không tìm thấy lệnh \"{}\" trong PATH hệ thống.",
            cli_name
        ))
    })?;

    create_safe_command(&exe_path, &[])
}

/// Helper to build a custom command.
fn build_custom_command(raw_cmd: &str, extra_args: Option<&[String]>) -> Result<CommandBuilder> {
    if let Some(direct_exe) = find_executable(raw_cmd) {
        let args = extra_args.unwrap_or(&[]);
        return create_safe_command(&direct_exe, args);
    }

    let tokens = split_command_line(raw_cmd);
    let Some(program) = tokens.first() else {
        return Err(DesktopError::InvalidLaunch(
            "Lệnh custom không được để rỗng.".to_string(),
        ));
    };

    let exe_path = find_executable(program).unwrap_or_else(|| PathBuf::from(program));
    let mut combined_args: Vec<String> = tokens.into_iter().skip(1).collect();
    if let Some(extra) = extra_args {
        combined_args.extend(extra.iter().cloned());
    }

    create_safe_command(&exe_path, &combined_args)
}

/// Handles Windows `.cmd`/`.bat` batch scripts safely by running via `cmd.exe /d /c call`
/// so cmd.exe quote-stripping never breaks paths or arguments containing spaces.
fn create_safe_command(exe_path: &Path, args: &[String]) -> Result<CommandBuilder> {
    if cfg!(windows) {
        if let Some(ext) = exe_path.extension() {
            let ext_str = ext.to_string_lossy().to_lowercase();
            if ext_str == "cmd" || ext_str == "bat" {
                let cmd_exe = find_executable("cmd").unwrap_or_else(|| PathBuf::from("cmd.exe"));
                let mut builder = CommandBuilder::new(cmd_exe);
                builder.arg("/d");
                builder.arg("/c");
                builder.arg("call");
                builder.arg(exe_path.to_string_lossy().to_string());
                for arg in args {
                    builder.arg(arg);
                }
                return Ok(builder);
            }
        }
    }

    let mut builder = CommandBuilder::new(exe_path);
    for arg in args {
        builder.arg(arg);
    }
    Ok(builder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_pty_command_shell() {
        let req = LaunchRequest {
            kind: LaunchKind::Shell,
            display_name: "Shell".to_string(),
            command: None,
            args: None,
            cwd: None,
        };
        let cwd = std::env::current_dir().unwrap().to_string_lossy().to_string();
        let cmd = build_pty_command(&req, &cwd);
        assert!(cmd.is_ok());
    }

    #[test]
    fn test_build_pty_command_invalid_cwd() {
        let req = LaunchRequest {
            kind: LaunchKind::Shell,
            display_name: "Shell".to_string(),
            command: None,
            args: None,
            cwd: None,
        };
        let res = build_pty_command(&req, "C:\\invalid_non_existent_folder_xyz123");
        assert!(res.is_err());
    }

    #[test]
    fn test_build_pty_command_custom_cwd_override() {
        let valid_cwd = std::env::current_dir().unwrap().to_string_lossy().to_string();
        let req = LaunchRequest {
            kind: LaunchKind::Shell,
            display_name: "Shell".to_string(),
            command: None,
            args: None,
            cwd: Some(valid_cwd),
        };
        let cmd = build_pty_command(&req, "C:\\invalid_workspace_fallback_xyz");
        assert!(cmd.is_ok());
    }

    #[test]
    fn test_build_pty_command_custom_empty() {
        let req = LaunchRequest {
            kind: LaunchKind::Custom,
            display_name: "Custom".to_string(),
            command: Some("   ".to_string()),
            args: None,
            cwd: None,
        };
        let cwd = std::env::current_dir().unwrap().to_string_lossy().to_string();
        let res = build_pty_command(&req, &cwd);
        assert!(res.is_err());
    }

    #[test]
    fn test_build_pty_command_custom_valid() {
        let req = LaunchRequest {
            kind: LaunchKind::Custom,
            display_name: "Custom".to_string(),
            command: Some("cmd".to_string()),
            args: Some(vec!["/c".to_string(), "echo test".to_string()]),
            cwd: None,
        };
        let cwd = std::env::current_dir().unwrap().to_string_lossy().to_string();
        let cmd = build_pty_command(&req, &cwd);
        assert!(cmd.is_ok());
    }

    #[test]
    fn test_split_command_line_with_quotes_and_spaces() {
        let tokens = split_command_line(r#""C:\Program Files\My App\cli.cmd" --msg "hello world" run"#);
        assert_eq!(
            tokens,
            vec![
                r"C:\Program Files\My App\cli.cmd",
                "--msg",
                "hello world",
                "run"
            ]
        );
    }

    #[test]
    fn test_build_pty_command_inline_custom_command() {
        let req = LaunchRequest {
            kind: LaunchKind::Custom,
            display_name: "Custom".to_string(),
            command: Some("cmd /c echo inline".to_string()),
            args: None,
            cwd: None,
        };
        let cwd = std::env::current_dir().unwrap().to_string_lossy().to_string();
        let cmd = build_pty_command(&req, &cwd);
        assert!(cmd.is_ok());
    }
}
