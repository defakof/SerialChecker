mod console;
mod disk;
mod error;
mod network;
mod output;
mod registry;
mod smbios;
mod snapshot;
mod validate;
mod wmi;

use output::{sha256_hex, SecurityInfo, SerialReport};
use std::env;

fn main() {
    let args: Vec<String> = env::args().collect();

    let mode_json = args.iter().any(|a| a == "--json");
    let mode_hash = args.iter().any(|a| a == "--hash");
    let mode_validate = args.iter().any(|a| a == "--validate");
    let mode_wmi = args.iter().any(|a| a == "--wmi");

    let mut report = collect_report(mode_wmi);
    let hash = build_hash(&report);
    report.composite_hash = Some(hash.clone());
    let snapshot_result = snapshot::sync_snapshot(&report);

    if mode_hash {
        println!("{}", hash);
        return;
    }

    if mode_json {
        let json = serde_json::to_string_pretty(&report).unwrap();
        console::prepare_for_render(&json);
        println!("{}", json);
    } else {
        // Build validation output if requested, so we can measure full content at once
        let validate_text = if mode_validate {
            let rows = validate::run_validation(&report);
            Some((validate::format_validation_table(&rows), rows))
        } else {
            None
        };

        let mut full = if snapshot::is_first_run(&snapshot_result) {
            snapshot::format_report_flat(&report)
        } else {
            snapshot::format_snapshot_result(&snapshot_result)
        };

        if let Some((ref table, _)) = validate_text {
            full.push_str(table);
        }

        console::prepare_for_render(&full);
        print!("{}", full);

        if let Some((_, rows)) = validate_text {
            let any_fail = rows.iter().any(|r| !r.pass);
            if any_fail {
                pause();
                std::process::exit(1);
            }
        }
    }

    pause();
}

fn pause() {
    use std::io::{self, Read, Write};
    print!("Press ENTER to exit...");
    let _ = io::stdout().flush();
    let _ = io::stdin().read(&mut [0u8]);
}

fn collect_report(prefer_wmi: bool) -> SerialReport {
    let mut disks = disk::get_disk_serials();

    let disks_empty = disks.is_empty() || disks.iter().all(|d| d.serial.is_empty());
    if prefer_wmi || disks_empty {
        if let Ok(conn) = wmi::WmiConnection::new() {
            let wmi_serials =
                conn.query_string_field("SELECT SerialNumber FROM Win32_DiskDrive", "SerialNumber");
            if !wmi_serials.is_empty() {
                for (i, serial) in wmi_serials.into_iter().enumerate() {
                    if let Some(d) = disks.get_mut(i) {
                        if d.serial.is_empty() {
                            d.serial = serial;
                        }
                    } else {
                        disks.push(disk::DiskSerial {
                            index: i as u32,
                            path: format!("WMI[{i}]"),
                            serial,
                            vendor: String::new(),
                            product: String::new(),
                            bus_type: "WMI".to_string(),
                        });
                    }
                }
            }
        }
    }

    let mut smbios = smbios::get_smbios_info().unwrap_or_default();

    if prefer_wmi || smbios.system_uuid.is_empty() {
        if let Ok(conn) = wmi::WmiConnection::new() {
            if smbios.system_uuid.is_empty() {
                let v =
                    conn.query_string_field("SELECT UUID FROM Win32_ComputerSystemProduct", "UUID");
                if let Some(u) = v.into_iter().next() {
                    smbios.system_uuid = u;
                }
            }
            if smbios.baseboard_serial.is_empty() {
                let v = conn
                    .query_string_field("SELECT SerialNumber FROM Win32_BaseBoard", "SerialNumber");
                if let Some(s) = v.into_iter().next() {
                    smbios.baseboard_serial = s;
                }
            }
            if smbios.bios_serial.is_empty() {
                let v =
                    conn.query_string_field("SELECT SerialNumber FROM Win32_BIOS", "SerialNumber");
                if let Some(s) = v.into_iter().next() {
                    smbios.bios_serial = s;
                }
            }
            if smbios.cpu_serial.is_empty() {
                let v = conn
                    .query_string_field("SELECT ProcessorId FROM Win32_Processor", "ProcessorId");
                if let Some(s) = v.into_iter().next() {
                    smbios.cpu_serial = s;
                }
            }
        }
    }

    let nics = network::get_network_adapters().unwrap_or_default();
    let machine_guid = registry::get_machine_guid().unwrap_or_default();
    let computer_name = registry::get_computer_name();
    let security = SecurityInfo {
        tpm_enabled: wmi::get_tpm_enabled(),
        secure_boot_enabled: registry::get_secure_boot_enabled(),
    };

    SerialReport {
        disks,
        smbios,
        nics,
        machine_guid,
        computer_name,
        security,
        composite_hash: None,
    }
}

fn build_hash(report: &SerialReport) -> String {
    let mut parts: Vec<String> = Vec::new();

    for d in &report.disks {
        if !d.serial.is_empty() {
            parts.push(format!("disk:{}", d.serial.to_ascii_uppercase()));
        }
    }
    if !report.smbios.system_uuid.is_empty() {
        parts.push(format!(
            "uuid:{}",
            report.smbios.system_uuid.to_ascii_uppercase()
        ));
    }
    if !report.smbios.baseboard_serial.is_empty() {
        parts.push(format!(
            "mb:{}",
            report.smbios.baseboard_serial.to_ascii_uppercase()
        ));
    }
    if !report.machine_guid.is_empty() {
        parts.push(format!(
            "mguid:{}",
            report.machine_guid.to_ascii_uppercase()
        ));
    }

    parts.sort();
    sha256_hex(parts.join("|").as_bytes())
}
