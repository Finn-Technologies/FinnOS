//! Present premultiplied pixels to winit's existing surface. The shared memory
//! slots become writable again only after the compositor releases them.
mod copy;
mod damage;
mod paste;
mod seat;
use damage::Damage;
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
        wl_shm::{self, Format, WlShm},
        wl_surface::WlSurface,
    },
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::{self as manager, ExtBackgroundEffectManagerV1 as Manager},
    ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1 as Effect,
};
use winit::{
    platform::wayland::MonitorHandleExtWayland,
    raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle},
    window::Window,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
#[derive(Default)]
struct Events {
    blur: bool,
    pixels: PixelOrder,
    paste: Option<paste::Receiver>,
    seat: Option<seat::Seat>,
}

impl Events {
    fn sender(&mut self) -> Option<&mut copy::Sender> {
        self.paste.as_mut()?.sender.as_mut()
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum PixelOrder {
    #[default]
    Argb,
    Abgr,
}

impl PixelOrder {
    fn advertise(&mut self, format: WEnum<Format>) {
        // tiny-skia stores premultiplied RGBA bytes. Only opt into the
        // matching native word layout once the compositor advertises it.
        if cfg!(target_endian = "little") && format == WEnum::Value(Format::Abgr8888) {
            *self = Self::Abgr;
        }
    }

    fn format(self) -> Format {
        match self {
            Self::Argb => Format::Argb8888,
            Self::Abgr => Format::Abgr8888,
        }
    }

    fn write(self, canvas: &mut [u8], pixels: &Pixmap) {
        debug_assert_eq!(canvas.len(), pixels.data().len());
        if self == Self::Abgr {
            canvas.copy_from_slice(pixels.data());
            return;
        }
        let (dst, _) = canvas.as_chunks_mut::<4>();
        let (src, _) = pixels.data().as_chunks::<4>();
        for (word, rgba) in dst.iter_mut().zip(src) {
            // Read ABGR, swap red and blue, then store native ARGB.
            let abgr = u32::from_le_bytes(*rgba);
            *word = ((abgr & 0xff00_ff00) | (abgr.rotate_left(16) & 0x00ff_00ff)).to_ne_bytes();
        }
    }
}

impl Dispatch<WlShm, ()> for Events {
    fn event(
        state: &mut Self,
        _: &WlShm,
        event: wl_shm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_shm::Event::Format { format } = event {
            state.pixels.advertise(format);
        }
    }
}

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
    order: PixelOrder,
    // Relative to the last surface commit, not the last use of this slot.
    behind: Damage,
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

// Before a legacy wl_surface enters its first output, winit reports
// scale 1. A single 2× output lets us supply its full resolution
// immediately. Leave preferred buffer scales (v6), fractional
// viewports and all later scale changes entirely to winit.
fn use_initial_scale(
    version: u32,
    fractional: bool,
    mut outputs: impl Iterator<Item = u32>,
    mut monitors: impl Iterator<Item = (u32, f64)>,
) -> bool {
    // winit can list a monitor twice at startup. Count wl_output
    // globals and require every handle to agree on the ID and scale.
    let Some(id) = outputs.next() else {
        return false;
    };
    (3..=5).contains(&version)
        && !fractional
        && outputs.next().is_none()
        && monitors.next() == Some((id, 2.))
        && monitors.all(|handle| handle == (id, 2.))
}

pub(super) struct Presenter {
    initial_double: bool,
    fallback: Option<smithay_clipboard::Clipboard>,
    wants_paste: bool,
    buffers: Vec<FrameBuffer>,
    mapping: Option<(f32, f32)>,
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
        let copy = wants_clipboard && copy::SUPPORTED;
        if wants_paste || copy {
            events.paste = events.seat.as_ref().and_then(|s| {
                paste::Receiver::bind(&globals, &qh, &s.seat, &surface, wants_primary, copy)
            });
        }
        let manager = globals.bind::<Manager, _, _>(&qh, 1..=1, ()).ok();
        // Get the seat capabilities and request its keyboard before
        // the first buffer. A listener added after mapping can miss
        // the only Enter until the user switches to another window.
        if manager.is_some() || events.sender().is_some() {
            queue.roundtrip(&mut events)?;
        }
        let effect = manager.map(|m| m.get_background_effect(&surface, &qh, ()));
        // Keep the existing worker for multiple seats and older devices.
        let fallback = if wants_clipboard
            && events.sender().is_none()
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
        let initial_double = globals.contents().with_list(|list| {
            use_initial_scale(
                surface.version(),
                list.iter()
                    .any(|g| g.interface == "wp_fractional_scale_manager_v1"),
                list.iter()
                    .filter(|g| g.interface == "wl_output")
                    .map(|g| g.name),
                window
                    .available_monitors()
                    .map(|m| (m.native_id(), m.scale_factor())),
            )
        });
        Ok(Self {
            initial_double,
            fallback,
            wants_paste,
            buffers: Vec::new(),
            mapping: None,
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

    pub(super) fn can_copy(&self) -> bool {
        self.fallback.is_some()
            || self
                .events
                .paste
                .as_ref()
                .is_some_and(|p| p.sender.is_some())
    }

    // Check before routing an edit. Cut must leave the text alone
    // when keyboard focus or the seat has just gone away.
    pub(super) fn can_offer(&mut self) -> bool {
        self.fallback.is_some()
            || (self.queue.dispatch_pending(&mut self.events).is_ok()
                && self
                    .events
                    .seat
                    .as_ref()
                    .is_some_and(|s| s.serial.is_some()))
    }

    pub(super) fn copy(&mut self, text: String) {
        if let Some(clipboard) = &self.fallback {
            clipboard.store(text);
            return;
        }
        if let Some(serial) = self.events.seat.as_ref().and_then(|s| s.serial) {
            if let Some(sender) = self.events.sender() {
                sender.store(text, serial, &self.queue.handle());
                let _ = self.queue.flush();
            }
        }
    }

    pub(super) fn press_time(&mut self) -> Option<u32> {
        self.queue.dispatch_pending(&mut self.events).ok()?;
        self.events.seat.as_mut()?.press_time()
    }

    /// Inspect only the seat's announced MIME types. The menu must not
    /// start a transfer until the user activates Paste.
    pub(super) fn offers_text(&mut self) -> bool {
        self.wants_paste
            && self.queue.dispatch_pending(&mut self.events).is_ok()
            && self
                .events
                .paste
                .as_ref()
                .is_some_and(paste::Receiver::offers_text)
    }

    pub(super) fn request_paste(&mut self, target: usize, limit: usize, source: Source) -> bool {
        if !self.wants_paste || self.queue.dispatch_pending(&mut self.events).is_err() {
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

    pub(super) fn file_target(&mut self, area: Option<crate::Area>) {
        if !self.wants_paste {
            return;
        }
        if let Some(paste) = &mut self.events.paste {
            paste.files.target(area);
        }
    }

    pub(super) fn cancel_drop(&mut self) {
        if let Some(paste) = &mut self.events.paste {
            paste.files.cancel();
        }
    }

    // Called after poll_paste dispatches the seat queue.
    pub(super) fn poll_drop(
        &mut self,
        now: std::time::Instant,
    ) -> (bool, Option<std::path::PathBuf>) {
        let Some(paste) = &mut self.events.paste else {
            return (false, None);
        };
        if !paste.files.enabled() {
            return (false, None);
        }
        let over = paste.files.over();
        let path = paste.files.poll(now);
        let _ = self.queue.flush();
        (over, path)
    }

    pub(super) fn paste_pending(&self) -> bool {
        self.events.paste.as_ref().is_some_and(|p| {
            p.transfer.is_some()
                || p.files.pending()
                || p.sender.as_ref().is_some_and(copy::Sender::pending)
        })
    }

    pub(super) fn poll_paste(
        &mut self,
        now: std::time::Instant,
    ) -> Option<(usize, Source, String)> {
        self.events.paste.as_ref()?;
        if self.queue.dispatch_pending(&mut self.events).is_err() {
            self.cancel_paste();
            self.cancel_drop();
            return None;
        }
        if let Some(sender) = self.events.sender() {
            sender.poll(now);
        }
        self.events.paste.as_mut()?.poll(now)
    }

    pub(super) fn blur_supported(&self) -> bool {
        self.events.blur
    }

    pub(super) fn waiting_for_double_scale(&self) -> bool {
        self.initial_double && self.window.current_monitor().is_none()
    }

    fn writable(&self) -> Option<usize> {
        self.buffers
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.buffer.slot().has_active_buffers())
            .min_by_key(|(_, b)| !b.behind.empty())
            .map(|(index, _)| index)
    }

    /// Compositors can hold the front buffer until the next commit. Bring
    /// a released slot up to date while the last client image still exists.
    /// Never read or write a busy slot, even to compare its contents.
    pub(super) fn prepare_repaint(&mut self, last: &Pixmap) -> Result<()> {
        if self.initial_double
            || self.surface.version() < 4
            || self.events.pixels != PixelOrder::Abgr
        {
            return Ok(());
        }
        // A frame callback can already have queued the previous slot's
        // release. Dispatch it now without waiting for another event.
        self.queue.dispatch_pending(&mut self.events)?;
        let Some(index) = self.writable() else {
            return Ok(());
        };
        let slot = &mut self.buffers[index];
        let stride = last.width() as usize * 4;
        if slot.behind.empty()
            || slot.order != PixelOrder::Abgr
            || stride != slot.buffer.stride() as usize
            || last.height() != slot.buffer.height() as u32
        {
            return Ok(());
        }
        if let Some(canvas) = slot.buffer.canvas(&mut slot.pool) {
            slot.behind.restore(canvas, last.data(), stride);
            slot.behind = Damage::default();
        }
        Ok(())
    }

    pub(super) fn present(&mut self, pixels: &Pixmap, scale: f32, radius: f32) -> Result<()> {
        self.queue.dispatch_pending(&mut self.events)?;
        let width = i32::try_from(pixels.width())?;
        let height = i32::try_from(pixels.height())?;
        let stride = width.checked_mul(4).ok_or("Wayland stride overflow")?;
        let size = pool_size(stride, height)?;
        // Formats may arrive after the first paint. Never reuse a wl_buffer
        // with a different declared format, even at unchanged dimensions.
        let order = self.events.pixels;
        let confirmed = self.initial_double && f64::from(scale) == self.window.scale_factor();
        self.buffers.retain(|b| {
            // When the initial scale is confirmed, keeping a busy startup
            // pool would pin two full windows until the next resize.
            // As on resize, SCTK defers wl_buffer destruction to release.
            b.order == order
                && b.buffer.stride() == stride
                && b.buffer.height() == height
                && (!confirmed || !b.buffer.slot().has_active_buffers())
        });
        let full = Damage::full(stride as usize, height as usize);
        let index = match self.writable() {
            Some(i) => i,
            None => {
                let mut pool = SlotPool::new(size, &self.shm)?;
                let (buffer, _) = pool.create_buffer(width, height, stride, order.format())?;
                self.buffers.push(FrameBuffer {
                    buffer,
                    pool,
                    order,
                    behind: full,
                });
                self.buffers.len() - 1
            }
        };
        let FrameBuffer {
            buffer,
            pool,
            behind,
            ..
        } = &mut self.buffers[index];
        let canvas = buffer.canvas(pool).ok_or("Wayland buffer still busy")?;
        let changed = if order == PixelOrder::Abgr
            && self.surface.version() >= 4
            && !self.initial_double
            && self.mapping == Some((scale, radius))
            && behind.empty()
        {
            Damage::update(canvas, pixels.data(), stride as usize)
        } else {
            order.write(canvas, pixels);
            full
        };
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
        if self.initial_double {
            // Apply this to the matching attach only. Once the surface
            // enters an output use its actual scale, even if it is 1×.
            // An output could have changed or gone away during launch.
            self.surface.set_buffer_scale(scale as i32);
            self.initial_double = !confirmed;
        }
        buffer.attach_to(&self.surface)?;
        if self.surface.version() >= 4 {
            // Keep the commit and frame callback even on a no-op redraw.
            let (x, y, w, h) = changed.pixels().unwrap_or((0, 0, 1, 1));
            self.surface.damage_buffer(x, y, w, h);
        } else {
            self.surface.damage(0, 0, i32::MAX, i32::MAX);
        }
        self.window.pre_present_notify();
        self.surface.commit();
        self.mapping = Some((scale, radius));
        for (i, slot) in self.buffers.iter_mut().enumerate() {
            if i == index {
                slot.behind = Damage::default();
            } else {
                slot.behind.include(changed);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_single_legacy_output_can_supply_the_initial_scale() {
        for version in 1..=7 {
            let choose = |fractional, ids: &[u32], handles: &[(u32, f64)]| {
                use_initial_scale(
                    version,
                    fractional,
                    ids.iter().copied(),
                    handles.iter().copied(),
                )
            };
            let legacy = (3..=5).contains(&version);
            assert_eq!(choose(false, &[7], &[(7, 2.)]), legacy);
            assert_eq!(choose(false, &[7], &[(7, 2.), (7, 2.)]), legacy);
            assert!(!choose(true, &[7], &[(7, 2.)]));
            assert!(!choose(false, &[], &[(7, 2.)]));
            assert!(!choose(false, &[7, 8], &[(7, 2.)]));
            assert!(!choose(false, &[7, 8], &[(7, 2.), (8, 2.)]));
            for handles in [
                &[][..],
                &[(7, 1.)],
                &[(7, 1.5)],
                &[(7, 3.)],
                &[(8, 2.)],
                &[(7, 2.), (8, 2.)],
                &[(7, 2.), (7, 1.)],
            ] {
                assert!(!choose(false, &[7], handles));
            }
        }
    }

    #[test]
    fn only_announced_alpha_preserving_formats_can_replace_argb() {
        let mut order = PixelOrder::default();
        assert_eq!(order.format(), Format::Argb8888);
        for format in [
            WEnum::Value(Format::Xrgb8888),
            WEnum::Value(Format::Xbgr8888),
            WEnum::Value(Format::Rgba8888),
            WEnum::Unknown(u32::MAX),
        ] {
            order.advertise(format);
            assert_eq!(order.format(), Format::Argb8888);
        }
        order.advertise(WEnum::Value(Format::Abgr8888));
        order.advertise(WEnum::Value(Format::Argb8888));
        order.advertise(WEnum::Unknown(0x12345678));
        assert_eq!(
            order.format(),
            if cfg!(target_endian = "little") {
                Format::Abgr8888
            } else {
                Format::Argb8888
            }
        );
    }

    #[test]
    fn both_layouts_preserve_premultiplied_channels_on_odd_unaligned_rows() {
        let mut image = Pixmap::new(17, 17).unwrap();
        for (n, rgba) in image
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            let alpha = n as u8;
            *rgba = [alpha & 0x75, alpha / 3, alpha & 0x8a, alpha];
        }
        let mut bytes = vec![0x5a; image.data().len() + 2];
        let mut advertised = PixelOrder::default();
        advertised.advertise(WEnum::Value(Format::Abgr8888));
        for order in [PixelOrder::default(), advertised] {
            let canvas = &mut bytes[1..=image.data().len()];
            order.write(canvas, &image);
            for (pixel, word) in image.pixels().iter().zip(canvas.as_chunks::<4>().0) {
                let expected = match order {
                    PixelOrder::Argb => [pixel.alpha(), pixel.red(), pixel.green(), pixel.blue()],
                    PixelOrder::Abgr => [pixel.alpha(), pixel.blue(), pixel.green(), pixel.red()],
                };
                assert_eq!(u32::from_ne_bytes(*word), u32::from_be_bytes(expected));
            }
            assert_eq!((bytes[0], bytes[bytes.len() - 1]), (0x5a, 0x5a));
        }
    }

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
