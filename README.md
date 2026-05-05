<p align="center">
  <img src="assets/banner.svg" alt="serial-checker" width="800"/>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-Windows-0078D4?logo=windows&logoColor=white&style=flat-square" alt="Platform: Windows"/>
  <img src="https://img.shields.io/badge/language-Rust-CE422B?logo=rust&logoColor=white&style=flat-square" alt="Language: Rust"/>
  <img src="https://img.shields.io/badge/runtime_deps-0-3fb950?style=flat-square" alt="Runtime deps: 0"/>
</p>

<br/>

Collects hardware identifiers from a Windows machine using direct Win32 APIs and raw SMBIOS byte parsing. On first run it saves a snapshot to `serial-checker-data.json`. Subsequent runs diff the current state against the snapshot and highlight anything that changed.

## Collected identifiers

| Field | Source |
|---|---|
| `disks[].serial` | `DeviceIoControl` + WMI fallback |
| `disks[].bus_type` | `DeviceIoControl` |
| `smbios.system_uuid` | SMBIOS raw bytes / WMI `Win32_ComputerSystemProduct` |
| `smbios.baseboard_serial` | SMBIOS raw bytes / WMI `Win32_BaseBoard` |
| `smbios.bios_serial` | SMBIOS raw bytes / WMI `Win32_BIOS` |
| `smbios.cpu_serial` | SMBIOS Type 4 offset 32 / WMI `Win32_Processor` |
| `nics[].mac_address` | IP Helper `GetAdaptersInfo` |
| `nics[].description` | IP Helper `GetAdaptersInfo` |
| `machine_guid` | `HKLM\SOFTWARE\Microsoft\Cryptography` |
| `computer_name` | Registry |
| `security.tpm_enabled` | WMI `Win32_Tpm` |
| `security.secure_boot_enabled` | `HKLM\SYSTEM\CurrentControlSet\Control\SecureBoot\State` |
| `composite_hash` | FNV-1a 64-bit over disk serials + UUID + baseboard serial + MachineGuid |

## Usage

```
serial-checker.exe [FLAGS]

FLAGS:
    --json        Print full report as JSON and exit
    --hash        Print only the composite hash (16 hex chars) and exit
    --validate    Compare native API results against wmic.exe output
    --wmi         Prefer WMI queries over direct Win32 API calls
```

## Output

**Default (human-readable):**

```
  disks[0].bus_type:              NVMe
  disks[0].serial:                S3EVNX0M716390B
  machine_guid:                   {a1b2c3d4-e5f6-7890-abcd-ef1234567890}
  nics[0].description:            Intel(R) Wi-Fi 6 AX200 160MHz
  nics[0].mac_address:            AA:BB:CC:DD:EE:FF
  nics[1].description:            Realtek PCIe GbE Family Controller
  nics[1].mac_address:            11:22:33:44:55:66
  smbios.baseboard_serial:        Default string
  smbios.bios_serial:             M80-12345
  smbios.cpu_serial:              BFEBFBFF000906A3
  smbios.system_uuid:             a1b2c3d4-0000-0000-0000-000000000001
  computer_name:                  DESKTOP-XYZ123
  security.secure_boot_enabled:   true
  security.tpm_enabled:           false
  composite_hash:                 a1b2c3d4e5f67890
```

OEM placeholder values (`Default string`, `To Be Filled By O.E.M.`) are highlighted in the terminal output — they indicate fields that don't uniquely identify the machine.

**JSON (`--json`, truncated):**

```json
{
  "disks": [
    {
      "index": 0,
      "path": "\\\\.\\PhysicalDrive0",
      "serial": "S3EVNX0M716390B",
      "vendor": "Samsung",
      "product": "MZALQ512HALU",
      "bus_type": "NVMe"
    }
  ],
  "smbios": {
    "system_uuid": "a1b2c3d4-0000-0000-0000-000000000001",
    "baseboard_serial": "Default string",
    "bios_serial": "M80-12345",
    "cpu_serial": "BFEBFBFF000906A3"
  },
  "nics": [
    { "description": "Intel(R) Wi-Fi 6 AX200 160MHz", "mac_address": "AA:BB:CC:DD:EE:FF" }
  ],
  "machine_guid": "{a1b2c3d4-e5f6-7890-abcd-ef1234567890}",
  "computer_name": "DESKTOP-XYZ123",
  "security": { "tpm_enabled": false, "secure_boot_enabled": true },
  "composite_hash": "a1b2c3d4e5f67890"
}
```

## Snapshot comparison

The first run writes `serial-checker-data.json` to the working directory. Every subsequent run loads it, diffs the current hardware state against the saved values, and prints:

- **Changed fields** — shown as `old → new`
- **Unchanged fields** — printed for reference
- Arrays (NICs, disks) are sorted before comparison so reordering doesn't register as a change

Delete `serial-checker-data.json` to reset the baseline.

## Validation mode

`--validate` runs `wmic.exe` queries and cross-checks each field against the native Win32 result:

```
--------------------------------------------------------------------------------
  VALIDATION RESULTS  (native API vs wmic.exe)
--------------------------------------------------------------------------------
FIELD                  RESULT     NATIVE                         WMIC
--------------------------------------------------------------------------------
disk_serial            PASS       S3EVNX0M716390B                S3EVNX0M716390B
baseboard_serial       PASS       Default string                 Default string
bios_serial            PASS       M80-12345                      M80-12345
system_uuid            PASS       A1B2C3D4-0000-...              A1B2C3D4-0000-...
cpu_serial             PASS       BFEBFBFF000906A3               BFEBFBFF000906A3
mac_address            PASS       AA:BB:CC:DD:EE:FF              AA:BB:CC:DD:EE:FF
--------------------------------------------------------------------------------
  OVERALL: ALL PASS — native API matches wmic.exe on all fields
--------------------------------------------------------------------------------
```

> `wmic.exe` is deprecated on Windows 11 and may not be available on all systems.

## Build

Requires the [Rust toolchain](https://rustup.rs) targeting `x86_64-pc-windows-msvc`.

```
cargo build --release
```

Output: `target/release/serial-checker.exe`
