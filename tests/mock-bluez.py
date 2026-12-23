#!/usr/bin/env python3
"""BlueZ D-Bus fixture. ObjectManager view of one adapter and one device."""
import signal
import os
WATCH = os.environ.get("UFLINUX_TEST_WATCH") == "1"
from gi.repository import Gio, GLib

NAME = "org.bluez"
ADAPTER = "/org/bluez/hci0"
DEVICE = "/org/bluez/hci0/dev_11_22_33_44_55_66"
ADAPTER_XML = """<node>
<interface name="org.bluez.Adapter1">
 <method name="StartDiscovery"/>
 <method name="StopDiscovery"/>
 <method name="RemoveDevice"><arg type="o" direction="in"/></method>
 <property name="Powered" type="b" access="readwrite"/>
 <property name="Discovering" type="b" access="read"/>
</interface></node>"""
DEVICE_XML = """<node>
<interface name="org.bluez.Device1">
 <property name="Alias" type="s" access="readwrite"/>
 <method name="Pair"/>
 <method name="CancelPairing"/>
 <method name="Connect"/>
 <method name="Disconnect"/>
 <property name="Paired" type="b" access="read"/>
 <property name="Trusted" type="b" access="readwrite"/>
 <property name="Connected" type="b" access="read"/>
</interface></node>"""
bus = Gio.bus_get_sync(Gio.BusType.SYSTEM, None)
bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName",
              GLib.Variant("(su)", (NAME, 4)), None, 0, 5000, None)
powered = True
discovering = False
paired = False
trusted = False
connected = False
removed = False
resolved = not WATCH
watch_controls_available = True
alias = "PineTime" if WATCH else "UFLinux Test Headset"
PULSE = DEVICE + "/service005/char006"
STEPS = DEVICE + "/service001/char002"
ALERT = DEVICE + "/service003/char004"
agent = None


def properties():
    return {
        "org.bluez.Adapter1": {"Address": GLib.Variant("s", "00:11:22:33:44:55"),
                               "Name": GLib.Variant("s", "UFLinux Test Adapter"),
                               "Powered": GLib.Variant("b", powered),
                               "Discovering": GLib.Variant("b", discovering)},
        "org.bluez.Device1": {"Address": GLib.Variant("s", "11:22:33:44:55:66"),
                              "Name": GLib.Variant("s", "PineTime" if WATCH else "UFLinux Test Headset"),
                              "Alias": GLib.Variant("s", alias),
                              "Paired": GLib.Variant("b", paired),
                              "Trusted": GLib.Variant("b", trusted),
                              "Connected": GLib.Variant("b", connected),
                              "ServicesResolved": GLib.Variant("b", resolved),
                              "RSSI": GLib.Variant("n", -60)},
    }


def managed_objects():
    objects = [(ADAPTER, [("org.bluez.Adapter1", properties()["org.bluez.Adapter1"])])]
    if not removed:
        objects.append((DEVICE, [("org.bluez.Device1", properties()["org.bluez.Device1"])]))
    if WATCH and connected and resolved and watch_controls_available:
        for path, uuid, flag in [(PULSE, "00002a37-0000-1000-8000-00805f9b34fb", "notify"),
                                 (STEPS, "00030001-78fc-48fe-8e23-433b3a1942d0", "read"),
                                 (ALERT, "00002a46-0000-1000-8000-00805f9b34fb", "write")]:
            service = path.rsplit("/", 1)[0]
            service_uuid = ("00030000-78fc-48fe-8e23-433b3a1942d0" if path == STEPS else
                            "0000180d-0000-1000-8000-00805f9b34fb" if path == PULSE else
                            "00001811-0000-1000-8000-00805f9b34fb")
            objects.append((service, [("org.bluez.GattService1",
                             {"UUID": GLib.Variant("s", service_uuid), "Device": GLib.Variant("o", DEVICE)})]))
            objects.append((path, [("org.bluez.GattCharacteristic1",
                             {"Service": GLib.Variant("o", service),
                              "UUID": GLib.Variant("s", uuid), "Flags": GLib.Variant("as", [flag])})]))
    return objects


def changed(interface):
    bus.emit_signal(None, ADAPTER if interface == "org.bluez.Adapter1" else DEVICE,
                    "org.freedesktop.DBus.Properties", "PropertiesChanged",
                    GLib.Variant("(sa{sv}as)", (interface, properties()[interface], [])))


def removed_signal():
    bus.emit_signal(None, ADAPTER, "org.freedesktop.DBus.ObjectManager", "InterfacesRemoved",
                    GLib.Variant("(oas)", (DEVICE, ["org.bluez.Device1"])))


