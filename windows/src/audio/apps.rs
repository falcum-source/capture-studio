//! An audio choice is an executable, independent of any captured HWND.
//! Include minimized windows and background apps with playback sessions.
use capture_studio::sound::routing::{app_name, Application, ProcessTree};
use std::collections::{BTreeMap, BTreeSet};
use windows::{
    core::{Interface, Result, PWSTR},
    Win32::{
        Foundation::*,
        Media::Audio::*,
        System::{Com::*, Diagnostics::ToolHelp::*, Threading::*},
        UI::WindowsAndMessaging::*,
    },
};

pub(super) fn image(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(handle);
        result.ok()?;
        String::from_utf16(&path[..len as usize]).ok()
    }
}

unsafe fn sessions(pids: &mut BTreeSet<u32>) -> Result<()> {
    let devices: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
    let outputs = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
    for i in 0..outputs.GetCount()? {
        let Ok(device) = outputs.Item(i) else {
            continue;
        };
        let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
            continue;
        };
        let Ok(list) = manager.GetSessionEnumerator() else {
            continue;
        };
        for j in 0..list.GetCount().unwrap_or(0) {
            if let Ok(pid) = list
                .GetSession(j)
                .and_then(|s| s.cast::<IAudioSessionControl2>())
                .and_then(|s| s.GetProcessId())
            {
                pids.insert(pid);
            }
        }
    }
    Ok(())
}

pub fn choices() -> Vec<String> {
    unsafe extern "system" fn window(w: HWND, data: LPARAM) -> BOOL {
        if IsWindowVisible(w).as_bool() && GetWindowTextLengthW(w) > 0 && w != GetShellWindow() {
            let mut pid = 0;
            GetWindowThreadProcessId(w, Some(&mut pid));
            (*(data.0 as *mut BTreeSet<u32>)).insert(pid);
        }
        TRUE
    }
    let mut pids = BTreeSet::new();
    unsafe {
        let _ = EnumWindows(Some(window), LPARAM(std::ptr::addr_of_mut!(pids) as isize));
        let _ = sessions(&mut pids);
    }
    let mut apps = BTreeMap::new();
    for pid in pids {
        if pid != 0 && pid != std::process::id() {
            if let Some(path) = image(pid) {
                apps.insert((app_name(&path).to_lowercase(), path.to_lowercase()), path);
            }
        }
    }
    apps.into_values().collect()
}

// Resolve saved apps even if their windows are now hidden. Skip inaccessible
// processes instead of substituting a similar name or the desktop endpoint.
pub(super) fn resolve(apps: &[Application]) -> Vec<(usize, u32)> {
    let mut tree = ProcessTree::default();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return vec![];
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more.is_ok() {
            let pid = entry.th32ProcessID;
            let name = String::from_utf16_lossy(
                &entry.szExeFile[..entry
                    .szExeFile
                    .iter()
                    .position(|&v| v == 0)
                    .unwrap_or(entry.szExeFile.len())],
            );
            let index = if apps
                .iter()
                .any(|a| app_name(&a.path).eq_ignore_ascii_case(&name))
            {
                image(pid)
                    .and_then(|path| apps.iter().position(|a| a.path.eq_ignore_ascii_case(&path)))
            } else {
                None
            };
            tree.insert(pid, entry.th32ParentProcessID, index);
            more = Process32NextW(snapshot, &mut entry);
        }
        let _ = CloseHandle(snapshot);
    }
    tree.roots(std::process::id())
}
