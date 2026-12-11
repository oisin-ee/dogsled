//! Local device credentials for the direct Tailscale entrance.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::io::Write as _;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use chrono::DateTime;
use qrcode::{QrCode, render::unicode::Dense1x2};
use rusqlite::params;
use sha2::{Digest as _, Sha256};
use subtle::ConstantTimeEq as _;

use crate::config::Web;
use crate::error::{Error, Result};
use crate::ledger::{Ledger, now_ms};
use crate::shell::{Shell, checked};
use crate::store;

pub(crate) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS paired_devices (
    id TEXT PRIMARY KEY,
    label TEXT NOT NULL,
    created_ms INTEGER NOT NULL CHECK (created_ms >= 0),
    verifier BLOB NOT NULL CHECK (length(verifier) = 32)
) STRICT;";

/// The Android emulator reaches its host's loopback address as 10.0.2.2.
const EMULATOR_HOST: Ipv4Addr = Ipv4Addr::new(10, 0, 2, 2);

/// The addresses at which paired apps reach the direct entrance, each with the device that
/// uses it. The entrance binds the first one; the others reach the same socket.
pub(crate) fn direct_addresses(
    shell: &dyn Shell,
    web: &Web,
) -> Result<Vec<(&'static str, SocketAddrV4)>> {
    let port = web
        .direct_port
        .ok_or_else(|| Error::Invalid("web.direct_port is unset".into()))?;
    if web.direct_loopback {
        return Ok(vec![
            (
                "iOS Simulator",
                SocketAddrV4::new(Ipv4Addr::LOCALHOST, port),
            ),
            ("Android emulator", SocketAddrV4::new(EMULATOR_HOST, port)),
        ]);
    }
    let args = ["ip".into(), "-4".into()];
    let out = shell
        .run_bounded("tailscale", &args, Duration::from_secs(5))
        .map_err(|error| {
            if matches!(&error, Error::Io(io) if io.kind() == std::io::ErrorKind::NotFound) {
                Error::Invalid("tailscale CLI not found".into())
            } else {
                error
            }
        })?;
    let out = checked("tailscale", &args, out)?;
    Ok(vec![(
        "Phone",
        SocketAddrV4::new(tailnet_address(&out.stdout)?, port),
    )])
}

fn tailnet_address(output: &str) -> Result<Ipv4Addr> {
    let first = output.lines().next().unwrap_or_default().trim();
    if first.is_empty() {
        return Err(Error::Invalid("tailscale returned no IPv4 address".into()));
    }
    let ip: Ipv4Addr = first
        .parse()
        .map_err(|_| Error::Invalid("tailscale returned an invalid IPv4 address".into()))?;
    if !matches!(ip.octets(), [100, 64..=127, _, _]) {
        return Err(Error::Invalid(format!(
            "tailscale address {ip} is outside 100.64.0.0/10"
        )));
    }
    Ok(ip)
}

fn random_hex<const N: usize>() -> Result<String> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes)
        .map_err(|error| Error::Invalid(format!("device randomness: {error}")))?;
    let mut hex = String::with_capacity(2 * N);
    for byte in bytes {
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

/// The return value is the only copy given to the caller. Only its digest enters SQLite.
pub(crate) fn mint(ledger: &Ledger, label: &str) -> Result<String> {
    if label.is_empty() || label.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "device label must be nonempty and contain no control characters".into(),
        ));
    }
    let id = random_hex::<8>()?;
    let token = random_hex::<32>()?;
    let verifier = Sha256::digest(token.as_bytes());
    store::write(ledger, |tx| {
        tx.execute(
            "INSERT INTO paired_devices (id,label,created_ms,verifier) VALUES (?1,?2,?3,?4)",
            params![
                id,
                label,
                crate::rows::integer(now_ms())?,
                verifier.as_slice()
            ],
        )?;
        Ok(())
    })?;
    Ok(token)
}

#[derive(Debug)]
struct Device {
    id: String,
    label: String,
    created_ms: i64,
}

