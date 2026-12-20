use settings_core::Network;
use std::time::{Duration, Instant};
use uflinux_installer_core::Software;

const SETTLE: Duration = Duration::from_secs(3);
const RETRY_DELAY: Duration = Duration::from_secs(2);
const RECOVERY_DELAY: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Link {
    known: bool,
    // ConnMan lists its preferred service first.
    routes: Vec<Route>,
    connecting: Vec<String>,
    wired: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Route {
    service: String,
    addresses: [Option<String>; 4],
    dns: Vec<String>,
}

impl From<&Network> for Link {
    fn from(network: &Network) -> Self {
        let mut link = Self {
            known: network.available,
            ..Self::default()
        };
        if !network.available || network.offline {
            return link;
        }
        for service in &network.services {
            if service.kind == "ethernet" {
                link.wired.push(service.path.clone());
            }
            match service.state.as_str() {
                "association" | "configuration" => link.connecting.push(service.path.clone()),
                "ready" | "online" => link.routes.push(Route {
                    service: service.path.clone(),
                    addresses: [
                        service.ipv4.get("Address").cloned(),
                        service.ipv4.get("Gateway").cloned(),
                        service.ipv6.get("Address").cloned(),
                        service.ipv6.get("Gateway").cloned(),
                    ],
                    dns: service.dns.clone(),
                }),
                _ => {}
            }
        }
        link.connecting.sort_unstable();
        link.wired.sort_unstable();
        link
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Status {
    #[default]
    Checking,
    Connecting,
    Online,
    Offline,
}

#[derive(Default)]
pub(super) struct Connectivity {
    link: Link,
    attempt: bool,
    verdict: Status,
    generation: u64,
    running: Option<u64>,
    due: Option<Instant>,
    failures: u8,
}

impl Connectivity {
    pub fn status(&self) -> Status {
        if self.attempt || (!self.link.connecting.is_empty() && self.verdict != Status::Online) {
            Status::Connecting
        } else {
            self.verdict
        }
    }

    fn reset(&mut self, now: Instant) {
        self.generation = self.generation.wrapping_add(1);
        self.verdict = Status::Checking;
        self.failures = 0;
        self.due = Some(now + SETTLE);
    }

    pub fn observe(&mut self, link: Link, now: Instant) -> bool {
        if self.link == link {
            return false;
        }
        let same_route =
            link.routes.first().is_some() && self.link.routes.first() == link.routes.first();
        self.link = link;
        if !(same_route && self.verdict == Status::Online) {
            self.reset(now);
        }
        true
    }

    pub fn set_attempt(&mut self, pending: bool, now: Instant) {
        if self.attempt != pending {
            self.attempt = pending;
            if self.verdict != Status::Online {
                self.reset(now);
            }
        }
    }

    pub fn ensure(&mut self, now: Instant) {
        if self.generation == 0 {
            self.reset(now);
        }
    }

    pub fn retry(&mut self, now: Instant) {
        if self.running.is_none() && matches!(self.status(), Status::Offline | Status::Online) {
            self.reset(now);
        }
    }

    pub fn due(&self) -> Option<Instant> {
        if self.running.is_some()
            || self.attempt
            || (self.link.routes.is_empty() && !self.link.connecting.is_empty())
        {
            None
        } else {
            self.due
        }
    }

    pub fn begin(&mut self, now: Instant) -> Option<u64> {
        (self.due()? <= now).then(|| {
            self.due = None;
            self.running = Some(self.generation);
            self.generation
        })
    }

    /// Only confirmed results change the wizard's package availability.
    pub fn complete(&mut self, probe: u64, result: Software, now: Instant) -> Option<Software> {
        if self.running != Some(probe) {
            return None;
        }
        self.running = None;
        if probe != self.generation {
            return None;
        }
        if result.connected {
            self.verdict = Status::Online;
        } else if !self.link.connecting.is_empty() {
            return None;
        } else {
            let retry = !self.link.known || !self.link.routes.is_empty();
            self.failures = self.failures.saturating_add(1);
            if self.failures < 2 && retry {
                self.due = Some(now + RETRY_DELAY);
                return None;
            }
            self.verdict = Status::Offline;
            // A portal or the upstream connection may recover without a link change.
            if retry {
                self.due = Some(now + RECOVERY_DELAY);
            }
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use settings_core::Service;

    fn service(kind: &str, state: &str) -> Service {
        Service {
            path: format!("/{kind}"),
            kind: kind.into(),
            state: state.into(),
            ..Service::default()
        }
    }

    fn link(services: Vec<Service>) -> Link {
        Link::from(&Network {
            available: true,
            services,
            ..Network::default()
        })
    }

    fn online() -> Software {
        Software {
            connected: true,
            nvidia: false,
        }
    }

    #[test]
    fn waits_for_wifi_authentication_and_address_configuration_on_both_transports() {
        let start = Instant::now();
        for kind in ["wifi", "ethernet"] {
            let mut network = Connectivity::default();
            network.ensure(start);
            if kind == "wifi" {
                network.set_attempt(true, start);
                assert_eq!(network.status(), Status::Connecting);
                assert!(network.due().is_none());
            }
            network.observe(link(vec![service(kind, "configuration")]), start);
            network.set_attempt(false, start);
            assert_eq!(network.status(), Status::Connecting);
            assert!(network.begin(start + Duration::from_secs(8)).is_none());

            let ready = start + Duration::from_secs(9);
            network.observe(link(vec![service(kind, "ready")]), ready);
            assert_eq!(network.status(), Status::Checking);
            let probe = network.begin(ready + SETTLE).unwrap();
            assert!(network.complete(probe, online(), ready + SETTLE).is_some());
            assert_eq!(network.status(), Status::Online);
        }
    }

    #[test]
    fn cable_changes_supersede_in_flight_results_and_disconnection_settles() {
        let start = Instant::now();
        let mut network = Connectivity::default();
        network.observe(link(vec![service("ethernet", "ready")]), start);
        let probe = network.begin(start + SETTLE).unwrap();
        let unplugged = start + SETTLE + Duration::from_secs(1);
        network.observe(link(vec![]), unplugged);
        assert!(network.begin(unplugged + SETTLE).is_none());
        assert!(network.complete(probe, online(), unplugged).is_none());
        assert_eq!(network.status(), Status::Checking);
        assert!(network.begin(unplugged + Duration::from_secs(2)).is_none());
        let probe = network.begin(unplugged + SETTLE).unwrap();
        assert!(
            network
                .complete(probe, Software::default(), unplugged + SETTLE)
                .is_some()
        );
        assert_eq!(network.status(), Status::Offline);
    }

    #[test]
    fn retries_reachability_and_keeps_a_working_connection_usable() {
        let start = Instant::now();
        let wired = service("ethernet", "ready");
        let mut network = Connectivity::default();
        network.observe(link(vec![wired.clone()]), start);
        let first = start + SETTLE;
        let probe = network.begin(first).unwrap();
        assert!(
            network
                .complete(probe, Software::default(), first)
                .is_none()
        );
        assert_eq!(network.status(), Status::Checking);
        assert!(network.begin(first + Duration::from_secs(1)).is_none());
        let second = first + RETRY_DELAY;
        let probe = network.begin(second).unwrap();
        assert!(network.complete(probe, online(), second).is_some());
        network.observe(link(vec![wired, service("wifi", "configuration")]), second);
        assert_eq!(network.status(), Status::Online);
        assert!(network.due().is_none());
    }

    #[test]
    fn a_link_with_no_repository_access_is_offline_only_after_two_failures() {
        let start = Instant::now();
        for link in [Link::default(), link(vec![service("ethernet", "ready")])] {
            let mut network = Connectivity::default();
            network.observe(link, start);
            network.ensure(start);
            let first = start + SETTLE;
            let probe = network.begin(first).unwrap();
            assert!(
                network
                    .complete(probe, Software::default(), first)
                    .is_none()
            );
            let second = first + RETRY_DELAY;
            let probe = network.begin(second).unwrap();
            assert!(
                network
                    .complete(probe, Software::default(), second)
                    .is_some()
            );
            assert_eq!(network.status(), Status::Offline);
            let recovery = second + RECOVERY_DELAY;
            let probe = network.begin(recovery).unwrap();
            assert_eq!(network.status(), Status::Offline);
            assert!(network.complete(probe, online(), recovery).is_some());
            assert_eq!(network.status(), Status::Online);
        }
    }
}
