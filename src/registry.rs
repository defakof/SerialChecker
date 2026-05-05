use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
    KEY_WOW64_64KEY, REG_DWORD, REG_SZ,
};

use crate::error::{Error, Result};

pub fn get_secure_boot_enabled() -> Option<bool> {
    query_reg_dword(
        r"SYSTEM\CurrentControlSet\Control\SecureBoot\State",
        "UEFISecureBootEnabled",
    )
    .ok()
    .map(|v| v != 0)
}

pub fn get_machine_guid() -> Result<String> {
    query_reg_sz(r"SOFTWARE\Microsoft\Cryptography", "MachineGuid")
}

pub fn get_computer_name() -> String {
    use windows_sys::Win32::System::SystemInformation::{
        ComputerNameDnsHostname, GetComputerNameExW,
    };
    let mut buf = vec![0u16; 256];
    let mut len = buf.len() as u32;
    let ok = unsafe { GetComputerNameExW(ComputerNameDnsHostname, buf.as_mut_ptr(), &mut len) };
    if ok != 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        String::new()
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn query_reg_dword(subkey: &str, value_name: &str) -> Result<u32> {
    let subkey_w = to_wide_null(subkey);
    let value_w = to_wide_null(value_name);
    let mut hkey: HKEY = std::ptr::null_mut();

    let ret = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey_w.as_ptr(),
            0,
            KEY_READ | KEY_WOW64_64KEY,
            &mut hkey,
        )
    };

    if ret != ERROR_SUCCESS {
        return Err(Error::Os(ret));
    }

    let mut data_type: u32 = 0;
    let mut data: u32 = 0;
    let mut data_size: u32 = std::mem::size_of::<u32>() as u32;

    let ret = unsafe {
        RegQueryValueExW(
            hkey,
            value_w.as_ptr(),
            std::ptr::null_mut(),
            &mut data_type,
            &mut data as *mut u32 as *mut u8,
            &mut data_size,
        )
    };

    unsafe { RegCloseKey(hkey) };

    if ret != ERROR_SUCCESS {
        return Err(Error::Os(ret));
    }

    if data_type != REG_DWORD {
        return Err(Error::NulInString);
    }

    Ok(data)
}

fn query_reg_sz(subkey: &str, value_name: &str) -> Result<String> {
    let subkey_w = to_wide_null(subkey);
    let value_w = to_wide_null(value_name);
    let mut hkey: HKEY = std::ptr::null_mut();

    let ret = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey_w.as_ptr(),
            0,
            KEY_READ | KEY_WOW64_64KEY,
            &mut hkey,
        )
    };

    if ret != ERROR_SUCCESS {
        return Err(Error::Os(ret));
    }

    let mut data_type: u32 = 0;
    let mut data_size: u32 = 0;

    // First call: get size
    unsafe {
        RegQueryValueExW(
            hkey,
            value_w.as_ptr(),
            std::ptr::null_mut(),
            &mut data_type,
            std::ptr::null_mut(),
            &mut data_size,
        )
    };

    let word_count = (data_size as usize + 1) / 2 + 1;
    let mut buf = vec![0u16; word_count];

    let ret = unsafe {
        RegQueryValueExW(
            hkey,
            value_w.as_ptr(),
            std::ptr::null_mut(),
            &mut data_type,
            buf.as_mut_ptr() as *mut u8,
            &mut data_size,
        )
    };

    unsafe { RegCloseKey(hkey) };

    if ret != ERROR_SUCCESS {
        return Err(Error::Os(ret));
    }

    if data_type != REG_SZ {
        return Err(Error::NulInString);
    }

    // data_size is in bytes; convert to u16 count, stripping trailing NUL
    let char_count = (data_size as usize / 2).saturating_sub(1);
    let s = String::from_utf16_lossy(&buf[..char_count]);
    Ok(s.trim().to_string())
}
