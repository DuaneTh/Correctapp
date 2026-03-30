use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct MonitorInfo {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
    pub device: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DisplayInfo {
    pub mode: String,
    pub monitor_count: u32,
    pub monitors: Vec<MonitorInfo>,
    pub raw_topology: Option<u32>,
}

#[cfg(windows)]
pub fn detect_display_mode() -> DisplayInfo {
    use windows::Win32::Devices::Display::{
        GetDisplayConfigBufferSizes, QueryDisplayConfig, QDC_DATABASE_CURRENT,
        DISPLAYCONFIG_TOPOLOGY_ID,
    };
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HMONITOR, MONITORINFOEXW,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics;
    use windows::Win32::UI::WindowsAndMessaging::SM_CMONITORS;

    let mut result = DisplayInfo {
        mode: "unknown".to_string(),
        monitor_count: 0,
        monitors: Vec::new(),
        raw_topology: None,
    };

    // 1. Topology via CCD API
    let topo_names: [(i32, &str); 4] = [
        (0x00000001, "single"),        // DISPLAYCONFIG_TOPOLOGY_INTERNAL
        (0x00000002, "mirror"),        // DISPLAYCONFIG_TOPOLOGY_CLONE
        (0x00000004, "extended"),      // DISPLAYCONFIG_TOPOLOGY_EXTEND
        (0x00000008, "external_only"), // DISPLAYCONFIG_TOPOLOGY_EXTERNAL
    ];

    unsafe {
        let mut num_paths: u32 = 0;
        let mut num_modes: u32 = 0;

        let ret = GetDisplayConfigBufferSizes(
            QDC_DATABASE_CURRENT,
            &mut num_paths,
            &mut num_modes,
        );
        if ret.is_ok() {
            let mut topology_id = DISPLAYCONFIG_TOPOLOGY_ID::default();
            // With QDC_DATABASE_CURRENT, pathArray and modeInfoArray can be null ptrs.
            let ret2 = QueryDisplayConfig(
                QDC_DATABASE_CURRENT,
                &mut num_paths,
                std::ptr::null_mut(),
                &mut num_modes,
                std::ptr::null_mut(),
                Some(&mut topology_id),
            );
            if ret2.is_ok() {
                let tid = topology_id.0;
                result.raw_topology = Some(tid as u32);
                for &(val, name) in &topo_names {
                    if tid == val {
                        result.mode = name.to_string();
                        break;
                    }
                }
            }
        }

        // 2. Monitor count
        result.monitor_count = GetSystemMetrics(SM_CMONITORS) as u32;

        // 3. Enumerate monitors for geometry
        let monitors_ptr: *mut Vec<MonitorInfo> = &mut result.monitors as *mut Vec<MonitorInfo>;

        unsafe extern "system" fn enum_callback(
            hmon: HMONITOR,
            _hdc: windows::Win32::Graphics::Gdi::HDC,
            _lprect: *mut windows::Win32::Foundation::RECT,
            lparam: windows::Win32::Foundation::LPARAM,
        ) -> windows::Win32::Foundation::BOOL {
            let monitors = &mut *(lparam.0 as *mut Vec<MonitorInfo>);
            let mut mi = MONITORINFOEXW::default();
            mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(hmon, &mut mi as *mut MONITORINFOEXW as *mut _).as_bool()
            {
                let rc = mi.monitorInfo.rcMonitor;
                let device_name: String = mi
                    .szDevice
                    .iter()
                    .take_while(|&&c| c != 0)
                    .map(|&c| char::from(c as u8))
                    .collect();
                monitors.push(MonitorInfo {
                    left: rc.left,
                    top: rc.top,
                    width: rc.right - rc.left,
                    height: rc.bottom - rc.top,
                    primary: (mi.monitorInfo.dwFlags & 0x00000001) != 0,
                    device: device_name,
                });
            }
            windows::Win32::Foundation::BOOL(1) // continue
        }

        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_callback),
            windows::Win32::Foundation::LPARAM(monitors_ptr as isize),
        );

        if result.monitor_count == 0 {
            result.monitor_count = result.monitors.len() as u32;
        }

        // 4. Fallback if CCD failed
        if result.mode == "unknown" && result.monitor_count > 0 {
            result.mode = if result.monitor_count <= 1 {
                "single"
            } else {
                "extended"
            }
            .to_string();
        }
    }

    result
}

/// Force display topology to clone/mirror mode.
/// Tries SetDisplayConfig via raw FFI (multiple flag combos), then falls back
/// to DisplaySwitch.exe /clone (same as Win+P → Duplicate).
#[cfg(windows)]
pub fn force_mirror_mode() -> Result<(), String> {
    #[link(name = "user32")]
    extern "system" {
        fn SetDisplayConfig(
            numPathArrayElements: u32,
            pathArray: *const u8,
            numModeInfoArrayElements: u32,
            modeInfoArray: *const u8,
            flags: u32,
        ) -> i32;
    }

    const SDC_APPLY: u32 = 0x00000080;
    const SDC_TOPOLOGY_CLONE: u32 = 0x00000002;
    const SDC_ALLOW_CHANGES: u32 = 0x00000400;

    // Attempt 1: minimal flags
    let flags1 = SDC_TOPOLOGY_CLONE | SDC_APPLY;
    let ret = unsafe {
        SetDisplayConfig(0, std::ptr::null(), 0, std::ptr::null(), flags1)
    };
    eprintln!("[force_mirror] SetDisplayConfig(0x{:08X}) = {}", flags1, ret);
    if ret == 0 {
        return Ok(());
    }

    // Attempt 2: allow resolution/refresh changes
    let flags2 = SDC_TOPOLOGY_CLONE | SDC_APPLY | SDC_ALLOW_CHANGES;
    let ret = unsafe {
        SetDisplayConfig(0, std::ptr::null(), 0, std::ptr::null(), flags2)
    };
    eprintln!("[force_mirror] SetDisplayConfig(0x{:08X}) = {}", flags2, ret);
    if ret == 0 {
        return Ok(());
    }

    // Attempt 3: fallback to DisplaySwitch.exe /clone (Win+P equivalent)
    eprintln!("[force_mirror] Falling back to DisplaySwitch.exe /clone");
    match std::process::Command::new("DisplaySwitch.exe")
        .arg("/clone")
        .status()
    {
        Ok(s) if s.success() => {
            eprintln!("[force_mirror] DisplaySwitch.exe OK");
            Ok(())
        }
        Ok(s) => Err(format!("All methods failed. DisplaySwitch.exe exited: {}", s)),
        Err(e) => Err(format!("All methods failed. DisplaySwitch.exe: {}", e)),
    }
}

#[cfg(not(windows))]
pub fn force_mirror_mode() -> Result<(), String> {
    Err("Not supported on this platform".to_string())
}

#[cfg(not(windows))]
pub fn detect_display_mode() -> DisplayInfo {
    DisplayInfo {
        mode: "unknown".to_string(),
        monitor_count: 0,
        monitors: Vec::new(),
        raw_topology: None,
    }
}
