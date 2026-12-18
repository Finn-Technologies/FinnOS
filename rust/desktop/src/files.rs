use gtk::{
    gio, glib, prelude::*, Box, Button, Entry, FileChooserAction, FileChooserWidget, Label,
    Orientation,
};
use std::path::{Path, PathBuf};

fn valid_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\0']) && !matches!(name, "." | "..")
}

fn open(chooser: &FileChooserWidget, status: &Label) {
    let Some(file) = chooser.file() else {
        status.set_text("Select a file or folder");
        return;
    };
    if file.query_file_type(gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE)
        == gio::FileType::Directory
    {
        if let Err(e) = chooser.set_current_folder_file(&file) {
            status.set_text(&e.to_string())
        }
    } else if let Err(e) =
        gio::AppInfo::launch_default_for_uri(&file.uri(), gio::AppLaunchContext::NONE)
    {
        status.set_text(&e.to_string());
    }
}

pub fn page() -> Box {
    let page = Box::new(Orientation::Vertical, 8);
    let chooser = FileChooserWidget::new(FileChooserAction::Open);
    chooser.set_local_only(true);
    page.pack_start(&chooser, true, true, 0);
    let status = Label::new(None);
    status.set_line_wrap(true);
    status.set_xalign(0.);
    let bar = Box::new(Orientation::Horizontal, 6);
    let launch = Button::with_label("Open");
    finn_ui::style(&launch, "suggested-action");
    let name = Entry::new();
    name.set_placeholder_text(Some("New name"));
    bar.add(&launch);
    bar.pack_start(&name, true, true, 0);
    page.add(&bar);
    page.add(&status);
    chooser.connect_file_activated({
        let status = status.clone();
        move |c| open(c, &status)
    });
    launch.connect_clicked({
        let chooser = chooser.clone();
        let status = status.clone();
        move |_| open(&chooser, &status)
    });
    for action in ["Create folder", "Rename", "Duplicate"] {
        let button = Button::with_label(action);
        bar.add(&button);
        let chooser = chooser.clone();
        let status = status.clone();
        let name = name.clone();
        button.connect_clicked(move |b| {
            let input = name.text();
            if !valid_name(&input) {
                status.set_text("Enter a single file or folder name");
                return;
            }
            if action == "Create folder" {
                let Some(folder) = chooser.current_folder() else {
                    status.set_text("Open a folder first");
                    return;
                };
                match std::fs::create_dir(folder.join(input.as_str())) {
                    Ok(()) => {
                        status.set_text("Folder created");
                        name.set_text("")
                    }
                    Err(e) => status.set_text(&e.to_string()),
                }
                return;
            }
            let Some(file) = chooser.file() else {
                status.set_text("Select a file first");
                return;
            };
            if action == "Rename" {
                match file.set_display_name(&input, gio::Cancellable::NONE) {
                    Ok(f) => {
                        status.set_text("Renamed");
                        name.set_text("");
                        let _ = chooser.set_file(&f);
                    }
                    Err(e) => status.set_text(&e.to_string()),
                }
                return;
            }
            let Some(folder) = file.parent() else {
                status.set_text("No parent folder");
                return;
            };
            status.set_text("Copying…");
            b.set_sensitive(false);
            let b = b.clone();
            let status = status.clone();
            file.copy_async(
                &folder.child(Path::new(input.as_str())),
                gio::FileCopyFlags::NOFOLLOW_SYMLINKS,
                glib::Priority::DEFAULT,
                gio::Cancellable::NONE,
                None,
                move |result| {
                    b.set_sensitive(true);
                    match result {
                        Ok(()) => status.set_text("Copy created"),
                        Err(e) => status.set_text(&e.to_string()),
                    }
                },
            );
        });
    }
    if let Some(path) = std::env::args_os().nth(2).map(PathBuf::from) {
        match path.canonicalize() {
            Ok(p) => {
                let ok = if p.is_dir() {
                    chooser.set_current_folder(p)
                } else {
                    chooser.set_filename(p)
                };
                if !ok {
                    status.set_text("Could not select the requested path")
                }
            }
            Err(e) => status.set_text(&e.to_string()),
        }
    }
    page
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_stay_inside_folder() {
        for name in ["", ".", "..", "/etc", "../a", "a/b", "a\0"] {
            assert!(!super::valid_name(name))
        }
        for name in ["résumé.pdf", ".config", "notes 2"] {
            assert!(super::valid_name(name))
        }
    }
}
