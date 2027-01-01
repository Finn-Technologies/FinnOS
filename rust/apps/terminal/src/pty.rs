//! Pure-Rust PTY lifecycle via `libc::openpty` + `fork` + `execvp` (zero `libvte` dependency).

use std::{
    ffi::CString,
    io,
    os::unix::io::RawFd,
    path::PathBuf,
    ptr,
};

pub struct PtySession {
    pub master_fd: RawFd,
    child_pid: libc::pid_t,
    reaped: std::cell::Cell<bool>,
}

impl PtySession {
    pub fn spawn(cols: u16, rows: u16) -> io::Result<Self> {
        Self::spawn_in(cols, rows, None, "FinnOS")
    }

    pub fn spawn_in(cols: u16, rows: u16, workdir: Option<PathBuf>, theme: &str) -> io::Result<Self> {
        let mut master: RawFd = -1;
        let mut slave: RawFd = -1;
        let mut ws = libc::winsize {
            ws_row: rows.max(2),
            ws_col: cols.max(2),
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let rc = unsafe {
            libc::openpty(&mut master, &mut slave, ptr::null_mut(), ptr::null_mut(), &mut ws)
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }

        let shell = std::env::var("SHELL")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/bin/sh".into());
        let shell_c = CString::new(shell.clone()).unwrap_or_else(|_| CString::new("/bin/sh").unwrap());
        let term_c = CString::new("TERM=xterm-256color").unwrap();
        let colorterm_c = CString::new("COLORTERM=truecolor").unwrap();
        let theme_c = CString::new(format!("FINN_TERM_THEME={theme}")).ok();
        let argv_shell = format!("-{}", shell.rsplit('/').next().unwrap_or("sh"));
        let arg0_c = CString::new(argv_shell).unwrap_or_else(|_| CString::new("sh").unwrap());
        let work_c = workdir
            .and_then(|p| CString::new(p.to_string_lossy().as_bytes().to_vec()).ok());

        let pid = unsafe { libc::fork() };
        if pid < 0 {
            let err = io::Error::last_os_error();
            unsafe {
                libc::close(master);
                libc::close(slave);
            }
            return Err(err);
        }
        if pid == 0 {
            unsafe {
                libc::close(master);
                libc::setsid();
                libc::ioctl(slave, libc::TIOCSCTTY as _, 0);
                libc::dup2(slave, 0);
                libc::dup2(slave, 1);
                libc::dup2(slave, 2);
                if slave > 2 {
                    libc::close(slave);
                }
                libc::putenv(term_c.as_ptr() as *mut libc::c_char);
                libc::putenv(colorterm_c.as_ptr() as *mut libc::c_char);
                if let Some(ref tc) = theme_c {
                    libc::putenv(tc.as_ptr() as *mut libc::c_char);
                }
                if let Some(ref wc) = work_c {
                    libc::chdir(wc.as_ptr());
                }
                let argv = [arg0_c.as_ptr(), ptr::null()];
                libc::execvp(shell_c.as_ptr(), argv.as_ptr());
                libc::_exit(127);
            }
        }

        unsafe {
            libc::close(slave);
            let flags = libc::fcntl(master, libc::F_GETFL);
            if flags >= 0 {
                libc::fcntl(master, libc::F_SETFL, flags | libc::O_NONBLOCK);
            }
        }

        Ok(Self {
            master_fd: master,
            child_pid: pid,
            reaped: std::cell::Cell::new(false),
        })
    }

    pub fn cwd(&self) -> Option<PathBuf> {
        std::fs::read_link(format!("/proc/{}/cwd", self.child_pid)).ok()
    }

    pub fn read_available(&self, buf: &mut [u8]) -> io::Result<Option<usize>> {
        let n = unsafe { libc::read(self.master_fd, buf.as_mut_ptr() as *mut _, buf.len()) };
        if n > 0 {
            Ok(Some(n as usize))
        } else if n == 0 {
            Ok(Some(0))
        } else {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::WouldBlock || err.raw_os_error() == Some(libc::EIO) {
                Ok(None)
            } else {
                Err(err)
            }
        }
    }

    pub fn write_all(&self, mut data: &[u8]) {
        while !data.is_empty() {
            let n = unsafe { libc::write(self.master_fd, data.as_ptr() as *const _, data.len()) };
            if n > 0 {
                data = &data[n as usize..];
            } else if n < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            } else {
                break;
            }
        }
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let ws = libc::winsize {
            ws_row: rows.max(2),
            ws_col: cols.max(2),
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        unsafe {
            libc::ioctl(self.master_fd, libc::TIOCSWINSZ as _, &ws);
        }
    }

    pub fn try_reap(&self) -> Option<i32> {
        if self.reaped.get() {
            return None;
        }
        let mut status: libc::c_int = 0;
        let rc = unsafe { libc::waitpid(self.child_pid, &mut status, libc::WNOHANG) };
        if rc == self.child_pid {
            self.reaped.set(true);
            // WIFEXITED / WEXITSTATUS
            if status & 0x7f == 0 {
                Some((status >> 8) & 0xff)
            } else {
                Some(128 + (status & 0x7f))
            }
        } else {
            None
        }
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.master_fd);
            if self.reaped.get() {
                return;
            }
            libc::kill(self.child_pid, libc::SIGHUP);
            let mut status: libc::c_int = 0;
            libc::waitpid(self.child_pid, &mut status, libc::WNOHANG);
        }
    }
}
