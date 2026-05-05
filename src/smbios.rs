use windows_sys::Win32::System::SystemInformation::GetSystemFirmwareTable;

use crate::error::{Error, Result};

#[derive(Debug, Default, serde::Serialize)]
pub struct SmBiosInfo {
    pub system_uuid: String,
    pub system_serial: String,
    pub system_manufacturer: String,
    pub system_product: String,
    pub baseboard_serial: String,
    pub baseboard_manufacturer: String,
    pub baseboard_product: String,
    pub chassis_serial: String,
    pub bios_serial: String,
    pub cpu_serial: String,
}

// 'RSMB' as little-endian u32
const RSMB: u32 = 0x52534D42;

pub fn get_smbios_info() -> Result<SmBiosInfo> {
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0) };
    if size == 0 {
        let err = unsafe { windows_sys::Win32::Foundation::GetLastError() };
        return Err(Error::Os(err));
    }

    let mut buf = vec![0u8; size as usize];
    let written = unsafe { GetSystemFirmwareTable(RSMB, 0, buf.as_mut_ptr() as *mut _, size) };
    if written == 0 {
        let err = unsafe { windows_sys::Win32::Foundation::GetLastError() };
        return Err(Error::Os(err));
    }

    parse_rsmb_tables(&buf)
}

/// Raw SMBIOS firmware table header (EFI_SMBIOS_TABLE_HEADER equivalent):
///   0: Used20CallingMethod (1 byte)
///   1: MajorVersion
///   2: MinorVersion
///   3: DmiRevision
///   4: Length (4 bytes LE) — length of the table data that follows
///   8: SMBIOS table data
fn parse_rsmb_tables(buf: &[u8]) -> Result<SmBiosInfo> {
    if buf.len() < 8 {
        return Err(Error::NoDevices);
    }
    let data_len = u32::from_le_bytes(buf[4..8].try_into().unwrap()) as usize;
    let data = if buf.len() >= 8 + data_len {
        &buf[8..8 + data_len]
    } else {
        &buf[8..]
    };

    let mut info = SmBiosInfo::default();
    let mut offset = 0;

    while offset < data.len() {
        if offset + 4 > data.len() {
            break;
        }
        let struct_type = data[offset];
        let struct_len = data[offset + 1] as usize;
        if struct_len < 4 || offset + struct_len > data.len() {
            break;
        }

        // Find the string table: it follows the formatted area and ends at double-NUL
        let strings_start = offset + struct_len;
        let strings_end = find_double_nul(data, strings_start);

        let strings_area = if strings_end > strings_start {
            &data[strings_start..strings_end]
        } else {
            &[]
        };

        match struct_type {
            0 => parse_bios_info(data, offset, struct_len, strings_area, &mut info),
            1 => parse_system_info(data, offset, struct_len, strings_area, &mut info),
            2 => parse_baseboard_info(data, offset, struct_len, strings_area, &mut info),
            3 => parse_chassis_info(data, offset, struct_len, strings_area, &mut info),
            4 => parse_processor_info(data, offset, struct_len, strings_area, &mut info),
            127 => break, // End-of-table sentinel
            _ => {}
        }

        // Advance past formatted section + string table + terminating double-NUL
        offset = if strings_end + 2 <= data.len() {
            strings_end + 2
        } else if strings_end + 1 <= data.len() {
            strings_end + 1
        } else {
            break;
        };
    }

    Ok(info)
}

fn find_double_nul(data: &[u8], start: usize) -> usize {
    let mut i = start;
    while i + 1 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 {
            return i;
        }
        i += 1;
    }
    data.len()
}

/// Retrieve the nth SMBIOS string (1-indexed per spec; 0 means "not present")
fn get_smbios_string(strings_area: &[u8], index: u8) -> String {
    if index == 0 {
        return String::new();
    }
    let mut current = 1u8;
    let mut i = 0;
    while i < strings_area.len() {
        let end = strings_area[i..]
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(strings_area.len() - i);
        if current == index {
            let s: Vec<u8> = strings_area[i..i + end].to_vec();
            return String::from_utf8_lossy(&s).trim().to_string();
        }
        current += 1;
        i += end + 1;
    }
    String::new()
}

// SMBIOS Type 0 (BIOS Information)
// Offset 4: Vendor string index
// Offset 5: BIOSVersion string index  (not the serial)
// Offset 8: BIOSCharacteristics...
// BIOS serial: not standard in Type 0; some vendors put it at offset 0x08 or
// it appears in Type 1. We skip this unless vendor-specific.
fn parse_bios_info(
    _data: &[u8],
    _off: usize,
    _len: usize,
    _strings: &[u8],
    _info: &mut SmBiosInfo,
) {
    // BIOS serial is not a standard SMBIOS field; wmic bios get serialnumber
    // actually reads Type 1 (system serial) on most hardware.
    // Left intentionally empty — Type 1 covers this.
}

