use crate::{
    app::{App, Surface},
    widgets::tr,
};
use glib::{ControlFlow, IOCondition};
use gtk::prelude::*;
use settings_core::{Network, Service};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::CStr,
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    rc::{Rc, Weak},
};

type Addresses = BTreeMap<String, Vec<IpAddr>>;

struct Listener {
    source: glib::Source,
    _socket: OwnedFd,
}

impl Drop for Listener {
    fn drop(&mut self) {
        // The GLib source must stop using the descriptor before it is closed.
        self.source.destroy();
    }
}

/// One address cache for the open Network card. ConnMan still owns the
/// connection state and supplies a fallback while the kernel read completes.
#[derive(Default)]
struct State {
    mapped: bool,
    generation: u64,
    reading: bool,
    again: bool,
    connections: Vec<Connection>,
    listener: Option<Listener>,
    addresses: Option<Addresses>,
}

#[derive(PartialEq, Eq)]
struct Connection {
    path: String,
    interface: String,
    current: [Option<IpAddr>; 2],
}

pub(crate) struct Watch {
    app: Weak<App>,
    panel: glib::WeakRef<gtk::Box>,
    state: RefCell<State>,
}

impl Watch {
    pub(crate) fn new(app: &Rc<App>) -> Rc<Self> {
        Rc::new(Self {
            app: Rc::downgrade(app),
            panel: glib::WeakRef::new(),
            state: RefCell::new(State::default()),
        })
    }

    pub(crate) fn bind(self: &Rc<Self>, app: &Rc<App>, panel: &gtk::Box) {
        self.panel.set(Some(panel));
        let watch = self.clone();
        panel.connect_map(move |_| {
            watch.state.borrow_mut().mapped = true;
            if let Some(app) = watch.app.upgrade() {
                watch.update(&app.state.borrow().network);
            }
        });
        let watch = self.clone();
        panel.connect_unmap(move |_| {
            let mut state = watch.state.borrow_mut();
            state.mapped = false;
            state.generation = state.generation.wrapping_add(1);
            state.connections = Vec::new();
            state.listener = None;
            state.addresses = None;
            state.again = false;
        });
        let watch = self.clone();
        app.bind_for(Surface::Quick, panel, move |snapshot| {
            watch.update(&snapshot.network)
        });
    }

    fn update(self: &Rc<Self>, network: &Network) {
        let mut state = self.state.borrow_mut();
        if !state.mapped {
            return;
        }
        let services = || {
            network.services.iter().filter(|service| {
                matches!(service.kind.as_str(), "ethernet" | "wifi")
                    && super::network::connected(&service.state)
                    && !service.interface.is_empty()
            })
        };
        if state
            .connections
            .iter()
            .zip(services())
            .all(|(connection, service)| {
                connection.path == service.path
                    && connection.interface == service.interface
                    && connection.current == current(service)
            })
            && state.connections.len() == services().count()
        {
            return;
        }
        let was_empty = state.connections.is_empty();
        let connections = services()
            .map(|service| Connection {
                path: service.path.clone(),
                interface: service.interface.clone(),
                current: current(service),
            })
            .collect::<Vec<_>>();
        let same_connections = state.connections.len() == connections.len()
            && state
                .connections
                .iter()
                .zip(&connections)
                .all(|(old, new)| old.path == new.path && old.interface == new.interface);
        if !same_connections {
            state.addresses = None;
        }
        state.generation = state.generation.wrapping_add(1);
        state.connections = connections;
        if state.connections.is_empty() {
            state.listener = None;
            state.again = false;
            return;
        }
        if was_empty {
            state.listener = self.listen().ok();
        }
        drop(state);
        self.refresh();
    }

