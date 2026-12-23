use gio_unix::DesktopAppInfo;
use gtk::prelude::*;
use settings_core::graphics as gpu;

fn preferred_entry(info: &DesktopAppInfo) -> Option<DesktopAppInfo> {
    let key = gpu::entry(&info.filename()?, &info.id()?)?;
    DesktopAppInfo::from_keyfile(&key)
}

pub fn prepare(info: DesktopAppInfo) -> DesktopAppInfo {
    if !gpu::path().exists() {
        return info;
    }
    preferred_entry(&info).unwrap_or(info)
}

pub async fn open_uri(uri: &str, context: &gtk::gdk::AppLaunchContext) -> Result<(), glib::Error> {
    if gpu::path().exists()
        && let Ok(handler) = gio::File::for_uri(uri)
            .query_default_handler_future(glib::Priority::DEFAULT)
            .await
        && let Ok(app) = handler.downcast::<DesktopAppInfo>()
        && let Some(preferred) = preferred_entry(&app)
    {
        return preferred.launch_uris_future(&[uri], Some(context)).await;
    }
    gio::AppInfo::launch_default_for_uri_future(uri, Some(context)).await
}
