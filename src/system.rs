use crate::monitor::Shared;
use std::{
    ptr::{null, null_mut},
    thread,
    time::Duration,
};
use windows::core::PCWSTR;
use windows_sys::Win32::{
    Foundation::{ERROR_MORE_DATA, GetLastError},
    System::{RemoteDesktop::*, Services::*},
};

pub fn thread_counts() -> std::collections::HashMap<u32, u32> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::*,
    };
    let mut counts = std::collections::HashMap::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return counts;
        }
        let mut info = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut valid = Process32FirstW(snapshot, &mut info);
        while valid != 0 {
            counts.insert(info.th32ProcessID, info.cntThreads);
            valid = Process32NextW(snapshot, &mut info);
        }
        CloseHandle(snapshot);
    }
    counts
}

#[derive(Default)]
pub struct Service {
    pub name: String,
    pub display: String,
    pub state: &'static str,
    pub pid: u32,
}

#[derive(Default)]
pub struct Session {
    pub id: u32,
    pub name: String,
    pub state: &'static str,
}

fn services() -> Result<Vec<Service>, std::io::Error> {
    let mut rows = Vec::new();
    // The service manager limits each page to 256 KiB. Names live inside that page.
    let mut buf = vec![0u64; 32768];
    let mut resume = 0;
    unsafe {
        let manager = OpenSCManagerW(null(), null(), SC_MANAGER_ENUMERATE_SERVICE);
        if manager.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let result = loop {
            let mut size = 0;
            let mut count = 0;
            let ok = EnumServicesStatusExW(
                manager,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
                &mut size,
                &mut count,
                &mut resume,
                null(),
            );
            if ok == 0 && (GetLastError() != ERROR_MORE_DATA || count == 0) {
                break Err(std::io::Error::last_os_error());
            }
            for record in std::slice::from_raw_parts(
                buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                count as usize,
            ) {
                let status = record.ServiceStatusProcess;
                rows.push(Service {
                    name: PCWSTR(record.lpServiceName).to_string().unwrap_or_default(),
                    display: PCWSTR(record.lpDisplayName).to_string().unwrap_or_default(),
                    pid: status.dwProcessId,
                    state: match status.dwCurrentState {
                        SERVICE_RUNNING => "Running",
                        SERVICE_STOPPED => "Stopped",
                        SERVICE_PAUSED => "Paused",
                        SERVICE_START_PENDING => "Starting",
                        SERVICE_STOP_PENDING => "Stopping",
                        _ => "Pending",
                    },
                });
            }
            if ok != 0 {
                break Ok(rows);
            }
        };
        CloseServiceHandle(manager);
        result
    }
}
fn sessions() -> Vec<Session> {
    let mut rows = Vec::new();
    unsafe {
        let mut list = null_mut();
        let mut count = 0;
        if WTSEnumerateSessionsW(null_mut(), 0, 1, &mut list, &mut count) == 0 || list.is_null() {
            return rows;
        }
        for session in std::slice::from_raw_parts(list, count as usize) {
            let mut user = null_mut();
            let mut size = 0;
            let id = session.SessionId;
            let name =
                if WTSQuerySessionInformationW(null_mut(), id, WTSUserName, &mut user, &mut size)
                    != 0
                    && !user.is_null()
                {
                    let name = PCWSTR(user).to_string().unwrap_or_default();
                    WTSFreeMemory(user.cast());
                    name
                } else {
                    String::new()
                };
            let state = if session.State == WTSActive {
                "Active"
            } else if session.State == WTSDisconnected {
                "Disconnected"
            } else {
                "Connected"
            };
            if !name.is_empty() {
                rows.push(Session { id, name, state })
            }
        }
        WTSFreeMemory(list.cast());
    }
    rows
}
pub fn watch(data: Shared) {
    thread::spawn(move || {
        loop {
            let sessions = sessions();
            let services = services();
            {
                let mut d = data.lock().unwrap();
                d.sessions = sessions;
                d.services = Some(services.map_err(|e| e.to_string()));
            }
            thread::sleep(Duration::from_secs(5));
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn windows_sessions_and_services() {
        let services = super::services().unwrap();
        let sessions = super::sessions();
        println!(
            "{} services, {} user sessions",
            services.len(),
            sessions.len()
        );
        assert!(services.iter().any(|s| s.state == "Running" && s.pid != 0));
        assert!(!sessions.is_empty());
    }
}
