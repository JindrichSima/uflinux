//! Shared by first boot and the local and Moonlight greeters.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{self, Error, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

pub const BACKGROUND: &str = "/etc/uflinux/sign-in.png";
pub const MAX_BACKGROUND_BYTES: usize = 32 * 1024 * 1024;

pub fn valid_picture(data: &[u8]) -> bool {
    use crate::image::{ImageDimensions, dimensions_from_header};
    data.len() <= MAX_BACKGROUND_BYTES
        && matches!(
            dimensions_from_header(data),
            Some(ImageDimensions::Pixels { width, height })
                if width > 0 && height > 0 && u64::from(width) * u64::from(height) <= 16_777_216
        )
}

pub const POLICY: &str = "/etc/uflinux/lockscreen.json";

#[derive(Serialize, Deserialize)]
pub struct Policy {
    pub hide_accounts: bool,
}

impl Policy {
    pub fn load() -> Self {
        Self::from_file(std::fs::read(POLICY))
    }

    fn from_file(file: io::Result<Vec<u8>>) -> Self {
        match file {
            Ok(data) => serde_json::from_slice(&data).unwrap_or(Self {
                hide_accounts: true,
            }),
            Err(e) => Self {
                hide_accounts: e.kind() != io::ErrorKind::NotFound,
            },
        }
    }
}

pub struct Client(UnixStream);

impl Client {
    pub fn connect() -> io::Result<Self> {
        let socket = UnixStream::connect(
            std::env::var_os("GREETD_SOCK").ok_or_else(|| Error::other("greetd"))?,
        )?;
        socket.set_read_timeout(Some(Duration::from_secs(30)))?;
        socket.set_write_timeout(Some(Duration::from_secs(10)))?;
        Ok(Self(socket))
    }

    fn exchange(&mut self, request: Value) -> io::Result<Value> {
        let data = serde_json::to_vec(&request)?;
        self.0.write_all(&(data.len() as u32).to_ne_bytes())?;
        self.0.write_all(&data)?;
        let mut size = [0; 4];
        self.0.read_exact(&mut size)?;
        let length = u32::from_ne_bytes(size) as usize;
        if length > 65536 {
            return Err(Error::other("Invalid greeter frame"));
        }
        let mut bytes = vec![0; length];
        self.0.read_exact(&mut bytes)?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    /// Keep the connection across retries. The remote broker accepts a single socket.
    pub fn login(
        &mut self,
        user: &str,
        password: &str,
        mut prompt: impl FnMut(&str, bool) -> Option<String>,
    ) -> io::Result<()> {
        let mut reply = self.exchange(json!({"type":"create_session","username":user}))?;
        let mut first = Some(password);
        for _ in 0..32 {
            match reply["type"].as_str() {
                Some("success") => {
                    let result = self.exchange(json!({"type":"start_session",
                        "cmd":["/usr/bin/uflinux-session"],"env":["XDG_SESSION_TYPE=wayland"]}))?;
                    if result["type"] == "success" {
                        return Ok(());
                    }
                    break;
                }
                Some("auth_message") => {
                    let answer = match reply["auth_message_type"].as_str() {
                        Some("info" | "error") => None,
                        Some(kind @ ("secret" | "visible")) => {
                            let secret = kind == "secret";
                            let text = reply["auth_message"].as_str().unwrap_or_default();
                            let provided = if secret {
                                first.take().map(str::to_owned)
                            } else {
                                None
                            };
                            let Some(value) = provided.or_else(|| prompt(text, secret)) else {
                                break;
                            };
                            Some(value)
                        }
                        _ => break,
                    };
                    reply = self
                        .exchange(json!({"type":"post_auth_message_response","response":answer}))?;
                }
                _ => break,
            }
        }
        self.exchange(json!({"type":"cancel_session"}))?;
        Err(Error::from(io::ErrorKind::PermissionDenied))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_missing_policy_or_explicit_false_shows_accounts() {
        let missing = Err(io::Error::from(io::ErrorKind::NotFound));
        assert!(!Policy::from_file(missing).hide_accounts);
        assert!(!Policy::from_file(Ok(br#"{"hide_accounts":false}"#.to_vec())).hide_accounts);
        assert!(Policy::from_file(Ok(br#"{"hide_accounts":true}"#.to_vec())).hide_accounts);
        assert!(Policy::from_file(Ok(b"{}".to_vec())).hide_accounts);
        assert!(
            Policy::from_file(Err(io::Error::from(io::ErrorKind::PermissionDenied))).hide_accounts
        );
    }

    #[test]
    fn background_limits() {
        let mut header = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
        header.extend(4096u32.to_be_bytes());
        header.extend(4096u32.to_be_bytes());
        assert!(valid_picture(&header));
        header[23] = 1;
        assert!(!valid_picture(&header));
        assert!(!valid_picture(b"bad header"));
    }

    #[test]
    fn cancel_then_retry_on_same_socket() {
        let (one, mut peer) = UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            let mut answer = |kind, reply: Value| {
                let mut n = [0; 4];
                peer.read_exact(&mut n).unwrap();
                let mut data = vec![0; u32::from_ne_bytes(n) as usize];
                peer.read_exact(&mut data).unwrap();
                let req: Value = serde_json::from_slice(&data).unwrap();
                assert_eq!(req["type"], kind);
                let body = reply.to_string();
                peer.write_all(&(body.len() as u32).to_ne_bytes()).unwrap();
                peer.write_all(body.as_bytes()).unwrap();
                req
            };
            let ok = json!({"type":"success"});
            let secret = json!({"type":"auth_message","auth_message_type":"secret"});
            answer("create_session", secret.clone());
            answer("post_auth_message_response", json!({"type":"error"}));
            answer("cancel_session", ok.clone());
            answer(
                "create_session",
                json!({"type":"auth_message","auth_message_type":"info"}),
            );
            assert!(answer("post_auth_message_response", secret.clone())["response"].is_null());
            assert_eq!(
                answer("post_auth_message_response", secret)["response"],
                "second"
            );
            assert_eq!(
                answer("post_auth_message_response", ok.clone())["response"],
                "otp"
            );
            assert_eq!(
                answer("start_session", ok)["cmd"],
                json!(["/usr/bin/uflinux-session"])
            );
        });
        let mut client = Client(one);
        assert!(client.login("alice", "first", |_, _| None).is_err());
        client
            .login("alice", "second", |_, _| Some("otp".into()))
            .unwrap();
        server.join().unwrap();
    }
}
