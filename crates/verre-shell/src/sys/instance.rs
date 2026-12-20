use windows::core::{Result, HSTRING};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex};

pub struct SingleInstance(HANDLE);

impl SingleInstance {
    pub fn acquire(name: &str) -> Result<Option<Self>> {
        // SAFETY: name is a valid null terminated HSTRING and the handle is owned by the returned guard.
        let handle = unsafe { CreateMutexW(None, true, &HSTRING::from(name))? };
        // SAFETY: reads the thread error code set by CreateMutexW above.
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            // SAFETY: handle was just returned by CreateMutexW and is not used afterwards.
            unsafe { CloseHandle(handle)? };
            return Ok(None);
        }
        Ok(Some(Self(handle)))
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        // SAFETY: the guard owns the mutex handle and holds the initial ownership.
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}
