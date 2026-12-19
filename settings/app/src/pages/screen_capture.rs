use super::*;
use std::{cell::Cell, cell::RefCell, rc::Rc};

// Only one write in flight. A burst of edits replaces the waiting snapshot.
#[derive(Default)]
struct Editor {
    busy: Cell<bool>,
    initialized: Cell<bool>,
    displayed_dir: RefCell<Option<String>>,
    waiting: RefCell<Option<Action>>,
    syncing: Cell<bool>,
    refresh: RefCell<Vec<Box<dyn Fn(&Snapshot)>>>,
    draft: RefCell<ScreenCapture>,
    capabilities: RefCell<CaptureCapabilities>,
}
impl Editor {
    fn sync(&self, state: &Snapshot) {
        if self.busy.get()
            || (self.initialized.replace(true)
                && *self.draft.borrow() == state.screen_capture
                && *self.capabilities.borrow() == state.capture_capabilities)
        {
            return;
        }
        self.syncing.set(true);
        self.draft.replace(state.screen_capture.clone());
        self.capabilities
            .replace(state.capture_capabilities.clone());
        for update in self.refresh.borrow().iter() {
            update(state);
        }
        self.syncing.set(false);
    }
    fn save(self: &Rc<Self>, app: &Rc<App>, action: Action) {
        if self.syncing.get() {
            return;
        }
        self.waiting.replace(Some(action));
        if self.busy.replace(true) {
            return;
        }
        let editor = self.clone();
        let app = app.clone();
        let hold = app.application.hold();
        glib::spawn_future_local(async move {
            let _hold = hold;
            loop {
                let next = editor.waiting.take();
                let Some(action) = next else { break };
                match settings_core::bus::execute(&action).await {
                    Ok(_) => {
                        let value = match action {
                            Action::SetScreenCapture { screen_capture } => screen_capture,
                            Action::ResetScreenCapture {} => ScreenCapture::default(),
                            _ => unreachable!(),
                        };
                        app.state.borrow_mut().screen_capture = value;
                    }
                    Err(e) => app.error(&e),
                }
            }
            editor.busy.set(false);
            // Changed is coalesced by the service. An older local snapshot
            // must never overwrite a successful write before that signal.
            editor.initialized.set(false);
            editor.sync(&app.state.borrow());
        });
    }
}
pub fn page(app: &Rc<App>, parent: &gtk::Box) {
    let draft = Rc::new(Editor::default());
    draft
        .draft
        .replace(app.state.borrow().screen_capture.clone());
    let sender = Rc::downgrade(app);
    let send_draft = draft.clone();
    let send: Rc<dyn Fn()> = Rc::new(move || {
        if let Some(app) = sender.upgrade() {
            let screen_capture = send_draft.draft.borrow().clone();
            send_draft.save(&app, Action::SetScreenCapture { screen_capture });
        }
    });

    screenshots(app, parent, &draft, &send);
    recording(app, parent, &draft, &send);
    backend(app, parent);
    shortcuts(parent);

    let reset = group(parent, NO_TEXT);
    reset.set_description(Some(&crate::widgets::tr(
        "Restore all capture and recording options to their original values.",
    )));
    let restore = gtk::Button::with_label(&tr("Restore defaults"));
    let weak = Rc::downgrade(app);
    let editor = draft.clone();
    restore.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            editor.displayed_dir.take();
            editor.draft.replace(ScreenCapture::default());
            editor.save(&app, Action::ResetScreenCapture {});
        }
    });
    app.bind_for(Surface::Full, parent, move |state| draft.sync(state));
    restore.set_halign(gtk::Align::Start);
    reset.add(&restore);
}

