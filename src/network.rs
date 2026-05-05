use std::alloc::{alloc, dealloc, Layout};
use std::ffi::c_void;
use windows_sys::Win32::Foundation::NO_ERROR;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetAdaptersAddresses, GetIfTable2, GAA_FLAG_SKIP_ANYCAST,
    GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GAA_FLAG_SKIP_UNICAST,
    IP_ADAPTER_ADDRESSES_LH, MIB_IF_TABLE2,
};

use crate::error::{Error, Result};

#[derive(Debug, serde::Serialize)]
pub struct NicInfo {
    pub description: String,
    pub mac_address: String,
    pub if_type: u32,
}

const AF_UNSPEC: u32 = 0;
const GAA_FLAGS: u32 = GAA_FLAG_SKIP_UNICAST
    | GAA_FLAG_SKIP_ANYCAST
    | GAA_FLAG_SKIP_MULTICAST
    | GAA_FLAG_SKIP_DNS_SERVER;

// Loopback has no useful hardware identity for this report.
const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
const FILTER_LAYER_SUFFIXES: &[&str] = &[
    "-WFP Native MAC Layer LightWeight Filter-0000",
    "-Native WiFi Filter Driver-0000",
    "-QoS Packet Scheduler-0000",
    "-WFP 802.3 MAC Layer LightWeight Filter-0000",
];

pub fn get_network_adapters() -> Result<Vec<NicInfo>> {
    get_network_adapters_from_if_table().or_else(|_| get_network_adapters_from_addresses())
}

fn get_network_adapters_from_if_table() -> Result<Vec<NicInfo>> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    let ret = unsafe { GetIfTable2(&mut table) };

    if ret != NO_ERROR {
        return Err(Error::Os(ret));
    }

    if table.is_null() {
        return Ok(Vec::new());
    }

    let result = collect_if_table(table);
    unsafe {
        FreeMibTable(table as *const c_void);
    }
    result
}

fn collect_if_table(table: *const MIB_IF_TABLE2) -> Result<Vec<NicInfo>> {
    let table = unsafe { &*table };
    let rows =
        unsafe { std::slice::from_raw_parts(table.Table.as_ptr(), table.NumEntries as usize) };
    let mut results = Vec::new();

    for row in rows {
        let mac_len = row
            .PhysicalAddressLength
            .min(row.PhysicalAddress.len() as u32) as usize;
        if !include_interface(row.Type, mac_len) {
            continue;
        }

        let mut description = wide_array_to_string(&row.Description);
        if description.is_empty() {
            description = wide_array_to_string(&row.Alias);
        }

        results.push(NicInfo {
            description,
            mac_address: format_mac(&row.PhysicalAddress[..mac_len]),
            if_type: row.Type,
        });
    }

    Ok(dedupe_and_sort_adapters(results))
}

fn get_network_adapters_from_addresses() -> Result<Vec<NicInfo>> {
    let mut buf_size: u32 = 16384;

    for _ in 0..3 {
        let layout = Layout::from_size_align(buf_size as usize, 8).unwrap();
        let ptr = unsafe { alloc(layout) as *mut IP_ADAPTER_ADDRESSES_LH };
        let ret = unsafe {
            GetAdaptersAddresses(AF_UNSPEC, GAA_FLAGS, std::ptr::null(), ptr, &mut buf_size)
        };

        if ret == NO_ERROR {
            let result = collect_adapters(ptr);
            unsafe { dealloc(ptr as *mut u8, layout) };
            return result;
        }

        unsafe { dealloc(ptr as *mut u8, layout) };

        const ERROR_BUFFER_OVERFLOW: u32 = 111;
        if ret != ERROR_BUFFER_OVERFLOW {
            return Err(Error::Os(ret));
        }
        // buf_size was updated by the call; retry with larger buffer
    }

    Err(Error::NoDevices)
}

fn collect_adapters(head: *const IP_ADAPTER_ADDRESSES_LH) -> Result<Vec<NicInfo>> {
    let mut results = Vec::new();
    let mut p = head;

    while !p.is_null() {
        let adapter = unsafe { &*p };

        let if_type = adapter.IfType;

        let mac_len = (adapter.PhysicalAddressLength as usize).min(adapter.PhysicalAddress.len());
        if include_interface(if_type, mac_len) {
            let desc = if !adapter.Description.is_null() {
                wide_ptr_to_string(adapter.Description)
            } else {
                String::new()
            };

            results.push(NicInfo {
                description: desc,
                mac_address: format_mac(&adapter.PhysicalAddress[..mac_len]),
                if_type,
            });
        }

        p = adapter.Next;
    }

    Ok(dedupe_and_sort_adapters(results))
}

