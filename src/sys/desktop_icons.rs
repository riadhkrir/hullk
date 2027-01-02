//! Adjusts the desktop icon work area (`SysListView32` inside `Progman`/`WorkerW`) so desktop icons stay clear
//! of the top bar even when smart dodge (`bar_dodge`) or floating mode leaves the OS work area at `top = 0`.
//!
//! Uses `LVM_SETWORKAREAS` cross-process only when the requested margin actually changes, and restores the
//! default desktop work area on quit or when disabled.

use std::sync::Mutex;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_VM_OPERATION, PROCESS_VM_WRITE};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GetWindowThreadProcessId, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
};
use windows::core::{BOOL, w};

const LVM_SETWORKAREAS: u32 = 0x1041;

static LAST: Mutex<Option<Vec<(i32, i32, i32, i32)>>> = Mutex::new(None);

/// Finds Explorer's desktop `SysListView32` (`FolderView`) window.
fn find_listview() -> Option<HWND> {
    unsafe {
        if let Ok(progman) = FindWindowW(w!("Progman"), None) {
            if let Ok(def) = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None) {
                if let Ok(lv) = FindWindowExW(Some(def), None, w!("SysListView32"), None) {
                    return Some(lv);
                }
            }
        }
        let mut found = HWND::default();
        unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
            if let Ok(def) = unsafe { FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None) } {
                if let Ok(lv) = unsafe { FindWindowExW(Some(def), None, w!("SysListView32"), None) } {
                    unsafe {
                        *(out.0 as *mut HWND) = lv;
                    }
                    return BOOL(0);
                }
            }
            BOOL(1)
        }
        let _ = EnumWindows(Some(each), LPARAM(&mut found as *mut _ as isize));
        (!found.0.is_null()).then_some(found)
    }
}

/// Applies `areas` (screen-coordinate rectangles, one per monitor that should hold icons) to the desktop
/// `SysListView32`, or clears custom work areas when `areas` is empty. Safe no-op if nothing changed.
pub fn apply(areas: &[RECT]) {
    let key: Vec<(i32, i32, i32, i32)> = areas.iter().map(|r| (r.left, r.top, r.right, r.bottom)).collect();
    if let Ok(last) = LAST.lock() {
        if last.as_ref() == Some(&key) {
            return;
        }
    }
    let Some(lv) = find_listview() else { return };
    if areas.is_empty() {
        let mut out = 0usize;
        unsafe {
            let _ = SendMessageTimeoutW(lv, LVM_SETWORKAREAS, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 500, Some(&mut out));
        }
        if let Ok(mut last) = LAST.lock() {
            *last = Some(key);
        }
        return;
    }
    // Convert screen rects into SysListView32 client coordinates.
    let client: Vec<RECT> = areas
        .iter()
        .map(|r| {
            let mut tl = POINT { x: r.left, y: r.top };
            let mut br = POINT { x: r.right, y: r.bottom };
            unsafe {
                let _ = ScreenToClient(lv, &mut tl);
                let _ = ScreenToClient(lv, &mut br);
            }
            RECT { left: tl.x, top: tl.y, right: br.x, bottom: br.y }
        })
        .collect();

    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(lv, Some(&mut pid));
    }
    if pid == 0 {
        return;
    }
    let bytes = client.len() * std::mem::size_of::<RECT>();
    unsafe {
        let Ok(proc_) = OpenProcess(PROCESS_VM_OPERATION | PROCESS_VM_WRITE, false, pid) else { return };
        let remote = VirtualAllocEx(proc_, None, bytes, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        if !remote.is_null() {
            let mut written = 0usize;
            let ok = WriteProcessMemory(proc_, remote, client.as_ptr() as *const _, bytes, Some(&mut written)).is_ok()
                && written == bytes;
            if ok {
                let mut out = 0usize;
                let _ = SendMessageTimeoutW(
                    lv,
                    LVM_SETWORKAREAS,
                    WPARAM(client.len()),
                    LPARAM(remote as isize),
                    SMTO_ABORTIFHUNG,
                    500,
                    Some(&mut out),
                );
                if let Ok(mut last) = LAST.lock() {
                    *last = Some(key);
                }
            }
            let _ = VirtualFreeEx(proc_, remote, 0, MEM_RELEASE);
        }
        let _ = CloseHandle(proc_);
    }
}

/// Restores Windows' default desktop icon work area.
pub fn restore() {
    if let Ok(mut last) = LAST.lock() {
        if last.is_none() || last.as_ref().is_some_and(|v| v.is_empty()) {
            return;
        }
    }
    apply(&[]);
}
