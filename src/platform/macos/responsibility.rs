//! Makes the server its own responsible process.
//!
//! macOS charges privacy checks (Local Network, among others) to a process's
//! "responsible" process, which children inherit across fork and exec. The
//! server is always started by a process that exits: the launchd job that forks
//! it, or the old server in a live handoff. Left alone, the server and every
//! pane stay charged to a process that no longer exists. macOS then can't show
//! the permission prompt or match a permission already granted, and blocks LAN
//! connections from panes with "No route to host".
//!
//! A process can only give up its inherited responsible process at exec, so the
//! server replaces itself with the same program, arguments and pid.

use std::ffi::{CString, OsString};
use std::io;
use std::os::unix::ffi::OsStringExt;

use libc::{c_char, c_int, pid_t, posix_spawnattr_t};

/// Marks the replaced process, so it doesn't replace itself again.
const REPLACED_ENV: &str = "HERDR_OWN_RESPONSIBILITY";

type SetDisclaim = unsafe extern "C" fn(*mut posix_spawnattr_t, c_int) -> c_int;
type ResponsiblePid = unsafe extern "C" fn(pid_t) -> pid_t;

/// First step of a live handoff's new server. Returns a warning to log once
/// logging is up if the server keeps the old server's responsible process.
pub(crate) fn leave_handoff_source() -> Option<String> {
    if std::env::var_os(REPLACED_ENV).is_some() {
        std::env::remove_var(REPLACED_ENV);
        return None;
    }
    let result = responsible_pid(std::process::id() as pid_t).and_then(|responsible| {
        // SAFETY: plain process queries.
        let (own, parent) = unsafe { (libc::getpid(), libc::getppid()) };
        if outlives_handoff(responsible, own, parent) {
            Ok(())
        } else {
            replace_process(&[(REPLACED_ENV, "1")])
        }
    });
    result.err().map(|err| warning(&err))
}

/// Called in the server forked from its launchd job, before threads start.
pub(super) fn leave_launcher() -> Option<String> {
    replace_process(&[]).err().map(|err| warning(&err))
}

fn warning(err: &io::Error) -> String {
    format!("server could not become its own responsible process; macOS may block panes from the local network: {err}")
}

/// A server started directly from a terminal app or SSH login stays charged to
/// that app. macOS reports a process whose responsible process has exited as
/// responsible for itself, so that answer means a replacement is needed.
fn outlives_handoff(responsible: pid_t, own: pid_t, old_server: pid_t) -> bool {
    responsible > 0 && responsible != own && responsible != old_server
}

pub(super) fn responsible_pid(pid: pid_t) -> io::Result<pid_t> {
    let lookup = super::bootstrap::symbol(c"responsibility_get_pid_responsible_for_pid")?;
    // SAFETY: the symbol has this signature in libquarantine.
    let lookup = unsafe { std::mem::transmute::<*mut libc::c_void, ResponsiblePid>(lookup) };
    // SAFETY: plain process query.
    Ok(unsafe { lookup(pid) })
}

/// Replaces this process with a fresh copy that is its own responsible process.
/// Returns only on failure, with this process unchanged.
fn replace_process(extra_env: &[(&str, &str)]) -> io::Result<()> {
    let set_disclaim = super::bootstrap::symbol(c"responsibility_spawnattrs_setdisclaim")?;
    // SAFETY: the symbol has this signature in libquarantine.
    let set_disclaim =
        unsafe { std::mem::transmute::<*mut libc::c_void, SetDisclaim>(set_disclaim) };

    let exe = c_string(std::env::current_exe()?.into_os_string())?;
    let args = std::env::args_os()
        .map(c_string)
        .collect::<io::Result<Vec<_>>>()?;
    let env = std::env::vars_os()
        .chain(
            extra_env
                .iter()
                .map(|(key, value)| (OsString::from(key), OsString::from(value))),
        )
        .map(|(mut entry, value)| {
            entry.push("=");
            entry.push(value);
            c_string(entry)
        })
        .collect::<io::Result<Vec<_>>>()?;
    let argv = null_terminated(&args);
    let envp = null_terminated(&env);

    let mut attributes: posix_spawnattr_t = std::ptr::null_mut();
    // SAFETY: attributes are initialized before use and destroyed after; argv
    // and envp are NULL-terminated and outlive the call. SETEXEC replaces this
    // process, so the call returns only when it fails.
    unsafe {
        check(libc::posix_spawnattr_init(&mut attributes))?;
        let result = check(set_disclaim(&mut attributes, 1))
            .and_then(|()| {
                check(libc::posix_spawnattr_setflags(
                    &mut attributes,
                    libc::POSIX_SPAWN_SETEXEC as libc::c_short,
                ))
            })
            .and_then(|()| {
                check(libc::posix_spawn(
                    std::ptr::null_mut(),
                    exe.as_ptr(),
                    std::ptr::null(),
                    &attributes,
                    argv.as_ptr(),
                    envp.as_ptr(),
                ))
            });
        libc::posix_spawnattr_destroy(&mut attributes);
        result
    }
}

fn check(status: c_int) -> io::Result<()> {
    match status {
        0 => Ok(()),
        error => Err(io::Error::from_raw_os_error(error)),
    }
}

fn c_string(value: OsString) -> io::Result<CString> {
    CString::new(value.into_vec()).map_err(io::Error::other)
}

fn null_terminated(values: &[CString]) -> Vec<*mut c_char> {
    values
        .iter()
        .map(|value| value.as_ptr().cast_mut())
        .chain(std::iter::once(std::ptr::null_mut()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::outlives_handoff;

    #[test]
    fn a_handoff_keeps_only_a_responsible_process_that_outlives_it() {
        let (own, old_server, terminal) = (30, 20, 10);
        assert!(outlives_handoff(terminal, own, old_server));
        assert!(!outlives_handoff(old_server, own, old_server));
        assert!(!outlives_handoff(own, own, old_server), "already exited");
        assert!(!outlives_handoff(-1, own, old_server), "lookup failed");
    }
}
