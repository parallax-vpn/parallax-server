//! GUI topology workspace persistence: peer accent color and tags, saved
//! filter views, and saved node layouts (ADR 0020).
//!
//! All tables here are presentation-only GUI state in `parallax.db` (never
//! serialized to `parallax.toml`, never triggering daemon applies, and
//! included automatically in encrypted backups and restores).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use crate::{Error, Result, Store, BUSY_TIMEOUT};

/// Accent colors a peer can be given in the GUI topology.
pub const PEER_COLORS: [&str; 6] = ["sky", "violet", "rose", "amber", "emerald", "slate"];

const MAX_NAME_LEN: usize = 64;
const MAX_TAG_LEN: usize = 32;
const MAX_TAGS_PER_PEER: usize = 16;
const MAX_JSON_BYTES: usize = 256 * 1024;

/// Presentation metadata for one peer (`color` and ordered `tags`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerMeta {
    pub peer: String,
    pub color: Option<String>,
    pub tags: Vec<String>,
}

/// How a bulk metadata patch updates a peer's accent color.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColorPatch<'a> {
    Keep,
    Clear,
    Set(&'a str),
}

/// Outcome of [`GuiWorkspaceStore::bulk_update_peer_meta`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BulkMetaOutcome {
    Updated,
    MissingPeer(String),
}

/// Topology artboard orientation persisted with a saved layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutOrientation {
    Vertical,
    Horizontal,
}

impl LayoutOrientation {
    pub fn as_str(self) -> &'static str {
        match self {
            LayoutOrientation::Vertical => "vertical",
            LayoutOrientation::Horizontal => "horizontal",
        }
    }
}

impl std::str::FromStr for LayoutOrientation {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "vertical" => Ok(LayoutOrientation::Vertical),
            "horizontal" => Ok(LayoutOrientation::Horizontal),
            other => Err(Error::Invalid(format!(
                "layout orientation '{other}' must be 'vertical' or 'horizontal'"
            ))),
        }
    }
}

/// One saved topology filter view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopologyView {
    pub id: i64,
    pub name: String,
    pub filter_json: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// One saved topology node layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopologyLayout {
    pub id: i64,
    pub name: String,
    pub orientation: LayoutOrientation,
    pub positions_json: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Handle to the GUI workspace tables of an open database.
///
/// Cheap to clone and safe to use from Axum handlers without going through
/// the daemon's config apply loop.
#[derive(Clone)]
pub struct GuiWorkspaceStore {
    path: PathBuf,
    db: turso::Database,
}

impl std::fmt::Debug for GuiWorkspaceStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GuiWorkspaceStore")
            .field("path", &self.path)
            .finish()
    }
}

impl Store {
    /// A handle for reading and updating GUI peer styling and topology
    /// workspace views/layouts on this open database.
    pub fn gui_workspace(&self) -> GuiWorkspaceStore {
        GuiWorkspaceStore {
            path: self.path.clone(),
            db: self.db.clone(),
        }
    }
}

/// Validate a peer accent color key.
pub fn validate_color(color: &str) -> Result<()> {
    if PEER_COLORS.contains(&color) {
        Ok(())
    } else {
        Err(Error::Invalid(format!(
            "peer color '{color}' is not one of {}",
            PEER_COLORS.join(", ")
        )))
    }
}

/// Validate and normalize peer tags (lowercase slug characters, non-empty, unique).
pub fn validate_tags(tags: &[String]) -> Result<Vec<String>> {
    if tags.len() > MAX_TAGS_PER_PEER {
        return Err(Error::Invalid(format!(
            "a peer can have at most {MAX_TAGS_PER_PEER} tags"
        )));
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(tags.len());
    for raw in tags {
        let tag = raw.trim();
        if tag.is_empty() || tag.len() > MAX_TAG_LEN {
            return Err(Error::Invalid(format!(
                "tag '{raw}' must be 1-{MAX_TAG_LEN} characters"
            )));
        }
        if !tag
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        {
            return Err(Error::Invalid(format!(
                "tag '{tag}' may only use lower-case letters, digits, '-' and '_'"
            )));
        }
        if !seen.insert(tag.to_string()) {
            return Err(Error::Invalid(format!("tag '{tag}' is listed twice")));
        }
        out.push(tag.to_string());
    }
    Ok(out)
}

fn validate_label<'a>(what: &str, name: &'a str) -> Result<&'a str> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_NAME_LEN {
        return Err(Error::Invalid(format!(
            "{what} name must be 1-{MAX_NAME_LEN} characters"
        )));
    }
    Ok(trimmed)
}

