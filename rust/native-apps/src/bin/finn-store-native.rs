use finn_native_apps::*;
#[allow(dead_code)]
#[path = "../../../apps/store/src/catalog.rs"]
mod catalog;
use catalog::{ItemAction, StoreItem};
#[derive(Default)]
struct Store {
    items: Vec<StoreItem>,
    query: Editor,
    start: usize,
    count: usize,
    shown: Vec<usize>,
    confirmation: Option<StoreItem>,
    status: String,
    task: Option<Task<(Vec<StoreItem>, String)>>,
}
impl Store {
    fn load(&mut self, action: Option<ItemAction>) {
        self.status = "Loading…".into();
        self.confirmation = None;
        self.task = Some(Task::spawn(move || {
            match action {
                Some(ItemAction::Launch(id)) => {
                    finn_session_client::launch(&id, None).map_err(|e| e.to_string())?
                }
                Some(ItemAction::InstallFlatpak { remote, id, branch }) => {
                    catalog::install_flatpak(&remote, &id, &branch)?
                }
                Some(ItemAction::UninstallFlatpak { id, branch }) => {
                    catalog::uninstall_flatpak(&id, &branch)?
                }
                _ => {}
            }
            let snapshot = catalog::load_catalogue();
            Ok((
                snapshot.items,
                snapshot.warning.unwrap_or(snapshot.source_label),
            ))
        }));
    }
}
fn verb(action: &ItemAction) -> &'static str {
    match action {
        ItemAction::Launch(_) => "Open",
        ItemAction::InstallFlatpak { .. } => "Install",
        ItemAction::UninstallFlatpak { .. } => "Remove",
        ItemAction::Unavailable => "Unavailable",
    }
}
impl Client for Store {
    fn paint(&mut self, f: &mut Frame, i: &mut Input, w: f32, h: f32) {
        window_title(f, i, w, h, "Store");
        if let Some(item) = &self.confirmation {
            f.label(
                &format!("{} {}?", verb(&item.action), item.name),
                12.,
                74.,
                SECTION,
                w - 24.,
                WINDOW_INK,
            );
            f.label(
                &format!("{} · {}", item.source, item.id),
                12.,
                102.,
                BODY,
                w - 24.,
                WINDOW_HINT,
            );
            i.button(f, Area(12., 134., 100., 34.), 2, "Cancel", false);
            i.button(f, Area(120., 134., 100., 34.), 3, verb(&item.action), true);
            return;
        }
        self.query
            .field(f, i, Area(12., 44., w - 132., 32.), "Search apps");
        i.button_enabled(
            f,
            Area(w - 112., 44., 100., 32.),
            4,
            "Refresh",
            false,
            self.task.is_none(),
        );
        self.count = count(h);
        let q = self.query.text.to_lowercase();
        self.shown = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, a)| a.name.to_lowercase().contains(&q) || a.id.contains(&q))
            .map(|(n, _)| n)
            .collect();
        if self.task.is_none() {
            for (n, &id) in self
                .shown
                .iter()
                .skip(self.start)
                .take(self.count)
                .enumerate()
            {
                let app = &self.items[id];
                row(
                    f,
                    i,
                    w,
                    n,
                    ROW + id,
                    &app.name,
                    &format!("{}   ·   {}", app.source, verb(&app.action)),
                    false,
                );
            }
        }
        footer(f, w, h, &self.status);
    }
    fn activate(&mut self, id: usize, _: &mut Input) {
        if self.task.is_some() {
            return;
        }
        if let Some(item) = &self.confirmation {
            if id == 3 {
                self.load(Some(item.action.clone()))
            } else if id == 2 {
                self.confirmation = None
            }
        } else if id == 4 {
            self.load(None)
        } else if let Some(app) = id.checked_sub(ROW).and_then(|n| self.items.get(n)) {
            match &app.action {
                ItemAction::Launch(_) => self.load(Some(app.action.clone())),
                ItemAction::Unavailable => self.status = app.note.clone(),
                _ => self.confirmation = Some(app.clone()),
            }
        }
    }
    fn key(&mut self, k: &Key, i: &mut Input) {
        if let Some(id) = focused_button(k, i) {
            self.activate(id, i);
            return;
        }
        if self.confirmation.is_some() {
            if matches!(k, Key::Named(NamedKey::Escape)) {
                self.confirmation = None
            }
            return;
        }
        if !page(k, &mut self.start, self.count, self.shown.len()) && self.query.key(k, i) {
            self.start = 0;
            i.focus = Action::Control(FIELD)
        }
    }
    fn wants_paste(&self) -> bool {
        true
    }
    fn wants_clipboard(&self) -> bool {
        true
    }
    fn paste(&mut self, id: usize, t: &str) {
        if id == FIELD && self.confirmation.is_none() {
            self.query.insert(t);
            self.start = 0
        }
    }
    fn select_text(&mut self, _: usize, s: TextSelection) {
        self.query.select(s)
    }
    fn commit_text(&mut self, _: usize, t: &str) {
        self.query.insert(t);
        self.start = 0;
    }
    fn poll(&mut self) -> bool {
        let Some(res) = Task::poll(&mut self.task) else {
            return false;
        };
        match res {
            Ok((items, status)) => {
                self.items = items;
                self.status = status;
                self.start = 0;
            }
            Err(e) => self.status = e,
        }
        true
    }
    fn work_pending(&self) -> bool {
        self.task.is_some()
    }
}
fn main() -> Result {
    let mut store = Store::default();
    store.load(None);
    window::run("Store", store)
}
