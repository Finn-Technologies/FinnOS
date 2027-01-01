//! Route the authenticated virtual seat to Wayland resources owned by the hit client.
use super::{ClientConn, CompositorState, ObjKind, WireBuf};
use finn_comp_core::Target;
use std::os::fd::AsRawFd;

pub(super) enum Action {
    Pointer(i32, i32, u32, i32),
    Key(u32, u32),
}

pub(super) struct Request {
    pub reply: u32,
    pub action: Action,
}

// A process may host multiple test displays. Never reuse another seat's map.
pub(crate) fn keymap(state: &CompositorState) -> Option<&[u8]> {
    state
        .keymap
        .get_or_init(|| {
            let mut cmd = std::process::Command::new("xkbcli");
            cmd.args(["compile-keymap", "--layout", &state.keyboard_layout])
                .env_remove("XKB_DEFAULT_VARIANT")
                .env_remove("XKB_DEFAULT_OPTIONS")
                .env_remove("XKB_DEFAULT_MODEL")
                .env_remove("XKB_DEFAULT_RULES");
            if !state.keyboard_variant.is_empty() {
                cmd.args(["--variant", &state.keyboard_variant]);
            }
            let output = cmd.output().ok()?;
            if !output.status.success() || !output.stdout.starts_with(b"xkb_keymap") {
                return None;
            }
            let mut bytes = output.stdout;
            bytes.push(0);
            Some(bytes)
        })
        .as_deref()
}

impl ClientConn {
    pub(super) fn bind_keyboard(&mut self, id: u32, version: u32, state: &CompositorState) {
        let Some(map) = keymap(state) else {
            return self.send_error(id, 0, "XKB keymap unavailable");
        };
        let Ok(fd) = super::create_memfd(map) else {
            return self.send_error(id, 0, "Cannot share XKB keymap");
        };
        self.objects.insert(id, ObjKind::Keyboard(None));
        let mut event = WireBuf::new(id, 0);
        event.u32(1);
        event.u32(map.len() as u32);
        self.send(event.finish(), &[fd.as_raw_fd()]);
        if version >= 4 {
            self.event(id, 5, &[25, 600]);
        }
    }

    fn event(&mut self, id: u32, opcode: u16, words: &[u32]) {
        let mut msg = WireBuf::new(id, opcode);
        for &word in words {
            msg.u32(word);
        }
        self.send(msg.finish(), &[]);
    }

    fn serial_event(&mut self, id: u32, opcode: u16, words: &[u32]) {
        let mut msg = WireBuf::new(id, opcode);
        let serial = self.next_serial();
        if matches!(self.objects.get(&id), Some(ObjKind::Keyboard(_)) if matches!(opcode, 1 | 3 | 4))
            || matches!(self.objects.get(&id), Some(ObjKind::Pointer(..)) if opcode == 3)
        {
            self.selection.record(serial);
        }
        msg.u32(serial);
        for &word in words {
            msg.u32(word);
        }
        self.send(msg.finish(), &[]);
    }

    pub(super) fn surface_for(&self, window: Option<u64>) -> Option<u32> {
        let wid = window?;
        self.objects.iter().find_map(|(&id, object)| match object {
            ObjKind::Surface { window_id: Some(w) } if *w == wid => Some(id),
            _ => None,
        })
    }

    fn focus_keys(&mut self, window: Option<u64>) -> Vec<u32> {
        let target = self.surface_for(window);
        self.selection.focus(target);
        let mut active = Vec::new();
        let mut changes = Vec::new();
        for (&id, object) in &mut self.objects {
            if let ObjKind::Keyboard(last) = object {
                if target != *last {
                    changes.push((id, *last));
                    *last = target;
                }
                if target.is_some() {
                    active.push(id);
                }
            }
        }
        for (id, prev) in changes {
            if let Some(old) = prev {
                if self.surfaces.contains_key(&old) {
                    self.serial_event(id, 2, &[old]);
                }
            }
            if let Some(surface) = target {
                self.serial_event(id, 1, &[surface, 0]);
                self.serial_event(id, 4, &[0, 0, 0, 0]);
            }
        }
        active
    }

