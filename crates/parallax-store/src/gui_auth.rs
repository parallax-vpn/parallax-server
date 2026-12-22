//! Local admin authentication, session storage, and per-peer GUI metadata for
//! the built-in web GUI (docs/adr/0019-web-gui.md).
//!
//! Passwords are stored as Argon2id PHC strings in `gui_users`. Session
//! cookies hold 32 random bytes (hex-encoded); only their SHA-256 digest is
//! kept in `gui_sessions`, which backup snapshots skip and restores clear.
//! Each session also carries an opaque random `id` for API listing/revocation
//! so token digests are never exposed to clients.

use std::path::PathBuf;

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2};
use parallax_core::secret::Secret;
use rand::Rng;
use sha2::{Digest, Sha256};

use crate::{Error, Result, Store, BUSY_TIMEOUT};

/// The single local admin username used in M3.
pub const ADMIN_USER: &str = "admin";
/// Minimum accepted password length (in Unicode scalar values).
pub const MIN_PASSWORD_LEN: usize = 8;
/// Maximum accepted length for newly set passwords.
pub const MAX_PASSWORD_LEN: usize = 1024;
/// Upper bound enforced during verification so legacy passwords longer than
/// `MAX_PASSWORD_LEN` can still sign in and rotate while preventing oversized
/// Argon2 inputs.
pub const MAX_VERIFY_PASSWORD_LEN: usize = 8192;
/// Default session lifetime (7 days, in seconds).
pub const SESSION_TTL_SECS: i64 = 7 * 24 * 60 * 60;

/// One signed-in admin browser returned by [`GuiAuthStore::list_sessions_for`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    /// Opaque random identifier for revoking this session (never the token or its digest).
    pub id: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub device: Option<String>,
    pub current: bool,
}

/// Parameters for [`GuiAuthStore::change_admin_password`].
#[derive(Debug, Clone, Copy)]
pub struct PasswordChange<'a> {
    pub user_id: i64,
    pub expected_gen: i64,
    pub password_hash: &'a str,
    pub current_token: &'a str,
    pub sign_out_others: bool,
    pub device: Option<&'a str>,
    pub now_secs: i64,
    pub ttl_secs: i64,
}

/// Result of [`GuiAuthStore::change_admin_password`].
#[derive(Debug)]
pub enum PasswordChangeOutcome {
    /// Password updated and a fresh session minted for the initiating browser.
    Changed(Secret),
    /// Credentials changed elsewhere while verification was in flight.
    StaleGeneration,
    /// The initiating browser's session expired or was revoked before commit.
    SessionInvalid,
}

/// Result of [`GuiAuthStore::delete_session_by_id_as`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionRevokeOutcome {
    /// Target session was removed.
    Removed,
    /// No session matched `target_id`.
    NotFound,
    /// `target_id` refers to the caller's own session (use logout instead).
    IsCurrent,
    /// The caller's session is no longer valid or unexpired.
    CallerInvalid,
}

/// Handle to the GUI auth, session, and presentation tables of an open database.
///
/// Cheap to clone and safe to use from the GUI's async handlers without
/// routing auth reads and writes through the daemon's apply engine.
#[derive(Clone)]
pub struct GuiAuthStore {
    path: PathBuf,
    db: turso::Database,
}

impl std::fmt::Debug for GuiAuthStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GuiAuthStore")
            .field("path", &self.path)
            .finish()
    }
}

impl Store {
    /// A handle for reading and updating GUI admin credentials and sessions on
    /// this open database.
    pub fn gui_auth(&self) -> GuiAuthStore {
        GuiAuthStore {
            path: self.path.clone(),
            db: self.db.clone(),
        }
    }
}

