//! Runtime `libloading` wrapper around `libpam.so.0`.
//! Compiles with zero `libpam-devel` headers installed and refuses authentication
//! loudly if `libpam.so.0` is absent at runtime (never fakes a login).

use libloading::{Library, Symbol};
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
    Unavailable,
}

struct ConvState {
    password: CString,
    username: CString,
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
            CStr::from_ptr((*pm).msg).to_string_lossy().to_ascii_lowercase()
        } else {
            String::new()
        };
        let answer = if style == PAM_PROMPT_ECHO_OFF && prompt.contains("password") {
            Some(state.password.as_ptr())
        } else if style == PAM_PROMPT_ECHO_ON && (prompt.contains("login") || prompt.contains("user")) {
            Some(state.username.as_ptr())
        } else if style == PAM_PROMPT_ECHO_OFF {
            Some(state.password.as_ptr())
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
    let lib = unsafe { Library::new("libpam.so.0") }
        .map_err(|e| format!("libpam.so.0 unavailable (refusing authentication): {e}"))?;

    type PamStartFn = unsafe extern "C" fn(*const c_char, *const c_char, *const PamConv, *mut *mut c_void) -> c_int;
    type PamOpFn = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
    type PamEndFn = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
    type PamGetItemFn = unsafe extern "C" fn(*const c_void, c_int, *mut *const c_void) -> c_int;

    let pam_start: Symbol<PamStartFn> = unsafe { lib.get(b"pam_start\0") }
        .map_err(|e| format!("missing pam_start symbol: {e}"))?;
    let pam_authenticate: Symbol<PamOpFn> = unsafe { lib.get(b"pam_authenticate\0") }
        .map_err(|e| format!("missing pam_authenticate symbol: {e}"))?;
    let pam_acct_mgmt: Symbol<PamOpFn> = unsafe { lib.get(b"pam_acct_mgmt\0") }
        .map_err(|e| format!("missing pam_acct_mgmt symbol: {e}"))?;
    let pam_end: Symbol<PamEndFn> = unsafe { lib.get(b"pam_end\0") }
        .map_err(|e| format!("missing pam_end symbol: {e}"))?;
    let pam_get_item: Symbol<PamGetItemFn> = unsafe { lib.get(b"pam_get_item\0") }
        .map_err(|e| format!("missing pam_get_item symbol: {e}"))?;

    let c_service = CString::new(service).map_err(|_| "invalid PAM service name")?;
    let c_user = CString::new(username).map_err(|_| "invalid username")?;
    let c_pass = CString::new(password).map_err(|_| "password contains NUL byte")?;

    let state = ConvState {
        password: c_pass,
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
            PAM_NEW_AUTHTOK_REQD => (rc_acct, AuthOutcome::PasswordChangeRequired),
            _ => (rc_acct, AuthOutcome::AuthFailed),
        }
    };
    unsafe {
        let _ = pam_end(pamh, outcome.0);
    }
    Ok(outcome.1)
}