/// Screenshots group: format, folder, clipboard, flash, cursor, delay.
fn screenshots(app: &Rc<App>, parent: &gtk::Box, draft: &Rc<Editor>, send: &Rc<dyn Fn()>) {
    let destination = group(parent, "Storage");
    let parent = &group(parent, "Screenshots");
    let formats = [
        (CaptureFormat::Webp, mark("WebP (smaller files)")),
        (CaptureFormat::Png, mark("PNG (lossless)")),
        (CaptureFormat::Jpeg, "JPEG"),
    ];
    let labels = formats
        .iter()
        .map(|(_, label)| tr(label).to_string())
        .collect::<Vec<_>>();
    let format = dropdown(parent, "Image format", &labels);
    bind_dropdown(draft, &format, move |s| {
        formats
            .iter()
            .position(|(format, _)| *format == s.screen_capture.image_format)
            .unwrap_or(0) as u32
    });
    let send1 = send.clone();
    let draft1 = draft.clone();
    format.connect_selected_notify(move |drop| {
        if let Some((format, _)) = formats.get(drop.selected() as usize) {
            draft1.draft.borrow_mut().image_format = *format;
            send1();
        }
    });

    let folder = entry(&destination, "Save location", "");
    folder.set_show_apply_button(true);
    destination.set_description(Some(&tr(
        "Screenshots and recordings use the same folder. Clear the path to use the default.",
    )));
    let target = folder.downgrade();
    let editor = Rc::downgrade(draft);
    draft.refresh.borrow_mut().push(Box::new(move |s| {
        let Some(editor) = editor.upgrade() else {
            return;
        };
        let path = &s.screen_capture.screenshot_dir;
        if editor.displayed_dir.borrow().as_ref() == Some(path) {
            return;
        }
        editor.displayed_dir.replace(Some(path.clone()));
        if let Some(folder) = target.upgrade() {
            let dir = settings_core::files::screenshot_dir(path);
            folder.set_text(&dir.to_string_lossy());
            folder.set_tooltip_text(Some(&dir.to_string_lossy()));
        }
    }));
    let picker = gtk::Button::from_icon_name("folder-open-symbolic");
    crate::pages::flyout::named(&picker, &tr("Choose save location"));
    picker.set_valign(gtk::Align::Center);
    folder.add_suffix(&picker);
    let weak = Rc::downgrade(app);
    let folder_text = folder.downgrade();
    picker.connect_clicked(move |_| {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let Some(folder) = folder_text.upgrade() else {
            return;
        };
        glib::MainContext::default().spawn_local(async move {
            let chooser = gtk::FileDialog::builder()
                .title(tr("Choose save location"))
                .build();
            if let Ok(file) = chooser.select_folder_future(app.parent().as_ref()).await {
                if let Some(path) = file.path().map(|path| path.to_string_lossy().to_string()) {
                    folder.set_text(&path);
                    folder.emit_by_name::<()>("apply", &[]);
                }
            }
        });
    });
    let send4 = send.clone();
    let draft4 = draft.clone();
    let weak = Rc::downgrade(app);
    folder.connect_apply(move |entry| {
        let path = field_text(entry);
        if !path.is_empty() && (!std::path::Path::new(&path).is_absolute() || path.len() > 4096) {
            if let Some(app) = weak.upgrade() {
                app.error(mark("Enter an absolute folder path."));
            }
            return;
        }
        draft4.displayed_dir.take();
        draft4.draft.borrow_mut().screenshot_dir = path;
        send4();
    });

    switch(
        app,
        parent,
        &draft,
        &send,
        "Copy to clipboard",
        |p| p.copy_to_clipboard,
        |p, value| p.copy_to_clipboard = value,
    );
    switch(
        app,
        parent,
        &draft,
        &send,
        "Flash screen when capturing",
        |p| p.flash,
        |p, value| p.flash = value,
    );
    switch(
        app,
        parent,
        &draft,
        &send,
        "Include mouse cursor",
        |p| p.include_cursor,
        |p, value| p.include_cursor = value,
    );

    let (delay, _) = spin(
        parent,
        mark("Delay before capture (seconds)"),
        0.,
        MAX_DELAY_SECONDS as f64,
        draft.draft.borrow().delay_seconds as f64,
    );
    let send5 = send.clone();
    let draft5 = draft.clone();
    let target = delay.downgrade();
    draft.refresh.borrow_mut().push(Box::new(move |s| {
        if let Some(spin) = target.upgrade() {
            spin.set_value(s.screen_capture.delay_seconds as f64);
        }
    }));
    delay.connect_value_notify(move |spin| {
        draft5.draft.borrow_mut().delay_seconds = spin.value() as u8;
        send5();
    });
}