/// Validate that a candidate password respects the length bounds before
/// spending CPU on Argon2.
pub fn validate_password_length(password: &Secret) -> Result<()> {
    let len = password.expose().chars().count();
    if len < MIN_PASSWORD_LEN {
        return Err(Error::Invalid(format!(
            "GUI admin password must be at least {MIN_PASSWORD_LEN} characters"
        )));
    }
    if len > MAX_PASSWORD_LEN {
        return Err(Error::Invalid(format!(
            "GUI admin password must be at most {MAX_PASSWORD_LEN} characters"
        )));
    }
    Ok(())
}

/// Hash `password` with Argon2id and a fresh 16-byte random salt.
///
/// CPU-intensive by design; call from `spawn_blocking` inside async servers.
pub fn hash_password(password: &Secret) -> Result<String> {
    validate_password_length(password)?;
    let raw = password.expose();
    let mut salt_bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut salt_bytes);
    let salt = SaltString::encode_b64(&salt_bytes)
        .map_err(|e| Error::Invalid(format!("encoding password salt: {e}")))?;
    Argon2::default()
        .hash_password(raw.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| Error::Invalid(format!("hashing GUI password: {e}")))
}

/// Validate that `phc` is a well-formed Argon2id PHC string.
pub fn validate_password_hash(phc: &str) -> Result<()> {
    let parsed = PasswordHash::new(phc)
        .map_err(|e| Error::Invalid(format!("malformed GUI password hash: {e}")))?;
    if parsed.algorithm != Algorithm::Argon2id.ident() {
        return Err(Error::Invalid(format!(
            "GUI password hash must use argon2id, got '{}'",
            parsed.algorithm
        )));
    }
    Ok(())
}

/// Verify `password` against an Argon2id PHC string in constant time.
pub fn verify_password(password: &Secret, phc: &str) -> bool {
    if password.expose().chars().count() > MAX_VERIFY_PASSWORD_LEN {
        return false;
    }
    let Ok(parsed) = PasswordHash::new(phc) else {
        return false;
    };
    if parsed.algorithm != Algorithm::Argon2id.ident() {
        return false;
    }
    Argon2::default()
        .verify_password(password.expose().as_bytes(), &parsed)
        .is_ok()
}

fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    hex_encode(&digest)
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn new_session_token() -> Secret {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    Secret::new(hex_encode(&bytes))
}

fn new_session_id() -> String {
    let mut bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    hex_encode(&bytes)
}

impl GuiAuthStore {
    async fn connect(&self) -> Result<turso::Connection> {
        let conn = self.db.connect()?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        conn.execute("PRAGMA foreign_keys = ON", ()).await?;
        Ok(conn)
    }

    /// True once at least one admin user exists.
    pub async fn has_admin(&self) -> Result<bool> {
        let conn = self.connect().await?;
        let mut rows = conn.query("SELECT COUNT(*) FROM gui_users", ()).await?;
        let count = match rows.next().await? {
            Some(row) => row.get::<i64>(0)?,
            None => 0,
        };
        Ok(count > 0)
    }

    /// Create the initial admin account if none exists yet. Returns
    /// `Some((user_id, password_gen))` if created, or `None` if an admin
    /// already existed (nothing changed).
    pub async fn setup_admin_if_empty(
        &self,
        password_hash: &str,
        now_secs: i64,
    ) -> Result<Option<(i64, i64)>> {
        validate_password_hash(password_hash)?;
        let conn = self.connect().await?;
        conn.execute("BEGIN IMMEDIATE", ()).await?;
        let res = async {
            let mut rows = conn.query("SELECT COUNT(*) FROM gui_users", ()).await?;
            let count = match rows.next().await? {
                Some(row) => row.get::<i64>(0)?,
                None => 0,
            };
            drop(rows);
            if count > 0 {
                return Ok(None);
            }
            conn.execute(
                "INSERT INTO gui_users (username, password_hash, password_gen, created_at, updated_at)
                 VALUES (?1, ?2, 1, ?3, ?3)",
                (ADMIN_USER, password_hash, now_secs),
            )
            .await?;
            let mut rows = conn
                .query(
                    "SELECT id, password_gen FROM gui_users WHERE username = ?1",
                    (ADMIN_USER,),
                )
                .await?;
            let created = rows
                .next()
                .await?
                .map(|r| Ok::<_, Error>((r.get::<i64>(0)?, r.get::<i64>(1)?)))
                .transpose()?;
            Ok(created)
        }
        .await;
        finish_tx(&conn, res).await
    }

