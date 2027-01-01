//! Present premultiplied pixels to winit's existing surface. The shared memory
//! slots become writable again only after the compositor releases them.
//! Adapted from finn-native's Wayland presenter. Search needs two disjoint
//! input and blur regions on one surface until it expands into the conversation.
use super::tokens::R_LG;
use finn_native::Area;
type Bounds = Option<[Area; 2]>;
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
mod protocol {
    use wayland_client::{self, protocol::wl_surface};
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("../../src/protocol/finn-shortcuts-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("../../src/protocol/finn-shortcuts-v1.xml");
}
use protocol::finn_shortcuts_v1::FinnShortcutsV1;
#[derive(Default)]
struct Events {
    blur: bool,
}
delegate_noop!(Events: ignore FinnShortcutsV1);
delegate_noop!(Events: ignore WlShm);
delegate_noop!(Events: ignore WlRegion);
delegate_noop!(Events: ignore WlCompositor);
delegate_noop!(Events: ignore Effect);
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Events {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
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

// Qt can still have the previous frame mapped when the conversation shrinks
// to Search. As in finn-native, never grow a pool behind a live wl_buffer.
struct FrameBuffer {
    buffer: Buffer,
    pool: SlotPool,
}

fn pool_size(stride: i32, height: i32) -> Result<usize> {
    let bytes = stride
        .checked_mul(height)
        .and_then(|n| n.checked_add(63))
        .ok_or("Wayland buffer too large")?;
    Ok((bytes & !63) as usize)
}

pub(super) struct Presenter {
    clipboard: Option<smithay_clipboard::Clipboard>,
    buffers: Vec<FrameBuffer>,
    shm: Shm,
    surface: WlSurface,
    compositor: WlCompositor,
    effect: Option<Effect>,
    region_size: Option<(i32, i32, Bounds)>,
    events: Events,
    queue: EventQueue<Events>,
    // Drop all proxies before their owning display and window.
    _connection: Connection,
    window: Rc<Window>,
}

impl Presenter {
    #[allow(unsafe_code)]
    pub(super) fn new(window: Rc<Window>, shortcut_target: bool) -> Result<Self> {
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
        if shortcut_target {
            if let Ok(actions) = globals.bind::<FinnShortcutsV1, _, _>(&qh, 1..=1, ()) {
                actions.set_target(&surface);
            }
        }
        let shm: WlShm = globals.bind(&qh, 1..=1, ())?;
        let compositor = globals.bind(&qh, 1..=1, ())?;
        let mut events = Events::default();
        let effect = if let Ok(manager) = globals.bind::<Manager, _, _>(&qh, 1..=1, ()) {
            queue.roundtrip(&mut events)?;
            let effect = manager.get_background_effect(&surface, &qh, ());
            Some(effect)
        } else {
            None
        };
        let clipboard = if globals.contents().with_list(|list| {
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

    pub(super) fn blur_supported(&self) -> bool {
        self.events.blur
    }

    pub(super) fn present(&mut self, pixels: &Pixmap, scale: f32, bounds: Bounds) -> Result<()> {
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
        let canvas = buffer
            .canvas(pool)
            .ok_or("Wayland buffer still busy")?;
        for (dst, src) in canvas.chunks_exact_mut(4).zip(pixels.pixels()) {
            let argb = u32::from_be_bytes([src.alpha(), src.red(), src.green(), src.blue()]);
            dst.copy_from_slice(&argb.to_ne_bytes());
        }
        let size = (
            (width as f32 / scale).round() as i32,
            (height as f32 / scale).round() as i32,
            bounds,
        );
        if self.region_size != Some(size) {
            let region = self.compositor.create_region(&self.queue.handle(), ());
            let rounded = |Area(left, top, w, h): Area, radius: f32| {
                let (x, y, w, h) = (left as i32, top as i32, w as i32, h as i32);
                let r = (radius as i32).min(w / 2).min(h / 2);
                if h > 2 * r {
                    region.add(x, y + r, w, h - 2 * r);
                }
                for row in 0..r {
                    let dy = (r - row) as f32 - 0.5;
                    let inset = r - ((r * r) as f32 - dy * dy).sqrt().round() as i32;
                    if w > 2 * inset {
                        region.add(x + inset, y + row, w - 2 * inset, 1);
                        region.add(x + inset, y + h - 1 - row, w - 2 * inset, 1);
                    }
                }
            };
            if let Some([pill, card]) = bounds {
                rounded(pill, 22.);
                rounded(card, R_LG);
            } else {
                rounded(Area(0., 0., size.0 as f32, size.1 as f32), R_LG);
            }
            self.surface.set_input_region(Some(&region));
            if let Some(effect) = &self.effect {
                effect.set_blur_region(Some(&region));
            }
            region.destroy();
            self.region_size = Some(size);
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

#[test]
fn pool_fits_aligned_conversation_and_search_frames() {
    assert_eq!(pool_size(3200, 700).unwrap(), 2_240_000);
    assert_eq!(pool_size(1552, 287).unwrap(), 445_440);
    assert!(pool_size(i32::MAX - 3, 1).is_err());
    assert!(pool_size(1 << 20, 2048).is_err());
}
