use std::path::Path;

use ambra_core::AmbraError;

pub const AUTOSTART_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
pub const AUTOSTART_VALUE_NAME: &str = "Ambra";

/// Formats the executable command value stored in the Windows Run registry key.
/// Strips Windows verbatim `\\?\` prefix if present and wraps in quotes so paths
/// with spaces or Unicode characters launch reliably.
pub fn format_autostart_command(exe_path: &Path) -> String {
    let raw = exe_path.to_string_lossy();
    let cleaned = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    format!("\"{cleaned}\"")
}

/// Builds `reg.exe` arguments for enabling or disabling per-user Windows autostart.
pub fn build_reg_args(enabled: bool, exe_path: &Path) -> Vec<String> {
    if enabled {
        vec![
            "add".to_string(),
            AUTOSTART_RUN_KEY.to_string(),
            "/v".to_string(),
            AUTOSTART_VALUE_NAME.to_string(),
            "/t".to_string(),
            "REG_SZ".to_string(),
            "/d".to_string(),
            format_autostart_command(exe_path),
            "/f".to_string(),
        ]
    } else {
        vec![
            "delete".to_string(),
            AUTOSTART_RUN_KEY.to_string(),
            "/v".to_string(),
            AUTOSTART_VALUE_NAME.to_string(),
            "/f".to_string(),
        ]
    }
}

/// Synchronizes per-user OS autostart state with `enabled` for `exe_path`.
#[cfg(target_os = "windows")]
pub fn sync_autostart(enabled: bool, exe_path: &Path) -> Result<(), AmbraError> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if !enabled {
        // Check if the registry value exists before deleting so missing keys succeed idempotently
        // across all Windows UI locales.
        let query = Command::new("reg.exe")
            .args(["query", AUTOSTART_RUN_KEY, "/v", AUTOSTART_VALUE_NAME])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| AmbraError::VaultIo(format!("Failed to invoke reg.exe query: {e}")))?;
        if !query.status.success() {
            return Ok(());
        }
    }

    let args = build_reg_args(enabled, exe_path);
    let output = Command::new("reg.exe")
        .args(&args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| AmbraError::VaultIo(format!("Failed to invoke reg.exe: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(AmbraError::VaultIo(format!(
            "Failed to update Windows autostart registry entry (exit {:?}): {} {}",
            output.status.code(),
            stderr.trim(),
            stdout.trim()
        )));
    }

    Ok(())
}

/// Non-Windows platforms: autostart synchronization is a clean no-op in v0.1.0.
#[cfg(not(target_os = "windows"))]
pub fn sync_autostart(_enabled: bool, _exe_path: &Path) -> Result<(), AmbraError> {
    Ok(())
}

/// Synchronizes OS autostart using the currently running Ambra executable path.
pub fn sync_current_exe_autostart(enabled: bool) -> Result<(), AmbraError> {
    let exe_path = std::env::current_exe().map_err(|e| {
        AmbraError::VaultIo(format!("Failed to resolve current executable path: {e}"))
    })?;
    sync_autostart(enabled, &exe_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn format_autostart_command_quotes_spaces_and_strips_verbatim_prefix() {
        let normal = PathBuf::from(r"C:\Program Files\Ambra\ambra.exe");
        assert_eq!(
            format_autostart_command(&normal),
            r#""C:\Program Files\Ambra\ambra.exe""#
        );

        let verbatim = PathBuf::from(r"\\?\D:\中文目录\Ambra\ambra.exe");
        assert_eq!(
            format_autostart_command(&verbatim),
            r#""D:\中文目录\Ambra\ambra.exe""#
        );
    }

    #[test]
    fn build_reg_args_matches_enable_and_disable_contracts() {
        let exe = PathBuf::from(r"E:\Apps\Ambra\ambra.exe");
        let add_args = build_reg_args(true, &exe);
        assert_eq!(
            add_args,
            vec![
                "add",
                AUTOSTART_RUN_KEY,
                "/v",
                AUTOSTART_VALUE_NAME,
                "/t",
                "REG_SZ",
                "/d",
                r#""E:\Apps\Ambra\ambra.exe""#,
                "/f",
            ]
        );

        let del_args = build_reg_args(false, &exe);
        assert_eq!(
            del_args,
            vec![
                "delete",
                AUTOSTART_RUN_KEY,
                "/v",
                AUTOSTART_VALUE_NAME,
                "/f"
            ]
        );
    }
}
