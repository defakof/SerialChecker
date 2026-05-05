use crate::output::SerialReport;
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::PathBuf;

const SNAPSHOT_FILE_NAME: &str = "serial-checker-data.json";
const GREEN: &str = "\x1b[32m";
const RED: &str = "\x1b[31m";
const RESET: &str = "\x1b[0m";

#[derive(Debug)]
pub struct SnapshotResult {
    pub path: PathBuf,
    pub state: SnapshotState,
}

#[derive(Debug)]
pub enum SnapshotState {
    Created,
    Compared {
        changes: Vec<SnapshotChange>,
        unchanged: Vec<SnapshotMatch>,
    },
    Failed(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct SnapshotChange {
    pub path: String,
    pub old: Option<String>,
    pub new: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct SnapshotMatch {
    pub path: String,
    pub value: String,
}

pub fn sync_snapshot(report: &SerialReport) -> SnapshotResult {
    let path = snapshot_path();

    match sync_snapshot_inner(report, path.clone()) {
        Ok(state) => SnapshotResult { path, state },
        Err(err) => SnapshotResult {
            path,
            state: SnapshotState::Failed(err.to_string()),
        },
    }
}

pub fn is_first_run(result: &SnapshotResult) -> bool {
    matches!(result.state, SnapshotState::Created)
}

pub fn format_report_flat(report: &SerialReport) -> String {
    let value = match serde_json::to_value(report) {
        Ok(value) => canonicalize_for_compare(value),
        Err(err) => {
            return format!("  report: could not format report: {err}\n");
        }
    };

    let mut rows = Vec::new();
    collect_matches("", &value, &mut rows);
    format_matches(&rows, None)
}

pub fn format_snapshot_result(result: &SnapshotResult) -> String {
    match &result.state {
        SnapshotState::Created => {
            format!(
                "\n=== DATA EXPORT ===\n  Created first-run export: {}\n",
                result.path.display()
            )
        }
        SnapshotState::Compared { changes, unchanged }
            if changes.is_empty() && unchanged.is_empty() =>
        {
            String::new()
        }
        SnapshotState::Compared { changes, unchanged } => {
            let mut out = String::with_capacity(512);
            let green_paths = green_paths_for_changed_macs(changes);

            for change in changes {
                if !should_display_path(&change.path) {
                    continue;
                }

                let old = change.old.as_deref().unwrap_or("(missing)");
                let new = change.new.as_deref().unwrap_or("(missing)");
                out.push_str(&format!(
                    "  {GREEN}{}: {} -> {}{RESET}\n",
                    change.path, old, new
                ));
            }
            out.push_str(&format_matches_with_highlights(
                unchanged,
                Some((RED, RESET)),
                &green_paths,
            ));
            out
        }
        SnapshotState::Failed(message) => {
            format!(
                "\n=== DATA EXPORT ===\n  Could not use {}: {}\n",
                result.path.display(),
                message
            )
        }
    }
}

fn sync_snapshot_inner(
    report: &SerialReport,
    path: PathBuf,
) -> Result<SnapshotState, SnapshotError> {
    let current = canonicalize_for_compare(serde_json::to_value(report)?);
    let current_json = serde_json::to_string_pretty(report)?;

    if !path.exists() {
        fs::write(&path, current_json)?;
        return Ok(SnapshotState::Created);
    }

    let saved_json = fs::read_to_string(&path)?;
    let saved: Value = canonicalize_for_compare(serde_json::from_str(&saved_json)?);
    let mut changes = Vec::new();
    let mut unchanged = Vec::new();
    diff_values("", &saved, &current, &mut changes, &mut unchanged);

    Ok(SnapshotState::Compared { changes, unchanged })
}

fn snapshot_path() -> PathBuf {
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(SNAPSHOT_FILE_NAME)
}

fn canonicalize_for_compare(value: Value) -> Value {
    match value {
        Value::Array(items) => {
            let mut items: Vec<Value> = items.into_iter().map(canonicalize_for_compare).collect();
            items.sort_by_key(|item| serde_json::to_string(item).unwrap_or_default());
            Value::Array(items)
        }
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, value)| (key, canonicalize_for_compare(value)))
                .collect(),
        ),
        value => value,
    }
}

