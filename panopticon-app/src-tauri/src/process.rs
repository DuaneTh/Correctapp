use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct ForbiddenProcess {
    pub name: String,
    pub category: String,
    pub pid: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessScanResult {
    pub forbidden_processes: Vec<ForbiddenProcess>,
    pub vm_detected: bool,
    pub vm_type: Option<String>,
    pub rdp_session: bool,
}

struct ForbiddenEntry {
    name: &'static str,
    category: &'static str,
}

const FORBIDDEN_PROCESSES: &[ForbiddenEntry] = &[
    // Screen recorders
    ForbiddenEntry { name: "obs64.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "obs32.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "obs.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "bdcam.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "bdcam64.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "bandicam.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "camtasia.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "camrecorder.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "camplay.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "xsplit.core.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "xsplitbroadcaster.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "xsplitgamecaster.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "action.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "fraps.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "medal.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "screenpal.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "screencastomatic.exe", category: "screen_recorder" },
    ForbiddenEntry { name: "flashbackrecorder.exe", category: "screen_recorder" },
    // Screen capture tools
    ForbiddenEntry { name: "sharex.exe", category: "screen_capture" },
    ForbiddenEntry { name: "snippingtool.exe", category: "screen_capture" },
    ForbiddenEntry { name: "screenclippinghost.exe", category: "screen_capture" },
    ForbiddenEntry { name: "greenshot.exe", category: "screen_capture" },
    ForbiddenEntry { name: "lightshot.exe", category: "screen_capture" },
    ForbiddenEntry { name: "lightscreen.exe", category: "screen_capture" },
    ForbiddenEntry { name: "snagit32.exe", category: "screen_capture" },
    ForbiddenEntry { name: "snagit64.exe", category: "screen_capture" },
    ForbiddenEntry { name: "picpick.exe", category: "screen_capture" },
    // Remote desktop
    ForbiddenEntry { name: "teamviewer.exe", category: "remote_desktop" },
    ForbiddenEntry { name: "teamviewer_service.exe", category: "remote_desktop" },
    ForbiddenEntry { name: "anydesk.exe", category: "remote_desktop" },
    ForbiddenEntry { name: "rustdesk.exe", category: "remote_desktop" },
    ForbiddenEntry { name: "remoting_host.exe", category: "remote_desktop" },
    ForbiddenEntry { name: "logmein.exe", category: "remote_desktop" },
    ForbiddenEntry { name: "supremo.exe", category: "remote_desktop" },
    ForbiddenEntry { name: "supremoservice.exe", category: "remote_desktop" },
    ForbiddenEntry { name: "mstsc.exe", category: "remote_desktop" },
    ForbiddenEntry { name: "msra.exe", category: "remote_desktop" },
    // VM guest tools
    ForbiddenEntry { name: "vboxtray.exe", category: "vm_tools" },
    ForbiddenEntry { name: "vboxservice.exe", category: "vm_tools" },
    ForbiddenEntry { name: "vmtoolsd.exe", category: "vm_tools" },
    ForbiddenEntry { name: "vmwaretray.exe", category: "vm_tools" },
    ForbiddenEntry { name: "vmwareuser.exe", category: "vm_tools" },
    ForbiddenEntry { name: "qemu-ga.exe", category: "vm_tools" },
    ForbiddenEntry { name: "xe-daemon.exe", category: "vm_tools" },
];

#[cfg(windows)]
pub fn scan_processes() -> ProcessScanResult {
    let forbidden = scan_forbidden_processes();
    let rdp = detect_rdp_session();
    let (vm_detected, vm_type) = detect_vm();

    ProcessScanResult {
        forbidden_processes: forbidden,
        vm_detected,
        vm_type,
        rdp_session: rdp,
    }
}

/// Scan for forbidden processes and terminate them. Returns the count killed.
#[cfg(windows)]
pub fn kill_forbidden_processes() -> u32 {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

    let found = scan_forbidden_processes();
    let mut killed = 0u32;

    for proc in &found {
        unsafe {
            if let Ok(handle) = OpenProcess(PROCESS_TERMINATE, false, proc.pid) {
                if TerminateProcess(handle, 1).is_ok() {
                    killed += 1;
                }
                let _ = CloseHandle(handle);
            }
        }
    }

    killed
}

#[cfg(windows)]
fn scan_forbidden_processes() -> Vec<ForbiddenProcess> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW,
        PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };

    let mut found = Vec::new();

    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    let snapshot = match snapshot {
        Ok(h) => h,
        Err(_) => return found,
    };

    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    let ok = unsafe { Process32FirstW(snapshot, &mut entry) };
    if ok.is_err() {
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(snapshot) };
        return found;
    }

    loop {
        let exe_name: String = entry
            .szExeFile
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| char::from(c as u8))
            .collect();
        let exe_lower = exe_name.to_lowercase();

        for fe in FORBIDDEN_PROCESSES {
            if exe_lower == fe.name {
                found.push(ForbiddenProcess {
                    name: exe_name.clone(),
                    category: fe.category.to_string(),
                    pid: entry.th32ProcessID,
                });
                break;
            }
        }

        if unsafe { Process32NextW(snapshot, &mut entry) }.is_err() {
            break;
        }
    }

    let _ = unsafe { windows::Win32::Foundation::CloseHandle(snapshot) };
    found
}

#[cfg(windows)]
fn detect_rdp_session() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics;

    // SM_REMOTESESSION = 0x1000
    let val = unsafe { GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX(0x1000)) };
    val != 0
}