    fn listen(self: &Rc<Self>) -> io::Result<Listener> {
        let fd = unsafe {
            libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_RAW | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
                libc::NETLINK_ROUTE,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let socket = unsafe { OwnedFd::from_raw_fd(fd) };
        let mut address: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
        address.nl_family = libc::AF_NETLINK as libc::sa_family_t;
        address.nl_groups = (libc::RTMGRP_IPV4_IFADDR | libc::RTMGRP_IPV6_IFADDR) as u32;
        let result = unsafe {
            libc::bind(
                socket.as_raw_fd(),
                (&raw const address).cast(),
                size_of_val(&address) as libc::socklen_t,
            )
        };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        let weak = Rc::downgrade(self);
        let source = glib_unix::unix_fd_add_local(
            socket.as_raw_fd(),
            IOCondition::IN | IOCondition::ERR | IOCondition::HUP,
            move |fd, condition| {
                let Some(watch) = weak.upgrade() else {
                    return ControlFlow::Break;
                };
                if condition.intersects(IOCondition::HUP | IOCondition::NVAL) || !drain(fd) {
                    watch.state.borrow_mut().listener = None;
                }
                watch.refresh();
                ControlFlow::Continue
            },
        );
        let source = glib::MainContext::default()
            .find_source_by_id(&source)
            .expect("address listener was just attached to the default context");
        Ok(Listener {
            source,
            _socket: socket,
        })
    }

    fn refresh(self: &Rc<Self>) {
        let mut state = self.state.borrow_mut();
        if !state.mapped || state.connections.is_empty() {
            return;
        }
        if state.reading {
            state.again = true;
            return;
        }
        state.reading = true;
        let generation = state.generation;
        let interfaces = state
            .connections
            .iter()
            .map(|connection| connection.interface.clone())
            .collect();
        drop(state);
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let addresses = gio::spawn_blocking(move || read(interfaces))
                .await
                .ok()
                .flatten();
            let Some(watch) = weak.upgrade() else { return };
            let mut state = watch.state.borrow_mut();
            state.reading = false;
            let changed =
                state.mapped && state.generation == generation && state.addresses != addresses;
            if changed {
                state.addresses = addresses;
            }
            let again = std::mem::take(&mut state.again);
            drop(state);
            if changed && let Some(app) = watch.app.upgrade() {
                app.refresh_quick_bindings(&app.state.borrow());
                if let Some(panel) = watch.panel.upgrade() {
                    panel.trigger_tooltip_query();
                }
            }
            if again {
                watch.refresh();
            }
        });
    }

    fn with_addresses<T>(
        &self,
        service: &Service,
        compare: impl FnOnce([Option<IpAddr>; 2], &mut dyn Iterator<Item = IpAddr>) -> T,
    ) -> T {
        let state = self.state.borrow();
        let reported = current(service);
        match state
            .addresses
            .as_ref()
            .and_then(|addresses| addresses.get(&service.interface))
        {
            Some(addresses) => compare(reported, &mut addresses.iter().copied()),
            None => compare(reported, &mut reported.into_iter().flatten()),
        }
    }

    pub(super) fn primary(&self, service: &Service) -> Option<IpAddr> {
        self.with_addresses(service, |reported, addresses| {
            addresses.min_by_key(|address| rank(*address, reported))
        })
    }

    pub(super) fn tooltip(
        self: &Rc<Self>,
        service: &Service,
        wifi_details: &str,
    ) -> Option<String> {
        let state = self.state.borrow();
        let read_on_hover = state.listener.is_none() && !state.reading;
        drop(state);
        if read_on_hover {
            self.refresh();
        }
        let addresses = self.with_addresses(service, |reported, addresses| {
            let mut addresses = addresses.collect::<Vec<_>>();
            addresses.sort_unstable_by_key(|address| rank(*address, reported));
            addresses
        });
        let mut lines = Vec::new();
        if !addresses.is_empty() {
            lines.push(tr("IP addresses").to_string());
        }
        for address in addresses {
            lines.push(match address {
                IpAddr::V4(_) => format!("IPv4  {address}"),
                IpAddr::V6(v6) if v6.is_unicast_link_local() => {
                    format!("IPv6  {address} · {}", tr("Link-local"))
                }
                IpAddr::V6(_) => format!("IPv6  {address}"),
            });
        }
        if !wifi_details.is_empty() {
            lines.push(wifi_details.to_string());
        }
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    #[cfg(test)]
    pub(crate) fn resources(&self) -> (bool, bool, bool) {
        let state = self.state.borrow();
        (
            state.listener.is_some(),
            state.addresses.is_some(),
            state.reading,
        )
    }
}

fn current(service: &Service) -> [Option<IpAddr>; 2] {
    [
        service
            .ipv4
            .get("Address")
            .and_then(|s| s.parse::<Ipv4Addr>().ok())
            .map(IpAddr::V4)
            .filter(|ip| valid(*ip)),
        service
            .ipv6
            .get("Address")
            .and_then(|s| s.parse::<Ipv6Addr>().ok())
            .map(IpAddr::V6)
            .filter(|ip| valid(*ip)),
    ]
}

