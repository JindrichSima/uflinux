use super::super::preferences::{BACKGROUNDS, WALLPAPERS, load_thumbnail};
use super::*;
use gtk::gdk::Texture;
use std::{
    cell::Cell,
    path::{Path, PathBuf},
};

const TITLE: &str = mark("Sign-in background");
const INVALID: &str = mark("Choose a PNG, JPEG or WebP image up to 32 MiB and 16 megapixels.");

fn current() -> String {
    if Path::new(greeter::BACKGROUND).is_file() {
        greeter::BACKGROUND
    } else {
        DEFAULT_WALLPAPER
    }
    .into()
}

fn picture(width: i32, height: i32) -> (gtk::Overlay, gtk::Picture) {
    // Constrain the preview independently of the source image's natural size.
    let frame = gtk::Overlay::builder()
        .width_request(width)
        .height_request(height)
        .overflow(gtk::Overflow::Hidden)
        .css_classes(["preview"])
        .build();
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .build();
    frame.add_overlay(&picture);
    (frame, picture)
}

pub(super) fn row(page: &Rc<List>, group: &adw::PreferencesGroup) {
    let row = adw::ActionRow::builder()
        .title(tr(TITLE))
        .activatable(true)
        .build();
    let (frame, preview) = picture(64, 36);
    frame.set_valign(gtk::Align::Center);
    row.add_prefix(&frame);
    row.add_suffix(&icon("go-next-symbolic", 16));
    preview.connect_map(|picture| load_thumbnail(current(), picture));
    let page = page.clone();
    row.connect_activated(move |_| open(&page, &preview));
    group.add(&row);
}