    /// Set or replace the local admin password and revoke every active session.
    pub async fn set_admin_password(&self, password_hash: &str, now_secs: i64) -> Result<()> {
        validate_password_hash(password_hash)?;
        let conn = self.connect().await?;
        conn.execute("BEGIN IMMEDIATE", ()).await?;
        let res = async {
            let mut rows = conn
                .query(
                    "SELECT id FROM gui_users WHERE username = ?1",
                    (ADMIN_USER,),
                )
                .await?;
            let existing = rows.next().await?.map(|r| r.get::<i64>(0)).transpose()?;
            drop(rows);
            match existing {
                Some(id) => {
                    conn.execute(
                        "UPDATE gui_users
                         SET password_hash = ?1, password_gen = password_gen + 1, updated_at = ?2
                         WHERE id = ?3",
                        (password_hash, now_secs, id),
                    )
                    .await?;
                }
                None => {
                    conn.execute(
                        "INSERT INTO gui_users (username, password_hash, password_gen, created_at, updated_at)
                         VALUES (?1, ?2, 1, ?3, ?3)",
                        (ADMIN_USER, password_hash, now_secs),
                    )
                    .await?;
                }
            }
            conn.execute("DELETE FROM gui_sessions", ()).await?;
            Ok(())
        }
        .await;
        finish_tx(&conn, res).await
    }

