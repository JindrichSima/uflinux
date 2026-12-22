use serde::{Deserialize, Serialize};

pub const MICROWATTS_PER_WATT: u64 = 1_000_000;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Cpu,
    Gpu,
    Other,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Limit {
    pub id: String,
    pub kind: Kind,
    /// Hardware model or driver name, or a zero-based CPU package number.
    pub name: String,
    pub current_uw: u64,
    pub min_uw: u64,
    pub max_uw: u64,
    pub restore_uw: Option<u64>,
    pub factory_default: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Status {
    pub limits: Vec<Limit>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Request {
    Status {},
    Set { id: String, microwatts: u64 },
    Restore { id: String },
}
