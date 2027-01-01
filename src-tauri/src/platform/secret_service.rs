//! Linux Secret Service (`org.freedesktop.secrets`) credential protection.
//!
//! Security model:
//! - Generates a single random 256-bit master key and stores it in the user's
//!   desktop Secret Service keyring (GNOME Keyring, KWallet, oo7, etc.) under
//!   `application=com.aegispc.app`, `key=session-master-key`.
//! - All session tokens saved locally are encrypted with `ring::aead::AES_256_GCM`
//!   using a fresh 96-bit random nonce (`v2:keyring:<base64url(nonce || ct+tag)>`).
//! - Fails closed whenever no Secret Service provider is running (e.g. headless
//!   sessions or minimal WMs without a keyring). Never falls back to XOR or plaintext.

pub const KEYRING_PREFIX: &str = "v2:keyring:";
#[cfg(any(target_os = "linux", test))]
const NONCE_LEN: usize = 12;

#[cfg(any(target_os = "linux", test))]
pub fn seal_with_key(key_bytes: &[u8; 32], plain: &[u8]) -> Result<String, String> {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;
    use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
    use ring::rand::{SecureRandom, SystemRandom};

    let rng = SystemRandom::new();
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rng.fill(&mut nonce_bytes)
        .map_err(|_| "Failed to generate random nonce for credential encryption.".to_string())?;

    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes)
        .map_err(|_| "Failed to initialize AES-256-GCM key.".to_string())?;
    let key = LessSafeKey::new(unbound);

    let mut in_out = plain.to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce_bytes),
        Aad::from(KEYRING_PREFIX.as_bytes()),
        &mut in_out,
    )
    .map_err(|_| "Failed to encrypt credential payload.".to_string())?;

    let mut combined = Vec::with_capacity(NONCE_LEN + in_out.len());
    combined.extend_from_slice(&nonce_bytes);
    combined.extend_from_slice(&in_out);
    Ok(format!("{KEYRING_PREFIX}{}", URL_SAFE_NO_PAD.encode(combined)))
}

#[cfg(any(target_os = "linux", test))]
pub fn open_with_key(key_bytes: &[u8; 32], encoded: &str) -> Result<String, String> {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;
    use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};

    let body = encoded
        .strip_prefix(KEYRING_PREFIX)
        .ok_or_else(|| "Invalid keyring ciphertext prefix.".to_string())?;
    let combined = URL_SAFE_NO_PAD
        .decode(body)
        .map_err(|e| format!("Corrupted keyring ciphertext base64: {e}"))?;
    if combined.len() <= NONCE_LEN + 16 {
        return Err("Keyring ciphertext is truncated.".to_string());
    }

    let (nonce_slice, ct_slice) = combined.split_at(NONCE_LEN);
    let mut nonce_bytes = [0u8; NONCE_LEN];
    nonce_bytes.copy_from_slice(nonce_slice);

    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes)
        .map_err(|_| "Failed to initialize AES-256-GCM key.".to_string())?;
    let key = LessSafeKey::new(unbound);

    let mut buf = ct_slice.to_vec();
    let plain = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(KEYRING_PREFIX.as_bytes()),
            &mut buf,
        )
        .map_err(|_| "Failed to decrypt credential payload (wrong key or tampered data).".to_string())?;
    String::from_utf8(plain.to_vec())
        .map_err(|e| format!("Invalid UTF-8 in decrypted credential payload: {e}"))
}

#[cfg(target_os = "linux")]
mod linux_impl {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;
    use ring::rand::{SecureRandom, SystemRandom};
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;
    use zbus::blocking::Connection;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    const SECRET_BUS_NAME: &str = "org.freedesktop.secrets";
    const SECRET_SERVICE_PATH: &str = "/org/freedesktop/secrets";
    const SECRET_SERVICE_IFACE: &str = "org.freedesktop.Secret.Service";
    const SECRET_COLLECTION_IFACE: &str = "org.freedesktop.Secret.Collection";
    const SECRET_ITEM_IFACE: &str = "org.freedesktop.Secret.Item";
    const APP_ATTR: &str = "com.aegispc.app";
    const KEY_ATTR: &str = "session-master-key";
    const ITEM_LABEL: &str = "AegisPC Session Master Key";

