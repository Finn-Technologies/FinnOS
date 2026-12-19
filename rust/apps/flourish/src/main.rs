mod icons;
mod tabs;
mod ui;
mod url;

use finn_ui::gtk::{self, prelude::*};

fn main() {
    let app = gtk::Application::builder()
        .application_id("org.finnos.flourish")
        .build();
    app.connect_activate(|app| {
        finn_ui::theme();
        let gw = ui::build_window();
        gw.window().set_application(Some(app));
        gw.show_all();
    });
    app.run();
}
