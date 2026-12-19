//! One-time import. No shell is run and no source file is modified.
use quick_xml::{Reader, events::Event};
use settings_core::{Result, files};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use toml::{Table, Value};

#[derive(Default)]
struct Element {
    name: String,
    attrs: BTreeMap<String, String>,
    children: Vec<Element>,
    text: String,
}

impl Element {
    fn get(&self, key: &str) -> &str {
        self.attrs
            .get(key)
            .map(String::as_str)
            .or_else(|| {
                self.children
                    .iter()
                    .find(|n| n.name == key)
                    .map(|n| n.text.trim())
            })
            .unwrap_or("")
    }
    fn check(&self, allowed: &[&str]) -> Result<()> {
        for name in self
            .attrs
            .keys()
            .chain(self.children.iter().map(|n| &n.name))
        {
            if !allowed.contains(&name.as_str()) {
                return Err(format!("unsupported {name}"));
            }
        }
        Ok(())
    }
}

fn parse(xml: &str) -> Result<Element> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().expand_empty_elements = true;
    let mut stack = vec![Element::default()];
    loop {
        match reader.read_event().map_err(|e| e.to_string())? {
            Event::Start(tag) => {
                if stack.len() > 64 {
                    return Err(crate::mark("XML nesting limit").into());
                }
                let mut node = Element {
                    name: String::from_utf8_lossy(tag.name().as_ref()).to_lowercase(),
                    ..Default::default()
                };
                for attr in tag.attributes() {
                    let a = attr.map_err(|e| e.to_string())?;
                    node.attrs.insert(
                        String::from_utf8_lossy(a.key.as_ref()).to_lowercase(),
                        a.decode_and_unescape_value(reader.decoder())
                            .map_err(|e| e.to_string())?
                            .into_owned(),
                    );
                }
                stack.push(node);
            }
            Event::End(_) => {
                let child = stack.pop().ok_or("unexpected end")?;
                stack.last_mut().ok_or("missing root")?.children.push(child);
            }
            Event::Text(t) => stack
                .last_mut()
                .unwrap()
                .text
                .push_str(&t.decode().map_err(|e| e.to_string())?),
            Event::CData(t) => stack
                .last_mut()
                .unwrap()
                .text
                .push_str(&t.decode().map_err(|e| e.to_string())?),
            Event::GeneralRef(r) => {
                let name = r.decode().map_err(|e| e.to_string())?;
                let escaped = format!("&{name};");
                let value = quick_xml::escape::unescape(&escaped).map_err(|e| e.to_string())?;
                stack.last_mut().unwrap().text.push_str(&value);
            }
            Event::DocType(_) => {
                return Err(crate::mark("unsupported XML declaration or text encoding").into());
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1
        || stack[0].children.len() != 1
        || stack[0].children[0].name != "labwc_config"
    {
        return Err(crate::mark("expected one complete labwc_config document").into());
    }
    Ok(stack.remove(0).children.remove(0))
}

fn shortcut(node: &Element) -> Result<(String, Value)> {
    node.check(&["key", "action", "onrelease", "allowwhenlocked"])?;
    let mut keys: Vec<_> = node.get("key").split('-').collect();
    let sym = keys.pop().filter(|v| !v.is_empty()).ok_or("missing key")?;
    for key in &mut keys {
        *key = match *key {
            "W" => "Super",
            "A" => "Alt",
            "S" => "Shift",
            "C" => "Ctrl",
            _ => return Err(crate::mark("unsupported modifier").into()),
        };
    }
    keys.push(sym);
    let combo = keys.join("+");
    if matches!(
        sym,
        "Super_L"
            | "Super_R"
            | "Alt_L"
            | "Alt_R"
            | "Control_L"
            | "Control_R"
            | "Shift_L"
            | "Shift_R"
    ) {
        return Err(crate::mark("Pila combines left and right modifier taps").into());
    }
    let actions: Vec<_> = node
        .children
        .iter()
        .filter(|n| n.name == "action")
        .collect();
    let [a] = actions.as_slice() else {
        return Err(crate::mark("requires a single action").into());
    };
    let name = a.get("name");
    let arg = match name {
        "Execute" => {
            a.check(&["name", "command"])?;
            let args = glib::shell_parse_argv(a.get("command")).map_err(|e| e.to_string())?;
            if args.is_empty() {
                return Err(crate::mark("missing command").into());
            }
            // Pila uses sh -c. Quote each original argv element independently.
            let argv = args
                .iter()
                .map(|v| glib::shell_quote(v).to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            format!("spawn {}", argv.join(" "))
        }
        "SnapToEdge" | "MoveToOutput" => {
            a.check(&["name", "direction", "wrap"])?;
            let d = a.get("direction");
            if name == "MoveToOutput"
                && matches!(d, "left" | "right")
                && matches!(a.get("wrap"), "no" | "false")
            {
                format!("move-to-output {d}")
            } else if name == "SnapToEdge" && matches!(d, "left" | "right" | "top" | "bottom") {
                format!("snap-{d}")
            } else {
                return Err(crate::mark("unsupported direction or wrap").into());
            }
        }
        "GoToDesktop" | "SendToDesktop" => {
            a.check(&["name", "to", "follow", "wrap"])?;
            let target = match a.get("to") {
                "left" | "right" if matches!(a.get("wrap"), "no" | "false") => {
                    if a.get("to") == "left" {
                        "prev"
                    } else {
                        "next"
                    }
                }
                n if n.parse::<u8>().is_ok_and(|v| (1..=4).contains(&v)) => n,
                _ => return Err(crate::mark("unsupported workspace").into()),
            };
            if name == "GoToDesktop" {
                format!("workspace {target}")
            } else {
                let follow = if matches!(a.get("follow"), "no" | "false") {
                    ""
                } else {
                    " follow"
                };
                format!("move-to-workspace {target}{follow}")
            }
        }
        _ => {
            a.check(&["name"])?;
            match name {
                "Close" => "close",
                "Iconify" => "minimize",
                "NextWindow" => "cycle-focus",
                "PreviousWindow" => "cycle-focus-back",
                "ToggleMaximize" => "maximize",
                "ToggleFullscreen" => "fullscreen",
                "ToggleShowDesktop" => "show-desktop",
                "ToggleAlwaysOnTop" => "toggle-always-on-top",
                "UnSnap" => "restore",
                "None" => "none",
                "Exit" => "confirm-quit",
                _ => return Err(format!("unsupported action {name}")),
            }
            .to_string()
        }
    };
    let mut binding = Table::new();
    binding.insert("action".into(), Value::String(arg));
    for (from, to) in [
        ("onrelease", "on-release"),
        ("allowwhenlocked", "allow-when-locked"),
    ] {
        if matches!(node.get(from), "yes" | "true" | "1") {
            binding.insert(to.into(), true.into());
        }
    }
    Ok((combo, Value::Table(binding)))
}

fn rule(node: &Element) -> Result<Value> {
    node.check(&["identifier", "title", "serverdecoration", "action"])?;
    let mut out = Table::new();
    for (key, to) in [("identifier", "app-id"), ("title", "title")] {
        let v = node.get(key);
        if v.contains(['?', '[', ']', '\\']) || (v.is_empty() && node.attrs.contains_key(key)) {
            return Err(crate::mark("unsupported matcher").into());
        }
        if !v.is_empty() {
            out.insert(to.into(), v.into());
        }
    }
    if out.is_empty() {
        return Err(crate::mark("missing window matcher").into());
    }
    out.insert("ignore-case".into(), true.into());
    if !node.get("serverdecoration").is_empty() {
        let value = match node.get("serverdecoration") {
            "yes" | "true" => true,
            "no" | "false" => false,
            _ => return Err(crate::mark("unsupported decoration").into()),
        };
        out.insert("title-bar".into(), value.into());
    }
    for a in node.children.iter().filter(|n| n.name == "action") {
        let (key, value) = match a.get("name") {
            "Maximize" => {
                a.check(&["name"])?;
                ("open-maximized", true.into())
            }
            "Fullscreen" => {
                a.check(&["name"])?;
                ("open-fullscreen", true.into())
            }
            "AlwaysOnTop" => {
                a.check(&["name"])?;
                ("always-on-top", true.into())
            }
            "SendToDesktop" if matches!(a.get("follow"), "no" | "false") => {
                a.check(&["name", "to", "follow"])?;
                (
                    "open-on-workspace",
                    Value::Integer(a.get("to").parse().map_err(|_| "invalid workspace")?),
                )
            }
            "MoveToOutput" if !a.get("output").is_empty() => {
                a.check(&["name", "output"])?;
                ("open-on-output", a.get("output").into())
            }
            "MoveTo" | "ResizeTo" => {
                let (key, x, y) = if a.get("name") == "MoveTo" {
                    ("position", "x", "y")
                } else {
                    ("size", "width", "height")
                };
                a.check(&["name", x, y])?;
                (
                    key,
                    Value::Array(
                        [x, y]
                            .into_iter()
                            .map(|k| {
                                a.get(k)
                                    .parse::<i32>()
                                    .map(Value::from)
                                    .map_err(|_| "non-pixel geometry")
                            })
                            .collect::<std::result::Result<_, _>>()?,
                    ),
                )
            }
            other => return Err(format!("unsupported rule action {other}")),
        };
        out.insert(key.into(), value);
    }
    Ok(Value::Table(out))
}

enum Entry {
    Binding(String, Value),
    Rule(Value),
    Keyboard(Table),
}

fn convert(root: &Element, report: &mut Vec<String>) -> Vec<(String, Entry)> {
    let mut entries = Vec::new();
    for section in &root.children {
        if !matches!(section.name.as_str(), "keyboard" | "windowrules") {
            report.push(format!("Skipped section {}", section.name));
            continue;
        }
        for node in &section.children {
            let (label, entry) = match (section.name.as_str(), node.name.as_str()) {
                ("keyboard", "keybind") => (
                    format!("shortcut {}", node.get("key")),
                    shortcut(node).map(|(key, value)| Entry::Binding(key, value)),
                ),
                ("windowrules", "windowrule") => (
                    format!(
                        "window rule {} {}",
                        node.get("identifier"),
                        node.get("title")
                    ),
                    rule(node).map(Entry::Rule),
                ),
                _ => {
                    report.push(format!("Skipped {} in {}", node.name, section.name));
                    continue;
                }
            };
            match entry {
                Ok(value) => entries.push((label, value)),
                Err(e) => report.push(format!("Skipped {label} — {e}")),
            }
        }
    }
    entries
}

fn assemble(
    entries: &[(String, Entry)],
    personal: &Table,
    report: &mut Vec<String>,
    mut accepts: impl FnMut(&Table) -> Result<bool>,
) -> Result<Table> {
    let mut data = Table::new();
    for (label, entry) in entries {
        match entry {
            Entry::Binding(key, value) => {
                let bindings = data
                    .entry("bindings")
                    .or_insert_with(|| Value::Table(Table::new()))
                    .as_table_mut()
                    .unwrap();
                if personal.get("bindings").and_then(|t| t.get(key)).is_some()
                    || bindings.contains_key(key)
                {
                    report.push(format!("Skipped {label} — conflicting binding"));
                    continue;
                }
                bindings.insert(key.clone(), value.clone());
            }
            Entry::Rule(value) => {
                // Pila replaces whole arrays when merging includes. Keep the
                // distribution blur policy when supplying our own rule list.
                if personal.contains_key("window-rule") {
                    report.push(format!(
                        "Skipped {label} — personal Pila rules take precedence"
                    ));
                    continue;
                }
                data.entry("window-rule")
                    .or_insert_with(|| {
                        let mut policy = Table::new();
                        policy.insert("blur".into(), false.into());
                        policy.insert("popup-blur".into(), false.into());
                        Value::Array(vec![Value::Table(policy)])
                    })
                    .as_array_mut()
                    .unwrap()
                    .push(value.clone());
            }
            Entry::Keyboard(table) => {
                data.insert("keyboard".into(), Value::Table(table.clone()));
            }
        }
        if accepts(&data)? {
            report.push(format!("Imported {label}"));
        } else {
            match entry {
                Entry::Binding(key, _) => {
                    data.get_mut("bindings")
                        .unwrap()
                        .as_table_mut()
                        .unwrap()
                        .remove(key);
                }
                Entry::Rule(_) => {
                    data.get_mut("window-rule")
                        .unwrap()
                        .as_array_mut()
                        .unwrap()
                        .pop();
                }
                Entry::Keyboard(_) => {
                    data.remove("keyboard");
                }
            }
            report.push(format!("Skipped {label} — rejected by Pila"));
        }
    }
    Ok(data)
}

fn valid(path: &Path, data: &Table) -> Result<bool> {
    let text = toml::to_string(data).map_err(|e| e.to_string())?;
    files::atomic(path, text.as_bytes(), 0o600)?;
    let result = Command::new("pila")
        .arg("--check-config")
        .arg("--config")
        .arg(path)
        .output();
    let _ = fs::remove_file(path);
    result
        .map(|v| v.status.success())
        .map_err(|e| e.to_string())
}

pub fn run() -> Result<()> {
    let dir = files::config_dir().with_file_name("pila");
    let personal = dir.join("config.toml");
    let target = dir.join("uflinux-migrated.toml");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if !personal.exists() {
        files::atomic(
            &personal,
            b"# Personal Pila overrides. UFlinux loads its defaults first.\n",
            0o600,
        )?;
    }
    if target.exists() {
        return Ok(());
    }
    let old = dir.with_file_name("labwc");
    let mut report = Vec::new();
    let prefs = fs::read_to_string(&personal)
        .map_err(|e| e.to_string())?
        .parse::<Table>()
        .map_err(|e| e.to_string())?;
    let mut entries = match fs::read_to_string(old.join("rc.xml")) {
        Ok(xml) => match parse(&xml) {
            Ok(root) => convert(&root, &mut report),
            Err(e) => {
                report.push(format!("Skipped rc.xml — {e}"));
                Vec::new()
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.to_string()),
    };
    for file in ["autostart", "menu.xml", "themerc-override", "shutdown"] {
        if old.join(file).exists() {
            report.push(format!("Skipped {file} — no automatic conversion"));
        }
    }
    let env = match fs::read_to_string(old.join("environment")) {
        Ok(env) => Some(env),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            report.push(format!("Skipped environment — {e}"));
            None
        }
    };
    if let Some(env) = env {
        let mut keyboard = Table::new();
        for (index, line) in env.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((name, v)) = line.split_once('=')
                && let Some(suffix) = name.strip_prefix("XKB_DEFAULT_")
            {
                let key = suffix.to_ascii_lowercase();
                if matches!(key.as_str(), "layout" | "model" | "variant" | "options")
                    && prefs.get("keyboard").and_then(|t| t.get(&key)).is_none()
                {
                    keyboard.insert(key, v.into());
                } else {
                    report.push(format!("Skipped {name} — unsupported or overridden"));
                }
            } else {
                // Personal environment files may contain secrets.
                report.push(format!(
                    "Skipped environment line {} — only XKB settings are imported",
                    index + 1
                ));
            }
        }
        if !keyboard.is_empty() {
            entries.push(("keyboard settings".into(), Entry::Keyboard(keyboard)));
        }
    }
    let candidate = dir.join(format!(".migration-{}.toml", files::unique()));
    let start = report.len();
    let mut data = assemble(&entries, &prefs, &mut report, |_| Ok(true))?;
    // Check once in the common case. On error isolate malformed keysyms,
    // keyboard layouts and conflicting rules without losing unrelated entries.
    if !data.is_empty() && !valid(&candidate, &data)? {
        report.truncate(start);
        data = assemble(&entries, &prefs, &mut report, |table| {
            valid(&candidate, table)
        })?;
    }
    let text = toml::to_string(&data).map_err(|e| e.to_string())?;
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
        });
    let path = state.join("uflinux/pila-migration.txt");
    if !report.is_empty() {
        files::atomic(&path, (report.join("\n") + "\n").as_bytes(), 0o600)?;
        if report.iter().any(|s| s.starts_with("Skipped")) {
            let runtime = PathBuf::from(
                std::env::var_os("XDG_RUNTIME_DIR").ok_or("missing session directory")?,
            );
            files::atomic(
                &runtime.join("uflinux-pila-notify"),
                path.as_os_str().as_encoded_bytes(),
                0o600,
            )?;
        }
    }
    files::atomic(&target, text.as_bytes(), 0o600)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolates_a_rejected_shortcut_and_preserves_escaped_arguments() {
        let root = parse(r#"<labwc_config><keyboard>
            <keybind key="W-Unknown"><action name="Close"/></keybind>
            <keybind key="W-g"><action name="Execute"><command>foot 'a&amp;b'</command></action></keybind>
        </keyboard></labwc_config>"#).unwrap();
        let mut report = vec![];
        let entries = convert(&root, &mut report);
        let data = assemble(&entries, &Table::new(), &mut report, |data| {
            Ok(data["bindings"].get("Super+Unknown").is_none())
        })
        .unwrap();
        assert_eq!(
            data["bindings"]["Super+g"]["action"].as_str(),
            Some("spawn 'foot' 'a&b'")
        );
        assert!(report[0].starts_with("Skipped shortcut W-Unknown"));
    }
    #[test]
    fn imports_safe_subset_and_reports_conflicts() {
        let root=parse(r#"<labwc_config><keyboard><keybind key="W-t" onRelease="yes"><action name="Execute" command="foot 'a b'"/></keybind><keybind key="A-F4"><action name="Close"/></keybind></keyboard><windowRules><windowRule identifier="Term*"><action name="Maximize"/></windowRule><windowRule identifier="?" type="dialog"><action name="MoveTo" x="1" y="2"/></windowRule></windowRules></labwc_config>"#).unwrap();
        let mut report = vec![];
        let personal = "[bindings]\n'Alt+F4'='none'".parse().unwrap();
        let entries = convert(&root, &mut report);
        let data = assemble(&entries, &personal, &mut report, |_| Ok(true)).unwrap();
        assert_eq!(
            data["bindings"]["Super+t"]["action"].as_str(),
            Some("spawn 'foot' 'a b'")
        );
        assert_eq!(
            data["window-rule"][1]["open-maximized"].as_bool(),
            Some(true)
        );
        assert_eq!(
            report.iter().filter(|s| s.starts_with("Skipped")).count(),
            2
        );
        assert!(parse("<labwc_config><keyboard>").is_err());
    }
}