/// Recording group: target, quality preset, audio, frame rate, and the advanced expander.
fn recording(app: &Rc<App>, parent: &gtk::Box, draft: &Rc<Editor>, send: &Rc<dyn Fn()>) {
    let target_group = group(parent, "Capture");
    let parent = &group(parent, "Screen recording");
    target_group.set_description(Some(&crate::widgets::tr(
        "Window is for screenshots only. Recording asks you to select an area instead.",
    )));
    let targets = [
        CaptureTarget::Screen,
        CaptureTarget::Window,
        CaptureTarget::Area,
    ];
    let labels = targets
        .iter()
        .map(|t| tr(t.label()).to_string())
        .collect::<Vec<_>>();
    let target = dropdown(&target_group, "Capture target", &labels);
    bind_dropdown(draft, &target, move |s| {
        targets
            .iter()
            .position(|t| *t == s.screen_capture.target)
            .unwrap_or(0) as u32
    });
    let send1 = send.clone();
    let draft1 = draft.clone();
    target.connect_selected_notify(move |drop| {
        if let Some(target) = targets.get(drop.selected() as usize) {
            draft1.draft.borrow_mut().target = *target;
            send1();
        }
    });

    let qualities = [
        CaptureQuality::Medium,
        CaptureQuality::High,
        CaptureQuality::VeryHigh,
        CaptureQuality::Ultra,
        CaptureQuality::ConstantBitrate,
    ];
    let labels = qualities
        .iter()
        .map(|quality| tr(quality.label()).to_string())
        .collect::<Vec<_>>();
    let quality = dropdown(parent, "Video quality", &labels);
    let row = quality.downgrade();
    draft.refresh.borrow_mut().push(Box::new(move |state| {
        if let Some(row) = row.upgrade() {
            row.set_subtitle(state.screen_capture.quality.hint());
        }
    }));
    bind_dropdown(draft, &quality, move |s| {
        qualities
            .iter()
            .position(|q| *q == s.screen_capture.quality)
            .unwrap_or(2) as u32
    });
    let send2 = send.clone();
    let draft2 = draft.clone();
    quality.connect_selected_notify(move |drop| {
        if let Some(quality) = qualities.get(drop.selected() as usize) {
            draft2.draft.borrow_mut().quality = *quality;
            send2();
        }
    });

    let sources = [
        AudioSource::None,
        AudioSource::Output,
        AudioSource::Input,
        AudioSource::OutputAndInput,
    ];
    let labels = sources
        .iter()
        .map(|a| tr(a.label()).to_string())
        .collect::<Vec<_>>();
    let audio = dropdown(parent, "Audio", &labels);
    bind_dropdown(draft, &audio, move |s| {
        sources
            .iter()
            .position(|a| *a == s.screen_capture.audio_source)
            .unwrap_or(0) as u32
    });
    let send3 = send.clone();
    let draft3 = draft.clone();
    audio.connect_selected_notify(move |drop| {
        if let Some(source) = sources.get(drop.selected() as usize) {
            draft3.draft.borrow_mut().audio_source = *source;
            send3();
        }
    });

    let (fps, _) = spin(
        parent,
        mark("Frame rate (frames per second)"),
        1.,
        MAX_FPS as f64,
        draft.draft.borrow().fps as f64,
    );
    let send4 = send.clone();
    let draft4 = draft.clone();
    let target = fps.downgrade();
    draft.refresh.borrow_mut().push(Box::new(move |s| {
        if let Some(spin) = target.upgrade() {
            spin.set_value(s.screen_capture.fps as f64);
        }
    }));
    fps.connect_value_notify(move |spin| {
        draft4.draft.borrow_mut().fps = spin.value() as u8;
        send4();
    });

    // Bitrate is only meaningful for the constant-bitrate preset, exactly like the
    // backend frontend, so its row is revealed only when that preset is selected.
    let (bitrate, bitrate_row) = spin(
        parent,
        mark("Bitrate (kilobits per second)"),
        1.,
        MAX_BITRATE_KBPS as f64,
        draft.draft.borrow().bitrate_kbps as f64,
    );
    let send5 = send.clone();
    let draft5 = draft.clone();
    let target = bitrate.downgrade();
    draft.refresh.borrow_mut().push(Box::new(move |s| {
        if let Some(spin) = target.upgrade() {
            spin.set_value(s.screen_capture.bitrate_kbps as f64);
        }
    }));
    bitrate.connect_value_notify(move |spin| {
        draft5.draft.borrow_mut().bitrate_kbps = spin.value() as u32;
        send5();
    });
    let target = bitrate_row.downgrade();
    draft.refresh.borrow_mut().push(Box::new(move |state| {
        if let Some(row) = target.upgrade() {
            row.set_visible(state.screen_capture.quality == CaptureQuality::ConstantBitrate);
        }
    }));

    // The expander's open state is the persisted advanced_view flag. A guard swallows
    // the notify emitted when the flag is written back from state.
    let advanced = adw::ExpanderRow::builder()
        .title(tr("Advanced"))
        .subtitle(tr("Codecs, container and color range"))
        .build();
    parent.add(&advanced);
    let box_ = advanced.clone();
    let guard = Rc::new(Cell::new(false));
    let send6 = send.clone();
    let draft6 = draft.clone();
    let flag = guard.clone();
    advanced.connect_expanded_notify(move |expander| {
        if flag.get() {
            return;
        }
        draft6.draft.borrow_mut().advanced_view = expander.is_expanded();
        send6();
    });
    let target = advanced.downgrade();
    let guard_for_bind = guard.clone();
    draft.refresh.borrow_mut().push(Box::new(move |state| {
        if let Some(expander) = target.upgrade() {
            guard_for_bind.set(true);
            expander.set_expanded(state.screen_capture.advanced_view);
            guard_for_bind.set(false);
        }
    }));

    option(
        app,
        &box_,
        &draft,
        &send,
        mark("Video codec"),
        CaptureCapabilities::video_codec_list,
        video_codec_label,
        |p| p.video_codec.clone(),
        |p, value| p.video_codec = value,
    );
    option(
        app,
        &box_,
        &draft,
        &send,
        "Container",
        CaptureCapabilities::container_list,
        |_, container| container.to_owned(),
        |p| p.container.clone(),
        |p, value| p.container = value,
    );

    let codecs = [AudioCodec::Opus, AudioCodec::Aac];
    let labels = std::iter::once(tr("Backend default").to_string())
        .chain(codecs.iter().map(|c| tr(c.label()).to_string()))
        .collect::<Vec<_>>();
    let codec = dropdown(&box_, mark("Audio codec"), &labels);
    bind_dropdown(draft, &codec, move |state| {
        match state.screen_capture.audio_codec {
            None => 0,
            Some(codec) => codecs
                .iter()
                .position(|candidate| *candidate == codec)
                .map(|index| index as u32 + 1)
                .unwrap_or(0),
        }
    });
    let send7 = send.clone();
    let draft7 = draft.clone();
    codec.connect_selected_notify(move |drop| {
        draft7.draft.borrow_mut().audio_codec = drop
            .selected()
            .checked_sub(1)
            .and_then(|index| codecs.get(index as usize).copied());
        send7();
    });

    let modes = [
        FramerateMode::Auto,
        FramerateMode::Constant,
        FramerateMode::Variable,
        FramerateMode::Content,
    ];
    let labels = modes
        .iter()
        .map(|m| tr(m.label()).to_string())
        .collect::<Vec<_>>();
    let mode = dropdown(&box_, mark("Frame rate mode"), &labels);
    bind_dropdown(draft, &mode, move |state| {
        modes
            .iter()
            .position(|m| *m == state.screen_capture.framerate_mode)
            .unwrap_or(0) as u32
    });
    let send8 = send.clone();
    let draft8 = draft.clone();
    mode.connect_selected_notify(move |drop| {
        if let Some(mode) = modes.get(drop.selected() as usize) {
            draft8.draft.borrow_mut().framerate_mode = *mode;
            send8();
        }
    });

    let ranges = [ColorRange::Limited, ColorRange::Full];
    let labels = ranges
        .iter()
        .map(|r| tr(r.label()).to_string())
        .collect::<Vec<_>>();
    let range = dropdown(&box_, mark("Colour range"), &labels);
    bind_dropdown(draft, &range, move |state| {
        ranges
            .iter()
            .position(|r| *r == state.screen_capture.color_range)
            .unwrap_or(0) as u32
    });
    let send9 = send.clone();
    let draft9 = draft.clone();
    range.connect_selected_notify(move |drop| {
        if let Some(range) = ranges.get(drop.selected() as usize) {
            draft9.draft.borrow_mut().color_range = *range;
            send9();
        }
    });
}

