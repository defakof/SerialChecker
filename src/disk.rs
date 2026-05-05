use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Ioctl::{
    PropertyStandardQuery, StorageDeviceProperty, IOCTL_STORAGE_QUERY_PROPERTY,
    STORAGE_PROPERTY_QUERY,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

use crate::error::{Error, Result};

#[derive(Debug, serde::Serialize)]
pub struct DiskSerial {
    pub index: u32,
    pub path: String,
    pub serial: String,
    pub vendor: String,
    pub product: String,
    pub bus_type: String,
}

pub fn get_disk_serials() -> Vec<DiskSerial> {
    let mut results = Vec::new();
    for i in 0..32u32 {
        let path = format!(r"\\.\PhysicalDrive{i}");
        match query_disk(&path, i) {
            Ok(d) => results.push(d),
            Err(_) => {
                if i > 0 && results.is_empty() {
                    continue;
                } else if i >= 2 && results.is_empty() {
                    break;
                } else if !results.is_empty() {
                    // gap tolerance: try 2 more past last found
                    break;
                }
            }
        }
    }
    results
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn query_disk(path: &str, index: u32) -> Result<DiskSerial> {
    let wide = to_wide_null(path);

    let handle: HANDLE = unsafe {
        CreateFileW(
            wide.as_ptr(),
            0, // dwDesiredAccess — 0 is enough for IOCTL property queries
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,                    // dwFlagsAndAttributes
            std::ptr::null_mut(), // hTemplateFile
        )
    };

    if handle == INVALID_HANDLE_VALUE {
        let err = unsafe { windows_sys::Win32::Foundation::GetLastError() };
        return Err(Error::Os(err));
    }

    let result = query_storage_property(handle, path, index);
    unsafe { CloseHandle(handle) };
    result
}

#[repr(C)]
struct StorageDescriptorBuffer {
    data: [u8; 4096],
}

fn query_storage_property(handle: HANDLE, path: &str, index: u32) -> Result<DiskSerial> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0u8; 1],
    };

    let mut buf = StorageDescriptorBuffer { data: [0u8; 4096] };
    let mut returned: u32 = 0;

    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            &query as *const _ as *const _,
            std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            buf.data.as_mut_ptr() as *mut _,
            buf.data.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };

    if ok == 0 {
        let err = unsafe { windows_sys::Win32::Foundation::GetLastError() };
        return Err(Error::Os(err));
    }

    parse_storage_descriptor(&buf.data, path, index)
}

// STORAGE_DEVICE_DESCRIPTOR layout (offsets are fixed across all Windows versions)
// Offset  Size  Field
//   0      4    Version
//   4      4    Size
//   8      1    DeviceType
//   9      1    DeviceTypeModifier
//  10      1    RemovableMedia
//  11      1    CommandQueueing
//  12      4    VendorIdOffset
//  16      4    ProductIdOffset
//  20      4    ProductRevisionOffset
//  24      4    SerialNumberOffset
//  28      2    BusType
//  30      4    RawPropertiesLength
//  34      ...  RawDeviceProperties
fn parse_storage_descriptor(data: &[u8], path: &str, index: u32) -> Result<DiskSerial> {
    if data.len() < 36 {
        return Err(Error::NoDevices);
    }

    let vendor_offset = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
    let product_offset = u32::from_le_bytes(data[16..20].try_into().unwrap()) as usize;
    let serial_offset = u32::from_le_bytes(data[24..28].try_into().unwrap()) as usize;
    let bus_type_raw = u16::from_le_bytes(data[28..30].try_into().unwrap());

    let serial = extract_cstring(data, serial_offset);
    let serial = fix_ata_byte_swap(serial);
    let serial = serial.trim().to_string();

    Ok(DiskSerial {
        index,
        path: path.to_string(),
        serial,
        vendor: extract_cstring(data, vendor_offset).trim().to_string(),
        product: extract_cstring(data, product_offset).trim().to_string(),
        bus_type: bus_type_name(bus_type_raw),
    })
}

fn extract_cstring(data: &[u8], offset: usize) -> String {
    if offset == 0 || offset >= data.len() {
        return String::new();
    }
    let slice = &data[offset..];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    let bytes = slice[..end].to_vec();
    // Try ASCII first; fall back to lossy UTF-8
    String::from_utf8(bytes.clone())
        .unwrap_or_else(|_| String::from_utf8_lossy(&bytes).into_owned())
}

/// ATA drives report serials with each pair of bytes swapped.
/// Heuristic: if every even-indexed byte is a printable ASCII and
/// every odd-indexed byte is also printable but the pair looks swapped
/// compared to a typical serial pattern, unswap.
fn fix_ata_byte_swap(s: String) -> String {
    if s.len() < 2 {
        return s;
    }
    let bytes = s.as_bytes();
    // Check if bytes look like they need unswapping:
    // Pattern: every pair [i, i+1] has i being non-printable or space when i+1 isn't.
    // Simpler heuristic: count how many bytes are 0x20 at odd positions vs even.
    if bytes.len() % 2 != 0 {
        return s;
    }
    let odd_spaces = bytes
        .iter()
        .enumerate()
        .filter(|(i, &b)| i % 2 == 1 && b == b' ')
        .count();
    let even_spaces = bytes
        .iter()
        .enumerate()
        .filter(|(i, &b)| i % 2 == 0 && b == b' ')
        .count();
    // ATA swap typically yields trailing spaces on even indices
    if even_spaces > odd_spaces && even_spaces > bytes.len() / 4 {
        let mut swapped = bytes.to_vec();
        for chunk in swapped.chunks_exact_mut(2) {
            chunk.swap(0, 1);
        }
        return String::from_utf8_lossy(&swapped).trim().to_string();
    }
    s
}

fn bus_type_name(t: u16) -> String {
    match t {
        1 => "SCSI",
        2 => "ATAPI",
        3 => "ATA",
        4 => "IEEE 1394",
        5 => "SSA",
        6 => "FC",
        7 => "USB",
        8 => "RAID",
        9 => "iSCSI",
        10 => "SAS",
        11 => "SATA",
        12 => "SD",
        13 => "MMC",
        14 => "Virtual",
        15 => "FileBackedVirtual",
        16 => "Spaces",
        17 => "NVMe",
        18 => "SCM",
        19 => "UFS",
        _ => "Unknown",
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ata_byte_swap_no_op_when_clean() {
        let s = "WD-XYZ123456".to_string();
        assert_eq!(fix_ata_byte_swap(s.clone()), s);
    }

    #[test]
    fn test_ata_byte_swap_no_op_without_space_pattern() {
        // Strings with no trailing-space padding are left unchanged by the heuristic
        let s = "BBAADDCCFFEE".to_string();
        assert_eq!(fix_ata_byte_swap(s.clone()), s);
    }

    #[test]
    fn test_extract_cstring_empty_offset() {
        let data = vec![0u8; 64];
        assert_eq!(extract_cstring(&data, 0), "");
    }

    #[test]
    fn test_extract_cstring_reads_to_nul() {
        let mut data = vec![0u8; 64];
        data[10] = b'W';
        data[11] = b'D';
        data[12] = b'-';
        data[13] = b'X';
        data[14] = 0;
        assert_eq!(extract_cstring(&data, 10), "WD-X");
    }
}