// SMBIOS Type 1 (System Information)
// Offset 4:  Manufacturer string index
// Offset 5:  ProductName string index
// Offset 6:  Version string index
// Offset 7:  SerialNumber string index
// Offset 8:  UUID (16 bytes) — mixed endian per SMBIOS 2.6+
// Offset 24: WakeUpType
// Offset 25: SKUNumber string index
// Offset 26: Family string index
fn parse_system_info(data: &[u8], off: usize, len: usize, strings: &[u8], info: &mut SmBiosInfo) {
    if len > 4 && off + 8 > data.len() {
        return;
    }
    if len >= 5 {
        info.system_manufacturer = get_smbios_string(strings, data[off + 4]);
    }
    if len >= 6 {
        info.system_product = get_smbios_string(strings, data[off + 5]);
    }
    if len >= 8 {
        info.system_serial = get_smbios_string(strings, data[off + 7]);
    }
    // BIOS serial (as reported by wmic bios) is the same as system serial on most hardware
    if info.bios_serial.is_empty() {
        info.bios_serial = info.system_serial.clone();
    }

    // UUID: bytes 8..24 in the structure
    if len >= 25 && off + 24 <= data.len() {
        let uuid_bytes = &data[off + 8..off + 24];
        // SMBIOS 2.6+ uses mixed endian: first 3 fields are LE, last 2 are BE
        // Field1 (4 bytes LE), Field2 (2 bytes LE), Field3 (2 bytes LE), Field4+5 (8 bytes BE)
        let f1 = u32::from_le_bytes(uuid_bytes[0..4].try_into().unwrap());
        let f2 = u16::from_le_bytes(uuid_bytes[4..6].try_into().unwrap());
        let f3 = u16::from_le_bytes(uuid_bytes[6..8].try_into().unwrap());
        let f4 = &uuid_bytes[8..10];
        let f5 = &uuid_bytes[10..16];
        let uuid_str = format!(
            "{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
            f1, f2, f3, f4[0], f4[1], f5[0], f5[1], f5[2], f5[3], f5[4], f5[5]
        );
        // Filter sentinel values
        if !is_sentinel_uuid(&uuid_str) {
            info.system_uuid = uuid_str;
        }
    }
}

// SMBIOS Type 2 (Baseboard Information)
// Offset 4:  Manufacturer string index
// Offset 5:  Product string index
// Offset 6:  Version string index
// Offset 7:  SerialNumber string index
fn parse_baseboard_info(
    data: &[u8],
    off: usize,
    len: usize,
    strings: &[u8],
    info: &mut SmBiosInfo,
) {
    if len >= 5 {
        info.baseboard_manufacturer = get_smbios_string(strings, data[off + 4]);
    }
    if len >= 6 {
        info.baseboard_product = get_smbios_string(strings, data[off + 5]);
    }
    if len >= 8 {
        info.baseboard_serial = get_smbios_string(strings, data[off + 7]);
    }
}

// SMBIOS Type 3 (Chassis Information)
// Offset 4:  Manufacturer string index
// Offset 5:  Type
// Offset 6:  Version string index
// Offset 7:  SerialNumber string index
fn parse_chassis_info(data: &[u8], off: usize, len: usize, strings: &[u8], info: &mut SmBiosInfo) {
    if len >= 8 {
        info.chassis_serial = get_smbios_string(strings, data[off + 7]);
    }
}

// SMBIOS Type 4 (Processor Information)
// Offset 4:  Socket Designation string index
// Offset 5:  Processor Type
// Offset 6:  Processor Family
// Offset 7:  Processor Manufacturer string index  (NOT the serial)
// Offset 8:  Processor ID (8 bytes / u64)
// Offset 16: Processor Version string index
// ...
// Offset 32: Serial Number string index (SMBIOS 2.3+, struct len >= 33)
fn parse_processor_info(
    data: &[u8],
    off: usize,
    len: usize,
    strings: &[u8],
    info: &mut SmBiosInfo,
) {
    if len >= 33 && off + 32 < data.len() && info.cpu_serial.is_empty() {
        info.cpu_serial = get_smbios_string(strings, data[off + 32]);
    }
}

const SENTINEL_UUIDS: &[&str] = &[
    "00000000-0000-0000-0000-000000000000",
    "FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF",
    "03000200-0400-0500-0006-000700080009", // Dell default
    "FFFFFFFF-FFFF-FFFF-0000-000000000000",
];

fn is_sentinel_uuid(uuid: &str) -> bool {
    SENTINEL_UUIDS.iter().any(|&s| uuid.eq_ignore_ascii_case(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_string_area(strings: &[&str]) -> Vec<u8> {
        let mut area = Vec::new();
        for s in strings {
            area.extend_from_slice(s.as_bytes());
            area.push(0);
        }
        area
    }

    #[test]
    fn test_get_smbios_string_first() {
        let area = make_string_area(&["hello", "world"]);
        assert_eq!(get_smbios_string(&area, 1), "hello");
    }

    #[test]
    fn test_get_smbios_string_second() {
        let area = make_string_area(&["hello", "world"]);
        assert_eq!(get_smbios_string(&area, 2), "world");
    }

    #[test]
    fn test_get_smbios_string_zero_returns_empty() {
        let area = make_string_area(&["hello"]);
        assert_eq!(get_smbios_string(&area, 0), "");
    }

    #[test]
    fn test_get_smbios_string_out_of_range() {
        let area = make_string_area(&["hello"]);
        assert_eq!(get_smbios_string(&area, 5), "");
    }

    #[test]
    fn test_sentinel_uuid_all_zeros() {
        assert!(is_sentinel_uuid("00000000-0000-0000-0000-000000000000"));
    }

    #[test]
    fn test_sentinel_uuid_real_not_flagged() {
        assert!(!is_sentinel_uuid("6BA7B810-9DAD-11D1-80B4-00C04FD430C8"));
    }

    #[test]
    fn test_find_double_nul() {
        let data = b"hello\0world\0\0extra";
        assert_eq!(find_double_nul(data, 0), 11);
    }
}