/// Backend availability line plus a button that re-runs the capability probe.
fn backend(app: &Rc<App>, parent: &gtk::Box) {
    let parent = &group(parent, "Backend");
    let status = info("GPU screen recorder", "", "camera-video-symbolic");
    parent.add(&status);
    let target = status.downgrade();
    app.bind_for(Surface::Full, &status, move |state| {
        if let Some(status) = target.upgrade() {
            let caps = &state.capture_capabilities;
            highlight_icon(&status, caps.backend_available);
            if caps.backend_available {
                status.set_subtitle(
                    &tr("{state} — {formats} image formats, {codecs} codecs, {containers} containers")
                        .replace("{state}", &tr("Available"))
                        .replace("{formats}", &caps.image_formats.len().to_string())
                        .replace("{codecs}", &caps.video_codec_list().len().to_string())
                        .replace(
                            "{containers}",
                            &caps.container_list().len().to_string(),
                        ),
                );
            } else {
                status.set_subtitle(&tr(match caps.backend_installed {
                    Some(true) => {
                        mark("Installed. Recording capabilities could not be detected for this session.")
                    }
                    Some(false) => {
                        mark("Not installed. Install gpu-screen-recorder to record video.")
                    }
                    None => mark("Checking the recorder…"),
                }));
            }
        }
    });
    let weak = Rc::downgrade(app);
    let refresh = gtk::Button::with_label(&tr("Refresh"));
    refresh.set_valign(gtk::Align::Center);
    refresh.connect_clicked(move |refresh| {
        if let Some(app) = weak.upgrade() {
            app.execute(
                Action::ScreenCaptureCapabilities {},
                Some(refresh.clone().upcast()),
            );
        }
    });
    status.add_suffix(&refresh);
}