    /// Change the admin password from a signed-in browser.
    ///
    /// Inside one `BEGIN IMMEDIATE` transaction, verifies both that:
    /// 1. The initiating session (`current_token`) still belongs to `user_id`
    ///    and has not expired or been revoked while Argon2 was running; and
    /// 2. The credential generation still matches `expected_gen`.
    ///
    /// On success, replaces the initiating browser's session with a fresh token
    /// (carrying its opaque `id` and `device` label) and revokes all other
    /// sessions when `sign_out_others` is true.
    pub async fn change_admin_password(
        &self,
        req: PasswordChange<'_>,
    ) -> Result<PasswordChangeOutcome> {
        validate_password_hash(req.password_hash)?;
        if req.current_token.is_empty() {
            return Ok(PasswordChangeOutcome::SessionInvalid);
        }
        let token = new_session_token();
        let session_id = new_session_id();
        let digest = sha256_hex(token.expose());
        let old_digest = sha256_hex(req.current_token);
        let expires = req.now_secs.saturating_add(req.ttl_secs);
        let conn = self.connect().await?;
        conn.execute("BEGIN IMMEDIATE", ()).await?;
        let res = async {
            let mut sess_rows = conn
                .query(
                    "SELECT 1 FROM gui_sessions
                     WHERE token_hash = ?1 AND user_id = ?2 AND expires_at > ?3",
                    (old_digest.as_str(), req.user_id, req.now_secs),
                )
                .await?;
            let caller_alive = sess_rows.next().await?.is_some();
            drop(sess_rows);
            if !caller_alive {
                return Ok(PasswordChangeOutcome::SessionInvalid);
            }

            let mut rows = conn
                .query(
                    "SELECT password_gen FROM gui_users WHERE id = ?1",
                    (req.user_id,),
                )
                .await?;
            let current_gen = rows.next().await?.map(|r| r.get::<i64>(0)).transpose()?;
            drop(rows);
            if current_gen != Some(req.expected_gen) {
                return Ok(PasswordChangeOutcome::StaleGeneration);
            }
            conn.execute(
                "UPDATE gui_users
                 SET password_hash = ?1, password_gen = password_gen + 1, updated_at = ?2
                 WHERE id = ?3",
                (req.password_hash, req.now_secs, req.user_id),
            )
            .await?;
            if req.sign_out_others {
                conn.execute("DELETE FROM gui_sessions", ()).await?;
            } else {
                conn.execute(
                    "DELETE FROM gui_sessions WHERE token_hash = ?1 OR expires_at <= ?2",
                    (old_digest.as_str(), req.now_secs),
                )
                .await?;
            }
            conn.execute(
                "INSERT INTO gui_sessions (token_hash, user_id, created_at, expires_at, id, device)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                (
                    digest.as_str(),
                    req.user_id,
                    req.now_secs,
                    expires,
                    session_id.as_str(),
                    req.device,
                ),
            )
            .await?;
            Ok(PasswordChangeOutcome::Changed(token))
        }
        .await;
        finish_tx(&conn, res).await
    }

    /// Look up `(user_id, password_hash, password_gen)` for `username`.
    pub async fn user_credentials(&self, username: &str) -> Result<Option<(i64, String, i64)>> {
        let conn = self.connect().await?;
        let mut rows = conn
            .query(
                "SELECT id, password_hash, password_gen FROM gui_users WHERE username = ?1",
                (username,),
            )
            .await?;
        match rows.next().await? {
            Some(row) => Ok(Some((
                row.get::<i64>(0)?,
                row.get::<String>(1)?,
                row.get::<i64>(2)?,
            ))),
            None => Ok(None),
        }
    }

    /// Mint a new session token for `user_id` only if its credential generation
    /// still matches `expected_gen`, pruning expired sessions in the same
    /// transaction. Returns `Ok(None)` if a password change or restore happened
    /// while verification was in flight.
    pub async fn create_session_for_gen(
        &self,
        user_id: i64,
        expected_gen: i64,
        device: Option<&str>,
        now_secs: i64,
        ttl_secs: i64,
    ) -> Result<Option<Secret>> {
        let token = new_session_token();
        let session_id = new_session_id();
        let digest = sha256_hex(token.expose());
        let expires = now_secs.saturating_add(ttl_secs);
        let conn = self.connect().await?;
        conn.execute("BEGIN IMMEDIATE", ()).await?;
        let res = async {
            let mut rows = conn
                .query(
                    "SELECT password_gen FROM gui_users WHERE id = ?1",
                    (user_id,),
                )
                .await?;
            let current_gen = rows.next().await?.map(|r| r.get::<i64>(0)).transpose()?;
            drop(rows);
            if current_gen != Some(expected_gen) {
                return Ok(false);
            }
            conn.execute(
                "DELETE FROM gui_sessions WHERE expires_at <= ?1",
                (now_secs,),
            )
            .await?;
            conn.execute(
                "INSERT INTO gui_sessions (token_hash, user_id, created_at, expires_at, id, device)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                (
                    digest.as_str(),
                    user_id,
                    now_secs,
                    expires,
                    session_id.as_str(),
                    device,
                ),
            )
            .await?;
            Ok(true)
        }
        .await;
        let minted = finish_tx(&conn, res).await?;
        Ok(minted.then_some(token))
    }

    /// Return the username if `token` matches an unexpired session.
    pub async fn validate_session(&self, token: &str, now_secs: i64) -> Result<Option<String>> {
        if token.is_empty() {
            return Ok(None);
        }
        let digest = sha256_hex(token);
        let conn = self.connect().await?;
        let mut rows = conn
            .query(
                "SELECT u.username
                 FROM gui_sessions s
                 JOIN gui_users u ON u.id = s.user_id
                 WHERE s.token_hash = ?1 AND s.expires_at > ?2",
                (digest.as_str(), now_secs),
            )
            .await?;
        match rows.next().await? {
            Some(row) => Ok(Some(row.get::<String>(0)?)),
            None => Ok(None),
        }
    }

    /// Every unexpired session, newest first with deterministic secondary
    /// ordering, with `current` marked for `caller_token`.
    pub async fn list_sessions_for(
        &self,
        caller_token: &str,
        now_secs: i64,
    ) -> Result<Vec<SessionInfo>> {
        let caller_digest = if caller_token.is_empty() {
            String::new()
        } else {
            sha256_hex(caller_token)
        };
        let conn = self.connect().await?;
        let mut rows = conn
            .query(
                "SELECT token_hash, id, created_at, expires_at, device FROM gui_sessions
                 WHERE expires_at > ?1 AND id IS NOT NULL
                 ORDER BY created_at DESC, id ASC",
                (now_secs,),
            )
            .await?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().await? {
            let token_hash = row.get::<String>(0)?;
            out.push(SessionInfo {
                id: row.get::<String>(1)?,
                created_at: row.get::<i64>(2)?,
                expires_at: row.get::<i64>(3)?,
                device: row.get::<Option<String>>(4)?,
                current: !caller_digest.is_empty() && token_hash == caller_digest,
            });
        }
        Ok(out)
    }

    /// Revoke one other session by its opaque `target_id`, verifying inside
    /// the transaction that `caller_token` is still a valid unexpired session.
    pub async fn delete_session_by_id_as(
        &self,
        caller_token: &str,
        target_id: &str,
        now_secs: i64,
    ) -> Result<SessionRevokeOutcome> {
        if caller_token.is_empty() {
            return Ok(SessionRevokeOutcome::CallerInvalid);
        }
        if target_id.is_empty() {
            return Ok(SessionRevokeOutcome::NotFound);
        }
        let caller_digest = sha256_hex(caller_token);
        let conn = self.connect().await?;
        conn.execute("BEGIN IMMEDIATE", ()).await?;
        let res = async {
            let mut caller_rows = conn
                .query(
                    "SELECT id FROM gui_sessions
                     WHERE token_hash = ?1 AND expires_at > ?2",
                    (caller_digest.as_str(), now_secs),
                )
                .await?;
            let Some(caller_row) = caller_rows.next().await? else {
                drop(caller_rows);
                return Ok(SessionRevokeOutcome::CallerInvalid);
            };
            let caller_id = caller_row.get::<Option<String>>(0)?;
            drop(caller_rows);
            if caller_id.as_deref() == Some(target_id) {
                return Ok(SessionRevokeOutcome::IsCurrent);
            }
            let n = conn
                .execute(
                    "DELETE FROM gui_sessions WHERE id = ?1 AND token_hash != ?2",
                    (target_id, caller_digest.as_str()),
                )
                .await?;
            Ok(if n > 0 {
                SessionRevokeOutcome::Removed
            } else {
                SessionRevokeOutcome::NotFound
            })
        }
        .await;
        finish_tx(&conn, res).await
    }

    /// Revoke every session except `caller_token`'s, verifying inside the
    /// transaction that `caller_token` is still valid and unexpired.
    /// Returns `Ok(None)` if the caller's session has ended.
    pub async fn delete_other_sessions_as(
        &self,
        caller_token: &str,
        now_secs: i64,
    ) -> Result<Option<u64>> {
        if caller_token.is_empty() {
            return Ok(None);
        }
        let caller_digest = sha256_hex(caller_token);
        let conn = self.connect().await?;
        conn.execute("BEGIN IMMEDIATE", ()).await?;
        let res = async {
            let mut caller_rows = conn
                .query(
                    "SELECT 1 FROM gui_sessions
                     WHERE token_hash = ?1 AND expires_at > ?2",
                    (caller_digest.as_str(), now_secs),
                )
                .await?;
            let alive = caller_rows.next().await?.is_some();
            drop(caller_rows);
            if !alive {
                return Ok(None);
            }
            let n = conn
                .execute(
                    "DELETE FROM gui_sessions WHERE token_hash != ?1",
                    (caller_digest.as_str(),),
                )
                .await?;
            Ok(Some(n))
        }
        .await;
        finish_tx(&conn, res).await
    }

    /// Revoke one session token (logout).
    pub async fn delete_session(&self, token: &str) -> Result<()> {
        if token.is_empty() {
            return Ok(());
        }
        let digest = sha256_hex(token);
        let conn = self.connect().await?;
        conn.execute(
            "DELETE FROM gui_sessions WHERE token_hash = ?1",
            (digest.as_str(),),
        )
        .await?;
        Ok(())
    }

    /// The device icon chosen for each peer in the GUI, as `(peer_name, icon)`
    /// pairs ordered by peer name.
    pub async fn peer_icons(&self) -> Result<Vec<(String, String)>> {
        let conn = self.connect().await?;
        let mut rows = conn
            .query(
                "SELECT p.name, i.icon
                 FROM gui_peer_icons i
                 JOIN peers p ON p.id = i.peer_id
                 ORDER BY p.name ASC",
                (),
            )
            .await?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().await? {
            out.push((row.get::<String>(0)?, row.get::<String>(1)?));
        }
        Ok(out)
    }

    /// Atomically set or clear the device icon for `peer_name`.
    /// Returns `Ok(false)` if no peer with `peer_name` exists.
    pub async fn set_peer_icon(&self, peer_name: &str, icon: Option<&str>) -> Result<bool> {
        let conn = self.connect().await?;
        conn.execute("BEGIN IMMEDIATE", ()).await?;
        let res = async {
            let mut rows = conn
                .query("SELECT id FROM peers WHERE name = ?1", (peer_name,))
                .await?;
            let peer_id = rows.next().await?.map(|r| r.get::<i64>(0)).transpose()?;
            drop(rows);
            let Some(peer_id) = peer_id else {
                return Ok(false);
            };
            match icon {
                Some(icon) => {
                    conn.execute(
                        "INSERT INTO gui_peer_icons (peer_id, icon)
                         VALUES (?1, ?2)
                         ON CONFLICT(peer_id) DO UPDATE SET icon = excluded.icon",
                        (peer_id, icon),
                    )
                    .await?;
                }
                None => {
                    conn.execute("DELETE FROM gui_peer_icons WHERE peer_id = ?1", (peer_id,))
                        .await?;
                }
            }
            Ok(true)
        }
        .await;
        finish_tx(&conn, res).await
    }
}