    fn cached_key() -> &'static Mutex<Option<[u8; 32]>> {
        static CACHE: OnceLock<Mutex<Option<[u8; 32]>>> = OnceLock::new();
        CACHE.get_or_init(|| Mutex::new(None))
    }

    fn connect_session_bus() -> Result<Connection, String> {
        zbus::blocking::connection::Builder::session()
            .map_err(|e| format!("Session D-Bus unavailable: {e}"))?
            .method_timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| format!("Failed to connect to session D-Bus: {e}"))
    }

    pub fn is_available() -> bool {
        let Ok(conn) = connect_session_bus() else {
            return false;
        };
        let Ok(reply) = conn.call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &(SECRET_BUS_NAME,),
        ) else {
            return false;
        };
        reply.body().deserialize::<bool>().unwrap_or(false)
    }

    fn open_plain_session(conn: &Connection) -> Result<OwnedObjectPath, String> {
        let reply = conn
            .call_method(
                Some(SECRET_BUS_NAME),
                SECRET_SERVICE_PATH,
                Some(SECRET_SERVICE_IFACE),
                "OpenSession",
                &("plain", Value::from("")),
            )
            .map_err(|e| format!("Secret Service OpenSession failed: {e}"))?;
        let (_out, session_path): (OwnedValue, OwnedObjectPath) = reply
            .body()
            .deserialize()
            .map_err(|e| format!("Invalid OpenSession response: {e}"))?;
        Ok(session_path)
    }

    fn close_session_quiet(conn: &Connection, session_path: &OwnedObjectPath) {
        let _ = conn.call_method(
            Some(SECRET_BUS_NAME),
            session_path.as_str(),
            Some("org.freedesktop.Secret.Session"),
            "Close",
            &(),
        );
    }

    fn unlock_object_if_needed(conn: &Connection, path: &OwnedObjectPath) -> Result<(), String> {
        let reply = conn
            .call_method(
                Some(SECRET_BUS_NAME),
                SECRET_SERVICE_PATH,
                Some(SECRET_SERVICE_IFACE),
                "Unlock",
                &(vec![path.clone()],),
            )
            .map_err(|e| format!("Secret Service Unlock failed: {e}"))?;
        let (unlocked, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = reply
            .body()
            .deserialize()
            .map_err(|e| format!("Invalid Unlock response: {e}"))?;
        if unlocked.iter().any(|p| p.as_str() == path.as_str()) {
            return Ok(());
        }
        if prompt.as_str() != "/" {
            return Err("Desktop keyring is locked. Please unlock it and try again.".to_string());
        }
        Ok(())
    }

    fn lookup_existing_key(
        conn: &Connection,
        session_path: &OwnedObjectPath,
    ) -> Result<Option<[u8; 32]>, String> {
        let mut attrs = HashMap::new();
        attrs.insert("application", APP_ATTR);
        attrs.insert("key", KEY_ATTR);

        let reply = conn
            .call_method(
                Some(SECRET_BUS_NAME),
                SECRET_SERVICE_PATH,
                Some(SECRET_SERVICE_IFACE),
                "SearchItems",
                &(attrs,),
            )
            .map_err(|e| format!("Secret Service SearchItems failed: {e}"))?;
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = reply
            .body()
            .deserialize()
            .map_err(|e| format!("Invalid SearchItems response: {e}"))?;

        let item_path = if let Some(first) = unlocked.first() {
            first.clone()
        } else if let Some(first) = locked.first() {
            unlock_object_if_needed(conn, first)?;
            first.clone()
        } else {
            return Ok(None);
        };

        let sec_reply = conn
            .call_method(
                Some(SECRET_BUS_NAME),
                item_path.as_str(),
                Some(SECRET_ITEM_IFACE),
                "GetSecret",
                &(session_path.clone(),),
            )
            .map_err(|e| format!("Secret Service GetSecret failed: {e}"))?;
        let (_sess, _params, secret_bytes, _content_type): (
            OwnedObjectPath,
            Vec<u8>,
            Vec<u8>,
            String,
        ) = sec_reply
            .body()
            .deserialize()
            .map_err(|e| format!("Invalid GetSecret response: {e}"))?;

        let text = String::from_utf8(secret_bytes)
            .map_err(|_| "Stored keyring master key is not valid UTF-8.".to_string())?;
        let decoded = URL_SAFE_NO_PAD
            .decode(text.trim())
            .map_err(|e| format!("Stored keyring master key is corrupted: {e}"))?;
        if decoded.len() != 32 {
            return Err("Stored keyring master key has unexpected length.".to_string());
        }
        let mut key = [0u8; 32];
        key.copy_from_slice(&decoded);
        Ok(Some(key))
    }

    fn create_and_store_key(
        conn: &Connection,
        session_path: &OwnedObjectPath,
    ) -> Result<[u8; 32], String> {
        let col_reply = conn
            .call_method(
                Some(SECRET_BUS_NAME),
                SECRET_SERVICE_PATH,
                Some(SECRET_SERVICE_IFACE),
                "ReadAlias",
                &("default",),
            )
            .map_err(|e| format!("Secret Service ReadAlias(default) failed: {e}"))?;
        let col_path: OwnedObjectPath = col_reply
            .body()
            .deserialize()
            .map_err(|e| format!("Invalid ReadAlias response: {e}"))?;
        if col_path.as_str() == "/" {
            return Err("No default Secret Service keyring collection is available.".to_string());
        }
        unlock_object_if_needed(conn, &col_path)?;

        let rng = SystemRandom::new();
        let mut key = [0u8; 32];
        rng.fill(&mut key)
            .map_err(|_| "Failed to generate random keyring master key.".to_string())?;
        let encoded_key = URL_SAFE_NO_PAD.encode(key);

        let mut attrs: HashMap<&str, &str> = HashMap::new();
        attrs.insert("application", APP_ATTR);
        attrs.insert("key", KEY_ATTR);

        let mut props: HashMap<&str, Value<'_>> = HashMap::new();
        props.insert("org.freedesktop.Secret.Item.Label", Value::from(ITEM_LABEL));
        props.insert("org.freedesktop.Secret.Item.Attributes", Value::from(attrs));

        let secret_struct = (
            session_path.clone(),
            Vec::<u8>::new(),
            encoded_key.into_bytes(),
            "text/plain; charset=utf8",
        );

        let create_reply = conn
            .call_method(
                Some(SECRET_BUS_NAME),
                col_path.as_str(),
                Some(SECRET_COLLECTION_IFACE),
                "CreateItem",
                &(props, secret_struct, true),
            )
            .map_err(|e| format!("Secret Service CreateItem failed: {e}"))?;
        let (_item, prompt): (OwnedObjectPath, OwnedObjectPath) = create_reply
            .body()
            .deserialize()
            .map_err(|e| format!("Invalid CreateItem response: {e}"))?;
        if prompt.as_str() != "/" {
            return Err("Desktop keyring required interactive confirmation to save key.".to_string());
        }
        Ok(key)
    }

    pub fn get_or_create_master_key(create_if_missing: bool) -> Result<[u8; 32], String> {
        if let Ok(guard) = cached_key().lock() {
            if let Some(key) = *guard {
                return Ok(key);
            }
        }

        let conn = connect_session_bus()?;
        let session_path = open_plain_session(&conn)?;
        let result = match lookup_existing_key(&conn, &session_path) {
            Ok(Some(key)) => Ok(key),
            Ok(None) if create_if_missing => create_and_store_key(&conn, &session_path),
            Ok(None) => Err("No AegisPC session key found in desktop keyring.".to_string()),
            Err(e) => Err(e),
        };
        close_session_quiet(&conn, &session_path);

        if let Ok(key) = result {
            if let Ok(mut guard) = cached_key().lock() {
                *guard = Some(key);
            }
        }
        result
    }

    pub fn delete_master_key() {
        if let Ok(mut guard) = cached_key().lock() {
            *guard = None;
        }
        let Ok(conn) = connect_session_bus() else {
            return;
        };
        let mut attrs = HashMap::new();
        attrs.insert("application", APP_ATTR);
        attrs.insert("key", KEY_ATTR);
        let Ok(reply) = conn.call_method(
            Some(SECRET_BUS_NAME),
            SECRET_SERVICE_PATH,
            Some(SECRET_SERVICE_IFACE),
            "SearchItems",
            &(attrs,),
        ) else {
            return;
        };
        let Ok((unlocked, _locked)) = reply
            .body()
            .deserialize::<(Vec<OwnedObjectPath>, Vec<OwnedObjectPath>)>()
        else {
            return;
        };
        for item_path in unlocked {
            let _ = conn.call_method(
                Some(SECRET_BUS_NAME),
                item_path.as_str(),
                Some(SECRET_ITEM_IFACE),
                "Delete",
                &(),
            );
        }
    }
}

