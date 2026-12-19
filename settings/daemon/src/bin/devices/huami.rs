//! Legacy Huami challenge/response. Only use an existing key supplied by the
//! owner, never enroll a new key or overwrite a bond.
use super::gatt::Gatt;
use super::*;
use settings_core::bus::Properties;
use std::{
    ffi::c_void,
    io::Write,
    process::{Command, Stdio},
    ptr,
    time::Duration,
};
const AUTH: &str = "00000009-0000-3512-2118-0009af100700";
pub(super) const STEPS: &str = "00000007-0000-3512-2118-0009af100700";

// OpenSSL 3 is part of the Alpine base system. One AES block, no padding.
#[link(name = "libcrypto.so.3", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn EVP_aes_128_ecb() -> *const c_void;
    fn EVP_CIPHER_CTX_new() -> *mut c_void;
    fn EVP_CIPHER_CTX_free(ctx: *mut c_void);
    fn EVP_EncryptInit_ex(
        ctx: *mut c_void,
        alg: *const c_void,
        engine: *mut c_void,
        key: *const u8,
        iv: *const u8,
    ) -> i32;
    fn EVP_EncryptUpdate(
        ctx: *mut c_void,
        out: *mut u8,
        len: *mut i32,
        input: *const u8,
        n: i32,
    ) -> i32;
}
fn encrypt(key: &[u8; 16], block: &[u8; 16]) -> Result<[u8; 16]> {
    let mut out = [0u8; 32];
    let mut size = 0;
    // EVP_EncryptUpdate takes at most input length + one block of output.
    let ok = unsafe {
        let ctx = EVP_CIPHER_CTX_new();
        if ctx.is_null() {
            return Err(crate::mark("Cipher allocation failed").into());
        }
        let ok = EVP_EncryptInit_ex(
            ctx,
            EVP_aes_128_ecb(),
            ptr::null_mut(),
            key.as_ptr(),
            ptr::null(),
        ) == 1
            && EVP_EncryptUpdate(ctx, out.as_mut_ptr(), &mut size, block.as_ptr(), 16) == 1;
        EVP_CIPHER_CTX_free(ctx);
        ok
    };
    if !ok || size != 16 {
        return Err(crate::mark("Cipher error").into());
    }
    Ok(out[..16].try_into()?)
}
fn parse(s: &str) -> Result<[u8; 16]> {
    if s.len() != 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(crate::mark("Expected a 16-byte watch key").into());
    }
    let mut bytes = [0; 16];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)?
    }
    Ok(bytes)
}
fn keyring(op: &str, r: &Request) -> Command {
    let mut cmd = Command::new("/usr/bin/secret-tool");
    cmd.arg(op);
    if op == "store" {
        cmd.arg("--label=UFLinux watch key");
    }
    cmd.args([
        "application",
        "org.uflinux.Settings",
        "bluetooth",
        r.address.as_str(),
        "protocol",
        "huami",
    ])
    .stderr(Stdio::null());
    cmd
}
fn authenticate(g: &Gatt, r: &Request) -> Result<()> {
    let key = if r.value.is_empty() {
        let reply = keyring("lookup", r).output()?;
        if !reply.status.success() {
            return Err(crate::mark("No saved watch key").into());
        }
        parse(std::str::from_utf8(&reply.stdout)?.trim())?
    } else {
        parse(&r.value)?
    };
    let path = &g
        .chars
        .get(AUTH)
        .ok_or(crate::mark("Missing authentication endpoint"))?
        .0;
    let (sender, receiver) = async_channel::bounded(4);
    let _sub = g.bus.subscribe_to_signal(
        Some("org.bluez"),
        Some("org.freedesktop.DBus.Properties"),
        Some("PropertiesChanged"),
        Some(path),
        Some("org.bluez.GattCharacteristic1"),
        gio::DBusSignalFlags::NONE,
        move |s| {
            if let Some((_, props, _)) = s.parameters.get::<(String, Properties, Vec<String>)>()
                && let Some(bytes) = props.get("Value").and_then(|v| v.get::<Vec<u8>>())
            {
                let _ = sender.try_send(bytes);
            }
        },
    );
    let wait = || -> Result<Vec<u8>> {
        Ok(
            glib::MainContext::default().block_on(glib::future_with_timeout(
                Duration::from_millis(1800),
                receiver.recv(),
            ))??,
        )
    };
    let name = r.name.to_ascii_lowercase();
    let modern = !["amazfit bip", "amazfit cor", "mi band 3"]
        .iter()
        .any(|m| name.starts_with(m));
    let flag = if modern || name.starts_with("mi band 3") {
        0
    } else {
        8
    };
    g.call(AUTH, "StartNotify", None)?;
    let query = if modern {
        vec![0x82, 0, 2, 1, 0]
    } else {
        vec![2, flag]
    };
    g.write(AUTH, &query)?;
    let challenge = wait()?;
    if !matches!(challenge.as_slice(), [16, 2 | 0x82, 1, ..]) || challenge.len() != 19 {
        return Err(crate::mark("Invalid watch challenge").into());
    }
    let mut response = vec![if modern { 0x83 } else { 3 }, flag];
    response.extend(encrypt(&key, challenge[3..].try_into()?)?);
    g.write(AUTH, &response)?;
    if !matches!(wait()?.as_slice(), [16, 3 | 0x83, 1, ..]) {
        return Err(crate::mark("Watch rejected key").into());
    }
    Ok(())
}
pub(super) fn controls(g: &Gatt, r: &Request, out: &mut Vec<Control>) -> Result<()> {
    if r.op == "unlock" {
        authenticate(g, r)?;
        if r.remember && !r.value.is_empty() {
            let stored = (|| -> Result<bool> {
                let mut child = keyring("store", r)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .spawn()?;
                child
                    .stdin
                    .take()
                    .ok_or(crate::mark("No input pipe"))?
                    .write_all(r.value.as_bytes())?;
                Ok(child.wait()?.success())
            })()
            .unwrap_or(false);
            if !stored {
                out.push(info(
                    "storage",
                    "Watch key",
                    crate::mark("Keyring unavailable · connected session only"),
                ))
            }
        }
    }
    if g.has(STEPS, "read") {
        out.push(info("activity", "Steps today", "Available"));
    }
    if g.writable(AUTH) && r.op != "unlock" {
        out.push(info("auth", "Watch key", "Unlock"));
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn block() {
        assert_eq!(
            encrypt(
                &parse("000102030405060708090a0b0c0d0e0f").unwrap(),
                &parse("00112233445566778899aabbccddeeff").unwrap()
            )
            .unwrap(),
            parse("69c4e0d86a7b0430d8cdb78070b4c55a").unwrap()
        );
        assert!(parse("xx").is_err());
    }
}
