//! Context actions for editable text fields. This is a modal layer in the
//! client window. It never takes the seat selection to inspect its contents.
use super::*;
mod motion;
pub(super) use motion::Motion;
use motion::Visual;

/// Localized labels for the same four actions as FinnSearchField.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditLabels {
    pub cut: &'static str,
    pub copy: &'static str,
    pub paste: &'static str,
    pub select_all: &'static str,
}

/// A menu needs only this state, never the contents of a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditState {
    Empty,
    Filled,
    Selected,
}

impl EditState {
    pub(super) fn rendered(filled: bool, selection: bool) -> Self {
        match (filled, selection) {
            (false, _) => Self::Empty,
            (true, false) => Self::Filled,
            (true, true) => Self::Selected,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Editor {
    pub id: usize,
    pub area: Area,
    pub labels: EditLabels,
    pub state: EditState,
}

impl Editor {
    fn current(mut self, client: &mut impl Client) -> Option<Self> {
        self.state = client.edit_state(self.id, self.state)?;
        Some(self)
    }
}

impl Input {
    /// Set the labels once after chrome() for this frame's editable fields.
    pub fn edit_labels(&mut self, labels: EditLabels) {
        self.edit_labels = Some(labels);
    }
}

const SHORTCUTS: [&str; 4] = ["x", "c", "v", "a"];
const HINTS: [&str; 4] = ["Ctrl+X", "Ctrl+C", "Ctrl+V", "Ctrl+A"];
const CUT: usize = 0;
const COPY: usize = 1;
const PASTE: usize = 2;

impl Input {
    pub(super) fn current_editor(
        &self,
        client: &mut impl Client,
        action: Action,
    ) -> Option<Editor> {
        self.fields.editor(action)?.current(client)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn middle_click(
        &mut self,
        client: &mut impl Client,
        state: ElementState,
        cursor: (f32, f32),
    ) -> Option<(usize, usize)> {
        let pressed = self.middle.take();
        if self.inactive
            || self.pressed != Action::None
            || self.sliding.is_some()
            || self.fields.dragging.is_some()
            || self.resize.is_some()
        {
            return None;
        }
        self.fields.cancel();
        let field = self.current_editor(client, self.hit(cursor.0, cursor.1))?;
        if self.preedit(field.id).is_some() {
            return None;
        }
        let at = self.fields.insertion(field.id, cursor.0)?;
        if state.is_pressed() {
            self.middle = Some(field);
            return None;
        }
        if pressed != Some(field) {
            return None;
        }
        // Backspace and the click can arrive before the next paint.
        // Keep the painted hit test for decorations, but an empty
        // editor has only one valid insertion boundary.
        let at = if field.state == EditState::Empty {
            0
        } else {
            at
        };
        Some((field.id, at))
    }

    // Both the editor and its menu treat Ctrl or Super as a command.
    // Check the full modifiers before that distinction is lost. Leave
    // Shift available for word selection and Redo.
    pub(super) fn mixed_edit_chord(&self, key: &Key, mods: ModifiersState) -> bool {
        let commands = ModifiersState::CONTROL | ModifiersState::SUPER;
        (mods.contains(commands) || (mods.alt_key() && mods.intersects(commands)))
            && matches!(
                key,
                Key::Character(_) | Key::Named(NamedKey::Backspace | NamedKey::Delete)
            )
            && self.fields.editor(self.visible_focus()).is_some()
    }

    /// Only editors that have opted into the edit menu claim these
    /// keys. Leave other clients and modified word deletion alone.
    pub(super) fn alternate(&self, key: &Key, mods: ModifiersState) -> Option<usize> {
        let index = match key {
            Key::Named(NamedKey::Delete) if mods == ModifiersState::SHIFT => CUT,
            Key::Named(NamedKey::Insert) if mods == ModifiersState::CONTROL => COPY,
            Key::Named(NamedKey::Insert) if mods == ModifiersState::SHIFT => PASTE,
            _ => return None,
        };
        self.fields.editor(self.visible_focus())?;
        Some(index)
    }

    // Use the client's own validation, selection and paste limits.
    // Restore the real modifiers before processing another event.
    fn invoke(&mut self, client: &mut impl Client, index: usize) {
        let modifiers = (self.shortcut, self.shift);
        self.shortcut = true;
        self.shift = false;
        client.key(&Key::Character(SHORTCUTS[index].into()), self);
        (self.shortcut, self.shift) = modifiers;
    }

    pub(super) fn alternate_key(&mut self, client: &mut impl Client, index: usize) {
        let Some(field) = self.current_editor(client, self.visible_focus()) else {
            return;
        };
        if index == PASTE || (field.state == EditState::Selected && self.can_copy()) {
            self.invoke(client, index);
        } else if index == CUT && field.state != EditState::Selected {
            // Like the Qt field, Shift+Delete without a selection
            // deletes forward. Never discard a selection we can't offer.
            client.key(&Key::Named(NamedKey::Delete), self);
        }
    }
}

// FinnContextMenu uses four 30px rows, a 9px divider, 2px gaps and
// 6px insets. Measure the captions before laying out the shortcuts.
const HEIGHT: f32 = 149.;
const INSET: f32 = SP_1 + SP_HALF;
const TEXT: f32 = (BODY + LABEL) * 0.5;

#[derive(Debug)]
pub(super) struct Menu {
    field: Editor,
    anchor: (f32, f32),
    bounds: Option<Area>,
    zoom: f32,
    enabled: [bool; 4],
    pointer: Option<(f32, f32)>,
    pressed: Option<usize>,
    holding: bool,
    tap: Option<(usize, (f32, f32))>,
    keyboard: Option<usize>,
}

impl Menu {
    fn new(field: Editor, anchor: (f32, f32), offer: bool, copy: bool) -> Self {
        let selection = field.state == EditState::Selected && copy;
        Self {
            field,
            anchor,
            bounds: None,
            zoom: 1.,
            enabled: [selection, selection, offer, field.state != EditState::Empty],
            pointer: None,
            pressed: None,
            holding: false,
            tap: None,
            keyboard: None,
        }
    }

    pub(super) fn offer(&mut self, available: bool) -> bool {
        if self.enabled[PASTE] == available {
            return false;
        }
        // An owner change must not arm Paste under a stationary pointer.
        if self.pointer.and_then(|p| self.row_at(p)) == Some(PASTE) {
            self.pointer = None;
        }
        self.enabled[PASTE] = available;
        if !available {
            if matches!(self.tap, Some((PASTE, _))) {
                self.tap = None;
            }
            for current in [&mut self.pressed, &mut self.keyboard] {
                if *current == Some(PASTE) {
                    *current = None;
                }
            }
        }
        true
    }

    fn row(area: Area, index: usize) -> Area {
        Area(
            area.0 + INSET,
            area.1 + INSET + [0., 32., 64., 107.][index],
            area.2 - 2. * INSET,
            30.,
        )
    }

    fn row_at(&self, (x, y): (f32, f32)) -> Option<usize> {
        let bounds = self.bounds?;
        let (x, y) = self.unscaled(bounds, (x, y));
        (0..4).find(|&idx| Self::row(bounds, idx).contains(x, y))
    }

    fn at(&self, pos: (f32, f32)) -> Option<usize> {
        self.row_at(pos).filter(|&idx| self.enabled[idx])
    }

    fn hover(&self) -> Option<usize> {
        // A reveal can move a row across the pointer without a motion event.
        self.pointer.and_then(|p| self.at(p))
    }

    fn unscaled(&self, bounds: Area, (x, y): (f32, f32)) -> (f32, f32) {
        (
            bounds.0 + (x - bounds.0) / self.zoom,
            bounds.1 + (y - bounds.1) / self.zoom,
        )
    }

    fn step(&mut self, forward: bool) {
        self.pointer = None;
        self.pressed = None;
        let mut index = self.keyboard.unwrap_or(if forward { 3 } else { 0 });
        for _ in 0..4 {
            index = (index + if forward { 1 } else { 3 }) % 4;
            if self.enabled[index] {
                self.keyboard = Some(index);
                return;
            }
        }
    }

    fn activate(&self) -> Option<usize> {
        // Never turn Return into an implicit Cut if the selection offer
        // disappears while Paste is highlighted.
        self.keyboard
            .or_else(|| self.hover())
            .filter(|&index| self.enabled[index])
    }

    fn highlight(&self) -> Option<(usize, bool)> {
        if let Some((row, _)) = self.tap {
            return Some((row, true));
        }
        self.activate().map(|row| (row, self.pressed == Some(row)))
    }

    pub(super) fn cursor(&self) -> CursorIcon {
        if self.hover().is_some() {
            CursorIcon::Pointer
        } else {
            CursorIcon::Default
        }
    }

    fn paint(&mut self, f: &mut Frame, width: f32, height: f32, visual: Visual) {
        let labels = self.field.labels;
        let names = [labels.cut, labels.copy, labels.paste, labels.select_all];
        let hints = HINTS.map(|s| f.measure(s, LABEL_SM));
        let w = names
            .iter()
            .zip(hints)
            .map(|(s, h)| f.measure(s, TEXT) + h + SP_10 + SP_1)
            .fold(184., f32::max)
            .min(260.)
            .min(width - 2. * SP_2);
        let x = self.anchor.0.min(width - w - SP_2).max(SP_2);
        let y = self.anchor.1.min(height - HEIGHT - SP_2).max(SP_2);
        let area = Area(x, y, w, HEIGHT);
        self.bounds = (visual.opacity > 0.).then_some(area);
        self.zoom = visual.zoom;
        if let Some((row, origin)) = self.tap {
            if self.at(origin) != Some(row) {
                self.tap = None;
            }
        }
        visual.render(f, area, |f, area| self.draw(f, area, names, hints));
    }

    fn draw(&self, f: &mut Frame, area: Area, names: [&str; 4], hints: [f32; 4]) {
        let Area(x, y, w, _) = area;
        let card = Area(x + INSET, y + INSET, w - 2. * INSET, HEIGHT - 2. * INSET);
        if !f.theme.high_contrast {
            for spread in [3., 2., 1.] {
                f.rect(
                    Area(
                        card.0 - spread,
                        card.1 - spread + 1.5,
                        card.2 + spread * 2.,
                        card.3 + spread * 2.,
                    ),
                    R_SM + spread,
                    Pair(0x07000000, 0x0e000000),
                    None,
                );
            }
        }
        f.rect(card, R_SM, TILE, Some(HAIR));
        f.rect(
            Area(x + SP_4, y + 106., w - 2. * SP_4, 1.),
            0.,
            HAIR_SOFT,
            None,
        );
        let highlight = self.highlight();
        for (idx, label) in names.iter().enumerate() {
            let row = Self::row(area, idx);
            let enabled = self.enabled[idx];
            if let Some((_, pressed)) = highlight.filter(|(n, _)| *n == idx) {
                let color = if pressed {
                    f.theme.focus().scale_alpha(0.16)
                } else {
                    INK.scale_alpha(if f.theme.dark { 0.08 } else { 0.06 })
                };
                f.rect(
                    row,
                    R_SM,
                    color,
                    f.theme.high_contrast.then_some(f.theme.focus_ring()),
                );
            }
            let center = row.1 + row.3 * 0.5;
            let hint = x + w - SP_4 - hints[idx];
            f.label(
                label,
                x + SP_4,
                center,
                TEXT,
                hint - x - SP_4 - SP_2,
                if enabled { INK } else { MUTE },
            );
            f.label(HINTS[idx], hint, center, LABEL_SM, hints[idx] + 1., MUTE);
        }
    }
}

// A disabled row, a separator and the card insets have no action.
// Dismissing the menu consumes the event, including over the window chrome.
#[derive(Debug, PartialEq, Eq)]
enum Response {
    Stay,
    Close,
    Invoke(usize),
}

impl Menu {
    fn mouse(&mut self, at: (f32, f32), button: MouseButton, state: ElementState) -> Response {
        let Some(bounds) = self.bounds else {
            return Response::Stay;
        };
        self.keyboard = None;
        self.pointer = Some(at);
        let hover = self.hover();
        let (x, y) = self.unscaled(bounds, at);
        if state == ElementState::Pressed && !bounds.contains(x, y) {
            return Response::Close;
        }
        if button != MouseButton::Left {
            self.pressed = None;
            return Response::Stay;
        }
        match state {
            ElementState::Pressed => self.pressed = hover,
            ElementState::Released => {
                if let Some(index) = self.pressed.take().filter(|&n| Some(n) == hover) {
                    return Response::Invoke(index);
                }
            }
        }
        Response::Stay
    }

    fn touch(&mut self, phase: TouchPhase, at: Option<(f32, f32)>, fit: f32) -> Response {
        // Until the opening contact lifts, another finger or a
        // compositor cancellation dismisses the entire gesture.
        if self.holding {
            if at.is_none() {
                return Response::Close;
            }
            self.holding = phase != TouchPhase::Ended;
            return Response::Stay;
        }
        let (Some(bounds), Some(at)) = (self.bounds, at) else {
            self.tap = None;
            return Response::Stay;
        };
        if phase == TouchPhase::Started {
            if self.pressed.is_some() {
                return Response::Stay;
            }
            self.pointer = None;
            self.keyboard = None;
            let (x, y) = self.unscaled(bounds, at);
            if !bounds.contains(x, y) {
                return Response::Close;
            }
            // A touch highlight is never a keyboard or mouse target.
            self.tap = self.at(at).map(|row| (row, at));
        } else if let Some((row, origin)) = self.tap {
            if !touch::within_tap(origin, at, fit) || self.at(at) != Some(row) {
                self.tap = None;
            } else if phase == TouchPhase::Ended {
                self.tap = None;
                return Response::Invoke(row);
            }
        }
        Response::Stay
    }

    fn key(&mut self, key: &Key, shortcut: bool, repeat: bool) -> Response {
        let selected = match key {
            Key::Named(NamedKey::Escape | NamedKey::Tab | NamedKey::ContextMenu) => {
                return Response::Close
            }
            Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown) => {
                self.step(*key == Key::Named(NamedKey::ArrowDown));
                None
            }
            Key::Named(NamedKey::Enter | NamedKey::Space) if !repeat => self.activate(),
            Key::Character(s) if shortcut && !repeat => SHORTCUTS
                .iter()
                .position(|ch| s.eq_ignore_ascii_case(ch))
                .filter(|&n| self.enabled[n]),
            _ => None,
        };
        selected.map_or(Response::Stay, Response::Invoke)
    }
}

impl<C: Client> App<C> {
    #[cfg(target_os = "linux")]
    fn text_offered(&mut self) -> bool {
        self.surface
            .as_mut()
            .is_some_and(crate::wayland::Presenter::offers_text)
    }
    #[cfg(not(target_os = "linux"))]
    fn text_offered(&mut self) -> bool {
        false
    }

    pub(super) fn refresh_menu(&mut self) -> bool {
        if self.menu.is_none() {
            return false;
        }
        let can_paste = self.text_offered();
        self.menu.as_mut().is_some_and(|m| m.offer(can_paste))
    }

    pub(super) fn open_touch_menu(&mut self, win: &Window, at: (f32, f32)) {
        // Drop the caret tap, but keep tracking its finger until lift.
        self.input.cancel_touch();
        self.open_menu(win, Some(at));
        if let Some(menu) = self.menu.as_mut() {
            menu.holding = true;
        }
    }

    fn open_menu(&mut self, win: &Window, cursor: Option<(f32, f32)>) -> Route {
        let i = &self.input;
        if i.inactive
            || i.pressed != Action::None
            || i.sliding.is_some()
            || i.fields.dragging.is_some()
        {
            return Route::Forward;
        }
        let target = cursor.map_or(i.focus, |(x, y)| i.hit(x, y));
        let Some(field) = i.current_editor(&mut self.client, target) else {
            return Route::Forward;
        };
        let area = field.area;
        let anchor = cursor.unwrap_or((area.0 + SP_3, area.1 + area.3));
        let available = self.text_offered();
        let i = &mut self.input;
        self.scroll = PageScroll::default();
        i.ime.disconnect(win);
        i.fields.cancel();
        i.focus = target;
        i.hover = Action::None;
        i.resize = None;
        win.set_cursor(CursorIcon::Default);
        self.menu = Some(Menu::new(field, anchor, available, i.can_copy()));
        self.menu_motion.open(Instant::now());
        Route::Redraw
    }

    /// Route only input events through the open menu. Lifecycle events
    /// still reach the normal resize, focus, redraw and close handlers.
    pub(super) fn edit_event(
        &mut self,
        event: &WindowEvent,
        win: &Window,
        alternate: Option<usize>,
    ) -> Route {
        let cursor = content_point(self.cursor, self.fit);
        if matches!(
            event,
            WindowEvent::Focused(false)
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::CloseRequested
        ) {
            self.menu_motion.cancel();
            if self.menu.take().is_some() {
                win.set_cursor(CursorIcon::Default);
            }
            return Route::Forward;
        }
        if self.menu.is_none() {
            return match event {
                WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    button: MouseButton::Right,
                    ..
                } => self.open_menu(win, Some(cursor)),
                WindowEvent::KeyboardInput { event, .. }
                    if event.state.is_pressed()
                        && !event.repeat
                        && (event.logical_key == Key::Named(NamedKey::ContextMenu)
                            || self.input.shift
                                && event.logical_key == Key::Named(NamedKey::F10)) =>
                {
                    self.open_menu(win, None)
                }
                _ => Route::Forward,
            };
        }
        let Some(menu) = self.menu.as_mut() else {
            return Route::Forward;
        };
        let previous_cursor = menu.cursor();
        let previous_highlight = menu.highlight();
        if touch::interrupts(event) {
            menu.tap = None;
        }
        let response = match event {
            WindowEvent::CursorMoved { position, .. } => {
                let p = position.to_logical::<f32>(win.scale_factor());
                self.cursor = (p.x, p.y);
                menu.pointer = Some(content_point(self.cursor, self.fit));
                menu.keyboard = None;
                Response::Stay
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor = (-1., -1.);
                menu.pointer = None;
                menu.pressed = None;
                Response::Stay
            }
            WindowEvent::MouseInput { button, state, .. } => menu.mouse(cursor, *button, *state),
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                if let Some(index) = alternate {
                    if menu.enabled[index] {
                        Response::Invoke(index)
                    } else {
                        Response::Stay
                    }
                } else {
                    menu.key(&event.logical_key, self.input.shortcut, event.repeat)
                }
            }
            WindowEvent::MouseWheel { .. } => Response::Close,
            WindowEvent::Touch(t) => {
                let at = self.input.touch.position(t, win.scale_factor(), self.fit);
                menu.touch(t.phase, at, self.fit)
            }
            // The IME is disconnected for the duration of the menu.
            WindowEvent::Ime(_) => Response::Stay,
            _ => return Route::Forward,
        };
        let next_cursor = if response == Response::Stay {
            menu.cursor()
        } else {
            CursorIcon::Default
        };
        if previous_cursor != next_cursor {
            win.set_cursor(next_cursor);
        }
        if response == Response::Stay {
            return if previous_highlight == menu.highlight() {
                Route::Consumed
            } else {
                Route::Redraw
            };
        }
        let Some(menu) = self.menu.take() else {
            return Route::Consumed;
        };
        let field = menu.field;
        self.menu_motion.close(menu, Instant::now());
        if let Response::Invoke(index) = response {
            if self
                .input
                .fields
                .editor(self.input.visible_focus())
                .and_then(|field| field.current(&mut self.client))
                != Some(field)
                || (index == PASTE && !self.text_offered())
            {
                return Route::Redraw;
            }
            self.input.invoke(&mut self.client, index);
        }
        Route::Redraw
    }
}

pub(super) enum Route {
    Forward,
    Consumed,
    Redraw,
}

impl Menu {
    pub(super) fn sync_editor(&mut self, input: &Input) -> bool {
        let Some(field) = input.fields.editor(input.visible_focus()) else {
            return false;
        };
        if self.field == field {
            return true;
        }
        // A preceding edit and the menu request can arrive between two
        // paints. Use the new selection only before showing the first row
        // or navigating by keyboard, and only for the same editor.
        if self.bounds.is_some()
            || self.keyboard.is_some()
            || field.id != self.field.id
            || field.area != self.field.area
            || field.labels != self.field.labels
        {
            return false;
        }
        let holding = self.holding;
        *self = Self::new(field, self.anchor, self.enabled[PASTE], input.can_copy());
        self.holding = holding;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ElementState::{Pressed, Released};
    use MouseButton::Left;
    use Response::{Close, Invoke, Stay};

    fn field(filled: bool, selection: bool) -> Editor {
        Editor {
            id: 42,
            area: Area(10., 10., 180., 30.),
            labels: EditLabels {
                cut: "Ausschneiden",
                copy: "Kopieren",
                paste: "Einfügen",
                select_all: "Alles auswählen",
            },
            state: EditState::rendered(filled, selection),
        }
    }

    pub(super) fn menu(offer: bool, copy: bool) -> Menu {
        let mut m = Menu::new(field(true, true), (0., 0.), offer, copy);
        m.bounds = Some(Area(0., 0., 184., HEIGHT));
        m
    }

    #[test]
    fn unavailable_actions_neither_highlight_nor_run_from_shortcuts() {
        let mut m = Menu::new(field(false, false), (0., 0.), false, true);
        m.step(true);
        assert_eq!(m.activate(), None);
        assert!(m.offer(true));
        m.step(false);
        assert_eq!(m.activate(), Some(2));
        let mut m = menu(false, false);
        for key in ["x", "C", "v"] {
            assert_eq!(m.key(&Key::Character(key.into()), true, false), Stay);
        }
        assert_eq!(m.key(&Key::Character("a".into()), false, false), Stay);
        assert_eq!(m.key(&Key::Character("A".into()), true, false), Invoke(3));
        assert_eq!(m.mouse((24., 18.), Left, Pressed), Stay);
        assert_eq!(m.cursor(), CursorIcon::Default);
        assert_eq!(m.mouse((24., 18.), Left, Released), Stay);
        m.step(true);
        assert_eq!(m.activate(), Some(3));
    }

    #[test]
    fn navigation_wraps_skips_unavailable_rows_and_rejects_repeats() {
        let mut m = menu(false, true);
        for (key, row) in [
            (NamedKey::ArrowUp, 3),
            (NamedKey::ArrowUp, 1),
            (NamedKey::ArrowDown, 3),
            (NamedKey::ArrowDown, 0),
        ] {
            assert_eq!(m.key(&Key::Named(key), false, false), Stay);
            assert_eq!(
                m.key(&Key::Named(NamedKey::Space), false, false),
                Invoke(row)
            );
            assert_eq!(m.key(&Key::Named(NamedKey::Enter), false, true), Stay);
        }
        for key in [NamedKey::Tab, NamedKey::Escape, NamedKey::ContextMenu] {
            assert_eq!(m.key(&Key::Named(key), false, false), Close);
        }
    }

    #[test]
    fn losing_an_offer_never_redirects_paste_to_cut() {
        let mut m = menu(true, true);
        m.step(false);
        m.step(false);
        assert_eq!(m.activate(), Some(2));
        assert!(m.offer(false));
        assert_eq!(m.key(&Key::Named(NamedKey::Enter), false, false), Stay);
        assert!(m.offer(true));
        assert_eq!(m.activate(), None);
        assert_eq!(m.mouse((20., 80.), Left, Pressed), Stay);
        assert_eq!(m.activate(), Some(2));
        assert!(m.offer(false));
        assert!(m.offer(true));
        assert_eq!(m.mouse((20., 80.), Left, Released), Stay);
    }

    #[test]
    fn highlights_only_change_for_visible_state_and_never_rearm_paste() {
        let mut m = menu(false, true);
        for x in [20., 34., 100.] {
            m.pointer = Some((x, 20.));
            assert_eq!(m.highlight(), Some((0, false)));
        }
        m.mouse((100., 20.), Left, Pressed);
        assert_eq!(m.highlight(), Some((0, true)));
        m.pointer = Some((100., 50.));
        assert_eq!(m.highlight(), Some((1, false)));
        assert_eq!(m.mouse((100., 50.), Left, Released), Stay);
        assert_eq!(m.highlight(), Some((1, false)));
        m.pointer = Some((100., 80.));
        assert_eq!(m.highlight(), None);
        m.offer(true);
        assert_eq!(m.highlight(), None);
        m.pointer = Some((101., 80.));
        assert_eq!(m.highlight(), Some((2, false)));
        m.offer(false);
        m.offer(true);
        assert_eq!(m.activate(), None);
    }

    #[test]
    fn opening_finger_cannot_trigger_a_command_and_cancellation_dismisses_the_menu() {
        use TouchPhase::*;
        let mut m = menu(true, true);
        m.holding = true;
        let cut = Some((70., 21.));
        assert_eq!(m.touch(Moved, cut, 1.), Stay);
        assert_eq!(m.highlight(), None);
        assert_eq!(m.touch(Ended, cut, 1.), Stay);
        assert!(!m.holding);
        assert_eq!(m.touch(Started, cut, 1.), Stay);
        assert_eq!(m.touch(Ended, cut, 1.), Invoke(CUT));
        for phase in [Started, Cancelled] {
            m.holding = true;
            assert_eq!(m.touch(phase, None, 1.), Close);
        }
    }

    #[test]
    fn touch_only_invokes_the_same_enabled_row_on_release() {
        use TouchPhase::*;
        let mut m = menu(false, true);
        let cut = Some((70., 21.));
        assert_eq!(m.touch(Ended, cut, 1.), Stay);
        m.step(false);
        assert_eq!(m.touch(Started, cut, 1.), Stay);
        assert_eq!(m.highlight(), Some((CUT, true)));
        assert_eq!(m.activate(), None);
        assert_eq!(m.cursor(), CursorIcon::Default);
        assert_eq!(m.touch(Ended, Some((74., 25.)), 1.), Invoke(CUT));
        assert_eq!(m.touch(Ended, cut, 1.), Stay);
        for y in [84., 106., 3.] {
            let at = Some((70., y));
            assert_eq!(m.touch(Started, at, 1.), Stay);
            assert_eq!(m.highlight(), None);
            assert_eq!(m.touch(Ended, at, 1.), Stay);
        }
        assert_eq!(m.touch(Started, Some((200., 15.)), 1.), Close);
    }

    #[test]
    fn interrupted_or_replaced_menu_rows_do_not_rearm() {
        use TouchPhase::*;
        let mut m = menu(true, true);
        let row = Some((40., 35.));
        for next in [None, Some((40., 39.)), Some((55., 35.))] {
            assert_eq!(m.touch(Started, row, 1.), Stay);
            assert_eq!(m.highlight(), Some((CUT, true)));
            assert_eq!(m.touch(Moved, next, 1.), Stay);
            assert_eq!(m.highlight(), None);
            assert_eq!(m.touch(Ended, row, 1.), Stay);
        }
        let paste = Some((50., 84.));
        assert_eq!(m.touch(Started, paste, 1.), Stay);
        assert_eq!(m.highlight(), Some((PASTE, true)));
        assert!(m.offer(false));
        assert!(m.offer(true));
        assert_eq!(m.touch(Ended, paste, 1.), Stay);
        assert_eq!(m.highlight(), None);
        m.zoom = 0.96;
        assert_eq!(m.touch(Started, Some((41., 34.)), 0.75), Stay);
        assert_eq!(m.touch(Ended, Some((51., 34.)), 0.75), Invoke(CUT));
    }

    #[test]
    fn matching_press_and_release_required_with_no_click_through() {
        let mut m = menu(true, true);
        for point in [(24., 106.), (2., 20.), (60., 144.)] {
            assert_eq!(m.mouse(point, Left, Pressed), Stay);
            assert_eq!(m.mouse(point, Left, Released), Stay);
        }
        assert_eq!(m.mouse((20., 16.), Left, Pressed), Stay);
        assert_eq!(m.cursor(), CursorIcon::Pointer);
        assert_eq!(m.mouse((20., 50.), Left, Released), Stay);
        assert_eq!(m.mouse((20., 50.), Left, Pressed), Stay);
        assert_eq!(m.mouse((20., 50.), Left, Released), Invoke(1));
        assert_eq!(m.mouse((20., 160.), Left, Pressed), Close);
    }

    #[test]
    fn menu_accelerators_use_the_live_selection_before_the_first_paint() {
        struct Field(Option<EditState>);
        impl Client for Field {
            fn paint(&mut self, _: &mut Frame, _: &mut Input, _: f32, _: f32) {}
            fn activate(&mut self, _: usize, _: &mut Input) {}
            fn key(&mut self, _: &Key, _: &mut Input) {}
            fn edit_state(&mut self, id: usize, _: EditState) -> Option<EditState> {
                assert_eq!(id, 42);
                self.0
            }
        }
        let unselected = field(true, false);
        let selected = field(true, true);
        let copy = Key::Character("c".into());
        let mut client = Field(Some(EditState::Selected));
        let editor = unselected.current(&mut client).unwrap();
        let mut menu = Menu::new(editor, (10., 10.), false, true);
        assert_eq!(menu.key(&copy, true, false), Invoke(1));
        assert_eq!(unselected.current(&mut client), Some(menu.field));
        client.0 = Some(EditState::Filled);
        assert_ne!(unselected.current(&mut client), Some(menu.field));
        let mut menu = Menu::new(
            selected.current(&mut client).unwrap(),
            (10., 10.),
            false,
            true,
        );
        assert_eq!(menu.key(&copy, true, false), Stay);
        client.0 = Some(EditState::Empty);
        let mut menu = Menu::new(
            selected.current(&mut client).unwrap(),
            (10., 10.),
            false,
            true,
        );
        assert_eq!(menu.key(&Key::Character("a".into()), true, false), Stay);
        client.0 = None;
        assert!(selected.current(&mut client).is_none());
    }

    #[test]
    fn mixed_commands_cannot_change_a_live_editor_or_its_clipboard() {
        let mut renderer = Renderer::new().unwrap();
        let frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        let field = field(true, true);
        let ctrl = ModifiersState::CONTROL;
        let meta = ModifiersState::SUPER;
        let alt = ModifiersState::ALT;
        let shift = ModifiersState::SHIFT;
        let cut = Key::Character("x".into());
        i.focus = Action::Control(field.id);
        assert!(!i.mixed_edit_chord(&cut, ctrl | alt));
        i.edit_labels(field.labels);
        i.register_editor(
            field.area,
            field.id,
            TextLine::new(&frame, 30., LABEL, "abc", 0..3),
            true,
        );
        for key in [
            cut.clone(),
            Key::Character("V".into()),
            Key::Character("c".into()),
            Key::Character("z".into()),
            Key::Named(NamedKey::Delete),
            Key::Named(NamedKey::Backspace),
        ] {
            for mixed in [ctrl | alt, meta | alt, ctrl | meta, ctrl | alt | meta] {
                assert!(i.mixed_edit_chord(&key, mixed));
                assert!(i.mixed_edit_chord(&key, mixed | shift));
            }
            for mods in [
                ModifiersState::empty(),
                shift,
                alt,
                ctrl,
                meta,
                ctrl | shift,
                meta | shift,
            ] {
                assert!(!i.mixed_edit_chord(&key, mods));
            }
        }
        assert!(!i.mixed_edit_chord(&Key::Named(NamedKey::Tab), ctrl | alt));
        i.inactive = true;
        assert!(!i.mixed_edit_chord(&cut, ctrl | alt));
        i.inactive = false;
        i.focus = Action::Control(70);
        assert!(!i.mixed_edit_chord(&cut, ctrl | alt));
    }

    #[test]
    fn alternate_chords_belong_only_to_the_visible_editor() {
        let mut renderer = Renderer::new().unwrap();
        let frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        let field = field(true, true);
        let insert = Key::Named(NamedKey::Insert);
        let delete = Key::Named(NamedKey::Delete);
        let ctrl = ModifiersState::CONTROL;
        let shift = ModifiersState::SHIFT;
        i.focus = Action::Control(field.id);
        assert_eq!(i.alternate(&insert, ctrl), None);
        i.edit_labels(field.labels);
        let line = TextLine::new(&frame, 30., LABEL, "abc", 0..3);
        i.register_editor(field.area, field.id, line, true);
        assert_eq!(i.alternate(&insert, ctrl), Some(COPY));
        assert_eq!(i.alternate(&insert, shift), Some(PASTE));
        assert_eq!(i.alternate(&delete, shift), Some(CUT));
        assert_eq!(i.alternate(&delete, ctrl), None);
        for mods in [
            ModifiersState::empty(),
            ModifiersState::SUPER,
            ctrl | shift,
            shift | ModifiersState::ALT,
        ] {
            assert_eq!(i.alternate(&insert, mods), None);
            assert_eq!(i.alternate(&delete, mods), None);
        }
        i.inactive = true;
        assert_eq!(i.alternate(&insert, shift), None);
        i.inactive = false;
        i.focus = Action::Control(70);
        assert_eq!(i.alternate(&delete, shift), None);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn middle_clear_before_repaint_uses_the_only_live_byte_boundary() {
        struct Field(EditState);
        impl Client for Field {
            fn paint(&mut self, _: &mut Frame, _: &mut Input, _: f32, _: f32) {}
            fn activate(&mut self, _: usize, _: &mut Input) {}
            fn key(&mut self, _: &Key, _: &mut Input) {}
            fn edit_state(&mut self, _: usize, _: EditState) -> Option<EditState> {
                Some(self.0)
            }
        }
        let mut renderer = Renderer::new().unwrap();
        let editor = field(true, true);
        for scale in [1., 1.25, 2.] {
            let f = renderer.frame(360, 480, scale, Theme::default()).unwrap();
            let mut i = Input::default();
            i.edit_labels(editor.labels);
            let mut client = Field(EditState::Selected);
            let text = "İzmir e\u{301} مرحبا 🪿!";
            let line = TextLine::new(&f, 45., LABEL, text, 0..text.len());
            i.register_editor(Area(12., 63., 226., 32.), editor.id, line, true);
            let point = (64., 79.);
            let old = i.fields.insertion(editor.id, point.0).unwrap();
            assert!(old > 0);
            let mut click = |client: &mut Field, point| {
                assert_eq!(i.middle_click(client, Pressed, point), None);
                i.middle_click(client, Released, point)
            };
            assert_eq!(click(&mut client, point), Some((editor.id, old)));
            client.0 = EditState::Empty;
            assert_eq!(click(&mut client, (18., 79.)), None);
            for pos in [point, (162., 79.), (45., 79.)] {
                assert_eq!(click(&mut client, pos), Some((editor.id, 0)));
            }
            i.middle_click(&mut client, Pressed, point);
            client.0 = EditState::Filled;
            assert_eq!(i.middle_click(&mut client, Released, point), None);
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn middle_paste_requires_a_matching_release_on_the_same_live_editor() {
        struct Field(Option<EditState>);
        impl Client for Field {
            fn paint(&mut self, _: &mut Frame, _: &mut Input, _: f32, _: f32) {}
            fn activate(&mut self, _: usize, _: &mut Input) {}
            fn key(&mut self, _: &Key, _: &mut Input) {}
            fn edit_state(&mut self, _: usize, _: EditState) -> Option<EditState> {
                self.0
            }
        }
        let mut renderer = Renderer::new().unwrap();
        let frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        let first = field(true, true);
        let mut client = Field(Some(first.state));
        i.edit_labels(first.labels);
        for (id, y) in [(first.id, 10.), (43, 50.)] {
            let line = TextLine::new(&frame, 30., LABEL, "abc", 0..3);
            i.register_editor(Area(10., y, 180., 30.), id, line, true);
        }
        let point = (30., 20.);
        assert_eq!(i.middle_click(&mut client, Released, point), None);
        for other in [(15., 20.), (35., 60.), (250., 20.)] {
            assert_eq!(i.middle_click(&mut client, Pressed, point), None);
            assert_eq!(i.middle_click(&mut client, Released, other), None);
            assert_eq!(i.middle_click(&mut client, Released, point), None);
        }
        i.middle_click(&mut client, Pressed, point);
        client.0 = None;
        assert_eq!(i.middle_click(&mut client, Released, point), None);
        client.0 = Some(first.state);
        i.middle_click(&mut client, Pressed, point);
        i.inactive = true;
        assert_eq!(i.middle_click(&mut client, Released, point), None);
        i.inactive = false;
        i.middle_click(&mut client, Pressed, point);
        assert_eq!(
            i.middle_click(&mut client, Released, (120., 20.)),
            Some((42, 3))
        );
    }

    #[test]
    fn alternate_cut_preserves_unavailable_selections_and_restores_modifiers() {
        struct Field(Option<EditState>, Vec<(Key, bool, bool)>);
        impl Client for Field {
            fn paint(&mut self, _: &mut Frame, _: &mut Input, _: f32, _: f32) {}
            fn activate(&mut self, _: usize, _: &mut Input) {}
            fn key(&mut self, key: &Key, i: &mut Input) {
                self.1.push((key.clone(), i.shortcut, i.shift));
            }
            fn edit_state(&mut self, _: usize, _: EditState) -> Option<EditState> {
                self.0
            }
        }
        let mut renderer = Renderer::new().unwrap();
        let frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        let field = field(true, false);
        i.edit_labels(field.labels);
        i.focus = Action::Control(field.id);
        i.shift = true;
        let line = TextLine::new(&frame, 30., LABEL, "abc", 0..3);
        i.register_editor(field.area, field.id, line, false);
        let mut client = Field(Some(EditState::Selected), Vec::new());
        i.alternate_key(&mut client, CUT);
        assert!(client.1.is_empty());
        i.clipboard_available = true;
        i.alternate_key(&mut client, CUT);
        assert_eq!((i.shortcut, i.shift), (false, true));
        client.0 = Some(EditState::Filled);
        i.alternate_key(&mut client, CUT);
        i.alternate_key(&mut client, COPY);
        i.alternate_key(&mut client, PASTE);
        client.0 = None;
        i.alternate_key(&mut client, PASTE);
        assert_eq!(
            client.1,
            [
                (Key::Character("x".into()), true, false),
                (Key::Named(NamedKey::Delete), false, true),
                (Key::Character("v".into()), true, false),
            ]
        );
        assert_eq!((i.shortcut, i.shift), (false, true));
    }

    #[test]
    fn first_menu_frame_uses_edits_queued_before_the_open_request() {
        let mut renderer = Renderer::new().unwrap();
        let mut f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        let before = field(true, false);
        i.edit_labels(before.labels);
        i.focus = Action::Control(before.id);
        i.clipboard_available = true;
        let register = |i: &mut Input, f: &Frame, text: &str, selected| {
            i.fields.clear();
            let line = TextLine::new(f, 30., LABEL, text, 0..text.len());
            i.register_editor(before.area, before.id, line, selected);
        };
        register(&mut i, &f, "abc", true);
        let mut m = Menu::new(before, (20., 20.), true, true);
        assert!(m.sync_editor(&i));
        assert_eq!(m.enabled, [true; 4]);
        m.paint(&mut f, 360., 480., Visual::SHOWN);
        register(&mut i, &f, "abcd", false);
        assert!(!m.sync_editor(&i), "close a visible menu on a change");

        let mut pending = Menu::new(field(true, true), (20., 20.), false, true);
        pending.step(true);
        assert!(!pending.sync_editor(&i), "never change a pending command");
        let mut m = Menu::new(field(true, true), (20., 20.), false, true);
        assert!(m.sync_editor(&i));
        assert_eq!(m.enabled, [false, false, false, true]);
        register(&mut i, &f, "", false);
        assert!(m.sync_editor(&i));
        assert_eq!(m.enabled, [false; 4]);
        i.clipboard_available = false;
        register(&mut i, &f, "abc", true);
        assert!(m.sync_editor(&i));
        assert_eq!(m.enabled, [false, false, false, true]);
    }

    #[test]
    fn editor_must_still_be_visible_focused_and_editable() {
        let mut renderer = Renderer::new().unwrap();
        let mut f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        let field = field(true, true);
        let mut m = Menu::new(field, (358., 477.), true, true);
        let line = |f: &Frame| TextLine::new(f, 30., LABEL, "abc", 0..3);
        i.edit_labels(field.labels);
        i.register_editor(field.area, field.id, line(&f), true);
        assert!(!m.sync_editor(&i));
        i.focus = Action::Control(42);
        assert!(m.sync_editor(&i));
        i.inactive = true;
        assert!(!m.sync_editor(&i));
        i.inactive = false;
        i.fields.clear();
        i.register_editor(Area(20., 10., 180., 30.), field.id, line(&f), true);
        assert!(!m.sync_editor(&i), "the field moved");
        i.fields.clear();
        i.focus = Action::Control(43);
        i.register_editor(field.area, 43, line(&f), true);
        assert!(!m.sync_editor(&i), "focus changed");
        i.focus = Action::Control(field.id);
        m.paint(&mut f, 360., 480., Visual::SHOWN);
        i.fields.clear();
        i.register_editor(field.area, field.id, line(&f), false);
        assert!(!m.sync_editor(&i));
        i.fields.clear();
        i.register_text(field.area, field.id, line(&f));
        assert!(!m.sync_editor(&i));
        let Area(x, y, w, h) = m.bounds.unwrap();
        assert!(x >= SP_2 && y >= SP_2 && x + w <= 352. && y + h <= 472.);
        assert_eq!(m.at((x + 20., y + 128.)), Some(3));
    }
}