async fn finish_tx<T>(conn: &turso::Connection, result: Result<T>) -> Result<T> {
    match result {
        Ok(val) => {
            conn.execute("COMMIT", ()).await?;
            Ok(val)
        }
        Err(e) => {
            let _ = conn.execute("ROLLBACK", ()).await;
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TempDir;
    use parallax_core::testing::canonical_config;

    #[tokio::test]
    async fn admin_setup_login_sessions_and_backup_restore_clear_sessions() {
        let dir = TempDir::new_in(&std::env::temp_dir(), "parallax-gui-auth").unwrap();
        let db_path = dir.path().join("parallax.db");
        let key_path = dir.path().join("wg.key");
        std::fs::write(
            &key_path,
            format!(
                "{}\n",
                parallax_core::testing::keypair(200).private.expose_base64()
            ),
        )
        .unwrap();

        let mut store = Store::create(&db_path).await.unwrap();
        let cfg = canonical_config();
        store.save(&cfg).await.unwrap();

        let auth = store.gui_auth();
        assert!(!auth.has_admin().await.unwrap());

        // Peer icons: keyed by peer_id, rejects unknown peers, upserts atomically,
        // travels with backups, and cleans up on peer deletion.
        assert!(auth.peer_icons().await.unwrap().is_empty());
        assert!(!auth
            .set_peer_icon("no-such-peer", Some("laptop"))
            .await
            .unwrap());
        let first_peer = cfg.peers[0].name.clone();
        let second_peer = cfg.peers[1].name.clone();
        assert!(auth
            .set_peer_icon(&first_peer, Some("laptop"))
            .await
            .unwrap());
        assert!(auth
            .set_peer_icon(&second_peer, Some("phone"))
            .await
            .unwrap());
        assert!(auth
            .set_peer_icon(&first_peer, Some("desktop"))
            .await
            .unwrap());
        let mut expected = vec![
            (first_peer.clone(), "desktop".to_string()),
            (second_peer.clone(), "phone".to_string()),
        ];
        expected.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(auth.peer_icons().await.unwrap(), expected);

        // Short, oversized, and non-Argon2id hashes refused.
        assert!(hash_password(&Secret::new("short")).is_err());
        assert!(hash_password(&Secret::new("a".repeat(MAX_PASSWORD_LEN + 1))).is_err());
        assert!(validate_password_hash("not-a-hash").is_err());
        assert!(validate_password_hash("$argon2i$v=19$m=4096,t=3,p=1$c2FsdHNhbHQ$abcd").is_err());

        let pw = Secret::new("correct-horse-battery");
        let hash = hash_password(&pw).unwrap();
        assert!(verify_password(&pw, &hash));
        assert!(!verify_password(&Secret::new("wrong-password"), &hash));
        assert!(!verify_password(
            &Secret::new("a".repeat(MAX_VERIFY_PASSWORD_LEN + 1)),
            &hash
        ));

        // First-run setup succeeds once, second is a no-op.
        let (uid, gen1) = auth
            .setup_admin_if_empty(&hash, 1_000)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(gen1, 1);
        assert!(auth
            .setup_admin_if_empty(&hash, 1_001)
            .await
            .unwrap()
            .is_none());
        assert!(auth.has_admin().await.unwrap());

        let (cred_uid, stored_hash, cred_gen) =
            auth.user_credentials(ADMIN_USER).await.unwrap().unwrap();
        assert_eq!((cred_uid, cred_gen), (uid, 1));
        assert!(verify_password(&pw, &stored_hash));

        // Create and validate session, check opaque id (not token digest), expiry, and listing.
        let tok = auth
            .create_session_for_gen(uid, gen1, Some("Firefox on Linux"), 1_000, 3_600)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            auth.validate_session(tok.expose(), 2_000)
                .await
                .unwrap()
                .as_deref(),
            Some(ADMIN_USER)
        );
        let listed = auth.list_sessions_for(tok.expose(), 2_000).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert!(listed[0].current);
        assert_eq!(listed[0].device.as_deref(), Some("Firefox on Linux"));
        assert_ne!(listed[0].id, sha256_hex(tok.expose()));
        assert_eq!(
            auth.validate_session(tok.expose(), 5_000).await.unwrap(),
            None
        );

        // Snapshot taken while a session is active must NOT change checksum when
        // another session is created, and restoring it must clear live sessions
        // while preserving admin + peer icons and bumping password_gen strictly
        // above both live_gen and backup_gen.
        let snap1 = store.snapshot(&key_path).await.unwrap();
        let tok2 = auth
            .create_session_for_gen(uid, gen1, Some("Chrome on Mac"), 2_000, 3_600)
            .await
            .unwrap()
            .unwrap();
        let snap2 = store.snapshot(&key_path).await.unwrap();
        assert_eq!(snap1.contents_sha256(), snap2.contents_sha256());

        // Advance live password_gen to 2 before restoring snap1 (which has gen 1),
        // ensuring restore jumps to max(2, 1) + 1 = 3 so an in-flight gen-2 login
        // cannot survive restore.
        let mid_hash = hash_password(&Secret::new("middle-strong-pass")).unwrap();
        auth.set_admin_password(&mid_hash, 2_100).await.unwrap();
        let (_, _, live_gen) = auth.user_credentials(ADMIN_USER).await.unwrap().unwrap();
        assert_eq!(live_gen, 2);

        // Clear one icon before restore to verify restore brings it back.
        assert!(auth.set_peer_icon(&first_peer, None).await.unwrap());
        assert_eq!(auth.peer_icons().await.unwrap().len(), 1);

        let (backup_file, _) =
            crate::backup::write(&snap1, dir.path(), None, std::time::UNIX_EPOCH).unwrap();
        let opened = crate::backup::open(&backup_file, None).unwrap();
        let stage_dir = TempDir::new_in(dir.path(), "stage").unwrap();
        let staged = opened.stage(stage_dir.path()).await.unwrap();
        store.replace_with(&staged, Some(&cfg)).await.unwrap();

        // Active sessions cleared by restore, peer icons restored, admin preserved,
        // and both gen1 and live_gen (2) are rejected.
        assert!(auth.has_admin().await.unwrap());
        assert_eq!(auth.peer_icons().await.unwrap(), expected);
        assert_eq!(
            auth.validate_session(tok2.expose(), 2_500).await.unwrap(),
            None
        );
        assert!(auth
            .create_session_for_gen(uid, gen1, None, 2_600, 3_600)
            .await
            .unwrap()
            .is_none());
        assert!(auth
            .create_session_for_gen(uid, live_gen, None, 2_600, 3_600)
            .await
            .unwrap()
            .is_none());

        let (_, _, gen3) = auth.user_credentials(ADMIN_USER).await.unwrap().unwrap();
        assert_eq!(gen3, 3);

        // Revoked caller cannot rotate password or revoke other sessions.
        let tok_a = auth
            .create_session_for_gen(uid, gen3, Some("Safari on Mac"), 3_000, 3_600)
            .await
            .unwrap()
            .unwrap();
        let tok_b = auth
            .create_session_for_gen(uid, gen3, Some("Chrome on Linux"), 3_001, 3_600)
            .await
            .unwrap()
            .unwrap();
        let list_b = auth.list_sessions_for(tok_b.expose(), 3_005).await.unwrap();
        let a_id = list_b.iter().find(|s| !s.current).unwrap().id.clone();
        let b_id = list_b.iter().find(|s| s.current).unwrap().id.clone();
        assert_eq!(
            auth.delete_session_by_id_as(tok_b.expose(), &b_id, 3_010)
                .await
                .unwrap(),
            SessionRevokeOutcome::IsCurrent
        );
        assert_eq!(
            auth.delete_session_by_id_as(tok_b.expose(), &a_id, 3_010)
                .await
                .unwrap(),
            SessionRevokeOutcome::Removed
        );
        // Revoked tok_a cannot change password or revoke tok_b.
        let new_hash = hash_password(&Secret::new("another-strong-pass")).unwrap();
        assert!(matches!(
            auth.change_admin_password(PasswordChange {
                user_id: uid,
                expected_gen: gen3,
                password_hash: &new_hash,
                current_token: tok_a.expose(),
                sign_out_others: true,
                device: Some("Safari on Mac"),
                now_secs: 3_020,
                ttl_secs: 3_600,
            })
            .await
            .unwrap(),
            PasswordChangeOutcome::SessionInvalid
        ));
        assert_eq!(
            auth.delete_other_sessions_as(tok_a.expose(), 3_020)
                .await
                .unwrap(),
            None
        );

        // Valid tok_b rotates password cleanly and gets a fresh token.
        let rotated = match auth
            .change_admin_password(PasswordChange {
                user_id: uid,
                expected_gen: gen3,
                password_hash: &new_hash,
                current_token: tok_b.expose(),
                sign_out_others: true,
                device: Some("Chrome on Linux"),
                now_secs: 3_030,
                ttl_secs: 3_600,
            })
            .await
            .unwrap()
        {
            PasswordChangeOutcome::Changed(t) => t,
            other => panic!("expected Changed, got {other:?}"),
        };
        assert_eq!(
            auth.validate_session(tok_b.expose(), 3_035).await.unwrap(),
            None
        );
        assert_eq!(
            auth.validate_session(rotated.expose(), 3_035)
                .await
                .unwrap()
                .as_deref(),
            Some(ADMIN_USER)
        );

        // Deleting a peer cascades its gui_peer_icons row automatically.
        let mut reduced = cfg.clone();
        reduced.peers.retain(|p| p.name != first_peer);
        store.save(&reduced).await.unwrap();
        assert_eq!(
            auth.peer_icons().await.unwrap(),
            vec![(second_peer.clone(), "phone".to_string())]
        );
    }
}
