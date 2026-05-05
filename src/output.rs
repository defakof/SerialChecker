use crate::disk::DiskSerial;
use crate::network::NicInfo;
use crate::smbios::SmBiosInfo;

#[derive(Debug, Default, serde::Serialize)]
pub struct SecurityInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tpm_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secure_boot_enabled: Option<bool>,
}

#[derive(Debug, serde::Serialize)]
pub struct SerialReport {
    pub disks: Vec<DiskSerial>,
    pub smbios: SmBiosInfo,
    pub nics: Vec<NicInfo>,
    pub machine_guid: String,
    pub computer_name: String,
    pub security: SecurityInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub composite_hash: Option<String>,
}

/// FNV-1a 64-bit hash over the stable hardware identifiers string.
/// Non-cryptographic but deterministic and collision-resistant enough for fingerprinting.
pub fn sha256_hex(data: &[u8]) -> String {
    const OFFSET: u64 = 0xcbf29ce484222325;
    const PRIME: u64 = 0x00000100000001B3;
    let mut hash = OFFSET;
    for &byte in data {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(PRIME);
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_deterministic() {
        assert_eq!(sha256_hex(b"hello"), sha256_hex(b"hello"));
    }

    #[test]
    fn hash_differs_for_different_inputs() {
        assert_ne!(sha256_hex(b"disk:ABC123"), sha256_hex(b"disk:XYZ999"));
    }

    #[test]
    fn hash_is_16_hex_chars() {
        assert_eq!(sha256_hex(b"test").len(), 16);
    }
}
