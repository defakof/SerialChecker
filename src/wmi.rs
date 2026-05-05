//! WMI fallback via PowerShell 5.1 (Get-CimInstance).
//! Used when native IOCTL / SMBIOS APIs return empty results.
//! PowerShell 5.1 is preinstalled on all Windows 10/11 systems.

use std::process::Command;

use crate::error::{Error, Result};

pub struct WmiConnection;

impl WmiConnection {
    pub fn new() -> Result<Self> {
        Ok(WmiConnection)
    }

    /// Run a WQL query and return the value of `field` for each result row.
    /// Example: query="SELECT SerialNumber FROM Win32_DiskDrive", field="SerialNumber"
    pub fn query_string_field(&self, wql: &str, field: &str) -> Vec<String> {
        // Escape single quotes in WQL for PowerShell string literal
        let safe_wql = wql.replace('\'', "''");
        let script = format!(
            "(Get-CimInstance -Query '{safe_wql}') | \
             ForEach-Object {{ $_.{field} }} | \
             Where-Object {{ $_ }} | \
             ForEach-Object {{ $_.ToString().Trim() }}"
        );
        run_powershell(&script).unwrap_or_default()
    }
}

pub fn get_tpm_enabled() -> Option<bool> {
    let script = "try { $t = Get-Tpm; \
        if ($t.TpmPresent -and $t.TpmEnabled) { 'true' } else { 'false' } \
        } catch { 'false' }";
    let lines = run_powershell(script).ok()?;
    lines.first().map(|s| s.trim() == "true")
}

fn run_powershell(script: &str) -> Result<Vec<String>> {
    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .output()
        .map_err(|e| Error::WmiInit(e.to_string()))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<String> = stdout
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    Ok(lines)
}