fn validate_json(what: &str, json: &str) -> Result<()> {
    if json.len() > MAX_JSON_BYTES {
        return Err(Error::Invalid(format!(
            "{what} payload exceeds {MAX_JSON_BYTES} bytes"
        )));
    }
    let parsed: serde_json::Value = serde_json::from_str(json)
        .map_err(|e| Error::Invalid(format!("{what} payload is not valid JSON: {e}")))?;
    if !parsed.is_object() {
        return Err(Error::Invalid(format!(
            "{what} payload must be a JSON object"
        )));
    }
    Ok(())
}

impl GuiWorkspaceStore {
    async fn connect(&self) -> Result<turso::Connection> {
        let conn = self.db.connect()?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        conn.execute("PRAGMA foreign_keys = ON", ()).await?;
        Ok(conn)
    }

    /// Presentation color and tags for every peer that has at least one set,
    /// ordered by peer name.
    pub async fn peer_meta(&self) -> Result<Vec<PeerMeta>> {
        let conn = self.connect().await?;
        conn.execute("BEGIN", ()).await?;
        let res = async {
            let mut by_peer: BTreeMap<String, PeerMeta> = BTreeMap::new();

            let mut meta_rows = conn
                .query(
                    "SELECT p.name, m.color
                     FROM gui_peer_meta m
                     JOIN peers p ON p.id = m.peer_id
                     WHERE m.color IS NOT NULL
                     ORDER BY p.name ASC",
                    (),
                )
                .await?;
            while let Some(row) = meta_rows.next().await? {
                let peer: String = row.get(0)?;
                let color: Option<String> = row.get(1)?;
                by_peer.insert(
                    peer.clone(),
                    PeerMeta {
                        peer,
                        color,
                        tags: Vec::new(),
                    },
                );
            }
            drop(meta_rows);

            let mut tag_rows = conn
                .query(
                    "SELECT p.name, t.tag
                     FROM gui_peer_tags t
                     JOIN peers p ON p.id = t.peer_id
                     ORDER BY p.name ASC, t.position ASC",
                    (),
                )
                .await?;
            while let Some(row) = tag_rows.next().await? {
                let peer: String = row.get(0)?;
                let tag: String = row.get(1)?;
                by_peer
                    .entry(peer.clone())
                    .or_insert_with(|| PeerMeta {
                        peer,
                        color: None,
                        tags: Vec::new(),
                    })
                    .tags
                    .push(tag);
            }
            drop(tag_rows);

            Ok(by_peer.into_values().collect())
        }
        .await;
        let _ = conn.execute("COMMIT", ()).await;
        res
    }

