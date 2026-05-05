//! --validate mode: runs wmic.exe queries and compares against native API results.

use std::collections::HashMap;
use std::process::Command;

use crate::output::SerialReport;

#[derive(Debug)]
pub struct ValidationRow {
    pub field: String,
    pub native: Vec<String>,
    pub wmic: Vec<String>,
    pub pass: bool,
}

pub fn run_validation(report: &SerialReport) -> Vec<ValidationRow> {
    let wmic_data = collect_wmic_data();
    let mut rows = Vec::new();

    // Disk serials
    let native_disks: Vec<String> = report
        .disks
        .iter()
        .map(|d| d.serial.clone())
        .filter(|s| !s.is_empty())
        .collect();
    let wmic_disks = wmic_data
        .get("diskdrive_serial")
        .cloned()
        .unwrap_or_default();
    rows.push(make_row("disk_serial", native_disks, wmic_disks));

    // Baseboard serial
    let native_baseboard = non_empty_vec(&report.smbios.baseboard_serial);
    let wmic_baseboard = wmic_data
        .get("baseboard_serial")
        .cloned()
        .unwrap_or_default();
    rows.push(make_row(
        "baseboard_serial",
        native_baseboard,
        wmic_baseboard,
    ));

    // BIOS / system serial
    let native_bios = non_empty_vec(&report.smbios.bios_serial);
    let wmic_bios = wmic_data.get("bios_serial").cloned().unwrap_or_default();
    rows.push(make_row("bios_serial", native_bios, wmic_bios));

    // System UUID
    let native_uuid = non_empty_vec(&report.smbios.system_uuid);
    let wmic_uuid = wmic_data.get("csproduct_uuid").cloned().unwrap_or_default();
    rows.push(make_row("system_uuid", native_uuid, wmic_uuid));

    // CPU serial
    let native_cpu = non_empty_vec(&report.smbios.cpu_serial);
    let wmic_cpu = wmic_data.get("cpu_serial").cloned().unwrap_or_default();
    rows.push(make_row("cpu_serial", native_cpu, wmic_cpu));

    // MAC addresses
    let native_macs: Vec<String> = report.nics.iter().map(|n| n.mac_address.clone()).collect();
    let wmic_macs = wmic_data.get("nic_mac").cloned().unwrap_or_default();
    rows.push(make_row("mac_address", native_macs, wmic_macs));

    rows
}

fn non_empty_vec(s: &str) -> Vec<String> {
    if s.is_empty() {
        vec![]
    } else {
        vec![s.to_string()]
    }
}

fn make_row(field: &str, native: Vec<String>, wmic: Vec<String>) -> ValidationRow {
    // Both empty = pass (nothing to compare)
    // One empty, one not = fail (mismatch)
    // Both non-empty = pass if they share at least one value (case-insensitive)
    let pass = if native.is_empty() && wmic.is_empty() {
        true
    } else if native.is_empty() || wmic.is_empty() {
        false
    } else {
        native.iter().any(|n| {
            wmic.iter()
                .any(|w| n.to_ascii_uppercase() == w.to_ascii_uppercase())
        })
    };

    ValidationRow {
        field: field.to_string(),
        native,
        wmic,
        pass,
    }
}

fn collect_wmic_data() -> HashMap<String, Vec<String>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();

    // Each tuple: (key, wmic_args)
    let queries: &[(&str, &[&str])] = &[
        (
            "baseboard_serial",
            &["baseboard", "get", "serialnumber", "/format:list"],
        ),
        (
            "bios_serial",
            &["bios", "get", "serialnumber", "/format:list"],
        ),
        (
            "csproduct_uuid",
            &["csproduct", "get", "uuid", "/format:list"],
        ),
        (
            "cpu_serial",
            &["cpu", "get", "serialnumber", "/format:list"],
        ),
        (
            "diskdrive_serial",
            &["diskdrive", "get", "serialnumber", "/format:list"],
        ),
        ("nic_mac", &["nic", "get", "macaddress", "/format:list"]),
    ];

    for (key, args) in queries {
        if let Ok(output) = run_wmic(args) {
            let values = parse_wmic_list_output(&output);
            if !values.is_empty() {
                map.insert(key.to_string(), values);
            }
        }
    }

    map
}

