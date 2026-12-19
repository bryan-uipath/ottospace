//! The control socket on Windows: a named pipe of a random name, written to `<home>\control.pipe`
//! (the home is this user's alone, so no other account learns it). Its DACL lets this user alone
//! connect, remote clients are refused, and the first instance must be new (no other process
//! holds the name). A client never lets the worker impersonate it beyond identification.

use std::fs::File;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};

use windows_sys::Win32::Foundation::{ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};

use crate::home::{self, Home};
use crate::win::{self, Descriptor};

const NAME_FILE: &str = "control.pipe";
const PREFIX: &str = r"\\.\pipe\ottospace-worker-";

/// The pipe's instances, one waiting for a client at a time.
pub(crate) struct Listener {
    name: Vec<u16>,
    sd: Descriptor,
    /// The instance waiting for the next client.
    next: OwnedHandle,
}

// SAFETY: the descriptor is only read, by `CreateNamedPipeW`, on the thread that owns the listener.
unsafe impl Send for Listener {}

impl Listener {
    /// The pipe, its name written for clients.
    pub(crate) fn new(home: &Home) -> Result<Self, String> {
        let name = format!("{PREFIX}{}", home::hex(&home::random::<16>()));
        let sd = Descriptor::of(&format!("D:P(A;;GA;;;{})", win::user_sid()?))?;
        let wide = win::wide(&name);
        let next = instance(&wide, &sd, true).map_err(|e| format!("{name}: {e}"))?;
        home::write_private(&home.path(NAME_FILE), name.as_bytes()).map_err(|e| e.to_string())?;
        Ok(Self { name: wide, sd, next })
    }
}

/// A new instance of the pipe; `first`: refused if the name exists.
fn instance(name: &[u16], sd: &Descriptor, first: bool) -> io::Result<OwnedHandle> {
    let attrs = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.raw(),
        bInheritHandle: 0,
    };
    let open = PIPE_ACCESS_DUPLEX | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
    let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    // SAFETY: a NUL-terminated name and attributes that live for the call.
    let h = unsafe { CreateNamedPipeW(name.as_ptr(), open, mode, PIPE_UNLIMITED_INSTANCES, 4096, 4096, 0, &attrs) };
    if h == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a handle we just made, owned from here.
    Ok(unsafe { OwnedHandle::from_raw_handle(h) })
}

impl Iterator for Listener {
    type Item = File;

    /// The next client's connection. Never `None`: an instance that can't be made now (all in
    /// use) is tried again, so the worker stays reachable.
    fn next(&mut self) -> Option<File> {
        loop {
            use std::os::windows::io::AsRawHandle;
            // SAFETY: our waiting instance, blocking until a client connects.
            let ok = unsafe { ConnectNamedPipe(self.next.as_raw_handle(), std::ptr::null_mut()) } != 0
                || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
            let fresh = loop {
                match instance(&self.name, &self.sd, false) {
                    Ok(fresh) => break fresh,
                    Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
                }
            };
            let connected = std::mem::replace(&mut self.next, fresh);
            if ok {
                return Some(File::from(connected));
            }
        }
    }
}

/// The running worker's pipe; `None` if none runs.
pub(crate) fn connect(home: &Home) -> Option<File> {
    let name = std::fs::read_to_string(home.path(NAME_FILE)).ok()?;
    let hex = name.strip_prefix(PREFIX)?;
    if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut open = std::fs::OpenOptions::new();
    open.read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION);
    // Every instance busy with another client: tried again, briefly.
    for _ in 0..40 {
        match open.open(&name) {
            Ok(pipe) => return Some(pipe),
            // ERROR_PIPE_BUSY
            Err(e) if e.raw_os_error() == Some(231) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(_) => return None,
        }
    }
    None
}
