# Bluetooth

Use **Settings → Bluetooth** or the Bluetooth button beside Network. UFLinux
shows them on local systems with a Bluetooth controller or radio switch.
Bluetooth starts off on fresh installations. The switch changes a machine-wide
preference, so turning it off also disconnects other users' devices. Have a
wired input device available before switching off a Bluetooth keyboard or mouse.

**Add Device** starts a 30-second scan. Select **Pair**, check any code on both
devices and confirm. Use the gear beside a saved device to rename, trust or
forget it. Connecting a supported device adds its controls to the card. The
taskbar includes quick controls such as noise cancellation. **Refresh** reads
the device again after a change made on the hardware. A device can still pair
and play audio even if it has no module, another app owns its vendor channel,
or the firmware uses a different protocol.

* **Sound** uses PipeWire and WirePlumber. Choose **Use for Sound** on an
  available Bluetooth output. Use Sound settings for profiles and microphones.
* **Power** includes connected devices reporting a battery level. The desktop
  reports a connected device crossing down to 15%. Separate earbud and case
  readings appear in the device card when the module reports them.
* In Files, select up to 64 local regular files and choose **Send via Bluetooth**.
  Select a paired recipient supporting Object Push. For incoming files, choose
  **Receive Files**. Only paired senders can request a transfer for the next
  ten minutes. Approve each file within 30 seconds. Downloads keeps a numbered
  copy on a name collision. Locking ends the receive window. The desktop also
  closes the window on logout, radio loss or OBEX service loss.
* On watches with a writable New Alert characteristic, **Watch notifications**
  takes a comma-separated allowlist of desktop IDs, for example
  `org.example.Chat, org.example.Mail`. Use the app name if it sends no desktop
  ID. An empty list turns forwarding off. App name is the default content.
  Titles and previews are optional and truncated to the available alert size.
  Do Not Disturb, muted apps, private or transient notices, a locked screen,
  remote sessions and unverified or inactive login sessions suppress forwarding.
  Delivery is best effort. Busy or disconnected watches do not queue messages.
* Some older Huami models need their existing 16-byte watch key. Use **Unlock**
  and enter 32 hexadecimal characters. By default the authorization lasts for
  the watch connection. **Save in Secret Service** requires a running keyring.
  Leave the entry blank on a subsequent unlock to use a saved key. Forgetting a
  device removes its forwarding preferences. Delete a saved key in the keyring
  separately. UFLinux does not obtain keys from cloud accounts or enroll new keys.

## Activation and ownership

The OpenRC `uflinux-bluetooth` hook checks
`/etc/uflinux/bluetooth-enabled`. Only the authorized Settings system helper
changes the flag during normal operation. The boot hook and udev hotplug hook
serialize service changes. Removing the last controller stops bluetoothd and
preserves the preference. Upgrades from before 0.1.0-r54 preserve reconnection
for an enabled boot hook with a stored BlueZ bond. A later opt-out survives
upgrades. A hardware radio block takes precedence.

The desktop session owns one event-driven BlueZ object cache, pairing agent
and discovery session. It watches service ownership, controller and rfkill
changes and resume. It skips BlueZ enumeration when disabled or unavailable.
The UI consumes the same snapshot in GTK4 and libadwaita. The OBEX agent
registers only on request. The desktop shares no pairing replies or watch
keys in the snapshot. Device status and visible pairing prompts are accessible
to applications on the user's session bus.

## Device modules

The [registry](../settings/data/bluetooth/devices.json) lists the exact model
names, profile IDs and service UUIDs. All listed integrations are **experimental**.
Automated coverage uses mocks and packet vectors. No physical models have
been certified. A family name alone does not establish support. Some devices
need a second BLE connection provided by BlueZ. UFLinux never creates that
connection just to run a module.

