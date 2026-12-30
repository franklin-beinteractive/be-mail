//! The named pipe between the bridge and the app, and who may use it.
//!
//! - The app creates the pipe with a DACL that lets only this Windows user and
//!   SYSTEM open it ([`PipeSecurity`]).
//! - The bridge only talks to a pipe served by this same user
//!   ([`server_is_this_user`]). Another account that claimed the name while the
//!   app was closed could otherwise answer, and the answer is text an AI acts on.
//!
//! The same approach as Vanguard's CLI pipe. This is the only place that calls
//! the Win32 API directly.

use std::ffi::c_void;
use std::os::windows::io::AsRawHandle;

use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetLengthSid, GetTokenInformation, IsValidSid, TokenUser, PSECURITY_DESCRIPTOR,
    SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// Pipe name of this user; a dev build has its own, so it can run next to the
/// installed app.
pub fn name() -> String {
    let user: String = std::env::var("USERNAME")
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    let dev = if cfg!(debug_assertions) { "-dev" } else { "" };
    format!(r"\\.\pipe\be-mail-mcp-{user}{dev}")
}

/// The user a process runs as, as the raw bytes of its SID.
fn user_of(process: HANDLE) -> Option<Vec<u8>> {
    // SAFETY: every pointer handed to Windows points at a live local or at a
    // buffer of the size Windows asked for, and the token handle is closed on
    // every path after it was opened.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        // First ask how large the answer is, then ask for it. The buffer is
        // made of u64s so the TOKEN_USER at its start is properly aligned.
        let mut needed = 0u32;
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr().cast::<c_void>(),
            needed,
            &mut needed,
        );
        CloseHandle(token);
        if ok == 0 {
            return None;
        }
        let sid = (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        if IsValidSid(sid) == 0 {
            return None;
        }
        let length = GetLengthSid(sid) as usize;
        Some(std::slice::from_raw_parts(sid.cast::<u8>(), length).to_vec())
    }
}

fn this_user() -> Option<Vec<u8>> {
    // SAFETY: GetCurrentProcess returns a pseudo handle that needs no closing.
    user_of(unsafe { GetCurrentProcess() })
}

/// A SID in its `S-1-5-21-...` text form, for a security descriptor string.
fn sid_text(sid: &[u8]) -> Option<String> {
    // SAFETY: `sid` holds a valid SID (it came from `user_of`); Windows
    // allocates the string, which is read up to its terminator and freed.
    unsafe {
        let mut text: *mut u16 = std::ptr::null_mut();
        if ConvertSidToStringSidW(sid.as_ptr() as *mut c_void, &mut text) == 0 {
            return None;
        }
        let mut length = 0;
        while *text.add(length) != 0 {
            length += 1;
        }
        let result = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast::<c_void>());
        Some(result)
    }
}

/// Does the process serving the pipe that `pipe` is connected to run as this
/// same user?
pub fn server_is_this_user(pipe: &std::fs::File) -> bool {
    let Some(mine) = this_user() else {
        return false;
    };
    // SAFETY: the handle belongs to `pipe`, which outlives this call; the
    // process handle is closed after use.
    unsafe {
        let mut pid = 0u32;
        if GetNamedPipeServerProcessId(pipe.as_raw_handle() as HANDLE, &mut pid) == 0 {
            return false;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return false;
        }
        let theirs = user_of(process);
        CloseHandle(process);
        theirs.as_ref() == Some(&mine)
    }
}

/// Security attributes that let only this user and SYSTEM open a pipe. Keep it
/// alive during the call that creates the pipe; Windows copies what it needs.
pub struct PipeSecurity {
    attributes: SECURITY_ATTRIBUTES,
    descriptor: PSECURITY_DESCRIPTOR,
}

impl PipeSecurity {
    pub fn for_this_user() -> Option<PipeSecurity> {
        let user = sid_text(&this_user()?)?;
        // D:P - a protected DACL, nothing inherited. GA - full access, for this
        // user and for SYSTEM (SY); every other account is left out.
        let sddl: Vec<u16> = format!("D:P(A;;GA;;;{user})(A;;GA;;;SY)")
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: `sddl` is NUL-terminated and lives across the call; the
        // descriptor Windows allocates is freed in Drop.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return None;
        }
        Some(PipeSecurity {
            attributes: SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            },
            descriptor,
        })
    }

    /// The `SECURITY_ATTRIBUTES` pointer for `CreateNamedPipe`.
    pub fn as_ptr(&mut self) -> *mut c_void {
        (&mut self.attributes as *mut SECURITY_ATTRIBUTES).cast::<c_void>()
    }
}

impl Drop for PipeSecurity {
    fn drop(&mut self) {
        // SAFETY: the descriptor was allocated by Windows for this value alone.
        unsafe {
            LocalFree(self.descriptor);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_descriptor_for_this_user_can_be_made() {
        let sid = this_user().expect("the current process has a user");
        assert!(sid_text(&sid).expect("a SID has a text form").starts_with("S-1-"));
        assert!(PipeSecurity::for_this_user().is_some());
    }
}
