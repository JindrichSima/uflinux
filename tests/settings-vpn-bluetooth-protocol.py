#!/usr/bin/env python3
"""Exercise settings service Bluetooth and VPN flows against the D-Bus fixtures."""
import concurrent.futures
import os
import json
import time
from gi.repository import Gio, GLib

bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
path = "/org/uflinux/Settings"
name = "org.uflinux.Settings1"
device = "/org/bluez/hci0/dev_11_22_33_44_55_66"


def call(action):
    result = bus.call_sync(name, path, name, "Execute", GLib.Variant("(s)", (json.dumps(action),)), None, 0, 120000, None)
    return json.loads(result.unpack()[0])


def state():
    return json.loads(bus.call_sync(name, path, name, "GetState", None, None, 0, 5000, None).unpack()[0])


def wait(predicate, message, timeout=10):
    for _ in range(int(timeout / .05)):
        value = state()
        if predicate(value):
            return value
        while GLib.MainContext.default().iteration(False):
            pass
        time.sleep(.05)
    raise AssertionError(message)


def device_view(snapshot):
    return next(d for d in snapshot['bluetooth']['devices'] if d['path'] == device)


def tunnel(snapshot, number):
    return next(t for t in snapshot['vpn']['tunnels'] if t['path'].endswith(number))


# Bluetooth: the adapter fixture must appear, then power, scan and pairing all
# round-trip through the real service and the mock adapter.
wait(lambda s: s['bluetooth']['available'] and s['bluetooth']['powered'],
     'The Bluetooth fixture did not reach the settings service')
call({'action': 'bluetooth-power', 'enabled': False})
wait(lambda s: not s['bluetooth']['powered'], 'Bluetooth did not power off')
call({'action': 'bluetooth-power', 'enabled': True})
wait(lambda s: s['bluetooth']['powered'], 'Bluetooth did not power on')
call({'action': 'bluetooth-poll'})
assert not state()['bluetooth']['discovering']
call({'action': 'bluetooth-scan'})
wait(lambda s: s['bluetooth']['discovering'], 'Bluetooth scan did not start')
with concurrent.futures.ThreadPoolExecutor() as pool:
    pairing = pool.submit(call, {'action': 'bluetooth-pair', 'device': device})
    prompt = wait(lambda s: s['bluetooth']['prompt'], 'No confirmation')['bluetooth']['prompt']
    assert '013579' in prompt['message']
    call({'action': 'bluetooth-reply', 'id': prompt['id'], 'answer': ''})
    pairing.result()
assert not state()['bluetooth']['discovering']
# Pair returning and the Settings snapshot publishing Paired are separate events.
wait(lambda s: any(d['path'] == device and d['paired'] for d in s['bluetooth']['devices']),
     'The fixture device did not pair')
