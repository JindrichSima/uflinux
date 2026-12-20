//! Public local account metadata and the system service's non-secret requests.
use crate::{Result, mark};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct User {
    pub uid: u32,
    pub login: String,
    pub name: String,
    pub admin: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    Create {
        login: String,
        name: String,
        admin: bool,
    },
    Edit {
        user: User,
        name: String,
        admin: bool,
    },
    Password {
        user: User,
    },
    Remove {
        user: User,
        delete_files: bool,
    },
}

pub fn local() -> Result<Vec<User>> {
    let read = |file| {
        std::fs::read_to_string(file).map_err(|_| mark("Could not read local accounts.").to_owned())
    };
    Ok(accounts(&read("/etc/passwd")?, &read("/etc/group")?, None))
}

/// The lock screen always identifies the owner even for nonstandard session UIDs.
pub fn accounts(passwd: &str, groups: &str, owner: Option<u32>) -> Vec<User> {
    let wheel = groups.lines().find_map(|line| {
        let mut fields = line.split(':');
        if fields.next()? != "wheel" {
            return None;
        }
        Some((fields.nth(1)?, fields.next()?))
    });
    let mut list: Vec<_> = passwd
        .lines()
        .filter_map(|line| {
            let [login, _, uid, gid, info, _, shell] =
                *line.split(':').collect::<Vec<_>>().as_slice()
            else {
                return None;
            };
            let uid = uid.parse::<u32>().ok()?;
            if let Some(owner) = owner {
                if uid != owner {
                    return None;
                }
            } else if !(1000..60000).contains(&uid)
                || shell.ends_with("/nologin")
                || shell.ends_with("/false")
            {
                return None;
            }
            let name = info
                .split(',')
                .next()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(login);
            let admin = wheel
                .is_some_and(|(id, members)| id == gid || members.split(',').any(|u| u == login));
            Some(User {
                uid,
                login: login.into(),
                name: name.into(),
                admin,
            })
        })
        .collect();
    list.sort_by_key(|u| u.name.to_lowercase());
    list
}

pub fn suggested_user(name: &str) -> String {
    name.to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .skip_while(|c| !c.is_ascii_lowercase())
        .take(31)
        .collect()
}

pub fn valid_login(login: &str) -> bool {
    let bytes = login.as_bytes();
    (1..=31).contains(&bytes.len())
        && (bytes[0].is_ascii_lowercase() || bytes[0] == b'_')
        && bytes
            .iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-'))
        && !matches!(login, "root" | "live" | "greetd")
}
pub fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.chars().count() <= 128
        && !name.contains([':', ','])
        && !name.chars().any(char::is_control)
}
pub fn valid_password(password: &str) -> bool {
    (8..=1024).contains(&password.chars().count()) && !password.contains([':', '\n', '\r', '\0'])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interactive_users_and_wheel() {
        let records = "root:x:0:0::/:/bin/sh\nann:x:1000:10:Anna,,,:/home/ann:/bin/ash\nbob:x:1001:100::/home/bob:/bin/ash\nbo:x:1002:100::/home/bo:/bin/ash\nsvc:x:1003:100::/:/sbin/nologin";
        let names = accounts(records, "wheel:x:10:bob", None);
        assert_eq!(names.len(), 3);
        assert_eq!(names[0].name, "Anna");
        assert!(names[0].admin && !names[1].admin && names[2].admin);
        assert_eq!(accounts(records, "", Some(1003))[0].login, "svc");
    }
    #[test]
    fn validate_fields() {
        assert_eq!(suggested_user("123 Alex Novak"), "alexnovak");
        for login in [
            "", "-x", "root", "live", "greetd", "foo/bar", "a:b", "new user",
        ] {
            assert!(!valid_login(login));
        }
        assert!(valid_login("alex-1"));
        assert!(valid_name("Jiří Novák"));
        assert!(!valid_name("  ") && !valid_name("A,B"));
        assert!(!valid_password("1234567") && !valid_password("Password\nx"));
        assert!(valid_password("osm znaků"));
        assert!(serde_json::from_str::<Change>(r#"{"action":"create","login":"bob","admin":false,"name":"Bob","password":"ignored"}"#).is_err());
    }
}