#[cfg(target_os = "linux")]
pub fn is_secret_service_available() -> bool {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    static CACHE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    const TTL: Duration = Duration::from_secs(8);

    if let Ok(guard) = CACHE.lock() {
        if let Some((probed_at, available)) = *guard {
            if probed_at.elapsed() < TTL {
                return available;
            }
        }
    }

    let available = crate::platform::dbus_blocking::run("secret-service-probe", linux_impl::is_available)
        .unwrap_or(false);
    if let Ok(mut guard) = CACHE.lock() {
        *guard = Some((Instant::now(), available));
    }
    available
}

#[cfg(not(target_os = "linux"))]
pub fn is_secret_service_available() -> bool {
    false
}

#[cfg(target_os = "linux")]
pub fn protect_secret_linux(plain: &str) -> Result<String, String> {
    let plain = plain.to_string();
    crate::platform::dbus_blocking::run("secret-service-seal", move || {
        let key = linux_impl::get_or_create_master_key(true)?;
        seal_with_key(&key, plain.as_bytes())
    })?
}

#[cfg(target_os = "linux")]
pub fn unprotect_secret_linux(encoded: &str) -> Result<String, String> {
    let encoded = encoded.to_string();
    crate::platform::dbus_blocking::run("secret-service-open", move || {
        let key = linux_impl::get_or_create_master_key(false)?;
        open_with_key(&key, encoded.as_str())
    })?
}