def method(connection, sender, path, interface, name, args, invocation):
    global powered, discovering, paired, trusted, connected, removed, resolved, watch_controls_available
    if name == "GetManagedObjects":
        invocation.return_value(GLib.Variant("(a{oa{sa{sv}}})", (managed_objects(),)))
    elif path == PULSE and name == "StartNotify" and connected:
        invocation.return_value(None)
        bus.emit_signal(None, PULSE, "org.freedesktop.DBus.Properties", "PropertiesChanged",
                        GLib.Variant("(sa{sv}as)", ("org.bluez.GattCharacteristic1",
                                     {"Value": GLib.Variant("ay", [6, 73])}, [])))
    elif path == PULSE and name == "StopNotify":
        invocation.return_value(None)
    elif name == "ReadValue" and path == STEPS and connected:
        invocation.return_value(GLib.Variant("(ay)", ([0x34, 0x12, 0, 0],)))
    elif name == "RegisterAgent":
        global agent
        agent = (sender, args.unpack()[0])
        invocation.return_value(None)
    elif name == "StartDiscovery":
        if not powered:
            invocation.return_dbus_error("org.bluez.Error.NotReady", "Adapter is powered off")
            return
        discovering = True
        invocation.return_value(None)
        changed("org.bluez.Adapter1")
    elif name == "StopDiscovery":
        discovering = False
        invocation.return_value(None)
        changed("org.bluez.Adapter1")
    elif name == "RemoveDevice":
        if args.unpack()[0] != DEVICE:
            invocation.return_dbus_error("org.bluez.Error.DoesNotExist", "Unknown fixture device")
            return
        removed = True
        paired = trusted = connected = False
        invocation.return_value(None)
        removed_signal()
    elif name == "Pair":
        if not powered:
            invocation.return_dbus_error("org.bluez.Error.NotReady", "Adapter is powered off")
            return
        def confirmed(bus, result):
            global paired
            try:
                bus.call_finish(result)
            except GLib.Error:
                invocation.return_dbus_error("org.bluez.Error.AuthenticationRejected", "Declined")
                return
            paired = True
            invocation.return_value(None)
            # Deliver the property update independently of the method reply.
            GLib.timeout_add(200, lambda: (changed("org.bluez.Device1"), GLib.SOURCE_REMOVE)[1])
        if not agent:
            invocation.return_dbus_error("org.bluez.Error.NotReady", "No agent")
            return
        bus.call(*agent, "org.bluez.Agent1", "RequestConfirmation",
                 GLib.Variant("(ou)", (DEVICE, 13579)), None, 0, 10000, None, confirmed)
    elif name == "Connect":
        if not paired:
            invocation.return_dbus_error("org.bluez.Error.NotPaired", "Pair first")
            return
        connected = True
        invocation.return_value(None)
        changed("org.bluez.Device1")
        if WATCH:
            def complete_services():
                global resolved
                if connected:
                    resolved = True
                    changed("org.bluez.Device1")
                return GLib.SOURCE_REMOVE
            GLib.timeout_add(250, complete_services)
    elif name == "Disconnect":
        resolved = not WATCH
        connected = False
        invocation.return_value(None)
        changed("org.bluez.Device1")
    elif name == "RestartWatchServices":
        watch_controls_available = False
        for resolved in (False, True):
            bus.emit_signal(None, DEVICE, "org.freedesktop.DBus.Properties", "PropertiesChanged",
                            GLib.Variant("(sa{sv}as)", ("org.bluez.Device1",
                                         {"ServicesResolved": GLib.Variant("b", resolved)}, [])))
        invocation.return_value(None)
    elif name == "RestoreWatchControls":
        watch_controls_available = True
        invocation.return_value(None)
    else:
        invocation.return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", "Unknown fixture operation")


OM_XML = """<node>
<interface name="org.freedesktop.DBus.ObjectManager">
 <method name="GetManagedObjects"><arg type="a{oa{sa{sv}}}" direction="out" name="object_tree"/></method>
 <signal name="InterfacesAdded"><arg type="o" name="object_path"/><arg type="a{sa{sv}}" name="interfaces"/></signal>
 <signal name="InterfacesRemoved"><arg type="o" name="object_path"/><arg type="as" name="interfaces"/></signal>
</interface></node>"""

def set_prop(connection, sender, path, interface, key, value):
    global powered, discovering, trusted, alias
    if path == ADAPTER and key == "Powered":
        powered = value.unpack()
        discovering = discovering and powered
    elif path == DEVICE and key == "Trusted" and paired:
        trusted = value.unpack()
    elif path == DEVICE and key == "Alias":
        alias = value.unpack()
    else:
        return False
    changed(interface)
    return True


MANAGER = """<node><interface name="org.bluez.AgentManager1">
<method name="RegisterAgent"><arg type="o"/><arg type="s"/></method></interface></node>"""
if WATCH:
    char_node = Gio.DBusNodeInfo.new_for_xml("""<node><interface name="org.bluez.GattCharacteristic1">
        <method name="StartNotify"/><method name="StopNotify"/>
        <method name="ReadValue"><arg type="a{sv}" direction="in"/><arg type="ay" direction="out"/></method>
        </interface></node>""")
    bus.register_object(PULSE, char_node.interfaces[0], method, None, None)
    bus.register_object(STEPS, char_node.interfaces[0], method, None, None)
    fixture_node = Gio.DBusNodeInfo.new_for_xml("""<node><interface name="org.uflinux.TestBlueZ">
        <method name="RestartWatchServices"/><method name="RestoreWatchControls"/>
        </interface></node>""")
    bus.register_object(DEVICE, fixture_node.interfaces[0], method, None, None)
agent_node = Gio.DBusNodeInfo.new_for_xml(MANAGER)
bus.register_object("/org/bluez", agent_node.interfaces[0], method, None, set_prop)
# GDBus keeps interface infos as [transfer none]; the node infos must outlive registration.
NODES = [Gio.DBusNodeInfo.new_for_xml(ADAPTER_XML),
         Gio.DBusNodeInfo.new_for_xml(DEVICE_XML),
         Gio.DBusNodeInfo.new_for_xml(OM_XML)]
bus.register_object(ADAPTER, NODES[0].interfaces[0], method, None, set_prop)
bus.register_object(DEVICE, NODES[1].interfaces[0], method, None, set_prop)
bus.register_object("/", NODES[2].interfaces[0], method, None, set_prop)
loop = GLib.MainLoop()
GLib.unix_signal_add(GLib.PRIORITY_DEFAULT, signal.SIGTERM, lambda: (loop.quit(), False)[1])
loop.run()
