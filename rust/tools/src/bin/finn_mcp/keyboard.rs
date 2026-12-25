//! Map printable keys using the layout reported for this desktop action batch.
//! Resolve all keys before sending input so a missing symbol cannot leave a
//! partial command in a terminal.
use std::collections::BTreeMap;

pub(super) type Codes = BTreeMap<char, (i32, i32)>;

pub(super) fn codes(layout: &str, variant: &str) -> Result<Codes, &'static str> {
    if layout == "us" && variant.is_empty() {
        return Ok((' '..='~')
            .chain(['\t', '\n'])
            .filter_map(|ch| super::ascii_us_evdev(ch).map(|key| (ch, key)))
            .collect());
    }
    if layout.is_empty() {
        return Err("Desktop has no keyboard layout");
    }
    if layout.contains(',') || variant.contains(',') {
        return Err("Desktop did not identify a single active keyboard group");
    }
    #[cfg(target_os = "linux")]
    return from_xkb(layout, variant);
    #[cfg(not(target_os = "linux"))]
    Err("Keyboard layout lookup requires Linux")
}

#[cfg(target_os = "linux")]
fn from_xkb(layout: &str, variant: &str) -> Result<Codes, &'static str> {
    use std::{ffi::CString, ptr};
    use xkbcommon_dl as xkb;

    let api = xkb::xkbcommon_option().ok_or("libxkbcommon unavailable")?;
    let layout = CString::new(layout).map_err(|_| "Invalid layout")?;
    let variant = CString::new(variant).map_err(|_| "Invalid variant")?;
    let names = xkb::xkb_rule_names {
        rules: ptr::null(),
        model: ptr::null(),
        layout: layout.as_ptr(),
        variant: variant.as_ptr(),
        options: c"".as_ptr(),
    };
    let mut keys = Codes::from([('\t', (15, 0)), ('\n', (28, 0))]);
    // SAFETY: the C strings live through compilation. Each successful XKB
    // constructor retains its parent, so our reference can be dropped immediately.
    unsafe {
        let ctx = (api.xkb_context_new)(xkb::xkb_context_flags::XKB_CONTEXT_NO_ENVIRONMENT_NAMES);
        if ctx.is_null() {
            return Err("Cannot initialize XKB");
        }
        let map = (api.xkb_keymap_new_from_names)(
            ctx,
            &names,
            xkb::xkb_keymap_compile_flags::XKB_KEYMAP_COMPILE_NO_FLAGS,
        );
        (api.xkb_context_unref)(ctx);
        if map.is_null() {
            return Err("Cannot compile desktop keyboard layout");
        }
        let state = (api.xkb_state_new)(map);
        (api.xkb_keymap_unref)(map);
        if state.is_null() {
            return Err("Cannot initialize keyboard state");
        }
        // Prefer normal alphanumeric keys over the keypad. Wayland sends
        // evdev codes, whereas XKB keycodes include the eight reserved slots.
        for (mods, mask) in [(0, 0), (1, 1), (16, 128), (17, 129)] {
            (api.xkb_state_update_mask)(state, mask, 0, 0, 0, 0, 0);
            for code in (2..=13)
                .chain(16..=27)
                .chain(30..=41)
                .chain(43..=53)
                .chain([57, 86])
            {
                let cp = (api.xkb_state_key_get_utf32)(state, code + 8);
                if let Some(ch) = char::from_u32(cp).filter(|ch| !ch.is_control()) {
                    keys.entry(ch).or_insert((code as i32, mods));
                }
            }
        }
        (api.xkb_state_unref)(state);
    }
    Ok(keys)
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn german_keys_include_shift_altgr_and_variant() {
    let keys = codes("de", "nodeadkeys").unwrap();
    assert_eq!(keys[&'y'], (44, 0));
    assert_eq!(keys[&'Z'], (21, 1));
    assert_eq!(keys[&'@'], (16, 16));
    assert_eq!(keys[&'ü'], (26, 0));
    assert_eq!(keys[&'>'], (86, 1));
    assert_eq!(keys[&'^'], (41, 0));
    assert!(!codes("de", "").unwrap().contains_key(&'^'));
    assert!(codes("us,de", "").is_err());
    assert!(codes("", "").is_err());
}
