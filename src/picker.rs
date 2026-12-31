//! Linux's desktop portal separates files from folders. Run the GTK chooser
//! on its own main thread in a helper process, as we do for the artwork viewer.
use crate::State;
use rune::{FileDialogError, FileDialogFilesResult, Tx};
use std::{
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    process::{Command, Stdio},
};

pub fn run() -> anyhow::Result<()> {
    unsafe extern "C" {
        fn archivist_pick_local() -> std::ffi::c_int;
    }
    anyhow::ensure!(unsafe { archivist_pick_local() } == 0, "GTK picker failed");
    Ok(())
}

pub fn open(
    s: &mut State,
    tx: &mut Tx,
    selected: impl FnOnce(&mut State, FileDialogFilesResult, &mut Tx) + Send + 'static,
) {
    let child = std::env::current_exe().and_then(|exe| {
        Command::new(exe)
            .arg("--pin-picker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
    });
    let mut child = match child {
        Ok(child) => child,
        Err(e) => return selected(s, Err(FileDialogError(e.to_string())), tx),
    };
    s.picker = child.stdin.take();
    let request = s.pin_request;
    let h = s.h.clone();
    std::thread::spawn(move || {
        let result = match child.wait_with_output() {
            Ok(out) if out.status.success() => paths(&out.stdout),
            Ok(_) => Err(FileDialogError("GTK picker failed.".into())),
            Err(e) => Err(FileDialogError(e.to_string())),
        };
        h.update(move |s, tx| {
            if request == s.pin_request {
                s.picker.take();
                selected(s, result, tx);
            }
        });
    });
}

fn paths(bytes: &[u8]) -> FileDialogFilesResult {
    if bytes.is_empty() {
        return Ok(None);
    }
    // GTK emits absolute local paths separated by NUL, including non-UTF-8 names.
    let invalid = || FileDialogError("Invalid selection from GTK.".into());
    let mut paths = Vec::new();
    for raw in bytes
        .strip_suffix(&[0])
        .ok_or_else(invalid)?
        .split(|b| *b == 0)
    {
        let path = PathBuf::from(OsStr::from_bytes(raw));
        if !path.is_absolute() {
            return Err(invalid());
        }
        paths.push(path);
    }
    Ok(Some(paths))
}

#[test]
fn picker_preserves_unix_names_and_rejects_truncated_selections() {
    let items = paths(b"/tmp/one\nfile\0/tmp/\xff\0").unwrap().unwrap();
    assert_eq!(items[0], PathBuf::from("/tmp/one\nfile"));
    assert_eq!(items[1].as_os_str().as_bytes(), b"/tmp/\xff");
    assert!(paths(b"").unwrap().is_none());
    assert!(paths(b"/tmp/file\0/tmp/folder").is_err());
    assert!(paths(b"relative\0").is_err());
}
