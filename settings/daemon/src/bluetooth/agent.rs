use super::*;
const PATH: &str = "/org/uflinux/Settings/BluetoothAgent";
const XML: &str = r#"<node><interface name="org.bluez.Agent1">
<method name="Cancel"/><method name="Release"/>
<method name="RequestPinCode"><arg type="o"/><arg direction="out" type="s"/></method>
<method name="RequestPasskey"><arg type="o"/><arg direction="out" type="u"/></method>
<method name="RequestConfirmation"><arg type="o"/><arg type="u"/></method>
<method name="DisplayPasskey"><arg type="o"/><arg type="u"/><arg type="q"/></method>
<method name="DisplayPinCode"><arg type="o"/><arg type="s"/></method>
<method name="RequestAuthorization"><arg type="o"/></method>
<method name="AuthorizeService"><arg type="o"/><arg type="s"/></method>
</interface></node>"#;
#[derive(Default)]
pub(super) struct Agent {
    exported: Cell<bool>,
    next: Cell<u64>,
    pending: RefCell<Option<(String, gio::DBusMethodInvocation)>>,
}
impl Client {
    pub(super) fn register_agent(self: &Rc<Self>, owner: &str) {
        if !self.agent.exported.get() {
            let info = gio::DBusNodeInfo::for_xml(XML).unwrap().interfaces()[0].clone();
            let weak = Rc::downgrade(self);
            let reg = self
                .bus
                .register_object(PATH, &info)
                .method_call(move |_, sender, _, _, method, args, inv| {
                    if let Some(this) = weak.upgrade()
                        && sender == Some(this.owner.borrow().as_str())
                    {
                        this.prompt(method, args, inv);
                    } else {
                        inv.return_dbus_error("org.bluez.Error.Rejected", "Unknown agent caller");
                    }
                })
                .build();
            if reg.is_err() {
                return;
            }
            self.agent.exported.set(true);
        }
        let owner = owner.to_string();
        let bus = self.bus.clone();
        glib::MainContext::default().spawn_local(async move {
            let path = ObjectPath::try_from(PATH).unwrap();
            // The caller's agent handles local Pair requests. Never take over
            // unrelated applications' authorizations or incoming pairing.
            if let Err(e) = bus::call(
                &bus,
                &owner,
                "/org/bluez",
                "org.bluez.AgentManager1",
                "RegisterAgent",
                Some(&(path, "KeyboardDisplay").to_variant()),
            )
            .await
                && !e.contains("AlreadyExists")
            {
                eprintln!("Bluetooth pairing agent: {e}");
            }
        });
    }
    pub(super) fn cancel_prompt(&self) {
        if let Some((_, inv)) = self.agent.pending.take() {
            inv.return_dbus_error("org.bluez.Error.Canceled", "Cancelled");
        }
        self.view.borrow_mut().prompt = None;
    }
    fn prompt(self: &Rc<Self>, method: &str, args: glib::Variant, inv: gio::DBusMethodInvocation) {
        if matches!(method, "Release" | "Cancel") {
            self.cancel_prompt();
            self.render();
            inv.return_value(None);
            return;
        }
        let device = args.child_value(0).str().unwrap_or_default().to_owned();
        if obex::locked() || self.view.borrow().pairing.as_ref() != Some(&device) {
            inv.return_dbus_error("org.bluez.Error.Rejected", "No local pairing");
            return;
        }
        self.cancel_prompt();
        let id = self.agent.next.get() + 1;
        self.agent.next.set(id);
        let message = match method {
            "RequestPinCode" => crate::mark("Enter the PIN shown on the device").into(),
            "RequestPasskey" => crate::mark("Enter the six-digit passkey").into(),
            "RequestConfirmation" => {
                format!("Do the codes match?  {:06}", args.child_get::<u32>(1))
            }
            "DisplayPasskey" => format!(
                "Type {:06} on the device and press Enter",
                args.child_get::<u32>(1)
            ),
            "DisplayPinCode" => format!("Type {} on the device", args.child_get::<String>(1)),
            "AuthorizeService" => format!("Allow service {}?", args.child_get::<String>(1)),
            _ => crate::mark("Allow this device to pair?").into(),
        };
        let display = method.starts_with("Display");
        if display {
            inv.return_value(None)
        } else {
            self.agent.pending.replace(Some((method.into(), inv)));
        }
        self.view.borrow_mut().prompt = Some(BluetoothPrompt {
            id,
            device,
            message,
            display,
            input: matches!(method, "RequestPinCode" | "RequestPasskey"),
        });
        self.render();
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_secs(60), move || {
            if let Some(this) = weak.upgrade() {
                let _ = this.reply(id, None);
            }
        });
    }
    pub(super) fn reply(self: &Rc<Self>, id: u64, answer: Option<&str>) -> Result<()> {
        if self.view.borrow().prompt.as_ref().map(|p| p.id) != Some(id) {
            return Err(crate::mark("Pairing request expired").into());
        }
        let value = match (
            self.agent.pending.borrow().as_ref().map(|p| p.0.as_str()),
            answer,
        ) {
            (Some("RequestPasskey"), Some(s)) => {
                if s.is_empty() || s.len() > 6 || !s.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(crate::mark("Use up to six digits").into());
                }
                Some((s.parse::<u32>().unwrap(),).to_variant())
            }
            (Some("RequestPinCode"), Some(s)) => {
                if s.is_empty() || s.len() > 16 || s.chars().any(char::is_control) {
                    return Err(crate::mark("Enter a valid PIN").into());
                }
                Some((s,).to_variant())
            }
            _ => None,
        };
        if let Some((_, inv)) = self.agent.pending.take() {
            if answer.is_some() {
                inv.return_value(value.as_ref())
            } else {
                inv.return_dbus_error("org.bluez.Error.Rejected", "Pairing declined")
            }
        }
        self.view.borrow_mut().prompt = None;
        self.render();
        Ok(())
    }
}
