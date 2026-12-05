//! Single instance: the first process serves a named pipe derived from its
//! resolved executable path; later invocations send their arguments to it.

use std::io::{Read, Write};
use std::sync::mpsc::Sender;

use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_MESSAGE, PIPE_TYPE_MESSAGE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::core::HSTRING;

/// FNV-1a of the lower-cased, canonical executable path.
pub fn pipe_name() -> String {
    let exe = std::env::current_exe().ok().and_then(|p| std::fs::canonicalize(p).ok()).map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in exe.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    format!(r"\\.\pipe\snipaste-reimpl-{h:016x}")
}

struct Pipe(HANDLE);

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut n = 0u32;
        unsafe { ReadFile(self.0, Some(buf), Some(&mut n), None) }.map_err(|e| std::io::Error::other(e.to_string()))?;
        Ok(n as usize)
    }
}

impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut n = 0u32;
        unsafe { WriteFile(self.0, Some(buf), Some(&mut n), None) }.map_err(|e| std::io::Error::other(e.to_string()))?;
        Ok(n as usize)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn encode(args: &[String]) -> Vec<u8> {
    args.join("\0").into_bytes()
}

fn decode(b: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(b).split('\0').filter(|s| !s.is_empty()).map(str::to_string).collect()
}

/// Sends `args` to a running instance; `Some(reply)` if one answered.
pub fn send(args: &[String]) -> Option<String> {
    unsafe {
        let h = CreateFileW(
            &HSTRING::from(pipe_name()),
            (GENERIC_READ | GENERIC_WRITE).0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(FILE_ATTRIBUTE_NORMAL.0),
            None,
        )
        .ok()?;
        let mut p = Pipe(h);
        let ok = p.write_all(&encode(args)).is_ok();
        let mut buf = vec![0u8; 4096];
        let n = if ok { p.read(&mut buf).unwrap_or(0) } else { 0 };
        let _ = CloseHandle(h);
        ok.then(|| String::from_utf8_lossy(&buf[..n]).into_owned())
    }
}

/// Serves the pipe on a background thread. Each request is passed to
/// `deliver` (which forwards it to the UI thread) and answered with its reply.
pub fn serve(deliver: Sender<(Vec<String>, Sender<String>)>) -> bool {
    let name = HSTRING::from(pipe_name());
    let first = unsafe { CreateNamedPipeW(&name, PIPE_ACCESS_DUPLEX, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT, PIPE_UNLIMITED_INSTANCES, 4096, 4096, 0, None) };
    if first == INVALID_HANDLE_VALUE {
        return false;
    }
    let first = first.0 as usize;
    std::thread::Builder::new()
        .name("instance".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            let mut next = Some(HANDLE(first as *mut _));
            loop {
                let h = match next.take() {
                    Some(h) => h,
                    None => unsafe { CreateNamedPipeW(&name, PIPE_ACCESS_DUPLEX, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT, PIPE_UNLIMITED_INSTANCES, 4096, 4096, 0, None) },
                };
                if h == INVALID_HANDLE_VALUE {
                    return;
                }
                unsafe {
                    let _ = ConnectNamedPipe(h, None);
                }
                let mut p = Pipe(h);
                let mut buf = vec![0u8; 64 * 1024];
                if let Ok(n) = p.read(&mut buf) {
                    let (tx, rx) = std::sync::mpsc::channel();
                    if deliver.send((decode(&buf[..n]), tx)).is_err() {
                        return;
                    }
                    let reply = rx.recv_timeout(std::time::Duration::from_secs(600)).unwrap_or_default();
                    let _ = p.write_all(reply.as_bytes());
                }
                unsafe {
                    let _ = DisconnectNamedPipe(h);
                    let _ = CloseHandle(h);
                }
            }
        })
        .is_ok()
}