call({'action': 'bluetooth-rename', 'device': device, 'alias': 'My Headset'})
wait(lambda s: device_view(s)['alias'] == 'My Headset', 'Rename failed')
call({'action': 'bluetooth-trust', 'device': device, 'enabled': True})
wait(lambda s: device_view(s)['trusted'], 'The fixture device did not trust')
assert not device_view(state())['module']
call({'action': 'bluetooth-connect', 'device': device})
wait(lambda s: device_view(s)['connected'], 'The fixture device did not connect')
if os.environ.get("UFLINUX_TEST_WATCH") == "1":
    watch = device_view(wait(lambda s: device_view(s)['controls'], "No watch controls"))
    assert watch['module'] == 'pinetime'
    assert not watch['module_error'] and 'module_error_reason' not in watch
    assert any(c['id'] == 'alerts' for c in watch['controls'])
    assert any(c['id'] == 'activity' for c in watch['controls'])
    assert all(c['id'] not in ('steps', 'pulse') for c in watch['controls'])

    # Service resolution can bounce while Connected stays true. The module must
    # retry if its control transport becomes usable only after the first probe.
    def watch_fixture(method):
        bus.call_sync('org.bluez', device, 'org.uflinux.TestBlueZ', method, None, None, 0, 5000, None)

    watch_fixture('RestartWatchServices')
    watch = device_view(wait(lambda s: device_view(s)['module_error'], 'No probe after service restart'))
    assert watch['connected'] and not watch['controls']
    watch_fixture('RestoreWatchControls')
    watch = device_view(wait(lambda s: device_view(s)['controls'], 'Controls did not recover automatically'))
    assert watch['connected'] and not watch['module_error'] and 'module_error_reason' not in watch
    assert {c['id'] for c in watch['controls']} >= {'activity', 'alerts'}

    call({'action': 'bluetooth-poll', 'device': device})
    assert not device_view(state())['busy']
    # A user request takes priority even when a background read is pending.
    assert call({'action': 'bluetooth-activity', 'device': device}) == {'steps': 4660, 'pulse': 73, 'history': {}}
    prefs = {'favorite': True, 'threshold': 25, 'quick': [], 'step_history': True}
    call({'action': 'bluetooth-preferences', 'device': device, 'preferences': prefs})
    assert device_view(state())['preferences']['favorite']
    assert list(call({'action': 'bluetooth-activity', 'device': device})['history'].values()) == [4660]
    prefs['step_history'] = False
    call({'action': 'bluetooth-preferences', 'device': device, 'preferences': prefs})
    assert not call({'action': 'bluetooth-activity', 'device': device})['history']
    import tempfile
    from pathlib import Path
    with tempfile.TemporaryDirectory() as folder:
        prefs.update(sensor_history=True, sync_folder=folder)
        call({'action': 'bluetooth-preferences', 'device': device, 'preferences': prefs})
        reading = call({'action': 'bluetooth-activity', 'device': device})
        assert list(reading['samples'].values()) == [{'pulse': 73}]
        assert reading['synced'] and not reading['history']
        export, = Path(folder).glob('uflinux-activity-*.json')
        assert json.loads(export.read_text())['readings'] == {'steps': 4660, 'pulse': 73}
        assert export.stat().st_mode & 0o777 == 0o600
        prefs.update(sensor_history=False, sync_folder=None)
        call({'action': 'bluetooth-preferences', 'device': device, 'preferences': prefs})
        assert not list(Path(os.environ['XDG_CONFIG_HOME']).rglob("*.sensors.json"))
        export.unlink()
        assert 'samples' not in call({'action': 'bluetooth-activity', 'device': device})
        assert not export.exists()
    assert not watch['alerts']['apps']
    call({'action': 'bluetooth-alerts', 'device': device, 'alerts': {'apps': ['org.example.Chat'], 'detail': 0}})
    wait(lambda s: device_view(s)['alerts']['apps'], "Watch preferences did not update")
call({'action': 'bluetooth-disconnect', 'device': device})
wait(lambda s: not device_view(s)['connected'], 'The fixture device did not disconnect')

assert not device_view(state())['controls'] and not device_view(state())['module']

# VPN: an import becomes a ConnMan VPN provider, connects, and is removed again.
wait(lambda s: s['vpn']['available'], 'The ConnMan VPN fixture did not reach the settings service')
call({'action': 'vpn-import', 'name': 'UFLinux Fixture', 'host': 'vpn.example.test', 'keys': {
    'WireGuard.PrivateKey': 'aHl3Nzl4dThja2dwbG9rMnF6c3h2dTFoM25hbHl6cGQ=',
    'WireGuard.PublicKey': 'Q2dZSUtvWkl6ajBFQXdJRFNRQXdSZ0loQU9kU3lFOFFPUzA0VThYSk5',
    'WireGuard.AllowedIPs': '0.0.0.0/0',
    'WireGuard.Address': '10.192.122.2/32',
    'WireGuard.EndpointPort': '51820'}})
wait(lambda s: any(t['name'] == 'UFLinux Fixture' for t in s['vpn']['tunnels']),
     'The imported VPN tunnel never appeared')
tunnel_path = tunnel(state(), 'fixture1')['path']
assert tunnel(state(), 'fixture1')['state'] == 'idle'
assert tunnel(state(), 'fixture1')['host'] == 'vpn.example.test'
call({'action': 'vpn-connect', 'tunnel': tunnel_path})
wait(lambda s: tunnel(s, 'fixture1')['state'] == 'ready', 'The VPN tunnel never became ready')
call({'action': 'vpn-disconnect', 'tunnel': tunnel_path})
wait(lambda s: tunnel(s, 'fixture1')['state'] == 'idle', 'The VPN tunnel never disconnected')
call({'action': 'vpn-remove', 'tunnel': tunnel_path})
wait(lambda s: not s['vpn']['tunnels'], 'The VPN tunnel was not removed')

if os.environ.get("UFLINUX_TEST_OBEX") == "1":
    import subprocess
    import sys
    from pathlib import Path
    subprocess.run([sys.executable, Path(__file__).with_name("bluetooth-transfer-protocol.py")], check=True)

# Unpairing removes the fixture device from the adapter view.
call({'action': 'bluetooth-unpair', 'device': device})
wait(lambda s: all(d['path'] != device for d in s['bluetooth']['devices']),
     'The fixture device was not removed')
assert 'WireGuard.PrivateKey' not in json.dumps(state())
print('Bluetooth pairing/connections and WireGuard VPN import flows passed')