fn diff_values(
    path: &str,
    old: &Value,
    new: &Value,
    changes: &mut Vec<SnapshotChange>,
    unchanged: &mut Vec<SnapshotMatch>,
) {
    if old == new {
        collect_matches(path, new, unchanged);
        return;
    }

    match (old, new) {
        (Value::Object(old_map), Value::Object(new_map)) => {
            let keys: BTreeSet<&String> = old_map.keys().chain(new_map.keys()).collect();
            for key in keys {
                let child_path = join_path(path, key);
                match (old_map.get(key), new_map.get(key)) {
                    (Some(old_value), Some(new_value)) => {
                        diff_values(&child_path, old_value, new_value, changes, unchanged);
                    }
                    (Some(old_value), None) => {
                        changes.push(SnapshotChange {
                            path: child_path,
                            old: Some(format_value(old_value)),
                            new: None,
                        });
                    }
                    (None, Some(new_value)) => {
                        changes.push(SnapshotChange {
                            path: child_path,
                            old: None,
                            new: Some(format_value(new_value)),
                        });
                    }
                    (None, None) => {}
                }
            }
        }
        (Value::Array(old_items), Value::Array(new_items)) => {
            let max_len = old_items.len().max(new_items.len());
            for index in 0..max_len {
                let child_path = format!("{path}[{index}]");
                match (old_items.get(index), new_items.get(index)) {
                    (Some(old_value), Some(new_value)) => {
                        diff_values(&child_path, old_value, new_value, changes, unchanged);
                    }
                    (Some(old_value), None) => {
                        changes.push(SnapshotChange {
                            path: child_path,
                            old: Some(format_value(old_value)),
                            new: None,
                        });
                    }
                    (None, Some(new_value)) => {
                        changes.push(SnapshotChange {
                            path: child_path,
                            old: None,
                            new: Some(format_value(new_value)),
                        });
                    }
                    (None, None) => {}
                }
            }
        }
        _ => changes.push(SnapshotChange {
            path: path.to_string(),
            old: Some(format_value(old)),
            new: Some(format_value(new)),
        }),
    }
}

fn collect_matches(path: &str, value: &Value, unchanged: &mut Vec<SnapshotMatch>) {
    match value {
        Value::Object(map) => {
            for key in sorted_keys(path, map.keys()) {
                if let Some(child) = map.get(&key) {
                    collect_matches(&join_path(path, &key), child, unchanged);
                }
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                collect_matches(&format!("{path}[{index}]"), child, unchanged);
            }
        }
        _ if !path.is_empty() => unchanged.push(SnapshotMatch {
            path: path.to_string(),
            value: format_value(value),
        }),
        _ => {}
    }
}

fn format_matches(rows: &[SnapshotMatch], color: Option<(&str, &str)>) -> String {
    format_matches_with_highlights(rows, color, &BTreeSet::new())
}

fn format_matches_with_highlights(
    rows: &[SnapshotMatch],
    color: Option<(&str, &str)>,
    green_paths: &BTreeSet<String>,
) -> String {
    let mut out = String::with_capacity(rows.len() * 48);
    for item in rows {
        if !should_display_path(&item.path) {
            continue;
        }

        let item_color = display_color(item, green_paths).or(color);
        if let Some((start, end)) = item_color {
            out.push_str(&format!("  {start}{}: {}{end}\n", item.path, item.value));
        } else {
            out.push_str(&format!("  {}: {}\n", item.path, item.value));
        }
    }
    out
}

fn green_paths_for_changed_macs(changes: &[SnapshotChange]) -> BTreeSet<String> {
    changes
        .iter()
        .filter_map(|change| {
            let base = change.path.strip_suffix(".mac_address")?;
            if base.starts_with("nics[") {
                Some(format!("{base}.description"))
            } else {
                None
            }
        })
        .collect()
}

