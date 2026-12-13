//! Select a candidate for a read-only probe. A name never authorizes a write.
use super::Profile;

#[derive(Default, PartialEq)]
pub(super) struct Identity {
    pub name: String,
    pub uuids: Vec<String>,
    pub modalias: String,
    pub resolved: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Evidence {
    Personalized,
    Alternate,
    Exact,
    ModelId,
}

fn hex_suffix(s: &str) -> bool {
    matches!(s.len(), 4 | 6 | 8) && s.bytes().all(|c| c.is_ascii_hexdigit())
}

fn normalize(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .replace(['’', '‘'], "'")
        .replace(['‐', '‑', '–'], "-")
}

fn model_name(name: &str) -> &str {
    let name = if let Some((base, tail)) = name.rsplit_once('(')
        && tail.strip_suffix(')').is_some_and(hex_suffix)
    {
        base.trim_end()
    } else if let Some((base, tail)) = name.rsplit_once([' ', '-'])
        && hex_suffix(tail)
    {
        base.trim_end()
    } else {
        name
    };
    // Only strip recognized owner syntax. A brand preceding "Buds 4"
    // is part of the model, not an arbitrary owner name.
    if let Some((owner, model)) = name.rsplit_once("'s ")
        && !owner.is_empty()
    {
        return model;
    }
    for (prefix, separator) in [
        ("zařízení ", " uživatele "),
        ("zariadenie ", " používateľa "),
    ] {
        if let Some((model, owner)) = name
            .strip_prefix(prefix)
            .and_then(|n| n.split_once(separator))
            && !owner.is_empty()
        {
            return model;
        }
    }
    for separator in [" de ", " von ", " di ", " uživatele "] {
        if let Some((model, owner)) = name.split_once(separator)
            && !owner.is_empty()
        {
            return model;
        }
    }
    name
}

fn samsung_id(uuid: &str) -> Option<u16> {
    let uuid = uuid.to_ascii_lowercase();
    let digits = uuid.strip_prefix("d908aab5-7a90-4cbe-8641-86a553db")?;
    if digits.len() != 4 || !hex_suffix(digits) {
        return None;
    }
    let id = u16::from_str_radix(digits, 16).ok()?;
    matches!(id,298..=301 | 313..=323 | 325..=328 | 330..=331 | 333..=334 | 340..=341 | 347..=348 | 355..=356 | 359..=361 | 14337).then_some(id)
}

fn stadia(model: &str) -> bool {
    model
        .strip_prefix("stadia")
        .and_then(|s| s.split_once('-'))
        .is_some_and(|(serial, addr)| {
            serial.len() == 4
                && serial.bytes().all(|b| b.is_ascii_alphanumeric())
                && addr.len() == 4
                && hex_suffix(addr)
        })
}

impl Identity {
    pub fn model(&self) -> String {
        model_name(&normalize(&self.name)).to_owned()
    }
    pub fn model_id(&self) -> Option<u16> {
        self.uuids.iter().find_map(|s| samsung_id(s))
    }
    pub fn legacy_buds(&self) -> bool {
        match self.uuids.iter().find_map(|s| samsung_id(s)) {
            Some(id) => matches!(id, 298..=301),
            None => matches!(
                self.model().as_str(),
                "galaxy buds pro" | "samsung galaxy buds pro"
            ),
        }
    }

    pub fn select<'a>(&self, profiles: &'a [Profile]) -> Option<&'a Profile> {
        if self.resolved == Some(false) {
            return None;
        }
        let name = normalize(&self.name);
        let model = model_name(&name);
        let mut best: Option<(&Profile, (Evidence, bool))> = None;
        let mut tied = false;
        for p in profiles {
            let Some(score) = p.evidence(self, &name, model) else {
                continue;
            };
            match best {
                Some((_, prev)) if prev > score => (),
                Some((other, prev)) if prev == score => {
                    tied |= other.profile != p.profile || other.helper != p.helper;
                }
                _ => {
                    best = Some((p, score));
                    tied = false;
                }
            }
        }
        best.filter(|_| !tied).map(|(p, _)| p)
    }
}

impl Profile {
    fn evidence(&self, device: &Identity, name: &str, model: &str) -> Option<(Evidence, bool)> {
        let builtin = self.helper == "devices";
        let samsung = builtin && self.profile == "samsung";
        if samsung && device.uuids.iter().any(|u| samsung_id(u).is_some()) {
            return Some((Evidence::ModelId, true));
        }
        let cached = || {
            self.uuids
                .iter()
                .any(|u| device.uuids.iter().any(|s| s.eq_ignore_ascii_case(u)))
        };
        if !builtin {
            // Preserve v1 external modules' existing name and UUID contract.
            let raw = &device.name;
            let exact = self.names.iter().any(|n| raw.eq_ignore_ascii_case(n));
            let suffix = raw.rsplit_once([' ', '-']).is_some_and(|(base, s)| {
                hex_suffix(s) && self.names.iter().any(|n| base.eq_ignore_ascii_case(n))
            });
            let cached = cached();
            return ((exact || suffix) && (cached || self.uuids.is_empty())).then_some((
                if exact {
                    Evidence::Exact
                } else {
                    Evidence::Alternate
                },
                cached,
            ));
        }
        if model.is_empty() {
            return None;
        }
        if model == "wireless controller"
            && self.profile == "playstation"
            && !device
                .modalias
                .to_ascii_lowercase()
                .starts_with("usb:v054c")
            && !device
                .modalias
                .to_ascii_lowercase()
                .starts_with("bluetooth:v054c")
        {
            return None;
        }
        let canonical = self.names.iter().any(|n| model.eq_ignore_ascii_case(n));
        let alternate = self.aliases.iter().any(|n| model.eq_ignore_ascii_case(n));
        let special = match self.profile.as_str() {
            "samsung" => {
                let base = model.strip_prefix("samsung ").unwrap_or(model);
                let base = base
                    .replace("buds 2", "buds2")
                    .replace("buds 3", "buds3")
                    .replace("buds 4", "buds4");
                self.names
                    .iter()
                    .chain(&self.aliases)
                    .any(|n| base.eq_ignore_ascii_case(n))
            }
            "band" => model
                .strip_prefix("redmi watch 3 ")
                .is_some_and(|id| id.len() == 4 && id.bytes().all(|c| c.is_ascii_alphanumeric())),
            "gamepad" => stadia(model) || stadia(name),
            _ => false,
        };
        if !canonical && !alternate && !special {
            return None;
        }
        let cached = cached();
        if !cached && !self.uuids.is_empty() && !self.live_check {
            return None;
        }
        Some((
            if model != name {
                Evidence::Personalized
            } else if canonical {
                Evidence::Exact
            } else {
                Evidence::Alternate
            },
            cached,
        ))
    }