fn rank(address: IpAddr, reported: [Option<IpAddr>; 2]) -> (u8, bool, IpAddr) {
    let priority = match address {
        IpAddr::V6(ip) if ip.is_unicast_link_local() => 2,
        IpAddr::V6(_) => 0,
        IpAddr::V4(_) => 1,
    };
    (priority, !reported.contains(&Some(address)), address)
}

fn valid(address: IpAddr) -> bool {
    !address.is_unspecified() && !address.is_multicast()
}

/// Consume the multicast notification queue in batches. The next enumeration
/// is authoritative even when the kernel reports that notifications overflowed.
fn drain(fd: libc::c_int) -> bool {
    let mut byte = 0u8;
    for _ in 0..64 {
        match unsafe { libc::recv(fd, (&mut byte as *mut u8).cast(), 1, libc::MSG_DONTWAIT) } {
            0 => return false,
            n if n > 0 => {}
            _ => match io::Error::last_os_error().raw_os_error() {
                Some(libc::EAGAIN | libc::ENOBUFS) => return true,
                Some(libc::EINTR) => {}
                _ => return false,
            },
        }
    }
    true
}

fn read(interfaces: Vec<String>) -> Option<Addresses> {
    let mut head = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return None;
    }
    let mut addresses: Addresses = interfaces
        .into_iter()
        .map(|name| (name, Vec::new()))
        .collect();
    // getifaddrs owns the list and each address until freeifaddrs.
    let mut next = head;
    while let Some(entry) = unsafe { next.as_ref() } {
        next = entry.ifa_next;
        let Some(address) = (unsafe { entry.ifa_addr.as_ref() }) else {
            continue;
        };
        let Ok(name) = unsafe { CStr::from_ptr(entry.ifa_name) }.to_str() else {
            continue;
        };
        // Linux IPv4 alias labels can include a colon and suffix.
        let name = name.split(':').next().unwrap_or(name);
        let Some(list) = addresses.get_mut(name) else {
            continue;
        };
        // sa_family identifies the concrete socket address layout.
        let ip = unsafe {
            match address.sa_family as libc::c_int {
                libc::AF_INET => IpAddr::V4(Ipv4Addr::from(
                    (*entry.ifa_addr.cast::<libc::sockaddr_in>())
                        .sin_addr
                        .s_addr
                        .to_ne_bytes(),
                )),
                libc::AF_INET6 => IpAddr::V6(Ipv6Addr::from(
                    (*entry.ifa_addr.cast::<libc::sockaddr_in6>())
                        .sin6_addr
                        .s6_addr,
                )),
                _ => continue,
            }
        };
        if valid(ip) && !list.contains(&ip) {
            list.push(ip);
        }
    }
    unsafe { libc::freeifaddrs(head) };
    for list in addresses.values_mut() {
        list.sort_unstable();
    }
    Some(addresses)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_and_all_assigned_addresses() {
        let service = Service {
            interface: "wlan-test".into(),
            ipv4: BTreeMap::from([("Address".into(), "192.0.2.2".into())]),
            ipv6: BTreeMap::from([("Address".into(), "2001:db8::8".into())]),
            ..Default::default()
        };
        let watch = Rc::new(Watch {
            app: Weak::new(),
            panel: glib::WeakRef::new(),
            state: RefCell::new(State::default()),
        });
        let install = |addresses: &[&str]| {
            watch.state.borrow_mut().addresses = Some(BTreeMap::from([(
                service.interface.clone(),
                addresses
                    .iter()
                    .map(|address| address.parse().unwrap())
                    .collect(),
            )]));
        };
        assert_eq!(
            watch.primary(&service),
            Some("2001:db8::8".parse().unwrap())
        );
        install(&["192.0.2.3", "2001:db8::2", "2001:db8::8", "fe80::2"]);
        assert_eq!(
            watch.primary(&service),
            Some("2001:db8::8".parse().unwrap())
        );
        let tooltip = watch.tooltip(&service, "80% · WPA2").unwrap();
        for value in [
            "192.0.2.3",
            "2001:db8::2",
            "2001:db8::8",
            "fe80::2",
            "80% · WPA2",
        ] {
            assert!(tooltip.contains(value), "{tooltip}");
        }
        assert!(!tooltip.contains("192.0.2.2"));
        install(&["192.0.2.3", "fe80::2"]);
        assert_eq!(watch.primary(&service), Some("192.0.2.3".parse().unwrap()));
        install(&["fe80::2"]);
        assert_eq!(watch.primary(&service), Some("fe80::2".parse().unwrap()));
        install(&[]);
        assert_eq!(watch.primary(&service), None);
    }
}
