use crate::monitor::Task;
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null,
    sync::Arc,
    thread::{self, JoinHandle},
};
use windows_sys::Win32::{
    Foundation::{FILETIME, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{Power::*, SystemServices::POWER_REQUEST_CONTEXT_VERSION, Threading::*},
};

unsafe fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }
}

pub fn restriction(task: &Task) -> Option<&'static str> {
    if task.pid <= 4 || task.pid == std::process::id() {
        Some("Choose an individual job other than Pulse or System.")
    } else if task.started == 0 {
        Some("Windows did not report a start time for this process.")
    } else {
        None
    }
}

fn process(task: &Task) -> io::Result<OwnedHandle> {
    if let Some(reason) = restriction(task) {
        return Err(io::Error::other(reason));
    }
    let process = unsafe {
        owned(OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            task.pid,
        ))?
    };
    let [mut birth, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    let handle = process.as_raw_handle();
    if unsafe { GetProcessTimes(handle, &mut birth, &mut exit, &mut kernel, &mut user) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let ticks = (u64::from(birth.dwHighDateTime) << 32) | u64::from(birth.dwLowDateTime);
    if (ticks / 10_000_000).checked_sub(11_644_473_600) != Some(task.started)
        || unsafe { WaitForSingleObject(handle, 0) } != WAIT_TIMEOUT
    {
        return Err(io::Error::other(
            "The selected process is no longer running.",
        ));
    }
    Ok(process)
}

struct Request(OwnedHandle);

impl Request {
    fn acquire() -> io::Result<Self> {
        let mut reason: Vec<_> = "Pulse: waiting for the selected job to finish.\0"
            .encode_utf16()
            .collect();
        let context = REASON_CONTEXT {
            Version: POWER_REQUEST_CONTEXT_VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: reason.as_mut_ptr(),
            },
        };
        let request = unsafe { owned(PowerCreateRequest(&context))? };
        if unsafe { PowerSetRequest(request.as_raw_handle(), PowerRequestSystemRequired) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(request))
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        unsafe { PowerClearRequest(self.0.as_raw_handle(), PowerRequestSystemRequired) };
        // Closing the owned handle also releases the request if Windows already revoked it.
    }
}

fn event() -> io::Result<OwnedHandle> {
    unsafe { owned(CreateEventW(null(), 1, 0, null())) }
}

struct Watch {
    cancel: Arc<OwnedHandle>,
    worker: Option<JoinHandle<io::Result<()>>>,
}

impl Watch {
    fn new(process: OwnedHandle, request: impl Send + 'static) -> io::Result<Self> {
        let cancel = Arc::new(event()?);
        let stop = cancel.clone();
        // Wait on the original process object, not a PID or a possibly frozen UI snapshot.
        let worker = thread::Builder::new()
            .name("Pulse job".into())
            .spawn(move || {
                let handles = [process.as_raw_handle(), stop.as_raw_handle()];
                let result = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
                let outcome = if result == WAIT_OBJECT_0 || result == WAIT_OBJECT_0 + 1 {
                    Ok(())
                } else {
                    Err(io::Error::last_os_error())
                };
                drop(request);
                outcome
            })?;
        Ok(Self {
            cancel,
            worker: Some(worker),
        })
    }

    fn completed(&mut self) -> Option<io::Result<()>> {
        if !self.worker.as_ref()?.is_finished() {
            return None;
        }
        Some(
            self.worker
                .take()?
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("The job monitor stopped unexpectedly."))),
        )
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take()
            && unsafe { SetEvent(self.cancel.as_raw_handle()) } != 0
        {
            let _ = worker.join();
        }
    }
}

#[derive(Default)]
pub struct KeepAwake {
    active: Option<(String, Watch)>,
    pub notice: Option<Result<String, String>>,
}

impl KeepAwake {
    pub fn target(&self) -> Option<&str> {
        self.active.as_ref().map(|(name, _)| name.as_str())
    }

    pub fn start(&mut self, task: &Task) {
        if self.active.is_some() {
            return;
        }
        let result = process(task).and_then(|handle| Watch::new(handle, Request::acquire()?));
        match result {
            Ok(watch) => {
                self.active = Some((format!("{}  /  PID {}", task.name, task.pid), watch));
                self.notice = None;
            }
            Err(e) => {
                self.notice = Some(Err(format!(
                    "Could not keep awake for {} (PID {}): {e}",
                    task.name, task.pid
                )))
            }
        }
    }

    pub fn stop(&mut self) {
        if self.active.take().is_some() {
            self.notice = Some(Ok("Keep awake turned off. The job was not stopped.".into()));
        }
    }

    pub fn refresh(&mut self) -> bool {
        if let Some((name, watch)) = &mut self.active
            && let Some(result) = watch.completed()
        {
            self.notice = Some(match result {
                Ok(()) => Ok(format!("{name} exited. Power request released.")),
                Err(e) => Err(format!(
                    "Power request released. Could not watch {name}: {e}"
                )),
            });
            self.active = None;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    // Only unnamed, process-local events and a mock lease. Never make a Windows power request.
    fn mock_job() -> (KeepAwake, OwnedHandle, mpsc::Receiver<()>) {
        let finished = event().unwrap();
        let (lease, released) = mpsc::channel();
        let watch = Watch::new(finished.try_clone().unwrap(), lease).unwrap();
        let state = KeepAwake {
            active: Some(("test job".into(), watch)),
            notice: None,
        };
        (state, finished, released)
    }

    #[test]
    fn exit_releases_before_the_dashboard_refreshes() {
        let (mut state, finished, released) = mock_job();
        assert!(!state.refresh());
        assert_ne!(unsafe { SetEvent(finished.as_raw_handle()) }, 0);
        assert_eq!(
            released.recv_timeout(Duration::from_secs(3)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        let worker = state.active.as_ref().unwrap().1.worker.as_ref().unwrap();
        assert_eq!(
            unsafe { WaitForSingleObject(worker.as_raw_handle(), 3000) },
            WAIT_OBJECT_0
        );
        assert!(state.refresh());
        assert!(state.target().is_none());
        assert!(state.notice.unwrap().is_ok());
    }

    #[test]
    fn off_and_dashboard_close_release_without_signalling_the_job() {
        for close in [true, false] {
            let (mut state, finished, released) = mock_job();
            if close {
                drop(state);
            } else {
                state.stop();
                assert!(state.target().is_none());
            }
            assert_eq!(released.try_recv(), Err(mpsc::TryRecvError::Disconnected));
            assert_eq!(
                unsafe { WaitForSingleObject(finished.as_raw_handle(), 0) },
                WAIT_TIMEOUT
            );
        }
    }
}
