//! Present premultiplied pixels to winit's existing surface. The shared memory
//! slots become writable again only after the compositor releases them.
mod paste;
mod seat;
pub(crate) use paste::Source;
use resvg::tiny_skia::Pixmap;
use smithay_client_toolkit::shm::{
    slot::{Buffer, SlotPool},
    Shm,
};
use std::{error::Error, rc::Rc};
use wayland_client::{
    backend::{Backend, ObjectId},
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{
        wl_compositor::WlCompositor,
        wl_region::WlRegion,
        wl_registry,
        wl_shm::{Format, WlShm},
        wl_surface::WlSurface,
    },
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::{self as manager, ExtBackgroundEffectManagerV1 as Manager},
    ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1 as Effect,
};
use winit::{
    raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle},
    window::Window,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
#[derive(Default)]
struct Events {
    blur: bool,
    paste: Option<paste::Receiver>,
    seat: Option<seat::Seat>,
}
delegate_noop!(Events: ignore WlShm);
delegate_noop!(Events: ignore WlRegion);
delegate_noop!(Events: ignore WlCompositor);
delegate_noop!(Events: ignore Effect);
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Events {
    fn event(
        state: &mut Self,
        _: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let changed = match event {
            wl_registry::Event::GlobalRemove { name } => {
                state.seat.as_ref().is_some_and(|s| s.name == name)
            }
            wl_registry::Event::Global { interface, .. } => interface == "wl_seat",
            _ => false,
        };
        if changed {
            state.paste = None;
            state.seat = None;
        }
    }
}
impl Dispatch<Manager, ()> for Events {
    fn event(
        state: &mut Self,
        _: &Manager,
        event: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let manager::Event::Capabilities { flags } = event {
            state.blur = match flags {
                WEnum::Value(v) => v.contains(manager::Capability::Blur),
                WEnum::Unknown(bits) => bits & manager::Capability::Blur.bits() != 0,
            };
        }
    }
}

// Qt may keep a mapping of the currently displayed buffer. Growing that
// pool and immediately attaching beyond its old end can fail with
// WL_SHM_ERROR_INVALID_STRIDE. Keep each reusable buffer in a fixed pool.
struct FrameBuffer {
    buffer: Buffer,
    pool: SlotPool,
}

fn pool_size(stride: i32, height: i32) -> Result<usize> {
    // SlotPool rounds each slot up to 64 bytes. Both the pool size and
    // the wl_buffer dimensions must fit signed Wayland protocol fields.
    let size = stride
        .checked_mul(height)
        .and_then(|bytes| bytes.checked_add(63))
        .ok_or("Wayland buffer too large")?;
    Ok((size & !63) as usize)
}

pub(super) struct Presenter {
    clipboard: Option<smithay_clipboard::Clipboard>,
    buffers: Vec<FrameBuffer>,
    shm: Shm,
    surface: WlSurface,
    compositor: WlCompositor,
    effect: Option<Effect>,
    region_size: Option<(i32, i32, i32)>,
    events: Events,
    queue: EventQueue<Events>,
    // Drop all proxies before their owning display and window.
    _connection: Connection,
    window: Rc<Window>,
}

impl Presenter {
    #[allow(unsafe_code)]
    pub(super) fn new(
        window: Rc<Window>,
        wants_clipboard: bool,
        wants_paste: bool,
        wants_primary: bool,
    ) -> Result<Self> {
        let RawDisplayHandle::Wayland(display) = window.display_handle()?.as_raw() else {
            return Err("A Wayland display is required".into());
        };
        let RawWindowHandle::Wayland(handle) = window.window_handle()?.as_raw() else {
            return Err("A Wayland surface is required".into());
        };
        // SAFETY: Both handles come from this same live winit window. Presenter
        // retains it on the event-loop thread for the entire proxy lifetime.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        // SAFETY: RawWindowHandle::Wayland supplies a wl_surface proxy on that display.
        let id =
            unsafe { ObjectId::from_ptr(WlSurface::interface(), handle.surface.as_ptr().cast()) }?;
        let surface = WlSurface::from_id(&connection, id)?;
        let (globals, mut queue) = registry_queue_init::<Events>(&connection)?;
        let qh = queue.handle();
        let shm: WlShm = globals.bind(&qh, 1..=1, ())?;
        let compositor = globals.bind(&qh, 1..=1, ())?;
        let mut events = Events {
            seat: seat::Seat::bind(&globals, &qh, &surface),
            ..Events::default()
        };
        let effect = if let Ok(manager) = globals.bind::<Manager, _, _>(&qh, 1..=1, ()) {
            queue.roundtrip(&mut events)?;
            let effect = manager.get_background_effect(&surface, &qh, ());
            Some(effect)
        } else {
            None
        };
        if wants_paste {
            events.paste = events
                .seat
                .as_ref()
                .and_then(|s| paste::Receiver::bind(&globals, &qh, &s.seat, wants_primary));
        }
        let clipboard = if wants_clipboard
            && globals.contents().with_list(|list| {
                list.iter().any(|g| g.interface == "wl_data_device_manager")
                    && list.iter().any(|g| g.interface == "wl_seat")
            }) {
            // SAFETY: The worker joins on drop before the retained window and
            // its display are released. It uses a separate Wayland event queue.
            Some(unsafe { smithay_clipboard::Clipboard::new(display.display.as_ptr()) })
        } else {
            None
        };
        Ok(Self {
            clipboard,
            buffers: Vec::new(),
            shm: Shm::from(shm),
            surface,
            compositor,
            effect,
            region_size: None,
            events,
            queue,
            _connection: connection,
            window,
        })
    }

