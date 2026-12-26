//! The shared shelf. Files can be added with a button or by dropping them here.

use super::{Window, ago, icon_button, nothing, now, section};
use crate::local::{Request, ask};
use crate::shelf::{Item, ItemKind, MAX_ITEM_BYTES, Shelf};
use crate::status;
use anyhow::{Context, Result, ensure};
use gtk4::prelude::*;
use gtk4::{Align, Box as Column, Button, ListBox, Orientation, gdk, gio, glib};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

pub struct Page {
    pub root: Column,
    empty: Column,
    list: ListBox,
    window: Weak<Window>,
    folder: RefCell<PathBuf>,
    /// What the list shows now, with its times.
    shown: RefCell<Option<Vec<(Item, String)>>>,
}

impl Page {
    pub fn new(window: &Weak<Window>) -> Self {
        let list = ListBox::builder()
            .selection_mode(gtk4::SelectionMode::None)
            .css_classes(["oxideck-shelf"])
            .build();
        let folder = icon_button("folder-open-symbolic", "Open the shelf's folder");
        folder.connect_clicked({
            let window = window.clone();
            move |_| {
                if let Some(window) = window.upgrade() {
                    let folder = window.shelf.folder.borrow().clone();
                    window.say_if_failed(open(&folder));
                }
            }
        });
        let empty = nothing(
            "folder-symbolic",
            "Drop files here to get them on your phone and tablet. What they send, and what you copy on this laptop, shows up here too.",
        );
        let content = Column::new(Orientation::Vertical, 0);
        content.append(&list);
        content.append(&empty);
        let beside = [folder.upcast_ref(), add_button(window).upcast_ref()]
            .map(|w: &gtk4::Widget| w.clone());
        Self {
            root: section("Shelf", &beside.each_ref(), &content),
            empty,
            list,
            window: window.clone(),
            folder: RefCell::default(),
            shown: RefCell::default(),
        }
    }

    pub fn show(&self, folder: PathBuf) {
        let now = now();
        let shelf = Shelf { folder };
        let items: Vec<_> = shelf
            .list()
            .into_iter()
            .map(|item| {
                let time = ago(item.time, now);
                (item, time)
            })
            .collect();
        self.folder.replace(shelf.folder);
        if self.shown.borrow().as_ref() == Some(&items) {
            return;
        }
        self.list.remove_all();
        for (item, time) in &items {
            self.list.append(&self.row(item, time));
        }
        self.empty.set_visible(items.is_empty());
        self.shown.replace(Some(items));
    }

    fn row(&self, item: &Item, time: &str) -> adw::ActionRow {
        let title = match &item.text {
            Some(text) => text.split_whitespace().collect::<Vec<_>>().join(" "),
            None => item.name.clone(),
        };
        let subtitle = match item.kind {
            ItemKind::Text => format!("From {}, {time}", item.from),
            _ => format!(
                "From {}, {time}, {}",
                item.from,
                glib::format_size(item.size)
            ),
        };
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(title)
            .title_lines(2)
            .subtitle(subtitle)
            .build();
        let path = self.folder.borrow().join(&item.id);
        let picture = match item.kind {
            ItemKind::Image => gtk4::Image::from_file(&path),
            ItemKind::Text => gtk4::Image::from_icon_name("edit-copy-symbolic"),
            ItemKind::File => gtk4::Image::from_icon_name("text-x-generic-symbolic"),
        };
        if item.kind == ItemKind::Image {
            picture.set_pixel_size(48);
        }
        row.add_prefix(&picture);
        let main = Button::builder()
            .label(if item.kind == ItemKind::Text {
                "Copy"
            } else {
                "Open"
            })
            .valign(Align::Center)
            .build();
        main.connect_clicked({
            let (window, kind, path) = (self.window.clone(), item.kind, path.clone());
            move |_| {
                let Some(window) = window.upgrade() else {
                    return;
                };
                if kind == ItemKind::Text {
                    window.say_if_failed(copy(&window, &path));
                } else {
                    window.say_if_failed(open(&path));
                }
            }
        });
        row.add_suffix(&main);
        let delete = icon_button("user-trash-symbolic", "Delete from the shelf");
        delete.add_css_class("dim-label");
        delete.connect_clicked({
            let (window, id) = (self.window.clone(), item.id.clone());
            move |_| {
                let Some(window) = window.upgrade() else {
                    return;
                };
                let folder = window.shelf.folder.borrow().clone();
                window.say_if_failed(Shelf { folder }.delete(&id));
                window.say_if_failed(ask(&Request::ShelfChanged));
                window.refresh();
            }
        });
        row.add_suffix(&delete);
        row
    }
}