fn should_display_path(path: &str) -> bool {
    if path.starts_with("nics[") && path.ends_with(".if_type") {
        return false;
    }

    if path.starts_with("disks[") {
        return !(path.ends_with(".index")
            || path.ends_with(".path")
            || path.ends_with(".product")
            || path.ends_with(".vendor"));
    }

    if matches!(
        path,
        "smbios.system_manufacturer"
            | "smbios.system_product"
            | "smbios.baseboard_manufacturer"
            | "smbios.baseboard_product"
    ) {
        return false;
    }

    true
}

fn display_color(
    item: &SnapshotMatch,
    green_paths: &BTreeSet<String>,
) -> Option<(&'static str, &'static str)> {
    if matches!(
        item.path.as_str(),
        "security.tpm_enabled" | "security.secure_boot_enabled"
    ) {
        return if item.value == "true" {
            Some((RED, RESET))
        } else {
            Some((GREEN, RESET))
        };
    }

    if item.path.starts_with("disks[")
        && item.path.ends_with(".bus_type")
        && item.value.eq_ignore_ascii_case("RAID")
    {
        Some((GREEN, RESET))
    } else if item.value.eq_ignore_ascii_case("Default string")
        || item.value.eq_ignore_ascii_case("To Be Filled By O.E.M.")
        || green_paths.contains(&item.path)
    {
        Some((GREEN, RESET))
    } else {
        None
    }
}

fn sorted_keys<'a>(path: &str, keys: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut keys: Vec<String> = keys.cloned().collect();
    if path.is_empty() {
        keys.sort_by_key(|key| {
            let priority = match key.as_str() {
                "disks" => 0,
                "machine_guid" => 1,
                "nics" => 2,
                "smbios" => 3,
                "computer_name" => 4,
                "security" => 5,
                "composite_hash" => 6,
                _ => 7,
            };
            (priority, key.clone())
        });
    } else {
        keys.sort();
    }
    keys
}

fn join_path(parent: &str, key: &str) -> String {
    if parent.is_empty() {
        key.to_string()
    } else {
        format!("{parent}.{key}")
    }
}

fn format_value(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(value) => value.to_string(),
        Value::Number(value) => value.to_string(),
        Value::String(value) if value.is_empty() => "(empty)".to_string(),
        Value::String(value) => value.clone(),
        Value::Array(_) | Value::Object(_) => serde_json::to_string(value).unwrap_or_default(),
    }
}

#[derive(Debug)]
enum SnapshotError {
    Io(io::Error),
    Json(serde_json::Error),
}

impl std::fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SnapshotError::Io(err) => write!(f, "{err}"),
            SnapshotError::Json(err) => write!(f, "{err}"),
        }
    }
}

impl From<io::Error> for SnapshotError {
    fn from(value: io::Error) -> Self {
        SnapshotError::Io(value)
    }
}