/// Read-only shortcut rows, mirroring the Pila keybinds installed by uflinux-defaults.
fn shortcuts(parent: &gtk::Box) {
    let shortcuts = group(parent, "Keyboard shortcuts");
    for (keys, action) in [
        ("Print Screen", mark("Open the capture tool")),
        ("Shift + Print Screen", mark("Start a screen recording")),
        ("Ctrl + Print Screen", mark("Start a screen recording")),
    ] {
        let row = info(action, "", "");
        let shortcut = adw::ShortcutLabel::new(match keys {
            "Print Screen" => "Print",
            "Shift + Print Screen" => "<Shift>Print",
            _ => "<Control>Print",
        });
        row.add_suffix(&shortcut);
        shortcuts.add(&row);
    }
}

/// A "Backend default" plus fixed string list option (video codec, container). Index 0
/// is the default (None); the remaining entries map to the given backend values.
fn video_codec_label(caps: &CaptureCapabilities, codec: &str) -> String {
    let (codec, encoder) = if let Some(codec) = codec.strip_suffix("_vulkan") {
        (codec, Some("Vulkan"))
    } else if let Some(codec) = codec.strip_suffix("_v4l2") {
        (codec, Some("V4L2"))
    } else if caps.gpu_vendor.as_deref() == Some("nvidia") {
        (codec, Some("NVENC"))
    } else {
        (codec, None)
    };
    let codec = match codec {
        "h264" => "H.264",
        "hevc" => "HEVC",
        "hevc_10bit" => "HEVC 10-bit",
        "av1" => "AV1",
        "av1_10bit" => "AV1 10-bit",
        "vp8" => "VP8",
        "vp9" => "VP9",
        codec => codec,
    };
    encoder.map_or_else(
        || codec.to_owned(),
        |encoder| format!("{codec} ({encoder})"),
    )
}

