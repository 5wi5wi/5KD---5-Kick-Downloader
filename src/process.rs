#[cfg(not(target_os = "android"))]
use std::panic::{catch_unwind, AssertUnwindSafe};
#[cfg(any(target_os = "windows", target_os = "macos"))]
use std::path::Path;
use std::process::Command;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
#[cfg(not(target_os = "android"))]
use std::sync::mpsc::Sender;
#[cfg(not(target_os = "android"))]
use std::thread;

#[cfg(not(target_os = "android"))]
use crate::model::{UiNotifier, WorkerEvent};

#[cfg(target_os = "windows")]
pub const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Spawns a background worker thread wrapped in `catch_unwind` so a panic in network/decode/external
/// process code logs cleanly to the terminal instead of crashing the GUI.
#[cfg(not(target_os = "android"))]
pub fn spawn_worker<F>(label: &'static str, tx: Sender<WorkerEvent>, notifier: UiNotifier, f: F)
where
    F: FnOnce() + Send + 'static,
{
    let _ = spawn_worker_handle(label, tx, notifier, f);
}

/// Same as [`spawn_worker`], but hands back the thread handle so a caller can join it
/// (used to drain yt-dlp's stderr before reporting the job as finished).
#[cfg(not(target_os = "android"))]
pub fn spawn_worker_handle<F>(
    label: &'static str,
    tx: Sender<WorkerEvent>,
    notifier: UiNotifier,
    f: F,
) -> thread::JoinHandle<()>
where
    F: FnOnce() + Send + 'static,
{
    thread::spawn(move || {
        if let Err(payload) = catch_unwind(AssertUnwindSafe(f)) {
            let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "unknown panic".to_string()
            };
            let _ = tx.send(WorkerEvent::Log(format!(
                "[error] Background worker '{}' recovered from panic: {}",
                label, msg
            )));
            notifier.wake_immediate();
        }
    })
}

#[cfg(target_os = "windows")]
mod win_proc {
    use std::ffi::c_void;
    use std::mem::{size_of, transmute, zeroed};

    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const PROCESS_TERMINATE: u32 = 0x0001;
    const PROCESS_SYNCHRONIZE: u32 = 0x0010_0000;
    const PROCESS_SUSPEND_RESUME: u32 = 0x0800;
    const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    type NtProcessFn = unsafe extern "system" fn(*mut c_void) -> i32;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> *mut c_void;
        fn Process32FirstW(h_snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(h_snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;
        fn OpenProcess(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            dw_process_id: u32,
        ) -> *mut c_void;
        fn TerminateProcess(h_process: *mut c_void, u_exit_code: u32) -> i32;
        fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
        fn GetModuleHandleA(lp_module_name: *const u8) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *const c_void;
    }

    fn collect_process_tree(root_pid: u32) -> Vec<u32> {
        let mut pairs: Vec<(u32, u32)> = Vec::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if !snap.is_null() && snap != INVALID_HANDLE_VALUE {
                let mut entry: ProcessEntry32W = zeroed();
                entry.dw_size = size_of::<ProcessEntry32W>() as u32;
                if Process32FirstW(snap, &mut entry) != 0 {
                    loop {
                        pairs.push((entry.th32_process_id, entry.th32_parent_process_id));
                        if Process32NextW(snap, &mut entry) == 0 {
                            break;
                        }
                    }
                }
                CloseHandle(snap);
            }
        }

        let mut pids = vec![root_pid];
        let mut idx = 0;
        while idx < pids.len() {
            let current = pids[idx];
            idx += 1;
            for &(pid, ppid) in &pairs {
                if ppid == current && !pids.contains(&pid) {
                    pids.push(pid);
                }
            }
        }
        pids
    }

    pub fn set_process_tree_paused(root_pid: u32, paused: bool) -> bool {
        if root_pid <= 1 {
            return false;
        }
        let proc_name: &[u8] = if paused {
            b"NtSuspendProcess\0"
        } else {
            b"NtResumeProcess\0"
        };
        unsafe {
            let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
            if ntdll.is_null() {
                return false;
            }
            let addr = GetProcAddress(ntdll, proc_name.as_ptr());
            if addr.is_null() {
                return false;
            }
            let func: NtProcessFn = transmute(addr);
            let mut any_ok = false;
            for pid in collect_process_tree(root_pid) {
                let handle = OpenProcess(PROCESS_SUSPEND_RESUME, 0, pid);
                if !handle.is_null() {
                    if func(handle) == 0 {
                        any_ok = true;
                    }
                    CloseHandle(handle);
                }
            }
            any_ok
        }
    }