    fn pointer(
        &mut self,
        target: Option<(u64, u32, u32)>,
        button: u32,
        scroll: i32,
        time: u32,
    ) -> bool {
        let surface = self.surface_for(target.map(|t| t.0));
        let mut pointers = Vec::new();
        for (&id, object) in &mut self.objects {
            if let ObjKind::Pointer(version, last) = object {
                if last.is_some() || surface.is_some() {
                    pointers.push((id, *version, *last));
                    *last = surface;
                }
            }
        }
        let mut sent = false;
        for (id, version, previous) in pointers {
            if previous != surface {
                if let Some(old) = previous.filter(|s| self.surfaces.contains_key(s)) {
                    self.serial_event(id, 1, &[old]);
                }
            }
            if let (Some(s), Some((_, x, y))) = (surface, target) {
                if previous != surface {
                    self.serial_event(id, 0, &[s, x, y]);
                }
                self.event(id, 2, &[time, x, y]);
                if button != 0 {
                    let code = match button {
                        1 => 0x110,
                        2 => 0x111,
                        _ => 0x112,
                    };
                    self.serial_event(id, 3, &[time, code, 1]);
                    self.serial_event(id, 3, &[time, code, 0]);
                }
                if scroll != 0 {
                    if version >= 5 {
                        self.event(id, 6, &[0]);
                        self.event(id, 8, &[0, (-scroll) as u32]);
                    }
                    self.event(id, 4, &[time, 0, (-scroll * 10 * 256) as u32]);
                }
                sent = !self.dead;
            }
            if version >= 5 {
                self.event(id, 5, &[]);
            }
        }
        sent
    }
}

pub(super) fn focused(state: &CompositorState) -> Option<u64> {
    state
        .windows
        .iter()
        .find(|w| {
            !state.session_locked
                && w.mapped
                && w.focused
                && !w.minimized
                && (w.desktop == Some(state.current_desktop) || w.accepts_overlay_keys())
        })
        .map(|w| w.id.get())
}

pub(super) fn sync_focus(clients: &mut [ClientConn], state: &CompositorState) {
    let focus = focused(state);
    for client in clients {
        if state.desktop_protocol_allowed(client.peer_uid) {
            client.focus_keys(focus);
        } else {
            client.focus_keys(None);
            client.pointer(None, 0, 0, 0);
        }
    }
}

pub(super) fn route(
    clients: &mut [ClientConn],
    state: &mut CompositorState,
    action: Action,
    time: u32,
) -> &'static str {
    match action {
        Action::Pointer(x, y, button, scroll) => {
            let target = match state.hit_test_at(x as f64, y as f64) {
                Some((id, Target::Client { x, y })) => Some((
                    id.get(),
                    (x * 256.).round() as u32,
                    (y * 256.).round() as u32,
                )),
                _ => None,
            };
            if let Some((id, _, _)) = target {
                if button != 0 && state.focus_clicked(id) {
                    let _ = state.write_windows_tsv();
                    sync_focus(clients, state);
                }
            }
            let mut delivered = false;
            for c in clients {
                if state.desktop_protocol_allowed(c.peer_uid) {
                    delivered |= c.pointer(target, button, scroll, time);
                }
            }
            if !delivered && (button != 0 || scroll != 0) {
                return "No pointer target";
            }
        }
        Action::Key(code, mask) => {
            let focus = focused(state);
            if !state.session_locked && mask == 6 && matches!(code, 105 | 106) {
                // Ctrl+Alt+Left/Right: keep the outermost workspace at its edge.
                let next = if code == 105 {
                    state.current_desktop.saturating_sub(1)
                } else {
                    state.current_desktop.saturating_add(1)
                };
                state.switch_desktop(next);
                let _ = state.write_windows_tsv();
                return "";
            }
            if let Some(id) = focus.filter(|id| state.find_window(*id).is_some_and(|w| w.desktop.is_some())) {
                if mask == 4 && code == 62 {
                    state.pending_close = Some(id);
                    return "";
                }
                if matches!(mask, 4 | 5) && code == 15 {
                    // Cycle in stable creation order even as raising changes Z order.
                    let candidates = state.windows.iter().filter(|w| {
                        w.mapped && !w.minimized && w.desktop == Some(state.current_desktop)
                            && w.id.get() != id
                    }).map(|w| w.id.get());
                    let next = if mask == 4 {
                        candidates.min_by_key(|other| other.wrapping_sub(id))
                    } else {
                        candidates.min_by_key(|other| id.wrapping_sub(*other))
                    };
                    if let Some(next) = next {
                        state.focus_window(next);
                        let _ = state.write_windows_tsv();
                    }
                    return "";
                }
            }
            let mut delivered = false;
            for c in clients {
                if !state.desktop_protocol_allowed(c.peer_uid) {
                    continue;
                }
                for id in c.focus_keys(focus) {
                    // XKB Shift, Control, Mod1, Mod4, Mod5 in the evdev map.
                    let mods = (mask & 1) | ((mask & 6) << 1) | ((mask & 24) << 3);
                    if mods != 0 {
                        c.serial_event(id, 4, &[mods, 0, 0, 0]);
                    }
                    c.serial_event(id, 3, &[time, code, 1]);
                    c.serial_event(id, 3, &[time, code, 0]);
                    if mods != 0 {
                        c.serial_event(id, 4, &[0, 0, 0, 0]);
                    }
                    delivered |= !c.dead;
                }
            }
            if !delivered {
                return "No keyboard target";
            }
        }
    }
    ""
}