#[cfg(windows)]
fn detect_vm() -> (bool, Option<String>) {
    // Check registry first, then CPUID
    if let Some(vm) = detect_vm_registry() {
        return (true, Some(vm));
    }
    if let Some(vm) = detect_vm_cpuid() {
        return (true, Some(vm));
    }
    (false, None)
}

#[cfg(windows)]
fn detect_vm_registry() -> Option<String> {
    use windows::Win32::System::Registry::{
        RegOpenKeyExW, RegCloseKey, HKEY_LOCAL_MACHINE, KEY_READ,
    };
    use windows::core::PCWSTR;

    let checks: &[(&[u16], &str)] = &[
        // VirtualBox ACPI
        (&to_wide("HARDWARE\\ACPI\\DSDT\\VBOX__\0"), "VirtualBox"),
        // VirtualBox Guest Additions
        (&to_wide("SOFTWARE\\Oracle\\VirtualBox Guest Additions\0"), "VirtualBox"),
        // VMware Tools
        (&to_wide("SOFTWARE\\VMware, Inc.\\VMware Tools\0"), "VMware"),
        // Hyper-V Guest Parameters
        (&to_wide("SOFTWARE\\Microsoft\\Virtual Machine\\Guest\\Parameters\0"), "Hyper-V"),
    ];

    for (path, vm_name) in checks {
        let mut hkey = windows::Win32::System::Registry::HKEY::default();
        let result = unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(path.as_ptr()),
                0,
                KEY_READ,
                &mut hkey,
            )
        };
        if result.is_ok() {
            let _ = unsafe { RegCloseKey(hkey) };
            return Some(vm_name.to_string());
        }
    }
    None
}

/// Convert a &str (with null terminator) to Vec<u16> for wide string.
/// Caller must include \0 in the input string.
#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

#[cfg(windows)]
fn detect_vm_cpuid() -> Option<String> {
    // CPUID-based VM detection only works on x86/x86_64
    #[cfg(target_arch = "x86_64")]
    {
        detect_vm_cpuid_x86()
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        // On ARM64 (even under emulation), skip CPUID detection
        // to avoid false positives from Hyper-V/WSL2
        None
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn detect_vm_cpuid_x86() -> Option<String> {
    use std::arch::x86_64::__cpuid;

    // Check hypervisor present bit (CPUID leaf 1, ECX bit 31)
    let result = __cpuid(1);
    if result.ecx & (1 << 31) == 0 {
        return None; // No hypervisor
    }

    // Get hypervisor vendor string (leaf 0x40000000, EBX+ECX+EDX = 12-char string)
    let hv = __cpuid(0x40000000);
    let vendor_bytes: [u8; 12] = {
        let mut buf = [0u8; 12];
        buf[0..4].copy_from_slice(&hv.ebx.to_le_bytes());
        buf[4..8].copy_from_slice(&hv.ecx.to_le_bytes());
        buf[8..12].copy_from_slice(&hv.edx.to_le_bytes());
        buf
    };
    let vendor = String::from_utf8_lossy(&vendor_bytes);

    if vendor.contains("VMwareVMware") {
        return Some("VMware".to_string());
    }
    if vendor.contains("VBoxVBoxVBox") {
        return Some("VirtualBox".to_string());
    }
    if vendor.contains("KVMKVMKVM") {
        return Some("KVM".to_string());
    }
    if vendor.contains("XenVMMXenVMM") {
        return Some("Xen".to_string());
    }
    // "Microsoft Hv" — only flag if registry also confirmed Hyper-V
    // (bare metal Windows with WSL2/Hyper-V enabled also shows this)
    // Registry check already ran first, so if we're here, registry didn't match.
    // Don't flag Microsoft Hv alone as a VM.

    None
}

// ---- Non-Windows stubs ----

#[cfg(not(windows))]
pub fn scan_processes() -> ProcessScanResult {
    ProcessScanResult {
        forbidden_processes: Vec::new(),
        vm_detected: false,
        vm_type: None,
        rdp_session: false,
    }
}

#[cfg(not(windows))]
pub fn kill_forbidden_processes() -> u32 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_does_not_panic() {
        let result = scan_processes();
        // Just ensure it returns without panicking
        let _ = result.forbidden_processes.len();
    }

    #[test]
    fn forbidden_list_all_lowercase() {
        for entry in FORBIDDEN_PROCESSES {
            assert_eq!(
                entry.name,
                entry.name.to_lowercase(),
                "Process name '{}' must be lowercase",
                entry.name
            );
        }
    }

    #[test]
    fn forbidden_list_no_duplicates() {
        let mut names: Vec<&str> = FORBIDDEN_PROCESSES.iter().map(|e| e.name).collect();
        names.sort();
        for window in names.windows(2) {
            assert_ne!(
                window[0], window[1],
                "Duplicate forbidden process: '{}'",
                window[0]
            );
        }
    }

    #[test]
    fn result_serializes_to_json() {
        let result = ProcessScanResult {
            forbidden_processes: vec![ForbiddenProcess {
                name: "obs64.exe".to_string(),
                category: "screen_recorder".to_string(),
                pid: 1234,
            }],
            vm_detected: false,
            vm_type: None,
            rdp_session: false,
        };
        let json = serde_json::to_string(&result).unwrap();
        assert!(json.contains("obs64.exe"));
    }
}