| Profiles and example devices | Features to test |
| --- | --- |
| Samsung Galaxy Buds2 Pro, Buds4 and Buds4 Pro, AirPods Pro, Sony WH-1000XM5, Soundcore Q30 | Noise mode, plus component levels on Galaxy Buds |
| Bose QuietComfort Ultra | Quiet and Aware |
| Pixel Buds Pro, Nothing Ear, CMF Buds Pro 2, Jabra Elite 7 Active, SoundPEATS H3, EarFun Air Pro 4, 1MORE EVO, Baseus Bowie MH1 | Noise mode |
| Sennheiser Momentum 4, Skullcandy Crusher ANC 2, Bowers & Wilkins Pi5 S2 | ANC on and off |
| JBL Live Buds 3, Dell EB525 | Current noise filter |
| Huawei FreeBuds Pro 2, Honor Magic Earbuds, OnePlus Buds 4, OPPO Enco X2, QCY N70, Moondrop Space Travel 2 | Component or earbud battery |
| Cambridge Audio Melomania Touch, Fairphone Fairbuds | Sound through and firmware on Melomania, EQ presets on Fairbuds |
| Bose SoundLink Color II, Soundcore Motion+, JBL Flip 7 and Charge 5 | Bose standby timer, Motion+ EQ, JBL battery |
| Logitech MX Master, MX Anywhere, MX Ergo, MX Vertical, Signature M650, G604 | HID++ pointer resolution on feature 0x2201, input capabilities |
| Logitech MX Keys, Apple Magic Keyboard, Magic Mouse, Magic Trackpad, ZMK Corne | Input diagnostics including media keys, scrolling and multitouch when exposed |
| DualSense, DualSense Edge, DualShock 3 and 4, Xbox One S, Series and Elite 2, Nintendo Joy-Con, Switch Pro, Wii Remote and Balance Board | Axis samples, input capabilities, 300 ms vibration test when supported |
| 8BitDo Pro 2, GameSir T4 Pro, GuliKit KingKong 2 Pro, Steam Controller, Luna, Stadia, SHIELD | Same controller functions through the kernel input driver |
| Amazfit Bip, GTR, GTS, Cor, Band 5, Mi Band 3, Zepp E | Legacy watch authorization and current step count when available |
| PineTime running InfiniTime | Steps and watch alerts |
| Pebble Time, Casio GB-5600B, Fossil Hybrid HR, Withings ScanWatch | Pebble firmware, Casio clock sync, Fossil pairing status, ScanWatch battery |
| Sony SmartBand 2, Polar H10 | Stamina mode, dual connection respectively |
| Garmin Forerunner 55, Huawei Band 6, Honor Band 5, Redmi Watch 3 | Connection protocol diagnostics and readable Device Information only. Proprietary activity sync and encrypted message forwarding are unavailable. |

Input features depend on the kernel driver, current seat permissions and
Bluetooth address association. No global access to input or hidraw devices
is granted. Keyboard input is never sampled. Standard GATT Device Information,
Immediate Alert and New Alert rows depend on the device's actual characteristics
and flags. Use **Refresh** if a controller driver finishes loading after connection.

### Verification coverage

The registry tests cover all 43 profiles, including alternate names, owner names,
suffixes and missing cached UUIDs. The table describes the additional coverage.
Each row applies to the listed UFLinux profile IDs.

| Profiles | Verification beyond name matching |
| --- | --- |
| `samsung` | Physical Buds4 status and ANC round trip, recorded Buds2 packet, simulated fragmented messages |
| `sony`, `apple` | Simulated Sony MDR v2 negotiation, noise change and readback, complete and truncated AirPods status replies |
| `pinetime` | Private BlueZ bus with delayed services, step count and notification support |
| `fairbuds`, `charge`, `huami` | Preset, battery and authentication test vectors |
| `pixel`, `nothing` | Outgoing frame test vectors and shared serial discovery tests |
| `bose`, `q30`, `jbl`, `huawei`, `hey`, `sennheiser`, `jabra`, `soundpeats`, `earfun`, `1more`, `skull`, `baseus`, `cambridge`, `moondrop`, `dell`, `soundlink`, `motion`, `pebble` | Shared serial discovery tests only |
| `qcy`, `garmin`, `band`, `casio`, `fossil`, `withings`, `swr12`, `polar`, `bw` | Shared GATT service and duplicate characteristic tests only |
| `logitech`, `magic`, `zmk`, `playstation`, `xbox`, `nintendo`, `gamepad` | Shared input capabilities and bounded readiness retry tests only |