    pub(super) fn clipboard(&self) -> Option<&smithay_clipboard::Clipboard> {
        self.clipboard.as_ref()
    }

    pub(super) fn press_time(&mut self) -> Option<u32> {
        self.queue.dispatch_pending(&mut self.events).ok()?;
        self.events.seat.as_mut()?.press_time()
    }

    /// Inspect only the seat's announced MIME types. The menu must not
    /// start a transfer until the user activates Paste.
    pub(super) fn offers_text(&mut self) -> bool {
        self.queue.dispatch_pending(&mut self.events).is_ok()
            && self
                .events
                .paste
                .as_ref()
                .is_some_and(paste::Receiver::offers_text)
    }

    pub(super) fn request_paste(&mut self, target: usize, limit: usize, source: Source) -> bool {
        if self.queue.dispatch_pending(&mut self.events).is_err() {
            return false;
        }
        if let Some(paste) = self.events.paste.as_mut() {
            if paste.request(target, limit, source).is_some() {
                let _ = self.queue.flush();
                return true;
            }
        }
        false
    }

    pub(super) fn cancel_paste(&mut self) {
        if let Some(receiver) = self.events.paste.as_mut() {
            receiver.transfer = None;
        }
    }

    pub(super) fn paste_pending(&self) -> bool {
        self.events
            .paste
            .as_ref()
            .is_some_and(|p| p.transfer.is_some())
    }

    pub(super) fn poll_paste(
        &mut self,
        now: std::time::Instant,
    ) -> Option<(usize, Source, String)> {
        self.events.paste.as_ref()?;
        if self.queue.dispatch_pending(&mut self.events).is_err() {
            self.cancel_paste();
            return None;
        }
        self.events.paste.as_mut()?.poll(now)
    }

    pub(super) fn blur_supported(&self) -> bool {
        self.events.blur
    }

    pub(super) fn present(&mut self, pixels: &Pixmap, scale: f32, radius: f32) -> Result<()> {
        self.queue.dispatch_pending(&mut self.events)?;
        let width = i32::try_from(pixels.width())?;
        let height = i32::try_from(pixels.height())?;
        let stride = width.checked_mul(4).ok_or("Wayland stride overflow")?;
        let size = pool_size(stride, height)?;
        self.buffers
            .retain(|b| b.buffer.stride() == stride && b.buffer.height() == height);
        let index = match self
            .buffers
            .iter()
            .position(|b| !b.buffer.slot().has_active_buffers())
        {
            Some(i) => i,
            None => {
                let mut pool = SlotPool::new(size, &self.shm)?;
                let (buffer, _) = pool.create_buffer(width, height, stride, Format::Argb8888)?;
                self.buffers.push(FrameBuffer { buffer, pool });
                self.buffers.len() - 1
            }
        };
        let FrameBuffer { buffer, pool } = &mut self.buffers[index];
        let canvas = buffer.canvas(pool).ok_or("Wayland buffer still busy")?;
        let (words, remainder) = canvas.as_chunks_mut::<4>();
        debug_assert!(remainder.is_empty());
        for (dst, src) in words.iter_mut().zip(pixels.pixels()) {
            let argb = u32::from_be_bytes([src.alpha(), src.red(), src.green(), src.blue()]);
            *dst = argb.to_ne_bytes();
        }
        if let Some(effect) = &self.effect {
            let size = (
                (width as f32 / scale).round() as i32,
                (height as f32 / scale).round() as i32,
                radius.round() as i32,
            );
            if self.region_size != Some(size) {
                let region = self.compositor.create_region(&self.queue.handle(), ());
                let (w, h, radius) = size;
                let r = radius.min(w / 2).min(h / 2);
                if h > r * 2 {
                    region.add(0, r, w, h - 2 * r);
                }
                for y in 0..r {
                    let dy = (r - y) as f32 - 0.5;
                    let inset = r - ((r * r) as f32 - dy * dy).sqrt().round() as i32;
                    if w > 2 * inset {
                        region.add(inset, y, w - 2 * inset, 1);
                        region.add(inset, h - 1 - y, w - 2 * inset, 1);
                    }
                }
                effect.set_blur_region(Some(&region));
                region.destroy();
                self.region_size = Some(size);
            }
        }
        buffer.attach_to(&self.surface)?;
        if self.surface.version() >= 4 {
            self.surface.damage_buffer(0, 0, width, height);
        } else {
            self.surface.damage(0, 0, i32::MAX, i32::MAX);
        }
        self.window.pre_present_notify();
        self.surface.commit();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_aligned_slot_fits_without_resizing_the_pool() {
        assert_eq!(pool_size(3200, 500).unwrap(), 1_600_000);
        assert_eq!(pool_size(1520, 540).unwrap(), 820_800);
        assert_eq!(pool_size(4, 17).unwrap(), 128);
        assert_eq!(pool_size(i32::MAX - 63, 1).unwrap(), 2_147_483_584);
        assert!(pool_size(i32::MAX - 3, 1).is_err());
        assert!(pool_size(1 << 20, 2048).is_err());
    }
}