fn list(ledger: &Ledger) -> Result<Vec<Device>> {
    store::read(ledger, |tx| {
        let mut stmt =
            tx.prepare("SELECT id, label, created_ms FROM paired_devices ORDER BY created_ms, id")?;
        let rows = stmt.query_map([], |row| {
            Ok(Device {
                id: row.get(0)?,
                label: row.get(1)?,
                created_ms: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}

pub(crate) fn created_ms(ledger: &Ledger, id: &str) -> Result<Option<i64>> {
    use rusqlite::OptionalExtension;
    store::read(ledger, |tx| {
        Ok(tx
            .query_row(
                "SELECT created_ms FROM paired_devices WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?)
    })
}

pub(crate) fn revoke(ledger: &Ledger, id: &str) -> Result<bool> {
    store::write(ledger, |tx| {
        Ok(tx.execute("DELETE FROM paired_devices WHERE id = ?1", [id])? != 0)
    })
}

/// Return the paired device's public ID, or `None` for an unknown credential.
///
/// # Errors
/// Returns the store error if the registry cannot be read in full.
pub(crate) fn verify(ledger: &Ledger, token: &str) -> Result<Option<String>> {
    let candidate: [u8; 32] = Sha256::digest(token.as_bytes()).into();
    store::read(ledger, |tx| {
        let mut stmt = tx.prepare("SELECT id, verifier FROM paired_devices")?;
        let mut rows = stmt.query([])?;
        let mut found = None;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let verifier: [u8; 32] = row.get(1)?;
            if bool::from(candidate.ct_eq(&verifier)) {
                found = Some(id);
            }
        }
        Ok(found)
    })
}

/// Read the IDs of all devices that remain paired, for checking open sockets.
///
/// # Errors
/// Returns the store error if the set cannot be read in full.
pub(crate) fn valid_ids(ledger: &Ledger) -> Result<HashSet<String>> {
    store::read(ledger, |tx| {
        let mut stmt = tx.prepare("SELECT id FROM paired_devices")?;
        Ok(stmt
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    })
}

pub(crate) fn command(
    shell: &dyn Shell,
    ledger: &Ledger,
    web: &Web,
    name: &str,
    list_only: bool,
    revoke_id: Option<&str>,
) -> Result<()> {
    let mut out = std::io::stdout().lock();
    if list_only {
        for device in list(ledger)? {
            let date = DateTime::from_timestamp_millis(device.created_ms)
                .ok_or_else(|| Error::Invalid("invalid device creation date".into()))?;
            writeln!(out, "{}\t{}\t{date}", device.id, device.label)?;
        }
    } else if let Some(id) = revoke_id {
        if revoke(ledger, id)? {
            writeln!(out, "Revoked device {id}.")?;
        } else {
            writeln!(out, "No device has that ID.")?;
        }
    } else {
        let addresses = direct_addresses(shell, web)?;
        let token = mint(ledger, name)?;
        for (device, address) in &addresses {
            if addresses.len() > 1 {
                writeln!(out, "{device}:")?;
            }
            let link = format!("http://{address}/#pair={token}");
            let code = QrCode::new(link.as_bytes())
                .map_err(|error| Error::Invalid(format!("pairing QR code: {error}")))?;
            writeln!(out, "{link}")?;
            for line in code.render::<Dense1x2>().build().lines() {
                // Black ink on white paper, including the quiet zone on either terminal theme.
                writeln!(out, "\x1b[30;107m{line}\x1b[0m")?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revocation_removes_only_one_device() -> Result<()> {
        let ledger = Ledger::temporary();
        let phone = mint(&ledger, "phone")?;
        let tablet = mint(&ledger, "tablet")?;
        let phone_id = verify(&ledger, &phone)?.unwrap();
        let tablet_id = verify(&ledger, &tablet)?.unwrap();
        assert_ne!(phone_id, tablet_id);
        assert!(revoke(&ledger, &phone_id)?);
        assert_eq!(verify(&ledger, &phone)?, None);
        assert_eq!(verify(&ledger, &tablet)?.as_ref(), Some(&tablet_id));
        assert_eq!(valid_ids(&ledger)?, HashSet::from([tablet_id.clone()]));
        let devices = list(&ledger)?;
        assert_eq!(devices.len(), 1);
        let Device {
            id,
            label,
            created_ms,
        } = &devices[0];
        assert_eq!((id, label.as_str()), (&tablet_id, "tablet"));
        assert!(*created_ms > 0);
        Ok(())
    }

    #[test]
    fn origin_requires_a_tailnet_address_on_the_first_line() {
        assert_eq!(
            tailnet_address("100.127.1.2\n127.0.0.1\n").unwrap(),
            Ipv4Addr::new(100, 127, 1, 2)
        );
        assert!(tailnet_address("127.0.0.1").is_err());
        assert!(tailnet_address("").is_err());
    }
}
