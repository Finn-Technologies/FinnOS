//! Winit delivers button presses without their timestamps. Two clicks far
//! apart can arrive in one dispatch after a slow paint. Keep just the times
//! of primary presses on our surface for click counting. Copy also needs
//! a recent serial while this same surface has keyboard focus.
use super::Events;
use std::collections::VecDeque;
use wayland_client::{
    globals::GlobalList,
    protocol::{
        wl_keyboard::{self, WlKeyboard},
        wl_pointer::{self, WlPointer},
        wl_seat::{self, WlSeat},
        wl_surface::WlSurface,
    },
    Connection, Dispatch, Proxy, QueueHandle, WEnum,
};

const BTN_LEFT: u32 = 0x110;

pub(super) struct Seat {
    pub(super) name: u32,
    pub(super) seat: WlSeat,
    surface: WlSurface,
    pointer: Option<WlPointer>,
    keyboard: Option<WlKeyboard>,
    pub(super) serial: Option<u32>,
    inside: bool,
    times: PressTimes,
}

impl Seat {
    pub(super) fn bind(
        globals: &GlobalList,
        qh: &QueueHandle<Events>,
        surface: &WlSurface,
    ) -> Option<Self> {
        // Winit does not identify the seat. Never mix clipboard offers
        // or pointer timestamps from multiple seats.
        let name = globals.contents().with_list(|list| {
            let mut seats = list.iter().filter(|g| g.interface == "wl_seat");
            let seat = seats.next()?;
            seats.next().is_none().then_some(seat.name)
        })?;
        Some(Self {
            name,
            seat: globals.bind(qh, 1..=5, ()).ok()?,
            surface: surface.clone(),
            pointer: None,
            keyboard: None,
            serial: None,
            inside: false,
            times: PressTimes::default(),
        })
    }

    pub(super) fn press_time(&mut self) -> Option<u32> {
        self.pointer.as_ref()?;
        self.times.pop()
    }

    fn drop_keyboard(&mut self) {
        if let Some(keyboard) = self.keyboard.take() {
            if keyboard.version() >= 3 {
                keyboard.release();
            }
        }
        self.serial = None;
    }

    fn drop_pointer(&mut self) {
        if let Some(pointer) = self.pointer.take() {
            if pointer.version() >= 3 {
                pointer.release();
            }
        }
        self.inside = false;
        self.times = PressTimes::default();
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.drop_keyboard();
        self.drop_pointer();
        if self.seat.version() >= 5 {
            self.seat.release();
        }
    }
}

impl Dispatch<WlSeat, ()> for Events {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let copy = state.sender().is_some();
        let Some(s) = state.seat.as_mut() else { return };
        if let wl_seat::Event::Capabilities { capabilities } = event {
            let caps = match capabilities {
                WEnum::Value(caps) => caps,
                WEnum::Unknown(bits) => wl_seat::Capability::from_bits_truncate(bits),
            };
            if caps.contains(wl_seat::Capability::Pointer) {
                s.pointer.get_or_insert_with(|| seat.get_pointer(qh, ()));
            } else {
                s.drop_pointer();
            }
            if copy && caps.contains(wl_seat::Capability::Keyboard) {
                s.keyboard.get_or_insert_with(|| seat.get_keyboard(qh, ()));
            } else {
                s.drop_keyboard();
            }
        }
    }
}

impl Dispatch<WlKeyboard, ()> for Events {
    fn event(
        state: &mut Self,
        keyboard: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(s) = state.seat.as_mut() else { return };
        if s.keyboard.as_ref() != Some(keyboard) {
            return;
        }
        use wl_keyboard::Event;
        match event {
            Event::Enter {
                surface, serial, ..
            } => {
                s.serial = (surface == s.surface).then_some(serial);
            }
            Event::Leave { .. } => s.serial = None,
            Event::Key { serial, .. } | Event::Modifiers { serial, .. } if s.serial.is_some() => {
                s.serial = Some(serial);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for Events {
    fn event(
        state: &mut Self,
        pointer: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(s) = state.seat.as_mut() else { return };
        if s.pointer.as_ref() != Some(pointer) {
            return;
        }
        match event {
            wl_pointer::Event::Enter { surface, .. } => s.inside = surface == s.surface,
            wl_pointer::Event::Leave { .. } => s.inside = false,
            wl_pointer::Event::Button {
                button,
                state,
                time,
                serial,
            } if s.inside => {
                if s.serial.is_some() {
                    s.serial = Some(serial);
                }
                if button == BTN_LEFT && state == WEnum::Value(wl_pointer::ButtonState::Pressed) {
                    s.times.push(time);
                }
            }
            _ => {}
        }
    }
}

#[derive(Default)]
struct PressTimes {
    times: VecDeque<u32>,
    skipped: usize,
    late: usize,
}

impl PressTimes {
    fn push(&mut self, time: u32) {
        // The two protocol queues can dispatch in either order. Winit
        // already handled this press using its local delivery time.
        if self.late != 0 {
            self.late -= 1;
            return;
        }
        // A backlog must not shift subsequent timestamps onto older events.
        if self.times.len() == 32 {
            self.times.pop_front();
            self.skipped = self.skipped.saturating_add(1);
        }
        self.times.push_back(time);
    }

    fn pop(&mut self) -> Option<u32> {
        if self.skipped != 0 {
            self.skipped -= 1;
            return None;
        }
        if self.times.is_empty() {
            self.late = self.late.saturating_add(1);
        }
        self.times.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_timestamps_do_not_slide_forward_to_the_next_pair() {
        let mut times = PressTimes::default();
        times.push(100);
        assert_eq!(times.pop(), Some(100));
        assert_eq!(times.pop(), None);
        times.push(120);
        times.push(900);
        times.push(901);
        assert_eq!(times.pop(), Some(900));
        assert_eq!(times.pop(), Some(901));
        for _ in 0..2 {
            assert_eq!(times.pop(), None);
        }
        for t in [1100, 1300, 1800] {
            times.push(t);
        }
        assert_eq!(times.pop(), Some(1800));
    }

    #[test]
    fn a_long_backlog_preserves_the_mapping_to_the_newest_presses() {
        let mut times = PressTimes::default();
        for t in 0..40 {
            times.push(t);
        }
        for t in 0..40 {
            assert_eq!(times.pop(), (t >= 8).then_some(t));
        }
        assert_eq!(times.pop(), None);
    }
}