    /// Synchronously terminates `root_pid` and its descendants.
    ///
    /// `TerminateProcess` only *requests* termination: the kernel finishes tearing the
    /// process down asynchronously, and until it does the process still owns its file
    /// handles. Each handle is therefore waited on before it is closed, so when this
    /// returns the targets have released `.part` files and the caller may delete them.
    pub fn kill_process_tree(root_pid: u32) {
        if root_pid <= 1 {
            return;
        }
        let mut pids = collect_process_tree(root_pid);
        // Children first: after the root dies its children are re-parented, and this
        // snapshot is the only remaining way to find them.
        pids.reverse();
        let mut handles: Vec<*mut c_void> = Vec::with_capacity(pids.len());
        for pid in pids {
            // safety: `OpenProcess` returns NULL on failure (checked below) and otherwise a
            // handle this function owns; both calls only read the plain `u32` rights mask
            // and never dereference a pointer.
            let synchronized =
                unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid) };
            // safety: identical contract, narrower access mask; used only when the
            // SYNCHRONIZE-bearing open above failed.
            let handle = if synchronized.is_null() {
                unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) }
            } else {
                synchronized
            };
            if handle.is_null() {
                continue;
            }
            // safety: `handle` is non-null and was opened with PROCESS_TERMINATE, so the
            // call has the required right. It returns only an i32 status, which is ignored
            // because a failed terminate leaves the process alive and `handle` is still
            // closed by the loop below.
            unsafe {
                let _ = TerminateProcess(handle, 1);
            }
            handles.push(handle);
        }
        for handle in handles {
            // safety: `handle` came from a successful `OpenProcess` above and appears in
            // this vector exactly once, so it is closed exactly once here; `WaitForSingleObject`
            // on a process handle opened with SYNCHRONIZE blocks until the kernel has finished
            // process teardown (returns immediately if already signalled), returning
            // WAIT_FAILED for terminate-only handles that lack the SYNCHRONIZE right.
            unsafe {
                let _ = WaitForSingleObject(handle, 2000);
                CloseHandle(handle);
            }
        }
    }
}

#[cfg(unix)]
mod unix_proc {
    #[cfg(target_os = "linux")]
    const SIGSTOP: i32 = 19;
    #[cfg(target_os = "linux")]
    const SIGCONT: i32 = 18;

    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    const SIGSTOP: i32 = 17;
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    const SIGCONT: i32 = 19;

    #[cfg(not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    )))]
    const SIGSTOP: i32 = 19;
    #[cfg(not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    )))]
    const SIGCONT: i32 = 18;

    const SIGKILL: i32 = 9;

    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }

    pub fn set_process_tree_paused(root_pid: u32, paused: bool) -> bool {
        if root_pid <= 1 || root_pid > i32::MAX as u32 {
            return false;
        }
        let sig = if paused { SIGSTOP } else { SIGCONT };
        let pgid = -(root_pid as i32);
        unsafe {
            if kill(pgid, sig) == 0 {
                true
            } else {
                kill(root_pid as i32, sig) == 0
            }
        }
    }

    pub fn kill_process_group(root_pid: u32) {
        if root_pid <= 1 || root_pid > i32::MAX as u32 {
            return;
        }
        let pgid = -(root_pid as i32);
        unsafe {
            let _ = kill(pgid, SIGKILL);
            let _ = kill(root_pid as i32, SIGKILL);
        }
    }
}

pub fn set_process_tree_paused(pid: u32, paused: bool) -> bool {
    #[cfg(target_os = "windows")]
    {
        win_proc::set_process_tree_paused(pid, paused)
    }
    #[cfg(unix)]
    {
        unix_proc::set_process_tree_paused(pid, paused)
    }
    #[cfg(all(not(target_os = "windows"), not(unix)))]
    {
        let _ = (pid, paused);
        false
    }
}

pub fn kill_process_tree_by_pid(pid: u32) {
    #[cfg(target_os = "windows")]
    {
        kill_process_by_pid(pid);
    }
    #[cfg(unix)]
    {
        unix_proc::kill_process_group(pid);
    }
    #[cfg(all(not(target_os = "windows"), not(unix)))]
    {
        kill_process_by_pid(pid);
    }
}

pub fn kill_process_by_pid(pid: u32) {
    #[cfg(target_os = "windows")]
    {
        win_proc::kill_process_tree(pid);
    }
    #[cfg(unix)]
    {
        // Direct `kill(2)` on the process group: no `/bin/kill` child to reap, and it
        // returns only after the kernel has signalled the group.
        unix_proc::kill_process_group(pid);
    }
    #[cfg(all(not(target_os = "windows"), not(unix)))]
    {
        let _ = pid;
    }
}

#[cfg(not(target_os = "android"))]
pub fn read_clipboard_text() -> Option<String> {
    let mut clipboard = arboard::Clipboard::new().ok()?;
    let text = clipboard.get_text().ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[cfg(not(target_os = "android"))]
pub fn open_output_folder(folder: &str, saved_file: Option<&str>) {
    #[cfg(target_os = "windows")]
    {
        if let Some(file) = saved_file {
            if !file.is_empty() && Path::new(file).exists() {
                let _ = Command::new("explorer")
                    .raw_arg(format!("/select,\"{}\"", file))
                    .spawn();
                return;
            }
        }
        if !folder.is_empty() {
            let _ = Command::new("explorer").arg(folder).spawn();
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(file) = saved_file {
            if !file.is_empty() && Path::new(file).exists() {
                let _ = Command::new("open").args(["-R", file]).spawn();
                return;
            }
        }
        if !folder.is_empty() {
            let _ = Command::new("open").arg(folder).spawn();
        }
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let _ = saved_file;
        if !folder.is_empty() {
            let _ = Command::new("xdg-open").arg(folder).spawn();
        }
    }
}