impl From<serde_json::Error> for SnapshotError {
    fn from(value: serde_json::Error) -> Self {
        SnapshotError::Json(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn diff_values_reports_nested_changes() {
        let old = json!({ "smbios": { "system_uuid": "old" } });
        let new = json!({ "smbios": { "system_uuid": "new" } });
        let mut changes = Vec::new();

        let mut unchanged = Vec::new();

        diff_values("", &old, &new, &mut changes, &mut unchanged);

        assert_eq!(
            changes,
            vec![SnapshotChange {
                path: "smbios.system_uuid".to_string(),
                old: Some("old".to_string()),
                new: Some("new".to_string()),
            }]
        );
    }

    #[test]
    fn diff_values_reports_array_additions() {
        let old = json!({ "disks": [] });
        let new = json!({ "disks": [{ "serial": "ABC" }] });
        let mut changes = Vec::new();

        let mut unchanged = Vec::new();

        diff_values("", &old, &new, &mut changes, &mut unchanged);

        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, "disks[0]");
        assert_eq!(changes[0].old, None);
    }

    #[test]
    fn diff_values_reports_unchanged_leaf_values() {
        let old = json!({ "machine_guid": "same" });
        let new = json!({ "machine_guid": "same" });
        let mut changes = Vec::new();
        let mut unchanged = Vec::new();

        diff_values("", &old, &new, &mut changes, &mut unchanged);

        assert!(changes.is_empty());
        assert_eq!(
            unchanged,
            vec![SnapshotMatch {
                path: "machine_guid".to_string(),
                value: "same".to_string(),
            }]
        );
    }

    #[test]
    fn canonicalize_for_compare_sorts_arrays_recursively() {
        let value = json!({
            "nics": [
                { "mac_address": "BB", "description": "second" },
                { "mac_address": "AA", "description": "first" }
            ]
        });

        let canonical = canonicalize_for_compare(value);

        assert_eq!(canonical["nics"][0]["mac_address"], "AA");
        assert_eq!(canonical["nics"][1]["mac_address"], "BB");
    }

    #[test]
    fn format_matches_outputs_plain_flat_lines() {
        let rows = vec![SnapshotMatch {
            path: "smbios.system_uuid".to_string(),
            value: "ABC".to_string(),
        }];

        assert_eq!(format_matches(&rows, None), "  smbios.system_uuid: ABC\n");
    }

    #[test]
    fn format_matches_skips_unneeded_disk_fields() {
        let rows = vec![
            SnapshotMatch {
                path: "disks[0].index".to_string(),
                value: "0".to_string(),
            },
            SnapshotMatch {
                path: "disks[0].serial".to_string(),
                value: "ABC".to_string(),
            },
        ];

        assert_eq!(format_matches(&rows, None), "  disks[0].serial: ABC\n");
    }

    #[test]
    fn format_matches_skips_nic_if_type() {
        let rows = vec![
            SnapshotMatch {
                path: "nics[0].if_type".to_string(),
                value: "71".to_string(),
            },
            SnapshotMatch {
                path: "nics[0].mac_address".to_string(),
                value: "AA:BB:CC:DD:EE:FF".to_string(),
            },
        ];

        assert_eq!(
            format_matches(&rows, None),
            "  nics[0].mac_address: AA:BB:CC:DD:EE:FF\n"
        );
    }

    #[test]
    fn format_matches_skips_unneeded_smbios_product_fields() {
        let rows = vec![
            SnapshotMatch {
                path: "smbios.system_manufacturer".to_string(),
                value: "Gigabyte Technology Co., Ltd.".to_string(),
            },
            SnapshotMatch {
                path: "smbios.system_uuid".to_string(),
                value: "ABC".to_string(),
            },
        ];

        assert_eq!(format_matches(&rows, None), "  smbios.system_uuid: ABC\n");
    }

    #[test]
    fn format_matches_colors_raid_bus_type_green() {
        let rows = vec![SnapshotMatch {
            path: "disks[0].bus_type".to_string(),
            value: "RAID".to_string(),
        }];

        assert_eq!(
            format_matches(&rows, None),
            format!("  {GREEN}disks[0].bus_type: RAID{RESET}\n")
        );
    }

    #[test]
    fn format_matches_colors_placeholder_values_green() {
        let rows = vec![SnapshotMatch {
            path: "smbios.baseboard_serial".to_string(),
            value: "Default string".to_string(),
        }];

        assert_eq!(
            format_matches(&rows, Some((RED, RESET))),
            format!("  {GREEN}smbios.baseboard_serial: Default string{RESET}\n")
        );
    }

    #[test]
    fn changed_mac_highlights_matching_description() {
        let changes = vec![SnapshotChange {
            path: "nics[3].mac_address".to_string(),
            old: Some("AA".to_string()),
            new: Some("BB".to_string()),
        }];
        let green_paths = green_paths_for_changed_macs(&changes);
        let rows = vec![SnapshotMatch {
            path: "nics[3].description".to_string(),
            value: "Realtek".to_string(),
        }];

        assert_eq!(
            format_matches_with_highlights(&rows, Some((RED, RESET)), &green_paths),
            format!("  {GREEN}nics[3].description: Realtek{RESET}\n")
        );
    }

    #[test]
    fn sorted_keys_uses_report_top_level_order() {
        let keys = [
            "smbios".to_string(),
            "composite_hash".to_string(),
            "disks".to_string(),
            "nics".to_string(),
            "machine_guid".to_string(),
        ];

        assert_eq!(
            sorted_keys("", keys.iter()),
            vec!["disks", "machine_guid", "nics", "smbios", "composite_hash"]
        );
    }
}
