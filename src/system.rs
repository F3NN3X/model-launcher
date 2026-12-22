//! Small questions to Windows: free RAM and disk space, and who holds a port.

use std::{
    mem,
    os::windows::ffi::OsStrExt as _,
    path::{Component, Path, Prefix},
    ptr,
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, NO_ERROR},
    NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
        TCP_TABLE_OWNER_PID_LISTENER,
    },
    Networking::WinSock::AF_INET,
    Storage::FileSystem::GetDiskFreeSpaceExW,
    System::{
        Power::{ES_SYSTEM_REQUIRED, SetThreadExecutionState},
        SystemInformation::{GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
    },
};

/// Today's year, month and day where the user is.
pub fn local_date() -> (i64, i64, i64) {
    let mut now = Default::default();
    // SAFETY: it only fills the struct.
    unsafe { GetLocalTime(&mut now) };
    (now.wYear.into(), now.wMonth.into(), now.wDay.into())
}

/// The time where the user is, as "14:03:22".
pub fn local_time() -> String {
    let mut now = Default::default();
    // SAFETY: it only fills the struct.
    unsafe { GetLocalTime(&mut now) };
    format!("{:02}:{:02}:{:02}", now.wHour, now.wMinute, now.wSecond)
}

/// Keep Windows from going to sleep by itself as if the user had just done
/// something. It lasts as long as that would, so it is called again and again.
/// The screen may still go off.
pub fn stay_awake() {
    // SAFETY: it takes a plain number.
    unsafe { SetThreadExecutionState(ES_SYSTEM_REQUIRED) };
}

/// Physical memory not in use, in GiB.
pub fn free_ram_gib() -> Option<f64> {
    memory().map(|status| status.ullAvailPhys as f64 / f64::from(1 << 30))
}

/// All physical memory.
pub fn total_ram_bytes() -> Option<u64> {
    memory().map(|status| status.ullTotalPhys)
}

fn memory() -> Option<MEMORYSTATUSEX> {
    let mut status = MEMORYSTATUSEX {
        dwLength: mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: dwLength is set, as the call requires.
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) } != 0;
    ok.then_some(status)
}

/// What the user may still write to the drive that `dir` is on, or will be.
pub fn free_disk_bytes(dir: &Path) -> Option<u64> {
    let dir = dir.ancestors().find(|dir| dir.is_dir())?;
    let dir: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // SAFETY: `dir` ends in a zero, and the numbers not asked for may be null.
    let ok =
        unsafe { GetDiskFreeSpaceExW(dir.as_ptr(), &mut free, ptr::null_mut(), ptr::null_mut()) }
            != 0;
    ok.then_some(free)
}

/// Whether both paths start with the same drive letter, so that moving between
/// them needs no space.
pub fn same_drive(a: &Path, b: &Path) -> bool {
    let drive = |path: &Path| match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(letter) => Some(letter.to_ascii_uppercase()),
            _ => None,
        },
        _ => None,
    };
    drive(a).is_some() && drive(a) == drive(b)
}

/// The process listening on `port` over IPv4, as `name (PID n)`.
pub fn port_owner(port: u16) -> Option<String> {
    let pid = listener_pid(port)?;
    let name = process_name(pid).unwrap_or_else(|| "another program".into());
    Some(format!("{name} (PID {pid})"))
}

fn listener_pid(port: u16) -> Option<u32> {
    let mut size = 0u32;
    // u32s, because the table must be 4-byte aligned.
    let mut buffer: Vec<u32> = Vec::new();
    // The table can grow between asking for its size and reading it.
    for _ in 0..5 {
        let table = if buffer.is_empty() {
            ptr::null_mut()
        } else {
            buffer.as_mut_ptr().cast()
        };
        // SAFETY: `table` is null with size 0, or a buffer of `size` bytes.
        let status = unsafe {
            GetExtendedTcpTable(
                table,
                &mut size,
                0,
                u32::from(AF_INET),
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if status == NO_ERROR && !buffer.is_empty() {
            return find_listener(&buffer, port);
        }
        buffer = vec![0; (size as usize).div_ceil(4) + 64];
        size = (buffer.len() * 4) as u32;
    }
    None
}

fn find_listener(buffer: &[u32], port: u16) -> Option<u32> {
    let table: *const MIB_TCPTABLE_OWNER_PID = buffer.as_ptr().cast();
    // SAFETY: Windows filled the buffer with a count followed by that many rows.
    let rows: &[MIB_TCPROW_OWNER_PID] = unsafe {
        std::slice::from_raw_parts(
            ptr::addr_of!((*table).table).cast(),
            (*table).dwNumEntries as usize,
        )
    };
    rows.iter()
        // the port sits in the low 16 bits, in network byte order.
        .find(|row| u16::from_be(row.dwLocalPort as u16) == port)
        .map(|row| row.dwOwningPid)
}

fn process_name(pid: u32) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    // SAFETY: the handle is checked and closed; `len` is the buffer's length.
    let ok = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut len);
        CloseHandle(process);
        ok != 0
    };
    let path = ok.then(|| String::from_utf16_lossy(&buffer[..len as usize]))?;
    Some(Path::new(&path).file_name()?.to_string_lossy().into_owned())
}