fn option(
    _app: &Rc<App>,
    parent: &adw::ExpanderRow,
    draft: &Rc<Editor>,
    send: &Rc<dyn Fn()>,
    label: &str,
    list: fn(&CaptureCapabilities) -> Vec<String>,
    format: fn(&CaptureCapabilities, &str) -> String,
    current: fn(&ScreenCapture) -> Option<String>,
    write: fn(&mut ScreenCapture, Option<String>),
) {
    let drop = dropdown(parent, label, &[tr("Automatic").to_string()]);
    let values = Rc::new(RefCell::new(Vec::<(String, String)>::new()));
    let target = drop.downgrade();
    let displayed = values.clone();
    draft.refresh.borrow_mut().push(Box::new(move |state| {
        let Some(drop) = target.upgrade() else { return };
        let caps = &state.capture_capabilities;
        let choices: Vec<_> = list(caps)
            .into_iter()
            .map(|value| {
                let label = format(caps, &value);
                (value, label)
            })
            .collect();
        if *displayed.borrow() != choices {
            let automatic = tr("Automatic");
            let labels: Vec<_> = std::iter::once(automatic.as_str())
                .chain(choices.iter().map(|(_, label)| label.as_str()))
                .collect();
            drop.set_model(Some(&gtk::StringList::new(&labels)));
            displayed.replace(choices);
        }
        let index = current(&state.screen_capture)
            .and_then(|value| {
                displayed
                    .borrow()
                    .iter()
                    .position(|(candidate, _)| *candidate == value)
            })
            .map_or(0, |index| index as u32 + 1);
        drop.set_selected(index);
    }));
    let send = send.clone();
    let draft = draft.clone();
    drop.connect_selected_notify(move |drop| {
        if draft.syncing.get() {
            return;
        }
        let value = drop.selected().checked_sub(1).and_then(|index| {
            values
                .borrow()
                .get(index as usize)
                .map(|(value, _)| value.clone())
        });
        write(&mut draft.draft.borrow_mut(), value);
        send();
    });
}

/// A labelled pick-one list over a fixed set of strings.
fn dropdown<W: Append + ?Sized>(parent: &W, label: &str, strings: &[String]) -> Combo {
    let refs = strings
        .iter()
        .map(|string| string.as_str())
        .collect::<Vec<_>>();
    combo_row(parent, label, &refs, 0)
}

/// Refresh a pick-one list's selection from state without echoing the change back.
fn bind_dropdown(draft: &Rc<Editor>, drop: &Combo, index: impl Fn(&Snapshot) -> u32 + 'static) {
    let target = drop.downgrade();
    draft.refresh.borrow_mut().push(Box::new(move |state| {
        if let Some(drop) = target.upgrade() {
            let want = index(state);
            if drop.selected() != want {
                drop.set_selected(want);
            }
        }
    }));
}

/// A labelled switch that mutates one draft field and resubmits the whole section.
fn switch(
    _app: &Rc<App>,
    parent: &Group,
    draft: &Rc<Editor>,
    send: &Rc<dyn Fn()>,
    name: &str,
    get: fn(&ScreenCapture) -> bool,
    set: fn(&mut ScreenCapture, bool),
) {
    let control = adw::SwitchRow::builder()
        .title(tr(name))
        .active(get(&draft.draft.borrow()))
        .build();
    parent.add(&control);
    let guard = Rc::new(Cell::new(false));
    let send = send.clone();
    let editing = draft.clone();
    let flag = guard.clone();
    control.connect_active_notify(move |control| {
        let value = control.is_active();
        if !flag.get() {
            set(&mut editing.draft.borrow_mut(), value);
            send();
        }
    });
    let target = control.downgrade();
    draft.refresh.borrow_mut().push(Box::new(move |state| {
        if let Some(control) = target.upgrade() {
            guard.set(true);
            control.set_active(get(&state.screen_capture));
            guard.set(false);
        }
    }));
}

fn spin(parent: &Group, name: &str, min: f64, max: f64, value: f64) -> (adw::SpinRow, Row) {
    let spin = adw::SpinRow::with_range(min, max, 1.);
    spin.set_title(&tr(name));
    spin.set_value(value);
    parent.add(&spin);
    (spin.clone(), spin.upcast())
}