#[cfg(target_os = "linux")]
pub fn clear_keyring_master_key() {
    let _ = crate::platform::dbus_blocking::run("secret-service-clear", || {
        linux_impl::delete_master_key();
    });
}

#[cfg(not(target_os = "linux"))]
pub fn clear_keyring_master_key() {}

#[cfg(test)]
mod tests {
    use super::{open_with_key, seal_with_key, KEYRING_PREFIX};

    #[test]
    fn aes_gcm_envelope_round_trips_and_rejects_tampering() {
        let key = [0x42u8; 32];
        let wrong_key = [0x24u8; 32];
        let plain = "secret-oauth-token-12345";

        let sealed1 = seal_with_key(&key, plain.as_bytes()).expect("seal succeeds");
        let sealed2 = seal_with_key(&key, plain.as_bytes()).expect("seal succeeds");
        assert!(sealed1.starts_with(KEYRING_PREFIX));
        assert_ne!(sealed1, sealed2, "fresh nonce must produce distinct ciphertexts");
        assert!(!sealed1.contains(plain));

        assert_eq!(open_with_key(&key, &sealed1).unwrap(), plain);
        assert!(open_with_key(&wrong_key, &sealed1).is_err());

        // Flip a character near the end (auth tag / ciphertext)
        let mut tampered = sealed1.clone();
        let last = tampered.pop().unwrap();
        tampered.push(if last == 'A' { 'B' } else { 'A' });
        assert!(open_with_key(&key, &tampered).is_err());

        assert!(open_with_key(&key, "v2:keyring:short").is_err());
        assert!(open_with_key(&key, "v1:legacy-xor").is_err());
    }
}
