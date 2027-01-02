//! Runtime `libloading` wrapper around `libpam.so.0`.
//! Compiles with zero `libpam-devel` headers installed and refuses authentication
//! loudly if `libpam.so.0` is absent at runtime (never fakes a login).

use libloading::{Library, Symbol};
use std::cell::Cell;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::ptr;

const PAM_SUCCESS: c_int = 0;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_NEW_AUTHTOK_REQD: c_int = 12;
const PAM_CONV_ERR: c_int = 19;

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

type PamConvFn = unsafe extern "C" fn(
    num_msg: c_int,
    msg: *mut *const PamMessage,
    resp: *mut *mut PamResponse,
    appdata_ptr: *mut c_void,
) -> c_int;

#[repr(C)]
struct PamConv {
    conv: Option<PamConvFn>,
    appdata_ptr: *mut c_void,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthOutcome {
    Success,
    AuthFailed,
    PasswordChangeRequired,
    PasswordChanged,
    Unavailable,
}

struct Secret(Vec<u8>);

impl Secret {
    fn new(value: &str) -> Result<Self, String> {
        if value.as_bytes().contains(&0) {
            return Err("password contains NUL byte".into());
        }
        let mut bytes = Vec::with_capacity(value.len() + 1);
        bytes.extend_from_slice(value.as_bytes());
        bytes.push(0);
        Ok(Self(bytes))
    }