fn open(page: &Rc<List>, thumbnail: &gtk::Picture) {
    let Some(app) = page.app.upgrade() else {
        return;
    };
    let form = Form::new(page, TITLE, mark("Save"));
    form.dialog.set_follows_content_size(false);
    form.dialog.set_content_height(570);
    form.save.set_sensitive(false);
    let (frame, preview) = picture(200, 176);
    let tint = gtk::Box::new(gtk::Orientation::Vertical, 0);
    tint.add_css_class("setup-tint");
    tint.set_can_target(false);
    frame.add_overlay(&tint);
    form.body.append(&frame);
    load_thumbnail(current(), &preview);
    let description = gtk::Label::builder().wrap(true).xalign(0.)
        .label(tr("Everyone can see this picture at local and Moonlight sign-in. A copy is saved on this device."))
        .css_classes(["dim-label"]).build();
    form.body.append(&description);

    let reset = Rc::new(Cell::new(false));
    let select = {
        let save = form.save.downgrade();
        let error = form.error.clone();
        let reset = reset.clone();
        let version = Rc::new(Cell::new(0));
        let preview = preview.clone();
        move |path: PathBuf| {
            let Some(save) = save.upgrade() else { return };
            save.set_sensitive(false);
            error.set_visible(false);
            preview.set_tooltip_text(None); // discard a late thumbnail of the previous image
            let request = version.get() + 1;
            version.set(request);
            let (preview, version, reset, error) = (
                preview.clone(),
                version.clone(),
                reset.clone(),
                error.clone(),
            );
            let default = path == Path::new(DEFAULT_WALLPAPER);
            glib::spawn_future_local(async move {
                let result = gio::spawn_blocking(move || decode(&path)).await;
                if version.get() != request {
                    return;
                }
                if let Ok(Some(texture)) = result {
                    preview.set_paintable(Some(&texture));
                    reset.set(default);
                    save.set_sensitive(!default || Path::new(greeter::BACKGROUND).exists());
                } else {
                    error.set_text(&tr(INVALID));
                    error.set_visible(true);
                }
            });
        }
    };
    let grid = gtk::Grid::builder()
        .column_homogeneous(true)
        .column_spacing(6)
        .row_spacing(6)
        .build();
    for (index, (file, label)) in WALLPAPERS.into_iter().enumerate() {
        let path = format!("{BACKGROUNDS}/{file}.jpg");
        let (frame, tile) = picture(64, 62);
        load_thumbnail(path.clone(), &tile);
        let button = gtk::Button::builder()
            .child(&frame)
            .tooltip_text(label)
            .css_classes(["flat", "gallery-tile"])
            .build();
        button.update_property(&[gtk::accessible::Property::Label(label)]);
        let select = select.clone();
        button.connect_clicked(move |_| select(PathBuf::from(&path)));
        grid.attach(&button, index as i32 % 3, index as i32 / 3, 1, 1);
    }
    form.body.append(&grid);
    let choose = gtk::Button::with_label(&tr("Choose Picture…"));
    let parent = page.app.clone();
    let pick = select.clone();
    choose.connect_clicked(move |_| {
        let Some(parent) = parent.upgrade().and_then(|app| app.parent()) else {
            return;
        };
        let pick = pick.clone();
        glib::spawn_future_local(async move {
            let dialog = gtk::FileDialog::builder()
                .title(tr("Choose wallpaper"))
                .build();
            let filter = gtk::FileFilter::new();
            for mime in ["image/png", "image/jpeg", "image/webp"] {
                filter.add_mime_type(mime);
            }
            dialog.set_default_filter(Some(&filter));
            if let Ok(file) = dialog.open_future(Some(&parent)).await
                && let Some(path) = file.path()
            {
                pick(path);
            }
        });
    });
    let restore = gtk::Button::with_label(&tr("Restore default wallpaper"));
    restore.add_css_class("flat");
    restore.connect_clicked(move |_| select(DEFAULT_WALLPAPER.into()));
    form.body.append(&choose);
    form.body.append(&restore);
    let weak = form.dialog.downgrade();
    let error = form.error;
    let thumbnail = thumbnail.downgrade();
    form.save.connect_clicked(move |_| {
        let Some(dialog) = weak.upgrade() else { return };
        let Some(texture) = preview.paintable().and_downcast::<Texture>() else {
            return;
        };
        let texture = (!reset.get()).then_some(texture);
        let error = error.clone();
        let thumbnail = thumbnail.clone();
        dialog.set_sensitive(false);
        dialog.set_can_close(false);
        glib::spawn_future_local(async move {
            let result = apply(texture).await;
            dialog.set_sensitive(true);
            dialog.set_can_close(true);
            match result {
                Ok(()) => {
                    if let Some(thumbnail) = thumbnail.upgrade() {
                        load_thumbnail(current(), &thumbnail);
                    }
                    dialog.close();
                }
                Err(message) => {
                    error.set_text(&tr(bus::error_message(&message)));
                    error.set_visible(true);
                }
            }
        });
    });
    form.dialog.present(app.parent().as_ref());
}

fn decode(path: &Path) -> Option<Texture> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > greeter::MAX_BACKGROUND_BYTES as u64 {
        return None;
    }
    let mut data = Vec::new();
    file.take(greeter::MAX_BACKGROUND_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .ok()?;
    if !greeter::valid_picture(&data) {
        return None;
    }
    Texture::from_bytes(&glib::Bytes::from_owned(data)).ok()
}

async fn apply(texture: Option<Texture>) -> Result<()> {
    let params = gio::spawn_blocking(move || {
        let bytes = texture.map(|image| image.save_to_png_bytes());
        let data = bytes.as_deref().unwrap_or_default();
        if data.len() > greeter::MAX_BACKGROUND_BYTES {
            return Err(mark(
                "The saved image exceeds 32 MiB. Choose a smaller picture.",
            ));
        }
        Ok(glib::Variant::tuple_from_iter([
            glib::Variant::array_from_fixed_array(data),
        ]))
    })
    .await
    .map_err(|_| INVALID)??;
    ensure_agent().await?;
    let system = gio::bus_get_future(gio::BusType::System)
        .await
        .map_err(|e| e.to_string())?;
    bus::call(
        &system,
        SYSTEM_NAME,
        SYSTEM_PATH,
        SYSTEM_NAME,
        "SetSignInBackground",
        Some(&params),
    )
    .await?;
    Ok(())
}
