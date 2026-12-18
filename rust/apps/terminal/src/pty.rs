//! Pure-Rust PTY lifecycle via `libc::openpty` + `fork` + `execvp` (zero `libvte` dependency).

use std::{
    ffi::CString,
    io,
    os::unix::io::RawFd,
    ptr,
};

pub struct PtySession {
    pub master_fd: RawFd,
    child_pid: libc::pid_t,
}

impl PtySession {
    pub fn spawn(cols: u16, rows: u16) -> io::Result<Self> {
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
                let argv = [shell_c.as_ptr(), ptr::null()];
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
        })
    }

    pub fn read_available(&self, buf: &mut [u8]) -> io::Result<Option<usize>> {
        let n = unsafe { libc::read(self.master_fd, buf.as_mut_ptr() as *mut _, buf.len()) };
        if n > 0 {
            Ok(Some(n as usize))
        } else if n == 0 {
            Ok(Some(0)) // EOF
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

    pub fn try_reap(&self) -> bool {
        let mut status: libc::c_int = 0;
        let rc = unsafe { libc::waitpid(self.child_pid, &mut status, libc::WNOHANG) };
        rc == self.child_pid
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        unsafe {
            libc::kill(self.child_pid, libc::SIGHUP);
            libc::close(self.master_fd);
            let mut status: libc::c_int = 0;
            libc::waitpid(self.child_pid, &mut status, libc::WNOHANG);
        }
    }
}