    fn as_ptr(&self) -> *const c_char {
        self.0.as_ptr().cast()
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        for b in &mut self.0 {
            unsafe { ptr::write_volatile(b, 0) };
        }
    }
}

struct ConvState {
    password: Secret,
    replacement: Option<Secret>,
    changing: Cell<bool>,
    username: CString,
}

impl ConvState {
    fn answer(&self, prompt: &str) -> *const c_char {
        if self.changing.get() && !prompt.contains("current") && !prompt.contains("old") {
            if let Some(new) = &self.replacement {
                return new.as_ptr();
            }
        }
        self.password.as_ptr()
    }
}

unsafe extern "C" fn pam_conv_callback(
    num_msg: c_int,
    msg: *mut *const PamMessage,
    resp: *mut *mut PamResponse,
    appdata_ptr: *mut c_void,
) -> c_int {
    if num_msg <= 0 || msg.is_null() || resp.is_null() || appdata_ptr.is_null() {
        return PAM_CONV_ERR;
    }
    let state = &*(appdata_ptr as *const ConvState);
    let count = num_msg as usize;
    let out = libc::calloc(count, std::mem::size_of::<PamResponse>()) as *mut PamResponse;
    if out.is_null() {
        return PAM_CONV_ERR;
    }
    for i in 0..count {
        let pm = *msg.add(i);
        if pm.is_null() {
            continue;
        }
        let style = (*pm).msg_style;
        let prompt = if !(*pm).msg.is_null() {
            CStr::from_ptr((*pm).msg)
                .to_string_lossy()
                .to_ascii_lowercase()
        } else {
            String::new()
        };
        let answer = if style == PAM_PROMPT_ECHO_OFF {
            Some(state.answer(&prompt))
        } else if style == PAM_PROMPT_ECHO_ON
            && (prompt.contains("login") || prompt.contains("user"))
        {
            Some(state.username.as_ptr())
        } else {
            None
        };
        if let Some(src) = answer {
            let dup = libc::strdup(src);
            if dup.is_null() {
                for j in 0..i {
                    libc::free((*out.add(j)).resp as *mut c_void);
                }
                libc::free(out as *mut c_void);
                return PAM_CONV_ERR;
            }
            (*out.add(i)).resp = dup;
        }
    }
    *resp = out;
    PAM_SUCCESS
}

/// Authenticate `username` with `password` against PAM service `service`.
/// Returns `AuthOutcome::Unavailable` if `libpam.so.0` cannot be opened.
pub fn authenticate(service: &str, username: &str, password: &str) -> Result<AuthOutcome, String> {
    transaction(service, username, password, None, None)
}

pub const DIRECTORY_SERVICE: &str = "finn-login-directory";

pub fn authenticate_directory(
    username: &str,
    password: &str,
    issued: &mut dyn FnMut(),
) -> Result<AuthOutcome, String> {
    transaction(DIRECTORY_SERVICE, username, password, None, Some(issued))
}

pub fn change_expired(
    service: &str,
    username: &str,
    old: &str,
    new: &str,
) -> Result<AuthOutcome, String> {
    if old.is_empty() || new.len() < 8 || old == new {
        return Ok(AuthOutcome::AuthFailed);
    }
    transaction(service, username, old, Some(new), None)
}

fn transaction(
    service: &str,
    username: &str,
    password: &str,
    replacement: Option<&str>,
    issued: Option<&mut dyn FnMut()>,
) -> Result<AuthOutcome, String> {
    let lib = unsafe { Library::new("libpam.so.0") }
        .map_err(|e| format!("libpam.so.0 unavailable (refusing authentication): {e}"))?;

    type PamStartFn = unsafe extern "C" fn(
        *const c_char,
        *const c_char,
        *const PamConv,
        *mut *mut c_void,
    ) -> c_int;
    type PamOpFn = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
    type PamEndFn = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
    type PamGetItemFn = unsafe extern "C" fn(*const c_void, c_int, *mut *const c_void) -> c_int;
    type PamGetEnvFn = unsafe extern "C" fn(*mut c_void, *const c_char) -> *const c_char;
    let get_env: Symbol<PamGetEnvFn> =
        unsafe { lib.get(b"pam_getenv\0") }.map_err(|e| format!("missing pam_getenv: {e}"))?;

    let pam_start: Symbol<PamStartFn> =
        unsafe { lib.get(b"pam_start\0") }.map_err(|e| format!("missing pam_start symbol: {e}"))?;
    let pam_authenticate: Symbol<PamOpFn> = unsafe { lib.get(b"pam_authenticate\0") }
        .map_err(|e| format!("missing pam_authenticate symbol: {e}"))?;
    let pam_acct_mgmt: Symbol<PamOpFn> = unsafe { lib.get(b"pam_acct_mgmt\0") }
        .map_err(|e| format!("missing pam_acct_mgmt symbol: {e}"))?;
    let pam_end: Symbol<PamEndFn> =
        unsafe { lib.get(b"pam_end\0") }.map_err(|e| format!("missing pam_end symbol: {e}"))?;
    let pam_get_item: Symbol<PamGetItemFn> = unsafe { lib.get(b"pam_get_item\0") }
        .map_err(|e| format!("missing pam_get_item symbol: {e}"))?;

    let c_service = CString::new(service).map_err(|_| "invalid PAM service name")?;
    let c_user = CString::new(username).map_err(|_| "invalid username")?;
    let change = if replacement.is_some() {
        let update: Symbol<PamOpFn> = unsafe { lib.get(b"pam_chauthtok\0") }
            .map_err(|e| format!("missing pam_chauthtok: {e}"))?;
        Some(update)
    } else {
        None
    };

    let state = ConvState {
        password: Secret::new(password)?,
        replacement: replacement.map(Secret::new).transpose()?,
        changing: Cell::new(false),
        username: c_user.clone(),
    };
    let conv = PamConv {
        conv: Some(pam_conv_callback),
        appdata_ptr: (&state as *const ConvState) as *mut c_void,
    };

    let mut pamh: *mut c_void = ptr::null_mut();
    let rc_start = unsafe { pam_start(c_service.as_ptr(), c_user.as_ptr(), &conv, &mut pamh) };
    if rc_start != PAM_SUCCESS || pamh.is_null() {
        return Err(format!("pam_start failed with code {rc_start}"));
    }

    let rc_auth = unsafe { pam_authenticate(pamh, 0) };
    if let Some(issued) = issued {
        // A provider can issue a ticket before account policy denies access.
        let cache = unsafe { get_env(pamh, c"KRB5CCNAME".as_ptr()) };
        if !cache.is_null() && unsafe { CStr::from_ptr(cache) } == c"KCM:" {
            issued();
        }
    }
    let outcome = if rc_auth != PAM_SUCCESS {
        (rc_auth, AuthOutcome::AuthFailed)
    } else {
        let rc_acct = unsafe { pam_acct_mgmt(pamh, 0) };
        // A module may canonicalize or change PAM_USER. Only the identity
        // checked against local account policy may own the resulting desktop.
        const PAM_USER: c_int = 2;
        let mut user = ptr::null();
        let same_user = unsafe {
            pam_get_item(pamh, PAM_USER, &mut user) == PAM_SUCCESS
                && !user.is_null()
                && CStr::from_ptr(user.cast()) == c_user.as_c_str()
        };
        match rc_acct {
            _ if !same_user => (rc_acct, AuthOutcome::AuthFailed),
            PAM_SUCCESS => (rc_acct, AuthOutcome::Success),
            PAM_NEW_AUTHTOK_REQD => {
                if let Some(update) = change {
                    // pam_unix can ask for the current secret during its preliminary
                    // pass even after pam_authenticate has verified it.
                    const PAM_CHANGE_EXPIRED_AUTHTOK: c_int = 0x20;
                    state.changing.set(true);
                    let rc = unsafe { update(pamh, PAM_CHANGE_EXPIRED_AUTHTOK) };
                    state.changing.set(false);
                    (
                        rc,
                        if rc == PAM_SUCCESS {
                            AuthOutcome::PasswordChanged
                        } else {
                            AuthOutcome::AuthFailed
                        },
                    )
                } else {
                    (rc_acct, AuthOutcome::PasswordChangeRequired)
                }
            }
            _ => (rc_acct, AuthOutcome::AuthFailed),
        }
    };
    unsafe {
        let _ = pam_end(pamh, outcome.0);
    }
    Ok(outcome.1)
}

#[test]
fn change_prompts_are_phase_specific() {
    let state = ConvState {
        password: Secret::new("old").unwrap(),
        replacement: Some(Secret::new("replacement").unwrap()),
        username: CString::new("qa").unwrap(),
        changing: Cell::new(false),
    };
    assert_eq!(state.answer("password:"), state.password.as_ptr());
    state.changing.set(true);
    for prompt in ["current password:", "old password:"] {
        assert_eq!(state.answer(prompt), state.password.as_ptr());
    }
    for prompt in ["new password:", "retype new password:"] {
        assert_eq!(
            state.answer(prompt),
            state.replacement.as_ref().unwrap().as_ptr()
        );
    }
}
