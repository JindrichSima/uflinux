#!/usr/bin/env python3
"""Exercise OBEX in an isolated session with the paired mock-bluez.py device."""
import concurrent.futures
import json
import os
from pathlib import Path
import tempfile
import threading
import time
from gi.repository import Gio, GLib

bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
root = "/org/bluez/obex"
session = root + "/server/session1"
transfer = session + "/transfer1"
device = "/org/bluez/hci0/dev_11_22_33_44_55_66"
agent = []
names = []
sent = []
session_iface = "org.bluez.obex.Session1"
transfer_iface = "org.bluez.obex.Transfer1"
settings = "org.uflinux.Settings1"
settings_path = "/org/uflinux/Settings"
assert os.getenv("UFLINUX_TEST_WATCH") == "1"
assert Path.home().parent == Path(os.environ["XDG_RUNTIME_DIR"])
xml = Gio.DBusNodeInfo.new_for_xml("""<node>
<interface name="org.bluez.obex.AgentManager1">
<method name="RegisterAgent"><arg type="o"/></method>
<method name="UnregisterAgent"><arg type="o"/></method></interface>
<interface name="org.bluez.obex.Client1">
<method name="CreateSession"><arg type="s"/><arg type="a{sv}"/><arg type="o" direction="out"/></method>
<method name="RemoveSession"><arg type="o"/></method></interface>
<interface name="org.bluez.obex.ObjectPush1"><method name="SendFile"><arg type="s"/>
<arg type="o" direction="out"/><arg type="a{sv}" direction="out"/></method></interface>
<interface name="org.bluez.obex.Session1"><property name="Destination" type="s" access="read"/></interface>
<interface name="org.bluez.obex.Transfer1"><property name="Session" type="o" access="read"/>
<property name="Name" type="s" access="read"/></interface></node>""")


def invoke(name, path, iface, method, params=None):
    return bus.call_sync(name, path, iface, method, params, None, 0, 5000, None).unpack()


def method(conn, sender, path, iface, member, args, invocation):
    reply = None
    if member == "RegisterAgent":
        agent[:] = [sender, args.unpack()[0]]
    elif member == "UnregisterAgent":
        agent.clear()
    elif member == "CreateSession":
        reply = GLib.Variant("(o)", (session,))
    elif member == "SendFile":
        sent.append(args.unpack()[0])
        reply = GLib.Variant("(oa{sv})", (transfer, {"Status": GLib.Variant("s", "complete")}))
    invocation.return_value(reply)


def prop(conn, sender, path, iface, key):
    if key == "Destination":
        return GLib.Variant("s", "11:22:33:44:55:66")
    if key == "Session":
        return GLib.Variant("o", session)
    return GLib.Variant("s", names[-1])


def action(verb, **args):
    data = json.dumps(dict(action="bluetooth-" + verb, **args))
    invoke(settings, settings_path, settings, "Execute", GLib.Variant("(s)", (data,)))


def wait(condition):
    for _ in range(100):
        state = json.loads(invoke(settings, settings_path, settings, "GetState")[0])["bluetooth"]
        if condition(state):
            return
        time.sleep(.04)
    raise AssertionError(state)


def push():
    return invoke(*agent, "org.bluez.obex.Agent1", "AuthorizePush", GLib.Variant("(o)", (transfer,)))[0]


for path, interface in zip([root, root, session, session, transfer], xml.interfaces):
    bus.register_object(path, interface, method, prop, None)
loop = GLib.MainLoop()
threading.Thread(target=loop.run, daemon=True).start()
assert invoke("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
              "RequestName", GLib.Variant("(su)", ("org.bluez.obex", 4))) == (1,)
downloads = Path.home() / "Downloads"
downloads.mkdir(parents=True, exist_ok=True)
original = downloads / "sample.txt"
original.write_text("original")
action("receive", enabled=True)
wait(lambda b: b["receiving"])
names.append("../rejected")
try:
    push()
    raise AssertionError("Unsafe path accepted")
except GLib.Error as e:
    assert "Rejected" in str(e)
names.append(original.name)
with concurrent.futures.ThreadPoolExecutor() as pool:
    result = pool.submit(push)
    wait(lambda b: b["transfers"] and b["transfers"][0]["status"] == "Incoming")
    assert not result.done()
    action("transfer", id=transfer, accept=True)
    stage = Path(result.result())
    assert stage.parent == downloads and stage != original
    stage.write_text("received")
    bus.emit_signal(None, transfer, "org.freedesktop.DBus.Properties", "PropertiesChanged",
                    GLib.Variant("(sa{sv}as)", (transfer_iface, {"Status": GLib.Variant("s", "complete")}, [])))
    wait(lambda b: not b["transfers"])
    assert original.read_text() == "original" and not stage.exists()
    assert (downloads / "1-sample.txt").read_text() == "received"
with tempfile.TemporaryDirectory() as tmp:
    files = [str(Path(tmp) / s) for s in ("a", "b")]
    for item in files:
        Path(item).write_text("test")
    action("send", device=device, files=files)
    assert sent == files
marker = Path(os.environ["XDG_RUNTIME_DIR"]) / "uflinux-locked"
marker.mkdir()
wait(lambda b: not b["receiving"] and not agent)
marker.rmdir()
print("Bluetooth transfer consent, collision, send and screen lock checks passed")