The Sony helper uses the [MDR v2 protocol](https://github.com/Omega-Destroyer/PairFree/blob/main/docs/sony/PROTOCOL.md).
It checks the protocol version and supported functions before requesting noise
status on table 1. It preserves the device's reported layout and requires a
fresh status after a change. Only the Buds4 have been tested on physical hardware here.

### Troubleshooting device controls

Run `uflinux-settingsctl bluetooth status` with the device connected. An empty
`module` means no profile has been selected. If `module_error` is true, check
`module_error_reason` and use **Refresh** beside the device to retry. A
successful refresh clears the error. After an upgrade, restart the desktop
session to load the updated registry parser and helper together. Older parsers
reject registry entries with unfamiliar fields.

For classic Bluetooth serial controls, run
`sdptool browse --uuid 0x0003 ADDRESS` with the device address from the
snapshot. This asks for RFCOMM services. A plain `sdptool browse` can report
`Service Search failed: Invalid argument` or omit the control service even
when audio works. The helper tries RFCOMM discovery first, then public
browsing if needed. It looks up the channel by service UUID on each connection.

On Galaxy Buds4, check for `2e73a4ad-332d-41fc-90e2-16bef06523f2`. The
earbuds can advertise a separate generic serial port. A hardware test with
BlueZ 5.88 verified both battery readings and an Off → ANC → Off round trip
with a fresh status read after each change.

## Adding a module

Package a root-owned regular file such as
`/usr/share/uflinux/bluetooth/example.json` with mode 0644 and an executable
`/usr/libexec/uflinux-bluetooth/example` with mode 0755. Neither file may be
a symlink or writable by group or others. Only install trusted packages.
Helpers run as the user, with that user's access to the session. Process
isolation protects desktop stability and does not sandbox a malicious package.

```json
[
  {
    "version": 1,
    "helper": "example",
    "profile": "example-pro",
    "names": ["Example Pro"],
    "uuids": ["12345678-0000-1000-8000-00805f9b34fb"]
  }
]
```

The registry loads on the first connected device and unloads after the last
disconnect. Files are limited to 256 KiB. Match the BlueZ **Name**, never the
editable Alias. External version 1 helpers retain case-insensitive exact names
and a space or hyphen followed by a 4, 6 or 8 digit hexadecimal suffix. If
`uuids` is nonempty, BlueZ must report at least one of those services.

The built-in `devices` helper supports two optional fields.

* `aliases` lists alternate **model names** used by the same device, such as
  `M4AEBT Black` for Momentum 4 Wireless. Include the complete model name.
  Do not list a brand name or a generic product family.
* `live_check` defaults to false. Enable it when the helper can verify the
  service and response independently of the cached UUID list. The daemon
  then allows an identified model to run one bounded probe even if the cached
  list is incomplete. This field cannot relax checks for external helpers.

For built-ins, [identification](../settings/daemon/src/bluetooth/modules/identify.rs)
normalizes spacing, dash variants, case and hexadecimal suffixes such as
`(A123)`. It recognizes owner syntax such as `Alex’s AirPods Pro` and
`Zařízení Buds4 uživatele Alex`. Model-specific rules handle Redmi Watch 3
identifiers and Stadia controllers. The generic name `Wireless Controller`
requires a Sony vendor ID in the BlueZ Modalias.

A verified Samsung model UUID takes precedence, followed by exact models,
documented alternatives and personalized names. A matching cached service
breaks ties at the same rank. Equally strong candidates for different
modules leave controls hidden. The daemon rechecks the choice when BlueZ
updates the name, service list, Modalias or resolution state. Disconnecting
or losing the selected profile cancels its helper and invalidates late replies.
A failed manual refresh keeps the last confirmed controls for that connection.

The Samsung request includes an optional `legacy_buds` boolean. Only the
original Galaxy Buds Pro use the generic serial port. A missing hint from an
older caller keeps the vendor-first lookup. Newer models require the Samsung
service. For any new profile, confirm the service, address, protocol and reply
before exposing writable controls.

The [runner](../settings/daemon/src/bluetooth/modules.rs) invokes the helper
without arguments. Read one UTF-8 JSON object from standard input until EOF.
The initial probe and manual refresh look like this.

```json
{"v":1,"op":"probe","profile":"example-pro","address":"11:22:33:44:55:66","source":"00:11:22:33:44:55","device":"/org/bluez/hci0/dev_11_22_33_44_55_66"}
```

Return the complete current set of controls as a JSON array on standard output
and exit successfully. Keep diagnostics on standard error and omit sensitive
data. An empty array indicates that no controls were discovered.
On failure, exit nonzero. Optionally write a single JSON string on standard
output with a code from [BluetoothControlError](../settings/core/src/model.rs),
such as `"missing-channel"`. Settings maps these codes to fixed descriptions.
Unknown error output and standard error stay out of the snapshot.

```json
[
  {"id":"noise","label":"Noise control","value":"ANC","choices":["Off","ANC","Ambient"],"quick":true},
  {"id":"left","label":"Left","value":"84%"}
]
```

* Omit choices for a read-only value. A single choice is a button. Two or three short choices use linked buttons.
  Longer lists use a drop-down. Only mark compact controls as quick.
* A write has the same addressing fields, `"op":"set"`, `"id":"noise"` and
  `"value":"Ambient"`. The runner accepts only choices last returned by this
  connected device. Check the ID and value again, write, read back or validate
  the acknowledgement, then return the full updated array. Exit nonzero on
  failure. Do not retry an uncertain write automatically.
* IDs, helper and profile names contain 1–64 ASCII letters, digits, hyphens or
  underscores. Use unique IDs, at most 32 controls, 48 distinct choices per
  control, labels up to 80 bytes and values up to 256 bytes without control
  characters. Replies are limited to 32 KiB and operations to eight seconds.
  Only one operation runs per device. A disconnect cancels the helper and
  invalidates late replies. Avoid persistent children, polling and scans.
* Reserve `auth` for the built-in Huami handler. A paired watch can advertise
  `alerts` to opt into the notification UI. A user-approved `notify` operation
  supplies text in `value`. Return `[]` after delivery. Never log the payload.
* For a built-in model, add the registry row and dispatch in
  [devices/main.rs](../settings/daemon/src/bin/devices/main.rs).
  [Fairbuds](../settings/daemon/src/bin/devices/gatt.rs) demonstrates GATT
  subscription, write and readback. The [audio codecs](../settings/daemon/src/bin/devices/audio.rs)
  include a socket-pair test for an ANC command. Add positive and malformed
  response vectors for new protocols.

## Verification

Run the following from the repository root in an Alpine build environment.

```sh
python3 scripts/check.py
cd settings
cargo test --locked --workspace
uflinux-settingsctl bluetooth status
uflinux-settingsctl bluetooth scan
uflinux-settingsctl bluetooth refresh /org/bluez/hci0/dev_11_22_33_44_55_66
uflinux-settingsctl bluetooth set /org/bluez/hci0/dev_11_22_33_44_55_66 noise ANC
```

Substitute the connected path and choices from status. For isolated tests,
run [the fixture harness](../tests/bluetooth-smoke.sh) with installed binaries,
Python GObject bindings and a private D-Bus session. On hardware, also check
cold boot without an adapter, hotplug with the preference off and on, failed
pairing, reconnect after suspend, cancellation during a write, OBEX consent
and lock, and physical state after every mode change. Record model, firmware,
controller and outcome without keys, personal data or addresses.

## Protocol references

The Bluetooth clients use [BlueZ GATT](https://github.com/bluez/bluez/blob/master/doc/org.bluez.GattCharacteristic.rst),
[OBEX](https://github.com/bluez/bluez/blob/master/doc/org.bluez.obex.Agent.rst)
and the [Linux input interface](https://docs.kernel.org/input/ff.html).
Audio packet layouts and test vectors draw on [PairFree](https://github.com/Omega-Destroyer/PairFree),
[OpenSCQ30](https://github.com/Oppzippy/OpenSCQ30) and
[JBLControl](https://github.com/ffrafat/JBLControl). Watch and accessory
protocol references include [Gadgetbridge](https://codeberg.org/Freeyourgadget/Gadgetbridge),
[WatchMate](https://github.com/azymohliad/watchmate) and
[LogiOps](https://github.com/PixlOne/logiops). The packaged helpers are Rust
implementations in this tree. These projects are not runtime dependencies.