    /// Atomically replace `peer_name`'s GUI color and tag list.
    /// Returns `Ok(false)` if no peer with `peer_name` exists.
    pub async fn set_peer_meta(
        &self,
        peer_name: &str,
        color: Option<&str>,
        tags: &[String],
    ) -> Result<bool> {
        if let Some(c) = color {
            validate_color(c)?;
        }
        let tags = validate_tags(tags)?;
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
            match color {
                Some(c) => {
                    conn.execute(
                        "INSERT INTO gui_peer_meta (peer_id, color)
                         VALUES (?1, ?2)
                         ON CONFLICT(peer_id) DO UPDATE SET color = excluded.color",
                        (peer_id, c),
                    )
                    .await?;
                }
                None => {
                    conn.execute("DELETE FROM gui_peer_meta WHERE peer_id = ?1", (peer_id,))
                        .await?;
                }
            }
            conn.execute("DELETE FROM gui_peer_tags WHERE peer_id = ?1", (peer_id,))
                .await?;
            for (pos, tag) in (0_i64..).zip(&tags) {
                conn.execute(
                    "INSERT INTO gui_peer_tags (peer_id, position, tag)
                     VALUES (?1, ?2, ?3)",
                    (peer_id, pos, tag.as_str()),
                )
                .await?;
            }
            Ok(true)
        }
        .await;
        finish_tx(&conn, res).await
    }

    /// Atomically patch color and/or add/remove tags across one or more peers
    /// in a single `BEGIN IMMEDIATE` transaction.
    ///
    /// If any peer does not exist (`Ok(BulkMetaOutcome::MissingPeer(_))`) or
    /// any merged tag list fails validation (such as exceeding 16 tags), the
    /// entire transaction rolls back and no peer is modified.
    pub async fn bulk_update_peer_meta(
        &self,
        peers: &[String],
        color: ColorPatch<'_>,
        add_tags: &[String],
        remove_tags: &[String],
    ) -> Result<BulkMetaOutcome> {
        if peers.is_empty() {
            return Err(Error::Invalid("select at least one peer".into()));
        }
        if let ColorPatch::Set(c) = color {
            validate_color(c)?;
        }
        let add_tags = validate_tags(add_tags)?;
        let remove_tags = validate_tags(remove_tags)?;

        let mut unique_peers: Vec<&str> = Vec::with_capacity(peers.len());
        let mut seen = BTreeSet::new();
        for p in peers {
            if seen.insert(p.as_str()) {
                unique_peers.push(p.as_str());
            }
        }

        let conn = self.connect().await?;
        conn.execute("BEGIN IMMEDIATE", ()).await?;
        let res = async {
            // Resolve every peer and compute + validate all merged tag lists
            // before executing any writes.
            let mut planned: Vec<(i64, Vec<String>)> = Vec::with_capacity(unique_peers.len());
            for &peer_name in &unique_peers {
                let mut rows = conn
                    .query("SELECT id FROM peers WHERE name = ?1", (peer_name,))
                    .await?;
                let peer_id = rows.next().await?.map(|r| r.get::<i64>(0)).transpose()?;
                drop(rows);
                let Some(peer_id) = peer_id else {
                    return Ok(BulkMetaOutcome::MissingPeer(peer_name.to_string()));
                };

                let mut tag_rows = conn
                    .query(
                        "SELECT tag FROM gui_peer_tags WHERE peer_id = ?1 ORDER BY position ASC",
                        (peer_id,),
                    )
                    .await?;
                let mut existing = Vec::new();
                while let Some(row) = tag_rows.next().await? {
                    existing.push(row.get::<String>(0)?);
                }
                drop(tag_rows);

                let mut next_tags: Vec<String> = existing
                    .into_iter()
                    .filter(|t| !remove_tags.contains(t))
                    .collect();
                for t in &add_tags {
                    if !next_tags.contains(t) {
                        next_tags.push(t.clone());
                    }
                }
                let next_tags = validate_tags(&next_tags)?;
                planned.push((peer_id, next_tags));
            }

            for (peer_id, next_tags) in planned {
                match color {
                    ColorPatch::Keep => {}
                    ColorPatch::Clear => {
                        conn.execute("DELETE FROM gui_peer_meta WHERE peer_id = ?1", (peer_id,))
                            .await?;
                    }
                    ColorPatch::Set(c) => {
                        conn.execute(
                            "INSERT INTO gui_peer_meta (peer_id, color)
                             VALUES (?1, ?2)
                             ON CONFLICT(peer_id) DO UPDATE SET color = excluded.color",
                            (peer_id, c),
                        )
                        .await?;
                    }
                }
                if !add_tags.is_empty() || !remove_tags.is_empty() {
                    conn.execute("DELETE FROM gui_peer_tags WHERE peer_id = ?1", (peer_id,))
                        .await?;
                    for (pos, tag) in (0_i64..).zip(&next_tags) {
                        conn.execute(
                            "INSERT INTO gui_peer_tags (peer_id, position, tag)
                             VALUES (?1, ?2, ?3)",
                            (peer_id, pos, tag.as_str()),
                        )
                        .await?;
                    }
                }
            }
            Ok(BulkMetaOutcome::Updated)
        }
        .await;
        match &res {
            Ok(BulkMetaOutcome::Updated) => {
                conn.execute("COMMIT", ()).await?;
                res
            }
            _ => {
                let _ = conn.execute("ROLLBACK", ()).await;
                res
            }
        }
    }

    /// All saved topology filter views, ordered by name.
    pub async fn list_views(&self) -> Result<Vec<TopologyView>> {
        let conn = self.connect().await?;
        let mut rows = conn
            .query(
                "SELECT id, name, filter_json, created_at, updated_at
                 FROM gui_topology_views
                 ORDER BY name ASC",
                (),
            )
            .await?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().await? {
            out.push(TopologyView {
                id: row.get(0)?,
                name: row.get(1)?,
                filter_json: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
            });
        }
        Ok(out)
    }

    /// Create or update a saved topology filter view by `name`.
    pub async fn upsert_view(
        &self,
        name: &str,
        filter_json: &str,
        now_secs: i64,
    ) -> Result<TopologyView> {
        let name = validate_label("saved view", name)?;
        validate_json("saved view", filter_json)?;
        let conn = self.connect().await?;
        conn.execute("BEGIN IMMEDIATE", ()).await?;
        let res = async {
            conn.execute(
                "INSERT INTO gui_topology_views (name, filter_json, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?3)
                 ON CONFLICT(name) DO UPDATE SET
                     filter_json = excluded.filter_json,
                     updated_at = excluded.updated_at",
                (name, filter_json, now_secs),
            )
            .await?;
            let mut rows = conn
                .query(
                    "SELECT id, name, filter_json, created_at, updated_at
                     FROM gui_topology_views WHERE name = ?1",
                    (name,),
                )
                .await?;
            let row = rows.next().await?.ok_or_else(|| {
                Error::Stored(format!("saved view '{name}' missing after upsert"))
            })?;
            Ok(TopologyView {
                id: row.get(0)?,
                name: row.get(1)?,
                filter_json: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
            })
        }
        .await;
        finish_tx(&conn, res).await
    }

    /// Delete a saved topology view by `id`. Returns `true` if a row was deleted.
    pub async fn delete_view(&self, id: i64) -> Result<bool> {
        let conn = self.connect().await?;
        let n = conn
            .execute("DELETE FROM gui_topology_views WHERE id = ?1", (id,))
            .await?;
        Ok(n > 0)
    }

    /// All saved topology layouts, ordered by name.
    pub async fn list_layouts(&self) -> Result<Vec<TopologyLayout>> {
        let conn = self.connect().await?;
        let mut rows = conn
            .query(
                "SELECT id, name, orientation, positions_json, created_at, updated_at
                 FROM gui_topology_layouts
                 ORDER BY name ASC",
                (),
            )
            .await?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().await? {
            let orient: String = row.get(2)?;
            out.push(TopologyLayout {
                id: row.get(0)?,
                name: row.get(1)?,
                orientation: orient.parse()?,
                positions_json: row.get(3)?,
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
            });
        }
        Ok(out)
    }

    /// Create or update a saved topology layout by `name`.
    pub async fn upsert_layout(
        &self,
        name: &str,
        orientation: LayoutOrientation,
        positions_json: &str,
        now_secs: i64,
    ) -> Result<TopologyLayout> {
        let name = validate_label("saved layout", name)?;
        validate_json("saved layout", positions_json)?;
        let orient = orientation.as_str();
        let conn = self.connect().await?;
        conn.execute("BEGIN IMMEDIATE", ()).await?;
        let res = async {
            conn.execute(
                "INSERT INTO gui_topology_layouts
                    (name, orientation, positions_json, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?4)
                 ON CONFLICT(name) DO UPDATE SET
                     orientation = excluded.orientation,
                     positions_json = excluded.positions_json,
                     updated_at = excluded.updated_at",
                (name, orient, positions_json, now_secs),
            )
            .await?;
            let mut rows = conn
                .query(
                    "SELECT id, name, orientation, positions_json, created_at, updated_at
                     FROM gui_topology_layouts WHERE name = ?1",
                    (name,),
                )
                .await?;
            let row = rows.next().await?.ok_or_else(|| {
                Error::Stored(format!("saved layout '{name}' missing after upsert"))
            })?;
            let stored_orient: String = row.get(2)?;
            Ok(TopologyLayout {
                id: row.get(0)?,
                name: row.get(1)?,
                orientation: stored_orient.parse()?,
                positions_json: row.get(3)?,
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
            })
        }
        .await;
        finish_tx(&conn, res).await
    }

    /// Delete a saved topology layout by `id`. Returns `true` if a row was deleted.
    pub async fn delete_layout(&self, id: i64) -> Result<bool> {
        let conn = self.connect().await?;
        let n = conn
            .execute("DELETE FROM gui_topology_layouts WHERE id = ?1", (id,))
            .await?;
        Ok(n > 0)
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
    use crate::backup;
    use crate::TempDir;
    use parallax_core::model::Rule;
    use parallax_core::secret::Secret;
    use parallax_core::testing::canonical_config;
    use std::time::SystemTime;

    #[tokio::test]
    async fn workspace_meta_views_layouts_cascade_and_backup_round_trip() {
        let dir = TempDir::new_in(&std::env::temp_dir(), "parallax-gui-ws").unwrap();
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
        let mut cfg = canonical_config();
        cfg.peers[2].rules = vec![
            "host:192.168.1.9:445/tcp".parse::<Rule>().unwrap(),
            Rule::PublicDns,
        ];
        store.save(&cfg).await.unwrap();

        let ws = store.gui_workspace();
        assert!(ws.peer_meta().await.unwrap().is_empty());

        // Validation rejects unknown colors, invalid tags, duplicate tags, unknown peers.
        assert!(ws.set_peer_meta("laptop", Some("neon"), &[]).await.is_err());
        assert!(ws
            .set_peer_meta("laptop", None, &["Bad Tag".into()])
            .await
            .is_err());
        assert!(ws
            .set_peer_meta("laptop", None, &["home".into(), "home".into()])
            .await
            .is_err());
        assert!(!ws
            .set_peer_meta("ghost", Some("sky"), &["work".into()])
            .await
            .unwrap());

        assert!(ws
            .set_peer_meta("laptop", Some("sky"), &["personal".into(), "work".into()])
            .await
            .unwrap());
        assert!(ws
            .set_peer_meta("sister-phone", Some("rose"), &["family".into()])
            .await
            .unwrap());
        assert_eq!(
            ws.peer_meta().await.unwrap(),
            vec![
                PeerMeta {
                    peer: "laptop".into(),
                    color: Some("sky".into()),
                    tags: vec!["personal".into(), "work".into()],
                },
                PeerMeta {
                    peer: "sister-phone".into(),
                    color: Some("rose".into()),
                    tags: vec!["family".into()],
                },
            ]
        );

        // Saved views CRUD (rejects malformed/non-object JSON; upsert updates
        // in place and keeps created_at).
        assert!(ws.upsert_view("Bad", "", 100).await.is_err());
        assert!(ws.upsert_view("Bad", "{not json", 100).await.is_err());
        assert!(ws.upsert_view("Bad", "[]", 100).await.is_err());
        let v1 = ws
            .upsert_view("Family", r#"{"tags":["family"]}"#, 100)
            .await
            .unwrap();
        let v1_upd = ws
            .upsert_view("Family", r#"{"tags":["family","mobile"]}"#, 200)
            .await
            .unwrap();
        assert_eq!(v1.id, v1_upd.id);
        assert_eq!(v1_upd.created_at, 100);
        assert_eq!(v1_upd.updated_at, 200);
        assert_eq!(ws.list_views().await.unwrap(), vec![v1_upd.clone()]);

        // Saved layouts CRUD.
        assert!(ws
            .upsert_layout("Bad", LayoutOrientation::Vertical, "123", 300)
            .await
            .is_err());
        let l1 = ws
            .upsert_layout(
                "Desk",
                LayoutOrientation::Horizontal,
                r#"{"peer:laptop":[10,20]}"#,
                300,
            )
            .await
            .unwrap();
        let l1_upd = ws
            .upsert_layout(
                "Desk",
                LayoutOrientation::Vertical,
                r#"{"peer:laptop":[40,50]}"#,
                400,
            )
            .await
            .unwrap();
        assert_eq!(l1.id, l1_upd.id);
        assert_eq!(l1_upd.orientation, LayoutOrientation::Vertical);
        assert_eq!(ws.list_layouts().await.unwrap(), vec![l1_upd.clone()]);

        // Encrypted backup + restore preserves peer_rules, peer_rule_ports,
        // gui_peer_meta, gui_peer_tags, gui_topology_views, and gui_topology_layouts.
        let snap = store.snapshot(&key_path).await.unwrap();
        let pass = Secret::new("test-passphrase-1234");
        let backup_dir = dir.path().join("backups");
        let (archive, _) =
            backup::write(&snap, &backup_dir, Some(&pass), SystemTime::UNIX_EPOCH).unwrap();

        let restored_path = dir.path().join("restored.db");
        let mut restored = Store::create(&restored_path).await.unwrap();
        let contents = backup::open(&archive, Some(&pass)).unwrap();
        let stage_dir = TempDir::new_in(dir.path(), "stage").unwrap();
        let staged = contents.stage(stage_dir.path()).await.unwrap();
        restored.replace_with(&staged, None).await.unwrap();
        drop(staged);

        assert_eq!(restored.load().await.unwrap(), cfg);
        let rws = restored.gui_workspace();
        assert_eq!(
            rws.peer_meta().await.unwrap(),
            ws.peer_meta().await.unwrap()
        );
        assert_eq!(rws.list_views().await.unwrap(), vec![v1_upd.clone()]);
        assert_eq!(rws.list_layouts().await.unwrap(), vec![l1_upd.clone()]);

        // Deleting a peer cascades its gui_peer_meta and gui_peer_tags rows.
        cfg.peers.retain(|p| p.name != "sister-phone");
        store.save(&cfg).await.unwrap();
        assert_eq!(
            ws.peer_meta().await.unwrap(),
            vec![PeerMeta {
                peer: "laptop".into(),
                color: Some("sky".into()),
                tags: vec!["personal".into(), "work".into()],
            }]
        );

        assert!(ws.delete_view(v1_upd.id).await.unwrap());
        assert!(!ws.delete_view(v1_upd.id).await.unwrap());
        assert!(ws.delete_layout(l1_upd.id).await.unwrap());
        assert!(!ws.delete_layout(l1_upd.id).await.unwrap());

        // Atomic bulk_update_peer_meta: if the second peer would exceed 16 tags,
        // the entire transaction rolls back and the first peer is untouched.
        let sixteen: Vec<String> = (1..=16).map(|i| format!("t{i}")).collect();
        assert!(ws
            .set_peer_meta("router", Some("amber"), &sixteen)
            .await
            .unwrap());
        let before = ws.peer_meta().await.unwrap();
        let err = ws
            .bulk_update_peer_meta(
                &["laptop".into(), "router".into()],
                ColorPatch::Set("emerald"),
                &["t17".into()],
                &[],
            )
            .await;
        assert!(err.is_err());
        assert_eq!(ws.peer_meta().await.unwrap(), before);

        // Missing peer rolls back the entire batch.
        let res = ws
            .bulk_update_peer_meta(
                &["laptop".into(), "ghost".into()],
                ColorPatch::Clear,
                &[],
                &[],
            )
            .await
            .unwrap();
        assert_eq!(res, BulkMetaOutcome::MissingPeer("ghost".into()));
        assert_eq!(ws.peer_meta().await.unwrap(), before);

        // ColorPatch::Clear clears color while keeping tags intact.
        let res = ws
            .bulk_update_peer_meta(&["laptop".into()], ColorPatch::Clear, &[], &[])
            .await
            .unwrap();
        assert_eq!(res, BulkMetaOutcome::Updated);
        let after = ws.peer_meta().await.unwrap();
        let laptop = after.iter().find(|m| m.peer == "laptop").unwrap();
        assert_eq!(laptop.color, None);
        assert_eq!(
            laptop.tags,
            vec!["personal".to_string(), "work".to_string()]
        );
    }
}