/// Adds the files that are dropped on it.
pub fn drop_target(window: &Weak<Window>) -> gtk4::DropTarget {
    let target = gtk4::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    let window = window.clone();
    target.connect_drop(move |_, dropped, _, _| {
        let (Some(window), Ok(files)) = (window.upgrade(), dropped.get::<gdk::FileList>()) else {
            return false;
        };
        add(&window, files.files());
        true
    });
    target
}

fn add_button(window: &Weak<Window>) -> Button {
    let button = Button::builder()
        .label("Add files")
        .valign(Align::Center)
        .build();
    let window = window.clone();
    button.connect_clicked(move |_| {
        let Some(window) = window.upgrade() else {
            return;
        };
        glib::spawn_future_local(async move {
            let dialog = gtk4::FileDialog::builder().title("Add files").build();
            // An error means that the user closed it.
            if let Ok(files) = dialog.open_multiple_future(Some(&window.main)).await {
                add(&window, files.iter::<gio::File>().flatten().collect());
            }
        });
    });
    button
}

fn add(window: &Rc<Window>, files: Vec<gio::File>) {
    let window = window.clone();
    let folder = window.shelf.folder.borrow().clone();
    let paths: Vec<_> = files.iter().filter_map(gio::File::path).collect();
    glib::spawn_future_local(async move {
        for path in paths {
            let shelf = Shelf {
                folder: folder.clone(),
            };
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let copied = gio::spawn_blocking(move || copy_in(&shelf, &path)).await;
            match copied {
                Ok(Ok(())) => window.say(&format!("{name} is on the shelf")),
                Ok(Err(error)) => window.say(&format!("{name}: {error:#}")),
                Err(_) => window.say(&format!("{name} couldn't be added")),
            }
            window.say_if_failed(ask(&Request::ShelfChanged));
        }
        window.refresh();
    });
}

fn copy_in(shelf: &Shelf, path: &Path) -> Result<()> {
    let mut from = File::open(path)?;
    let about = from.metadata()?;
    ensure!(about.is_file(), "only files can be added");
    ensure!(
        about.len() <= MAX_ITEM_BYTES,
        "this is too large for the shelf"
    );
    let part = shelf.new_part()?;
    std::io::copy(&mut from, &mut part.as_file())?;
    let name = path.file_name().context("no name")?.to_string_lossy();
    shelf.finish(part, &status::current().name, &name)?;
    Ok(())
}

fn copy(window: &Window, path: &Path) -> Result<()> {
    let text = std::fs::read_to_string(path).context("this is not on the shelf any more")?;
    window.main.clipboard().set_text(&text);
    window.say("Copied");
    Ok(())
}

fn open(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path.parent().context("no folder")?)?;
    let address = gio::File::for_path(path).uri();
    gio::AppInfo::launch_default_for_uri(&address, gio::AppLaunchContext::NONE)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_keep_their_name_and_large_ones_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = Shelf {
            folder: dir.path().join("shelf"),
        };
        let path = dir.path().join("notes.pdf");
        std::fs::write(&path, "content").unwrap();

        copy_in(&shelf, &path).unwrap();

        let items = shelf.list();
        assert_eq!((items[0].name.as_str(), items[0].size), ("notes.pdf", 7));

        File::create(&path)
            .unwrap()
            .set_len(MAX_ITEM_BYTES + 1)
            .unwrap();
        assert!(copy_in(&shelf, &path).is_err());
        assert!(copy_in(&shelf, dir.path()).is_err());
        assert_eq!(shelf.list().len(), 1);
    }
}
