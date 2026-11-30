//! Paired devices.

use nv_core::{Device, Timestamp};

use crate::util::{not_found, to_json};
use crate::{Durability, Result, Store};

impl Store {
    /// Paired devices, revoked last, newest pairing first.
    pub fn devices(&self) -> Result<Vec<Device>> {
        self.docs(
            "SELECT json FROM devices ORDER BY revoked, json_extract(json, '$.pairedAt') DESC, id",
            [],
        )
    }

    pub fn device(&self, id: &str) -> Result<Option<Device>> {
        self.doc("SELECT json FROM devices WHERE id = ?1", [id])
    }

    pub fn upsert_device(&self, device: &Device) -> Result<()> {
        self.exec(
            "INSERT INTO devices (id, public_key, revoked, json) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (id) DO UPDATE SET public_key = excluded.public_key,
                 revoked = excluded.revoked, json = excluded.json",
            (
                &device.id,
                &device.public_key,
                device.revoked,
                to_json(device)?,
            ),
        )?;
        Ok(())
    }

    /// The device holding this public key (authentication looks devices up by key).
    pub fn device_by_key(&self, public_key: &str) -> Result<Option<Device>> {
        self.doc(
            "SELECT json FROM devices WHERE public_key = ?1",
            [public_key],
        )
    }

    /// Revoke; returns the device. The host closes its sockets at once. `NotFound` when absent;
    /// revoking twice is a no-op. Revocation is committed with `synchronous = FULL`.
    pub fn revoke_device(&self, id: &str) -> Result<Device> {
        self.atomic(Durability::Full, |s| {
            let mut d = s.device(id)?.ok_or_else(|| not_found("device", id))?;
            if !d.revoked {
                d.revoked = true;
                s.upsert_device(&d)?;
            }
            Ok(d)
        })
    }

    /// Update `last_seen`. `NotFound` when absent.
    pub fn touch_device(&self, id: &str, at: Timestamp) -> Result<()> {
        self.atomic(Durability::Normal, |s| {
            let mut d = s.device(id)?.ok_or_else(|| not_found("device", id))?;
            d.last_seen = Some(at);
            s.upsert_device(&d)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StoreError;
    use nv_core::DeviceKind;

    #[test]
    fn revoke_and_touch() {
        let s = Store::open_in_memory().unwrap();
        let d = Device {
            id: "dev-1".into(),
            name: "Test phone".into(),
            kind: DeviceKind::Iphone,
            public_key: "a2V5".into(),
            paired_at: Timestamp::from_unix(100),
            last_seen: None,
            revoked: false,
        };
        s.upsert_device(&d).unwrap();
        s.touch_device("dev-1", Timestamp::from_unix(200)).unwrap();
        assert_eq!(
            s.device("dev-1").unwrap().unwrap().last_seen,
            Some(Timestamp::from_unix(200))
        );
        assert_eq!(s.device_by_key("a2V5").unwrap().unwrap().id, "dev-1");
        let r = s.revoke_device("dev-1").unwrap();
        assert!(r.revoked);
        assert_eq!(r.last_seen, Some(Timestamp::from_unix(200)));
        assert!(s.device("dev-1").unwrap().unwrap().revoked);
        assert!(s.revoke_device("dev-1").unwrap().revoked);
        assert!(matches!(
            s.revoke_device("zz"),
            Err(StoreError::NotFound { kind: "device", .. })
        ));
        assert!(matches!(
            s.touch_device("zz", Timestamp::from_unix(1)),
            Err(StoreError::NotFound { .. })
        ));
    }
}