fn include_interface(if_type: u32, physical_address_len: usize) -> bool {
    physical_address_len > 0 && if_type != IF_TYPE_SOFTWARE_LOOPBACK
}

fn format_mac(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

fn dedupe_and_sort_adapters(adapters: Vec<NicInfo>) -> Vec<NicInfo> {
    let mut results: Vec<NicInfo> = Vec::new();

    for mut adapter in adapters {
        adapter.description = canonical_adapter_description(&adapter.description);

        let duplicate = results.iter().any(|existing| {
            existing
                .mac_address
                .eq_ignore_ascii_case(&adapter.mac_address)
                && existing.if_type == adapter.if_type
                && existing
                    .description
                    .eq_ignore_ascii_case(&adapter.description)
        });

        if !duplicate {
            results.push(adapter);
        }
    }

    results.sort_by(|a, b| {
        a.mac_address
            .cmp(&b.mac_address)
            .then(a.if_type.cmp(&b.if_type))
            .then(a.description.cmp(&b.description))
    });
    results
}

fn canonical_adapter_description(description: &str) -> String {
    let mut canonical = description.trim().to_string();

    loop {
        let original_len = canonical.len();
        for suffix in FILTER_LAYER_SUFFIXES {
            if canonical.ends_with(suffix) {
                canonical.truncate(canonical.len() - suffix.len());
                canonical = canonical.trim().to_string();
            }
        }

        if canonical.len() == original_len {
            return canonical;
        }
    }
}

fn wide_ptr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        String::from_utf16_lossy(slice)
    }
}

fn wide_array_to_string(value: &[u16]) -> String {
    let len = value.iter().position(|&c| c == 0).unwrap_or(value.len());
    String::from_utf16_lossy(&value[..len]).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_mac_uses_uppercase_colon_pairs() {
        assert_eq!(
            format_mac(&[0x00, 0xE0, 0x4C, 0x7B, 0x4F, 0xFC]),
            "00:E0:4C:7B:4F:FC"
        );
    }

    #[test]
    fn wide_array_to_string_stops_at_first_nul() {
        let value = [
            'W' as u16, 'A' as u16, 'N' as u16, 0, 'X' as u16, 'X' as u16,
        ];

        assert_eq!(wide_array_to_string(&value), "WAN");
    }

    #[test]
    fn include_interface_accepts_tunnel_interfaces_with_mac() {
        const IF_TYPE_TUNNEL: u32 = 131;

        assert!(include_interface(IF_TYPE_TUNNEL, 6));
    }

    #[test]
    fn include_interface_rejects_loopback_even_with_mac() {
        assert!(!include_interface(IF_TYPE_SOFTWARE_LOOPBACK, 6));
    }

    #[test]
    fn include_interface_rejects_empty_mac() {
        assert!(!include_interface(6, 0));
    }

    #[test]
    fn canonical_adapter_description_strips_filter_layers() {
        assert_eq!(
            canonical_adapter_description(
                "Realtek PCIe GbE Family Controller-QoS Packet Scheduler-0000"
            ),
            "Realtek PCIe GbE Family Controller"
        );
    }

    #[test]
    fn dedupe_and_sort_adapters_collapses_filter_layer_duplicates() {
        let adapters = vec![
            NicInfo {
                description: "Realtek PCIe GbE Family Controller-QoS Packet Scheduler-0000"
                    .to_string(),
                mac_address: "00:E0:4C:7B:4F:FC".to_string(),
                if_type: 6,
            },
            NicInfo {
                description: "Realtek PCIe GbE Family Controller".to_string(),
                mac_address: "00:E0:4C:7B:4F:FC".to_string(),
                if_type: 6,
            },
        ];

        let result = dedupe_and_sort_adapters(adapters);

        assert_eq!(result.len(), 1);
        assert_eq!(result[0].description, "Realtek PCIe GbE Family Controller");
        assert_eq!(result[0].mac_address, "00:E0:4C:7B:4F:FC");
    }
}
