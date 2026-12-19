//! An activity reading goes only to the requesting view, never to the session
//! snapshot. History is capped at 30 local dates and requires explicit opt-in.
use super::*;
use std::collections::BTreeMap;

pub(in crate::bluetooth) fn history(d: &BluetoothDevice) -> std::path::PathBuf {
    preferences(d).with_extension("steps.json")
}
pub(in crate::bluetooth) fn sensor_history(d: &BluetoothDevice) -> std::path::PathBuf {
    preferences(d).with_extension("sensors.json")
}
impl Client {
    pub(crate) async fn activity(self: &Rc<Self>, path: &str) -> Result<serde_json::Value> {
        validate::bluetooth_device(path)?;
        if obex::locked() {
            return Err(crate::mark("Session locked").into());
        }
        let (token, child, request) = {
            let view = self.view.borrow();
            let d = view
                .devices
                .iter()
                .find(|d| d.path == path && d.paired && d.connected)
                .ok_or(crate::mark("Watch disconnected"))?;
            mac(&d.address)?;
            let mut active = self.modules.active.borrow_mut();
            let a = active
                .get_mut(path)
                .filter(|a| {
                    (a.child.is_none() || a.polling)
                        && a.helper == "devices"
                        && a.controls
                            .iter()
                            .any(|c| matches!(c.id.as_str(), "activity" | "sensors"))
                })
                .ok_or(crate::mark("Watch unavailable"))?;
            a.cancel_poll();
            let request = serde_json::json!({"v":1,"op":"activity","device":path,"profile":a.profile,"address":d.address});
            (a.token, launch(a)?, request)
        };
        let result = glib::future_with_timeout(
            Duration::from_secs(8),
            exchange(&child, request.to_string()),
        )
        .await;
        if !matches!(result, Ok(Ok(_))) {
            child.force_exit();
        }
        {
            let mut active = self.modules.active.borrow_mut();
            let a = active
                .get_mut(path)
                .filter(|a| a.token == token)
                .ok_or(crate::mark("Watch disconnected"))?;
            a.child = None;
        }
        self.render();
        let readings = result.map_err(|_| crate::mark("Watch timed out"))??;
        let metrics = readings
            .iter()
            .filter(|c| matches!(c.id.as_str(), "steps" | "pulse" | "speed" | "cadence"))
            .filter_map(|c| c.value.parse::<u32>().ok().map(|n| (c.id.clone(), n)))
            .collect::<BTreeMap<_, _>>();
        if metrics.is_empty() {
            return Err(crate::mark("No sensor reading").into());
        }
        let d = self
            .view
            .borrow()
            .devices
            .iter()
            .find(|d| d.path == path && d.connected && d.paired && !obex::locked())
            .cloned()
            .ok_or(crate::mark("Watch unavailable"))?;
        let now = glib::DateTime::now_local().map_err(|_| crate::mark("Date unavailable"))?;
        let mut response = serde_json::json!(&metrics);
        let mut dates = BTreeMap::new();
        if d.preferences.step_history
            && let Some(&steps) = metrics.get("steps")
        {
            let file = history(&d);
            dates = files::read_json(&file);
            let today = now
                .format("%F")
                .map_err(|_| crate::mark("Date unavailable"))?;
            if dates.insert(today.to_string(), steps) != Some(steps) {
                while dates.len() > 30 {
                    dates.pop_first();
                }
                files::save_json(&file, &dates, 0o600)?;
            }
        }
        response["history"] = serde_json::json!(dates);
        let mut sensors = metrics.clone();
        sensors.remove("steps");
        if d.preferences.sensor_history && !sensors.is_empty() {
            let file = sensor_history(&d);
            let mut past: BTreeMap<String, BTreeMap<String, u32>> = files::read_json(&file);
            let timestamp = now
                .format("%F %T")
                .map_err(|_| crate::mark("Time unavailable"))?;
            past.insert(timestamp.to_string(), sensors);
            while past.len() > 96 {
                past.pop_first();
            }
            files::save_json(&file, &past, 0o600)?;
            response["samples"] = serde_json::json!(past);
        }
        if let Some(folder) = d.preferences.sync_folder {
            use std::hash::{Hash, Hasher};
            let mut key = std::hash::DefaultHasher::new();
            d.address.hash(&mut key);
            let file =
                Path::new(&folder).join(format!("uflinux-activity-{:016x}.json", key.finish()));
            let export = serde_json::json!({"time":now.to_unix(),"readings":metrics,"units":{"speed":"cm/s","pulse":"bpm","cadence":"steps/min"}});
            let ok = gio::spawn_blocking(move || {
                Path::new(&folder).is_dir() && files::save_json(&file, &export, 0o600).is_ok()
            })
            .await
            .unwrap_or(false);
            response["synced"] = ok.into();
        }
        Ok(response)
    }
}