    #[cfg(test)]
    pub(super) fn matches(&self, name: &str, uuids: &[String]) -> bool {
        Identity {
            name: name.into(),
            uuids: uuids.to_vec(),
            ..Default::default()
        }
        .select(std::slice::from_ref(self))
        .is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn registry() -> Vec<Profile> {
        serde_json::from_str(include_str!("../../../../data/bluetooth/devices.json")).unwrap()
    }
    fn device(name: &str) -> Identity {
        Identity {
            name: name.into(),
            ..Default::default()
        }
    }
    #[test]
    fn catalog_with_and_without_cached_services() {
        let profiles = registry();
        assert_eq!(profiles.len(), 43);
        for p in &profiles {
            for model in p.names.iter().chain(&p.aliases) {
                for name in [
                    model.clone(),
                    format!("Alex’s {model}"),
                    format!("Zařízení {model} uživatele Test"),
                    format!("{model} (AB12)"),
                    format!("{model}-01F218"),
                ] {
                    let mut d = device(&name);
                    if model == "Wireless Controller" {
                        d.modalias = "usb:v054Cp09CCd0100".into();
                    }
                    for uuids in [vec![], p.uuids.clone()] {
                        d.uuids = uuids;
                        assert_eq!(
                            d.select(&profiles).map(|p| &p.profile),
                            Some(&p.profile),
                            "{name}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn complete_model_tokens_and_aliases() {
        let profiles = registry();
        for (name, target) in [
            ("OnePlus Buds 4", "hey"),
            ("Sam’s OnePlus Buds 4", "hey"),
            ("Zařízení Buds3 Pro uživatele Test", "samsung"),
            ("Buds4", "samsung"),
            ("Galaxy Buds 2 Pro (A123)", "samsung"),
            ("  AirPods   Pro de Marie ", "apple"),
            ("WH‑1000XM5", "sony"),
            ("StadiaZLHM-b498", "gamepad"),
            ("Redmi Watch 3 G123", "band"),
            ("M4AEBT Black", "sennheiser"),
            ("MARS", "sennheiser"),
            ("Ear (2)", "nothing"),
            ("Skullcandy Crusher ANC 2", "skull"),
        ] {
            assert_eq!(
                device(name).select(&profiles).map(|p| p.profile.as_str()),
                Some(target),
                "{name}"
            );
        }
        let mut d = device("Nothing Ear");
        d.uuids = profiles
            .iter()
            .find(|p| p.profile == "hey")
            .unwrap()
            .uuids
            .clone();
        assert_eq!(d.select(&profiles).unwrap().profile, "nothing");
        for name in [
            "Redmi Buds 4 Pro",
            "Redmi Buds4",
            "OnePlus Buds Pro 2",
            "CMF Buds Pro",
            "Wireless Controller",
            "Controller",
            "Buds Pro",
            "Pro",
            "Headphones",
            "AirPods Pro Max",
            "Galaxy Buds40",
            "Redmi Watch 3 Active G123",
            "StadiaTEST-xyzq",
            "Pixel Buds A-Series",
            "Amazfit Bip U",
            "EarFun Air Pro 4+",
            "ScanWatch 2",
            "Pixel Watch",
            "My Buds4 clone",
        ] {
            let mut d = device(name);
            d.uuids = profiles
                .iter()
                .flat_map(|p| p.uuids.iter().cloned())
                .collect();
            assert!(d.select(&profiles).is_none(), "{name}");
        }
    }

    #[test]
    fn rank_and_resolution() {
        let mut profiles = registry();
        let mut d = device("Pixel Buds Pro");
        d.resolved = Some(false);
        assert!(d.select(&profiles).is_none());
        d.resolved = Some(true);
        assert_eq!(d.select(&profiles).unwrap().profile, "pixel");
        d.uuids = vec!["d908aab5-7a90-4cbe-8641-86a553db0163".into()];
        assert_eq!(d.select(&profiles).unwrap().profile, "samsung");
        assert!(!d.legacy_buds());
        d.uuids = vec!["d908aab5-7a90-4cbe-8641-86a553db012a".into()];
        assert!(d.legacy_buds());
        d.uuids.clear();
        profiles[0].names.push(d.name.clone());
        assert!(d.select(&profiles).is_none());
        profiles.reverse();
        assert!(d.select(&profiles).is_none());
        d.uuids = vec!["25E97FF7-24CE-4C4C-8951-F764A708F7B5".into()];
        assert_eq!(d.select(&profiles).unwrap().profile, "pixel");
    }
}