fn run_wmic(args: &[&str]) -> std::io::Result<String> {
    let output = Command::new("wmic").args(args).output()?;

    // WMIC outputs UTF-16 LE sometimes; try UTF-8 first, then lossy
    if output.stdout.starts_with(&[0xFF, 0xFE]) || output.stdout.starts_with(&[0xFE, 0xFF]) {
        // UTF-16 BOM detected
        let words: Vec<u16> = output.stdout[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Ok(String::from_utf16_lossy(&words).to_string())
    } else {
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }
}

/// Parse `KEY=VALUE` lines from `wmic ... /format:list` output.
/// Returns only the values (not keys), filtering empty and whitespace-only values.
fn parse_wmic_list_output(output: &str) -> Vec<String> {
    output
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if let Some(pos) = line.find('=') {
                let value = line[pos + 1..].trim();
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
            None
        })
        .collect()
}

pub fn format_validation_table(rows: &[ValidationRow]) -> String {
    let mut out = String::with_capacity(1024);
    out.push_str(&format!("\n{:-<80}\n", ""));
    out.push_str("  VALIDATION RESULTS  (native API vs wmic.exe)\n");
    out.push_str(&format!("{:-<80}\n", ""));
    out.push_str(&format!(
        "{:<22} {:<10} {:<30} {:<30}\n",
        "FIELD", "RESULT", "NATIVE", "WMIC"
    ));
    out.push_str(&format!("{:-<80}\n", ""));

    let mut all_pass = true;
    for row in rows {
        let result = if row.pass { "PASS" } else { "FAIL" };
        if !row.pass {
            all_pass = false;
        }

        let native_str = if row.native.is_empty() {
            "(empty)".to_string()
        } else {
            row.native.join(", ")
        };
        let wmic_str = if row.wmic.is_empty() {
            "(empty)".to_string()
        } else {
            row.wmic.join(", ")
        };

        let native_display = truncate(&native_str, 28);
        let wmic_display = truncate(&wmic_str, 28);

        out.push_str(&format!(
            "{:<22} {:<10} {:<30} {:<30}\n",
            row.field, result, native_display, wmic_display
        ));
    }

    out.push_str(&format!("{:-<80}\n", ""));
    if all_pass {
        out.push_str("  OVERALL: ALL PASS — native API matches wmic.exe on all fields\n");
    } else {
        let fails = rows.iter().filter(|r| !r.pass).count();
        out.push_str(&format!("  OVERALL: {} FAIL(S) — see rows above\n", fails));
    }
    out.push_str(&format!("{:-<80}\n\n", ""));
    out
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_string()
    } else {
        format!("{}…", &s[..max - 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_wmic_list_output_basic() {
        let input = "SerialNumber=WD-ABC123\r\n\r\nSerialNumber=\r\n";
        let result = parse_wmic_list_output(input);
        assert_eq!(result, vec!["WD-ABC123"]);
    }

    #[test]
    fn test_parse_wmic_list_output_multiple() {
        let input = "SerialNumber=DISK1\r\nSerialNumber=DISK2\r\n";
        let result = parse_wmic_list_output(input);
        assert_eq!(result, vec!["DISK1", "DISK2"]);
    }

    #[test]
    fn test_make_row_both_empty_is_pass() {
        let row = make_row("test", vec![], vec![]);
        assert!(row.pass);
    }

    #[test]
    fn test_make_row_mismatch_is_fail() {
        let row = make_row("test", vec!["ABC".into()], vec!["XYZ".into()]);
        assert!(!row.pass);
    }

    #[test]
    fn test_make_row_case_insensitive_match() {
        let row = make_row("test", vec!["abc123".into()], vec!["ABC123".into()]);
        assert!(row.pass);
    }

    #[test]
    fn test_make_row_native_empty_wmic_has_value_is_fail() {
        let row = make_row("test", vec![], vec!["ABC".into()]);
        assert!(!row.pass);
    }
}
