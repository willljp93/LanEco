use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

pub const DELIVERY_QUEUED: u8 = 0;
pub const DELIVERY_SENT: u8 = 1;
pub const DELIVERY_ACKED: u8 = 2;

#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct StoredMessage {
    pub id: i64,
    pub wire_msg_id: u64,
    pub scope_type: String,
    pub scope_name: String,
    pub sender_peer_id: String,
    pub sender_peer_full: String,
    pub sender_nick: String,
    pub body: String,
    pub is_system: bool,
    pub is_edited: bool,
    pub is_pinned: bool,
    pub is_starred: bool,
    pub is_deleted: bool,
    pub delivery_status: u8,
    pub timestamp_unix_ms: u64,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct PendingOutboxEntry {
    pub id: i64,
    pub target_peer_id: String,
    pub wire_msg_id: u64,
    pub body: String,
    pub reply_to_msg_id: Option<u64>,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub struct ReactionSummary {
    pub emoji: String,
    pub count: usize,
    pub includes_self: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[allow(dead_code)]
pub struct PollOptionRecord {
    pub text: String,
    pub votes: usize,
    pub voted_by_self: bool,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct PollRecord {
    pub poll_id: String,
    pub scope_type: String,
    pub scope_name: String,
    pub creator_peer_id: String,
    pub creator_nick: String,
    pub question: String,
    pub options: Vec<PollOptionRecord>,
    pub allow_multiple: bool,
    pub closed: bool,
    pub total_votes: usize,
    pub created_at_ms: u64,
}

pub const MAX_REMOTE_AUDIT_ENTRIES: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteAuditEntry {
    pub id: i64,
    pub session_id: u64,
    pub peer_id_full: String,
    pub peer_short_id: String,
    pub peer_nick: String,
    pub role: String,
    pub access_level: String,
    pub allow_input: bool,
    pub allow_clipboard: bool,
    pub started_at_ms: u64,
    pub ended_at_ms: Option<u64>,
    pub duration_secs: u64,
    pub stop_reason: String,
}

pub fn lookup_reactions<'a>(
    map: &'a HashMap<(String, u64), Vec<ReactionSummary>>,
    sender_full: &str,
    sender_short: &str,
    wire_id: u64,
) -> &'a [ReactionSummary] {
    if !sender_full.is_empty()
        && let Some(v) = map.get(&(sender_full.to_string(), wire_id))
    {
        return v.as_slice();
    }
    if !sender_short.is_empty()
        && let Some(v) = map.get(&(sender_short.to_string(), wire_id))
    {
        return v.as_slice();
    }
    if let Some(v) = map.get(&(String::new(), wire_id)) {
        return v.as_slice();
    }
    &[]
}

#[derive(Clone)]
pub struct HistoryStore {
    conn: Option<Arc<Mutex<Connection>>>,
    max_messages: usize,
}

impl HistoryStore {
    pub fn open(
        profile_dir: &Path,
        enabled: bool,
        ephemeral: bool,
        max_messages: usize,
    ) -> Result<Self> {
        if !enabled || ephemeral {
            return Ok(Self {
                conn: None,
                max_messages,
            });
        }

        let db_path = profile_dir.join("history.sqlite");
        let conn = Connection::open(&db_path)
            .with_context(|| format!("No se pudo abrir historial SQLite en {:?}", db_path))?;
        Self::init_schema(&conn)?;

        Ok(Self {
            conn: Some(Arc::new(Mutex::new(conn))),
            max_messages: max_messages.max(100),
        })
    }

    #[cfg(test)]
    pub fn open_in_memory(max_messages: usize) -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init_schema(&conn)?;
        Ok(Self {
            conn: Some(Arc::new(Mutex::new(conn))),
            max_messages,
        })
    }

    fn init_schema(conn: &Connection) -> Result<()> {
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            CREATE TABLE IF NOT EXISTS messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                scope_type TEXT NOT NULL,
                scope_name TEXT NOT NULL,
                sender_peer_id TEXT NOT NULL,
                sender_nick TEXT NOT NULL,
                body TEXT NOT NULL,
                is_system INTEGER NOT NULL,
                timestamp_unix_ms INTEGER NOT NULL,
                wire_msg_id INTEGER NOT NULL DEFAULT 0,
                is_edited INTEGER NOT NULL DEFAULT 0,
                is_pinned INTEGER NOT NULL DEFAULT 0,
                is_deleted INTEGER NOT NULL DEFAULT 0,
                delivery_status INTEGER NOT NULL DEFAULT 1,
                sender_peer_full TEXT NOT NULL DEFAULT '',
                is_starred INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_messages_scope
                ON messages (scope_type, scope_name, id);

            CREATE TABLE IF NOT EXISTS pending_outbox (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                target_peer_id TEXT NOT NULL,
                wire_msg_id INTEGER NOT NULL,
                body TEXT NOT NULL,
                reply_to_msg_id INTEGER,
                created_at_ms INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_outbox_peer
                ON pending_outbox (target_peer_id, id);

            CREATE TABLE IF NOT EXISTS message_reactions (
                scope_type TEXT NOT NULL,
                scope_name TEXT NOT NULL,
                target_sender_peer_id TEXT NOT NULL DEFAULT '',
                wire_msg_id INTEGER NOT NULL,
                sender_peer_id TEXT NOT NULL,
                emoji TEXT NOT NULL,
                PRIMARY KEY (
                    scope_type,
                    scope_name,
                    target_sender_peer_id,
                    wire_msg_id,
                    sender_peer_id,
                    emoji
                )
            );

            CREATE TABLE IF NOT EXISTS polls (
                poll_id TEXT PRIMARY KEY,
                scope_type TEXT NOT NULL,
                scope_name TEXT NOT NULL,
                creator_peer_id TEXT NOT NULL,
                creator_nick TEXT NOT NULL,
                question TEXT NOT NULL,
                options_json TEXT NOT NULL,
                allow_multiple INTEGER NOT NULL DEFAULT 0,
                closed INTEGER NOT NULL DEFAULT 0,
                created_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS poll_votes (
                poll_id TEXT NOT NULL,
                voter_peer_id TEXT NOT NULL,
                option_index INTEGER NOT NULL,
                PRIMARY KEY (poll_id, voter_peer_id, option_index)
            );

            CREATE TABLE IF NOT EXISTS remote_audit_log (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id INTEGER NOT NULL,
                peer_id_full TEXT NOT NULL,
                peer_short_id TEXT NOT NULL,
                peer_nick TEXT NOT NULL,
                role TEXT NOT NULL,
                access_level TEXT NOT NULL,
                allow_input INTEGER NOT NULL DEFAULT 0,
                allow_clipboard INTEGER NOT NULL DEFAULT 0,
                started_at_ms INTEGER NOT NULL,
                ended_at_ms INTEGER,
                duration_secs INTEGER NOT NULL DEFAULT 0,
                stop_reason TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_remote_audit_started
                ON remote_audit_log (started_at_ms DESC, id DESC);
            ",
        )
        .context("Error inicializando esquema SQLite de historial")?;

        let mut has_wire = false;
        let mut has_edited = false;
        let mut has_pinned = false;
        let mut has_deleted = false;
        let mut has_delivery = false;
        let mut has_sender_full = false;
        let mut has_starred = false;
        {
            let mut stmt = conn.prepare("PRAGMA table_info(messages)")?;
            let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
            for name in cols.flatten() {
                match name.as_str() {
                    "wire_msg_id" => has_wire = true,
                    "is_edited" => has_edited = true,
                    "is_pinned" => has_pinned = true,
                    "is_deleted" => has_deleted = true,
                    "delivery_status" => has_delivery = true,
                    "sender_peer_full" => has_sender_full = true,
                    "is_starred" => has_starred = true,
                    _ => {}
                }
            }
        }
        if !has_wire {
            conn.execute(
                "ALTER TABLE messages ADD COLUMN wire_msg_id INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
        if !has_edited {
            conn.execute(
                "ALTER TABLE messages ADD COLUMN is_edited INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
        if !has_pinned {
            conn.execute(
                "ALTER TABLE messages ADD COLUMN is_pinned INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
        if !has_deleted {
            conn.execute(
                "ALTER TABLE messages ADD COLUMN is_deleted INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
        if !has_delivery {
            conn.execute(
                "ALTER TABLE messages ADD COLUMN delivery_status INTEGER NOT NULL DEFAULT 1",
                [],
            )?;
        }
        if !has_sender_full {
            conn.execute(
                "ALTER TABLE messages ADD COLUMN sender_peer_full TEXT NOT NULL DEFAULT ''",
                [],
            )?;
        }
        if !has_starred {
            conn.execute(
                "ALTER TABLE messages ADD COLUMN is_starred INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }

        let mut reactions_has_target_sender = false;
        {
            let mut stmt = conn.prepare("PRAGMA table_info(message_reactions)")?;
            let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
            for name in cols.flatten() {
                if name == "target_sender_peer_id" {
                    reactions_has_target_sender = true;
                    break;
                }
            }
        }
        if !reactions_has_target_sender {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(
                "
                CREATE TABLE message_reactions_v2 (
                    scope_type TEXT NOT NULL,
                    scope_name TEXT NOT NULL,
                    target_sender_peer_id TEXT NOT NULL DEFAULT '',
                    wire_msg_id INTEGER NOT NULL,
                    sender_peer_id TEXT NOT NULL,
                    emoji TEXT NOT NULL,
                    PRIMARY KEY (
                        scope_type,
                        scope_name,
                        target_sender_peer_id,
                        wire_msg_id,
                        sender_peer_id,
                        emoji
                    )
                );
                INSERT INTO message_reactions_v2 (
                    scope_type, scope_name, target_sender_peer_id, wire_msg_id, sender_peer_id, emoji
                )
                SELECT scope_type, scope_name, '', wire_msg_id, sender_peer_id, emoji
                FROM message_reactions;
                DROP TABLE message_reactions;
                ALTER TABLE message_reactions_v2 RENAME TO message_reactions;
                ",
            )
            .context("Error migrando tabla message_reactions a esquema v2")?;
            tx.commit()?;
        }

        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_messages_wire ON messages (sender_peer_id, wire_msg_id)",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_messages_wire_full ON messages (sender_peer_full, wire_msg_id)",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_messages_pinned ON messages (scope_type, scope_name, is_pinned)",
            [],
        )?;
        Ok(())
    }

    fn map_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredMessage> {
        let is_sys: i32 = row.get(6)?;
        let ts: i64 = row.get(7)?;
        let wire: i64 = row.get(8)?;
        let edited: i32 = row.get(9)?;
        let pinned: i32 = row.get(10)?;
        let delivery: i32 = row.get(11)?;
        let deleted: i32 = row.get(12)?;
        let sender_peer_full: String = row.get(13)?;
        let starred: i32 = row.get(14)?;
        Ok(StoredMessage {
            id: row.get(0)?,
            scope_type: row.get(1)?,
            scope_name: row.get(2)?,
            sender_peer_id: row.get(3)?,
            sender_peer_full,
            sender_nick: row.get(4)?,
            body: row.get(5)?,
            is_system: is_sys != 0,
            timestamp_unix_ms: ts.max(0) as u64,
            wire_msg_id: wire.max(0) as u64,
            is_edited: edited != 0,
            is_pinned: pinned != 0,
            is_starred: starred != 0,
            is_deleted: deleted != 0,
            delivery_status: delivery.clamp(0, 2) as u8,
        })
    }

    pub fn insert_message(&self, msg: &StoredMessage) -> Result<i64> {
        let Some(ref mutex) = self.conn else {
            return Ok(0);
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;

        guard.execute(
            "INSERT INTO messages (
                scope_type, scope_name, sender_peer_id, sender_nick,
                body, is_system, timestamp_unix_ms, wire_msg_id, is_edited,
                is_pinned, delivery_status, is_deleted, sender_peer_full, is_starred
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                msg.scope_type,
                msg.scope_name,
                msg.sender_peer_id,
                msg.sender_nick,
                msg.body,
                i32::from(msg.is_system),
                msg.timestamp_unix_ms as i64,
                msg.wire_msg_id as i64,
                i32::from(msg.is_edited),
                i32::from(msg.is_pinned),
                i32::from(msg.delivery_status),
                i32::from(msg.is_deleted),
                msg.sender_peer_full,
                i32::from(msg.is_starred),
            ],
        )?;
        let row_id = guard.last_insert_rowid();

        guard.execute(
            "DELETE FROM messages WHERE is_pinned = 0 AND id NOT IN (SELECT id FROM messages ORDER BY id DESC LIMIT ?1)",
            params![self.max_messages as i64],
        )?;
        Ok(row_id)
    }

    pub fn record_remote_session_start(&self, entry: &RemoteAuditEntry) -> Result<i64> {
        let Some(ref mutex) = self.conn else {
            return Ok(0);
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute(
            "INSERT INTO remote_audit_log (
                session_id, peer_id_full, peer_short_id, peer_nick, role,
                access_level, allow_input, allow_clipboard, started_at_ms,
                ended_at_ms, duration_secs, stop_reason
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                entry.session_id as i64,
                entry.peer_id_full,
                entry.peer_short_id,
                entry.peer_nick,
                entry.role,
                entry.access_level,
                i32::from(entry.allow_input),
                i32::from(entry.allow_clipboard),
                entry.started_at_ms as i64,
                entry.ended_at_ms.map(|v| v as i64),
                entry.duration_secs as i64,
                entry.stop_reason,
            ],
        )?;
        let row_id = guard.last_insert_rowid();
        guard.execute(
            "DELETE FROM remote_audit_log WHERE id NOT IN (SELECT id FROM remote_audit_log ORDER BY id DESC LIMIT ?1)",
            params![MAX_REMOTE_AUDIT_ENTRIES as i64],
        )?;
        Ok(row_id)
    }

    pub fn update_remote_session_permissions(
        &self,
        row_id: i64,
        access_level: &str,
        allow_input: bool,
        allow_clipboard: bool,
    ) -> Result<()> {
        if row_id <= 0 {
            return Ok(());
        }
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute(
            "UPDATE remote_audit_log
             SET access_level = ?1,
                 allow_input = CASE WHEN allow_input != 0 OR ?2 != 0 THEN 1 ELSE 0 END,
                 allow_clipboard = CASE WHEN allow_clipboard != 0 OR ?3 != 0 THEN 1 ELSE 0 END
             WHERE id = ?4",
            params![
                access_level,
                i32::from(allow_input),
                i32::from(allow_clipboard),
                row_id,
            ],
        )?;
        Ok(())
    }

    pub fn finish_remote_session(
        &self,
        row_id: i64,
        ended_at_ms: u64,
        duration_secs: u64,
        stop_reason: &str,
    ) -> Result<()> {
        if row_id <= 0 {
            return Ok(());
        }
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute(
            "UPDATE remote_audit_log
             SET ended_at_ms = ?1, duration_secs = ?2, stop_reason = ?3
             WHERE id = ?4",
            params![
                ended_at_ms as i64,
                duration_secs as i64,
                stop_reason,
                row_id
            ],
        )?;
        Ok(())
    }

    pub fn load_recent_remote_audit(&self, limit: usize) -> Result<Vec<RemoteAuditEntry>> {
        let Some(ref mutex) = self.conn else {
            return Ok(Vec::new());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        let mut stmt = guard.prepare(
            "SELECT id, session_id, peer_id_full, peer_short_id, peer_nick, role,
                    access_level, allow_input, allow_clipboard, started_at_ms,
                    ended_at_ms, duration_secs, stop_reason
             FROM remote_audit_log
             ORDER BY started_at_ms DESC, id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit.max(1) as i64], |row| {
            let sid: i64 = row.get(1)?;
            let ai: i32 = row.get(7)?;
            let ac: i32 = row.get(8)?;
            let start_ms: i64 = row.get(9)?;
            let end_ms: Option<i64> = row.get(10)?;
            let dur: i64 = row.get(11)?;
            Ok(RemoteAuditEntry {
                id: row.get(0)?,
                session_id: sid.max(0) as u64,
                peer_id_full: row.get(2)?,
                peer_short_id: row.get(3)?,
                peer_nick: row.get(4)?,
                role: row.get(5)?,
                access_level: row.get(6)?,
                allow_input: ai != 0,
                allow_clipboard: ac != 0,
                started_at_ms: start_ms.max(0) as u64,
                ended_at_ms: end_ms.map(|v| v.max(0) as u64),
                duration_secs: dur.max(0) as u64,
                stop_reason: row.get(12)?,
            })
        })?;
        let mut out = Vec::new();
        for item in rows.flatten() {
            out.push(item);
        }
        Ok(out)
    }

    pub fn has_message_by_wire(
        &self,
        scope_type: &str,
        scope_name: &str,
        sender_peer_full: &str,
        sender_short: &str,
        wire_msg_id: u64,
    ) -> Result<bool> {
        if wire_msg_id == 0 {
            return Ok(false);
        }
        let Some(ref mutex) = self.conn else {
            return Ok(false);
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        let count: i64 = guard.query_row(
            "SELECT COUNT(*) FROM messages
             WHERE scope_type = ?1 AND scope_name = ?2 AND wire_msg_id = ?3
               AND (
                   (?4 != '' AND (sender_peer_full = ?4 OR (sender_peer_full = '' AND sender_peer_id = ?5)))
                   OR (?4 = '' AND sender_peer_id = ?5)
               )",
            params![
                scope_type,
                scope_name,
                wire_msg_id as i64,
                sender_peer_full,
                sender_short,
            ],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    pub fn load_recent(
        &self,
        scope_type: &str,
        scope_name: &str,
        limit: usize,
    ) -> Result<Vec<StoredMessage>> {
        let Some(ref mutex) = self.conn else {
            return Ok(Vec::new());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;

        let mut stmt = guard.prepare(
            "SELECT id, scope_type, scope_name, sender_peer_id, sender_nick,
                    body, is_system, timestamp_unix_ms, wire_msg_id, is_edited,
                    is_pinned, delivery_status, is_deleted, sender_peer_full, is_starred
             FROM (
                 SELECT * FROM messages
                 WHERE scope_type = ?1 AND scope_name = ?2
                 ORDER BY id DESC
                 LIMIT ?3
             )
             ORDER BY id ASC",
        )?;

        let rows = stmt.query_map(params![scope_type, scope_name, limit as i64], Self::map_row)?;
        let mut result = Vec::new();
        for item in rows {
            result.push(item?);
        }
        Ok(result)
    }

    pub fn load_recent_including(
        &self,
        scope_type: &str,
        scope_name: &str,
        target_db_id: Option<i64>,
        min_limit: usize,
    ) -> Result<Vec<StoredMessage>> {
        let eff_limit = if let Some(tid) = target_db_id
            && tid > 0
            && let Some(ref mutex) = self.conn
        {
            let guard = mutex
                .lock()
                .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
            let count_after: i64 = guard
                .query_row(
                    "SELECT COUNT(*) FROM messages
                     WHERE scope_type = ?1 AND scope_name = ?2 AND id >= ?3",
                    params![scope_type, scope_name, tid],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            usize::try_from(count_after.max(0))
                .unwrap_or(0)
                .saturating_add(20)
                .max(min_limit)
                .min(2000)
        } else {
            min_limit
        };
        self.load_recent(scope_type, scope_name, eff_limit)
    }

    pub fn search_messages(
        &self,
        query: &str,
        scope_filter: Option<(&str, &str)>,
        limit: usize,
    ) -> Result<Vec<StoredMessage>> {
        let Some(ref mutex) = self.conn else {
            return Ok(Vec::new());
        };
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = format!("%{q}%");
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;

        let mut result = Vec::new();
        if let Some((stype, sname)) = scope_filter {
            let mut stmt = guard.prepare(
                "SELECT id, scope_type, scope_name, sender_peer_id, sender_nick,
                        body, is_system, timestamp_unix_ms, wire_msg_id, is_edited,
                        is_pinned, delivery_status, is_deleted, sender_peer_full, is_starred
                 FROM messages
                 WHERE scope_type = ?1 AND scope_name = ?2 AND is_system = 0 AND is_deleted = 0
                   AND (LOWER(body) LIKE ?3 OR LOWER(sender_nick) LIKE ?3)
                 ORDER BY id DESC
                 LIMIT ?4",
            )?;
            let rows =
                stmt.query_map(params![stype, sname, pattern, limit as i64], Self::map_row)?;
            for item in rows {
                result.push(item?);
            }
        } else {
            let mut stmt = guard.prepare(
                "SELECT id, scope_type, scope_name, sender_peer_id, sender_nick,
                        body, is_system, timestamp_unix_ms, wire_msg_id, is_edited,
                        is_pinned, delivery_status, is_deleted, sender_peer_full, is_starred
                 FROM messages
                 WHERE is_system = 0 AND is_deleted = 0
                   AND (LOWER(body) LIKE ?1 OR LOWER(sender_nick) LIKE ?1 OR LOWER(scope_name) LIKE ?1)
                 ORDER BY id DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![pattern, limit as i64], Self::map_row)?;
            for item in rows {
                result.push(item?);
            }
        }
        Ok(result)
    }

    pub fn load_recent_global(&self, limit: usize) -> Result<Vec<StoredMessage>> {
        let Some(ref mutex) = self.conn else {
            return Ok(Vec::new());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        let mut stmt = guard.prepare(
            "SELECT id, scope_type, scope_name, sender_peer_id, sender_nick,
                    body, is_system, timestamp_unix_ms, wire_msg_id, is_edited,
                    is_pinned, delivery_status, is_deleted, sender_peer_full, is_starred
             FROM messages
             WHERE is_system = 0 AND is_deleted = 0
             ORDER BY id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], Self::map_row)?;
        let mut result = Vec::new();
        for item in rows {
            result.push(item?);
        }
        Ok(result)
    }

    pub fn set_message_pinned(&self, id: i64, pinned: bool) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute(
            "UPDATE messages SET is_pinned = ?1 WHERE id = ?2",
            params![i32::from(pinned), id],
        )?;
        Ok(())
    }

    pub fn set_message_pinned_by_wire(
        &self,
        scope_type: &str,
        scope_name: &str,
        target_sender_peer_full: &str,
        target_sender_short: &str,
        wire_msg_id: u64,
        pinned: bool,
    ) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute(
            "UPDATE messages SET is_pinned = ?1
             WHERE scope_type = ?2 AND scope_name = ?3 AND wire_msg_id = ?4
               AND (
                   (?5 != '' AND (sender_peer_full = ?5 OR (sender_peer_full = '' AND sender_peer_id = ?6)))
                   OR (?5 = '' AND (?6 = '' OR sender_peer_id = ?6))
               )",
            params![
                i32::from(pinned),
                scope_type,
                scope_name,
                wire_msg_id as i64,
                target_sender_peer_full,
                target_sender_short,
            ],
        )?;
        Ok(())
    }

    pub fn set_message_starred(&self, id: i64, starred: bool) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute(
            "UPDATE messages SET is_starred = ?1 WHERE id = ?2",
            params![i32::from(starred), id],
        )?;
        Ok(())
    }

    pub fn set_message_starred_by_wire(
        &self,
        scope_type: &str,
        scope_name: &str,
        target_sender_peer_full: &str,
        target_sender_short: &str,
        wire_msg_id: u64,
        starred: bool,
    ) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute(
            "UPDATE messages SET is_starred = ?1
             WHERE scope_type = ?2 AND scope_name = ?3 AND wire_msg_id = ?4
               AND (
                   (?5 != '' AND (sender_peer_full = ?5 OR (sender_peer_full = '' AND sender_peer_id = ?6)))
                   OR (?5 = '' AND (?6 = '' OR sender_peer_id = ?6))
               )",
            params![
                i32::from(starred),
                scope_type,
                scope_name,
                wire_msg_id as i64,
                target_sender_peer_full,
                target_sender_short,
            ],
        )?;
        Ok(())
    }

    pub fn load_pinned(&self, scope_type: &str, scope_name: &str) -> Result<Vec<StoredMessage>> {
        let Some(ref mutex) = self.conn else {
            return Ok(Vec::new());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        let mut stmt = guard.prepare(
            "SELECT id, scope_type, scope_name, sender_peer_id, sender_nick,
                    body, is_system, timestamp_unix_ms, wire_msg_id, is_edited,
                    is_pinned, delivery_status, is_deleted, sender_peer_full, is_starred
             FROM messages
             WHERE scope_type = ?1 AND scope_name = ?2 AND is_pinned = 1 AND is_deleted = 0
             ORDER BY id DESC
             LIMIT 25",
        )?;
        let rows = stmt.query_map(params![scope_type, scope_name], Self::map_row)?;
        let mut result = Vec::new();
        for item in rows {
            result.push(item?);
        }
        Ok(result)
    }

    pub fn set_delivery_status_by_wire(
        &self,
        scope_peer_short: &str,
        local_sender_full: &str,
        local_sender_short: &str,
        wire_msg_id: u64,
        status: u8,
    ) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute(
            "UPDATE messages SET delivery_status = ?1
             WHERE scope_type = 'private' AND scope_name = ?2 AND wire_msg_id = ?3
               AND (
                   (?4 != '' AND (sender_peer_full = ?4 OR (sender_peer_full = '' AND sender_peer_id = ?5)))
                   OR (?4 = '' AND sender_peer_id = ?5)
               )",
            params![
                i32::from(status),
                scope_peer_short,
                wire_msg_id as i64,
                local_sender_full,
                local_sender_short,
            ],
        )?;
        Ok(())
    }

    pub fn enqueue_outbox(
        &self,
        target_peer_id: &str,
        wire_msg_id: u64,
        body: &str,
        reply_to_msg_id: Option<u64>,
        created_at_ms: u64,
    ) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute(
            "INSERT INTO pending_outbox (
                target_peer_id, wire_msg_id, body, reply_to_msg_id, created_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                target_peer_id,
                wire_msg_id as i64,
                body,
                reply_to_msg_id.map(|v| v as i64),
                created_at_ms as i64,
            ],
        )?;
        Ok(())
    }

    pub fn load_outbox_for_peer(&self, target_peer_id: &str) -> Result<Vec<PendingOutboxEntry>> {
        let Some(ref mutex) = self.conn else {
            return Ok(Vec::new());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        let mut stmt = guard.prepare(
            "SELECT id, target_peer_id, wire_msg_id, body, reply_to_msg_id, created_at_ms
             FROM pending_outbox
             WHERE target_peer_id = ?1
             ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![target_peer_id], |row| {
            let wire: i64 = row.get(2)?;
            let reply: Option<i64> = row.get(4)?;
            let created: i64 = row.get(5)?;
            Ok(PendingOutboxEntry {
                id: row.get(0)?,
                target_peer_id: row.get(1)?,
                wire_msg_id: wire.max(0) as u64,
                body: row.get(3)?,
                reply_to_msg_id: reply.map(|v| v.max(0) as u64),
                created_at_ms: created.max(0) as u64,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn remove_outbox_by_wire(&self, target_peer_id: &str, wire_msg_id: u64) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute(
            "DELETE FROM pending_outbox WHERE target_peer_id = ?1 AND wire_msg_id = ?2",
            params![target_peer_id, wire_msg_id as i64],
        )?;
        Ok(())
    }

    pub fn toggle_reaction(
        &self,
        scope_type: &str,
        scope_name: &str,
        target_sender_peer_id: &str,
        wire_msg_id: u64,
        reactor_peer_id: &str,
        emoji: &str,
    ) -> Result<bool> {
        let Some(ref mutex) = self.conn else {
            return Ok(true);
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        let exists: i64 = guard.query_row(
            "SELECT COUNT(*) FROM message_reactions
             WHERE scope_type = ?1 AND scope_name = ?2 AND target_sender_peer_id = ?3
               AND wire_msg_id = ?4 AND sender_peer_id = ?5 AND emoji = ?6",
            params![
                scope_type,
                scope_name,
                target_sender_peer_id,
                wire_msg_id as i64,
                reactor_peer_id,
                emoji
            ],
            |row| row.get(0),
        )?;
        if exists > 0 {
            guard.execute(
                "DELETE FROM message_reactions
                 WHERE scope_type = ?1 AND scope_name = ?2 AND target_sender_peer_id = ?3
                   AND wire_msg_id = ?4 AND sender_peer_id = ?5 AND emoji = ?6",
                params![
                    scope_type,
                    scope_name,
                    target_sender_peer_id,
                    wire_msg_id as i64,
                    reactor_peer_id,
                    emoji
                ],
            )?;
            Ok(false)
        } else {
            guard.execute(
                "DELETE FROM message_reactions
                 WHERE scope_type = ?1 AND scope_name = ?2 AND target_sender_peer_id = ?3
                   AND wire_msg_id = ?4 AND sender_peer_id = ?5",
                params![
                    scope_type,
                    scope_name,
                    target_sender_peer_id,
                    wire_msg_id as i64,
                    reactor_peer_id
                ],
            )?;
            guard.execute(
                "INSERT INTO message_reactions (
                    scope_type, scope_name, target_sender_peer_id, wire_msg_id, sender_peer_id, emoji
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    scope_type,
                    scope_name,
                    target_sender_peer_id,
                    wire_msg_id as i64,
                    reactor_peer_id,
                    emoji
                ],
            )?;
            Ok(true)
        }
    }

    pub fn load_reactions_for_scope(
        &self,
        scope_type: &str,
        scope_name: &str,
        self_peer_id: &str,
    ) -> Result<HashMap<(String, u64), Vec<ReactionSummary>>> {
        let Some(ref mutex) = self.conn else {
            return Ok(HashMap::new());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        let mut stmt = guard.prepare(
            "SELECT target_sender_peer_id, wire_msg_id, emoji, sender_peer_id
             FROM message_reactions
             WHERE scope_type = ?1 AND scope_name = ?2
             ORDER BY rowid ASC",
        )?;
        let mut grouped: HashMap<(String, u64), Vec<ReactionSummary>> = HashMap::new();
        let rows = stmt.query_map(params![scope_type, scope_name], |row| {
            let target_sender: String = row.get(0)?;
            let wire: i64 = row.get(1)?;
            let emoji: String = row.get(2)?;
            let reactor: String = row.get(3)?;
            Ok((target_sender, wire.max(0) as u64, emoji, reactor))
        })?;
        for item in rows {
            let (target_sender, wire, emoji, reactor) = item?;
            let list = grouped.entry((target_sender, wire)).or_default();
            if let Some(found) = list.iter_mut().find(|r| r.emoji == emoji) {
                found.count += 1;
                if reactor == self_peer_id {
                    found.includes_self = true;
                }
            } else {
                list.push(ReactionSummary {
                    emoji,
                    count: 1,
                    includes_self: reactor == self_peer_id,
                });
            }
        }
        Ok(grouped)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_poll(
        &self,
        poll_id: &str,
        scope_type: &str,
        scope_name: &str,
        creator_peer_id: &str,
        creator_nick: &str,
        question: &str,
        options: &[String],
        allow_multiple: bool,
        created_at_ms: u64,
    ) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let opts_json = encode_string_list_json(options);
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute(
            "INSERT OR IGNORE INTO polls (
                poll_id, scope_type, scope_name, creator_peer_id, creator_nick,
                question, options_json, allow_multiple, closed, created_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9)",
            params![
                poll_id,
                scope_type,
                scope_name,
                creator_peer_id,
                creator_nick,
                question,
                opts_json,
                i32::from(allow_multiple),
                created_at_ms as i64,
            ],
        )?;
        Ok(())
    }

    pub fn cast_poll_vote(
        &self,
        poll_id: &str,
        voter_peer_id: &str,
        option_index: u32,
    ) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        let (allow_multiple, options_json): (i32, String) = guard
            .query_row(
                "SELECT allow_multiple, options_json FROM polls WHERE poll_id = ?1",
                params![poll_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap_or((0, String::new()));

        let option_count = decode_string_list_json(&options_json).len();
        if option_count == 0 || (option_index as usize) >= option_count {
            return Ok(());
        }

        let already: i64 = guard.query_row(
            "SELECT COUNT(*) FROM poll_votes
             WHERE poll_id = ?1 AND voter_peer_id = ?2 AND option_index = ?3",
            params![poll_id, voter_peer_id, option_index as i64],
            |row| row.get(0),
        )?;

        if already > 0 {
            guard.execute(
                "DELETE FROM poll_votes
                 WHERE poll_id = ?1 AND voter_peer_id = ?2 AND option_index = ?3",
                params![poll_id, voter_peer_id, option_index as i64],
            )?;
            return Ok(());
        }

        if allow_multiple == 0 {
            guard.execute(
                "DELETE FROM poll_votes WHERE poll_id = ?1 AND voter_peer_id = ?2",
                params![poll_id, voter_peer_id],
            )?;
        }

        guard.execute(
            "INSERT OR IGNORE INTO poll_votes (poll_id, voter_peer_id, option_index)
             VALUES (?1, ?2, ?3)",
            params![poll_id, voter_peer_id, option_index as i64],
        )?;
        Ok(())
    }

    pub fn load_poll(&self, poll_id: &str, self_peer_id: &str) -> Result<Option<PollRecord>> {
        let Some(ref mutex) = self.conn else {
            return Ok(None);
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        let row_opt = guard.query_row(
            "SELECT poll_id, scope_type, scope_name, creator_peer_id, creator_nick,
                    question, options_json, allow_multiple, closed, created_at_ms
             FROM polls WHERE poll_id = ?1",
            params![poll_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, i32>(7)? != 0,
                    row.get::<_, i32>(8)? != 0,
                    row.get::<_, i64>(9)?.max(0) as u64,
                ))
            },
        );
        let Ok((
            pid,
            scope_type,
            scope_name,
            creator_peer_id,
            creator_nick,
            question,
            options_json,
            allow_multiple,
            closed,
            created_at_ms,
        )) = row_opt
        else {
            return Ok(None);
        };

        let raw_opts = decode_string_list_json(&options_json);
        let mut options: Vec<PollOptionRecord> = raw_opts
            .into_iter()
            .map(|text| PollOptionRecord {
                text,
                votes: 0,
                voted_by_self: false,
            })
            .collect();

        let mut stmt = guard
            .prepare("SELECT option_index, voter_peer_id FROM poll_votes WHERE poll_id = ?1")?;
        let votes = stmt.query_map(params![&pid], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut total_votes = 0usize;
        for v in votes {
            let (idx, voter) = v?;
            if let Ok(u) = usize::try_from(idx)
                && let Some(opt) = options.get_mut(u)
            {
                opt.votes += 1;
                total_votes += 1;
                if voter == self_peer_id {
                    opt.voted_by_self = true;
                }
            }
        }

        Ok(Some(PollRecord {
            poll_id: pid,
            scope_type,
            scope_name,
            creator_peer_id,
            creator_nick,
            question,
            options,
            allow_multiple,
            closed,
            total_votes,
            created_at_ms,
        }))
    }

    pub fn update_message_body(&self, id: i64, new_body: &str) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute(
            "UPDATE messages SET body = ?1, is_edited = 1 WHERE id = ?2",
            params![new_body, id],
        )?;
        Ok(())
    }

    pub fn update_message_by_wire(
        &self,
        sender_peer_full: &str,
        sender_short: &str,
        wire_msg_id: u64,
        new_body: &str,
    ) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute(
            "UPDATE messages SET body = ?1, is_edited = 1
             WHERE wire_msg_id = ?2
               AND (
                   (?3 != '' AND (sender_peer_full = ?3 OR (sender_peer_full = '' AND sender_peer_id = ?4)))
                   OR (?3 = '' AND sender_peer_id = ?4)
               )",
            params![
                new_body,
                wire_msg_id as i64,
                sender_peer_full,
                sender_short,
            ],
        )?;
        Ok(())
    }

    pub fn mark_message_deleted(&self, id: i64, placeholder_body: &str) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        if let Ok((scope_type, scope_name, wire_msg_id, sender_peer_full, sender_peer_id)) = guard
            .query_row(
                "SELECT scope_type, scope_name, wire_msg_id, sender_peer_full, sender_peer_id
                 FROM messages WHERE id = ?1",
                params![id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                    ))
                },
            )
            && wire_msg_id > 0
        {
            let _ = guard.execute(
                "DELETE FROM message_reactions
                 WHERE scope_type = ?1 AND scope_name = ?2 AND wire_msg_id = ?3
                   AND (target_sender_peer_id = ?4 OR target_sender_peer_id = ?5 OR target_sender_peer_id = '')",
                params![
                    scope_type,
                    scope_name,
                    wire_msg_id,
                    sender_peer_full,
                    sender_peer_id
                ],
            );
        }
        guard.execute(
            "UPDATE messages
             SET body = ?1, is_deleted = 1, is_pinned = 0, is_starred = 0, is_edited = 0
             WHERE id = ?2",
            params![placeholder_body, id],
        )?;
        Ok(())
    }

    pub fn mark_message_deleted_by_wire(
        &self,
        sender_peer_full: &str,
        sender_short: &str,
        wire_msg_id: u64,
        placeholder_body: &str,
    ) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        let _ = guard.execute(
            "DELETE FROM message_reactions
             WHERE wire_msg_id = ?1
               AND (target_sender_peer_id = ?2 OR target_sender_peer_id = ?3 OR target_sender_peer_id = '')",
            params![wire_msg_id as i64, sender_peer_full, sender_short],
        );
        guard.execute(
            "UPDATE messages
             SET body = ?1, is_deleted = 1, is_pinned = 0, is_starred = 0, is_edited = 0
             WHERE wire_msg_id = ?2
               AND (
                   (?3 != '' AND (sender_peer_full = ?3 OR (sender_peer_full = '' AND sender_peer_id = ?4)))
                   OR (?3 = '' AND sender_peer_id = ?4)
               )",
            params![
                placeholder_body,
                wire_msg_id as i64,
                sender_peer_full,
                sender_short,
            ],
        )?;
        Ok(())
    }

    pub fn delete_message(&self, id: i64) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute("DELETE FROM messages WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn delete_message_by_wire(
        &self,
        sender_peer_full: &str,
        sender_short: &str,
        wire_msg_id: u64,
    ) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute(
            "DELETE FROM messages
             WHERE wire_msg_id = ?1
               AND (
                   (?2 != '' AND (sender_peer_full = ?2 OR (sender_peer_full = '' AND sender_peer_id = ?3)))
                   OR (?2 = '' AND sender_peer_id = ?3)
               )",
            params![wire_msg_id as i64, sender_peer_full, sender_short],
        )?;
        Ok(())
    }

    pub fn clear_scope(&self, scope_type: &str, scope_name: &str) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute(
            "DELETE FROM messages WHERE scope_type = ?1 AND scope_name = ?2",
            params![scope_type, scope_name],
        )?;
        Ok(())
    }
}

fn encode_string_list_json(items: &[String]) -> String {
    let mut out = String::from("[");
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push('"');
        for ch in item.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if c.is_control() => {
                    let code = c as u32;
                    let _ = std::fmt::Write::write_fmt(&mut out, format_args!("\\u{code:04x}"));
                }
                c => out.push(c),
            }
        }
        out.push('"');
    }
    out.push(']');
    out
}

fn decode_string_list_json(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut chars = trimmed[1..trimmed.len() - 1].chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() || c == ',' {
            chars.next();
            continue;
        }
        if c != '"' {
            return Vec::new();
        }
        chars.next();
        let mut item = String::new();
        let mut closed = false;
        while let Some(ch) = chars.next() {
            match ch {
                '"' => {
                    closed = true;
                    break;
                }
                '\\' => match chars.next() {
                    Some('"') => item.push('"'),
                    Some('\\') => item.push('\\'),
                    Some('/') => item.push('/'),
                    Some('n') => item.push('\n'),
                    Some('r') => item.push('\r'),
                    Some('t') => item.push('\t'),
                    Some('b') => item.push('\u{0008}'),
                    Some('f') => item.push('\u{000c}'),
                    Some('u') => {
                        let mut hex = String::with_capacity(4);
                        for _ in 0..4 {
                            if let Some(h) = chars.next() {
                                hex.push(h);
                            }
                        }
                        if hex.len() == 4
                            && let Ok(code) = u32::from_str_radix(&hex, 16)
                            && let Some(decoded) = char::from_u32(code)
                        {
                            item.push(decoded);
                        }
                    }
                    Some(other) => item.push(other),
                    None => return Vec::new(),
                },
                other => item.push(other),
            }
        }
        if !closed {
            return Vec::new();
        }
        out.push(item);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_edits_deletes_and_prunes_history() {
        let store = HistoryStore::open_in_memory(3).expect("db en memoria");
        for i in 1..=5 {
            store
                .insert_message(&StoredMessage {
                    id: 0,
                    wire_msg_id: 100 + i,
                    scope_type: "channel".to_string(),
                    scope_name: "#Main".to_string(),
                    sender_peer_id: "abcd".to_string(),
                    sender_peer_full: "abcd_full".to_string(),
                    sender_nick: "Nodo1".to_string(),
                    body: format!("msg {i}"),
                    is_system: false,
                    is_edited: false,
                    is_pinned: false,
                    is_starred: false,
                    is_deleted: false,
                    delivery_status: DELIVERY_SENT,
                    timestamp_unix_ms: i,
                })
                .expect("insert");
        }
        let recent = store.load_recent("channel", "#Main", 10).expect("load");
        assert_eq!(recent.len(), 3);
        assert_eq!(recent[0].body, "msg 3");
        assert_eq!(recent[2].body, "msg 5");

        store
            .update_message_body(recent[0].id, "msg 3 editado")
            .expect("edit");
        store.delete_message(recent[1].id).expect("delete");
        let after = store.load_recent("channel", "#Main", 10).expect("reload");
        assert_eq!(after.len(), 2);
        assert_eq!(after[0].body, "msg 3 editado");
        assert!(after[0].is_edited);
    }

    #[test]
    fn supports_search_pins_reactions_outbox_and_polls() {
        let store = HistoryStore::open_in_memory(100).expect("db");
        let full1 = "peer1_full_hex";
        let id = store
            .insert_message(&StoredMessage {
                wire_msg_id: 501,
                scope_type: "channel".to_string(),
                scope_name: "#Main".to_string(),
                sender_peer_id: "peer1".to_string(),
                sender_peer_full: full1.to_string(),
                sender_nick: "William".to_string(),
                body: "Reunión de arquitectura LAN".to_string(),
                delivery_status: DELIVERY_QUEUED,
                timestamp_unix_ms: 1000,
                ..Default::default()
            })
            .expect("insert");

        assert!(
            store
                .has_message_by_wire("channel", "#Main", full1, "peer1", 501)
                .expect("dedup match")
        );
        assert!(
            !store
                .has_message_by_wire("channel", "#Main", "other_full", "peer2", 501)
                .expect("other peer not matched")
        );

        let hits = store
            .search_messages("arquitectura", None, 10)
            .expect("search");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, id);

        store.set_message_pinned(id, true).expect("pin");
        let pinned = store.load_pinned("channel", "#Main").expect("pinned");
        assert_eq!(pinned.len(), 1);

        assert!(
            store
                .toggle_reaction("channel", "#Main", full1, 501, "peer1", "👍")
                .expect("react")
        );
        let map = store
            .load_reactions_for_scope("channel", "#Main", "peer1")
            .expect("load react");
        assert_eq!(
            lookup_reactions(&map, full1, "peer1", 501)
                .first()
                .map(|r| r.count),
            Some(1)
        );

        store
            .enqueue_outbox("peer2", 501, "Hola offline", None, 1000)
            .expect("enqueue");
        assert_eq!(
            store.load_outbox_for_peer("peer2").expect("outbox").len(),
            1
        );
        store.remove_outbox_by_wire("peer2", 501).expect("remove");
        assert_eq!(
            store.load_outbox_for_peer("peer2").expect("outbox").len(),
            0
        );

        store
            .create_poll(
                "poll_1",
                "channel",
                "#Main",
                "peer1",
                "William",
                "¿Hora de reunión?",
                &["10:00".to_string(), "16:00".to_string()],
                false,
                1000,
            )
            .expect("poll");
        store.cast_poll_vote("poll_1", "peer1", 1).expect("vote");
        let poll = store
            .load_poll("poll_1", "peer1")
            .expect("load poll")
            .unwrap();
        assert_eq!(poll.total_votes, 1);
        assert_eq!(poll.options[1].votes, 1);
        assert!(poll.options[1].voted_by_self);

        // Test voting first and last options on a 3-option poll
        store
            .create_poll(
                "poll_multi_opt",
                "channel",
                "#Main",
                "peer1",
                "William",
                "¿Color favorito?",
                &["Rojo".to_string(), "Verde".to_string(), "Azul".to_string()],
                false,
                1000,
            )
            .expect("poll multi");
        // Vote first option (index 0)
        store
            .cast_poll_vote("poll_multi_opt", "peer1", 0)
            .expect("vote first");
        let p_first = store.load_poll("poll_multi_opt", "peer1").unwrap().unwrap();
        assert_eq!(p_first.options[0].votes, 1);
        assert!(p_first.options[0].voted_by_self);
        assert_eq!(p_first.options[1].votes, 0);
        assert_eq!(p_first.options[2].votes, 0);

        // Vote last option (index 2)
        store
            .cast_poll_vote("poll_multi_opt", "peer1", 2)
            .expect("vote last");
        let p_last = store.load_poll("poll_multi_opt", "peer1").unwrap().unwrap();
        assert_eq!(p_last.options[0].votes, 0);
        assert_eq!(p_last.options[1].votes, 0);
        assert_eq!(p_last.options[2].votes, 1);
        assert!(p_last.options[2].voted_by_self);

        // Out-of-range option index must be ignored cleanly
        store
            .cast_poll_vote("poll_multi_opt", "peer1", 99)
            .expect("ignore out of range");
        let p_same = store.load_poll("poll_multi_opt", "peer1").unwrap().unwrap();
        assert_eq!(p_same.options[2].votes, 1);

        let sample = vec![
            "Opción \"A\" \\ B".to_string(),
            "Línea 1\nLínea 2".to_string(),
        ];
        assert_eq!(
            decode_string_list_json(&encode_string_list_json(&sample)),
            sample
        );

        for idx in 0..12 {
            store
                .insert_message(&StoredMessage {
                    id: 0,
                    scope_type: "channel".to_string(),
                    scope_name: "#Main".to_string(),
                    sender_peer_id: "peer1".to_string(),
                    sender_peer_full: full1.to_string(),
                    sender_nick: "William".to_string(),
                    body: format!("Historial #{idx}"),
                    is_system: false,
                    timestamp_unix_ms: 2000 + idx,
                    wire_msg_id: 900 + idx,
                    is_edited: false,
                    is_pinned: false,
                    is_starred: false,
                    is_deleted: false,
                    delivery_status: 1,
                })
                .expect("hist insert");
        }
        let found_old = store
            .search_messages("Historial #0", Some(("channel", "#Main")), 5)
            .expect("search old");
        let old_id = found_old[0].id;
        let loaded_with_target = store
            .load_recent_including("channel", "#Main", Some(old_id), 3)
            .expect("load including");
        assert!(loaded_with_target.iter().any(|m| m.id == old_id));

        store
            .mark_message_deleted(id, "Eliminaste este mensaje")
            .expect("soft delete");
        let after_soft = store
            .load_recent("channel", "#Main", 50)
            .expect("load soft");
        let tomb = after_soft.iter().find(|m| m.id == id).expect("tombstone");
        assert!(tomb.is_deleted);
        assert!(!tomb.is_pinned);
        assert_eq!(tomb.body, "Eliminaste este mensaje");
        assert!(
            store
                .search_messages("Eliminaste", None, 10)
                .expect("search deleted")
                .is_empty()
        );
    }

    #[test]
    fn cross_peer_wire_id_collision_is_isolated_across_edits_pins_deletes_and_reactions() {
        let store = HistoryStore::open_in_memory(100).expect("db");
        let full_a = "aaaa000000000000000000000000000000000000000000000000000000000001";
        let full_b = "bbbb000000000000000000000000000000000000000000000000000000000002";

        store
            .insert_message(&StoredMessage {
                wire_msg_id: 500,
                scope_type: "channel".to_string(),
                scope_name: "#Main".to_string(),
                sender_peer_id: "aaaa0000".to_string(),
                sender_peer_full: full_a.to_string(),
                sender_nick: "Alice".to_string(),
                body: "Mensaje de Alice".to_string(),
                timestamp_unix_ms: 1000,
                delivery_status: DELIVERY_SENT,
                ..Default::default()
            })
            .expect("insert A");

        store
            .insert_message(&StoredMessage {
                wire_msg_id: 500,
                scope_type: "channel".to_string(),
                scope_name: "#Main".to_string(),
                sender_peer_id: "bbbb0000".to_string(),
                sender_peer_full: full_b.to_string(),
                sender_nick: "Bob".to_string(),
                body: "Mensaje de Bob".to_string(),
                timestamp_unix_ms: 1001,
                delivery_status: DELIVERY_SENT,
                ..Default::default()
            })
            .expect("insert B");

        store
            .toggle_reaction("channel", "#Main", full_a, 500, "alice", "🔥")
            .expect("react A");
        store
            .toggle_reaction("channel", "#Main", full_b, 500, "alice", "👍")
            .expect("react B");

        let reactions = store
            .load_reactions_for_scope("channel", "#Main", "alice")
            .expect("reactions");
        assert_eq!(
            lookup_reactions(&reactions, full_a, "aaaa0000", 500)
                .first()
                .map(|r| r.emoji.as_str()),
            Some("🔥")
        );
        assert_eq!(
            lookup_reactions(&reactions, full_b, "bbbb0000", 500)
                .first()
                .map(|r| r.emoji.as_str()),
            Some("👍")
        );

        store
            .update_message_by_wire(full_a, "aaaa0000", 500, "Mensaje de Alice editado")
            .expect("edit A");
        store
            .set_message_pinned_by_wire("channel", "#Main", full_a, "aaaa0000", 500, true)
            .expect("pin A");

        let rows = store.load_recent("channel", "#Main", 10).expect("load");
        let row_a = rows
            .iter()
            .find(|r| r.sender_peer_full == full_a)
            .expect("A");
        let row_b = rows
            .iter()
            .find(|r| r.sender_peer_full == full_b)
            .expect("B");
        assert_eq!(row_a.body, "Mensaje de Alice editado");
        assert!(row_a.is_edited);
        assert!(row_a.is_pinned);
        assert_eq!(row_b.body, "Mensaje de Bob");
        assert!(!row_b.is_edited);
        assert!(!row_b.is_pinned);

        store
            .mark_message_deleted_by_wire(full_a, "aaaa0000", 500, "Eliminado")
            .expect("delete A");
        let rows_after = store
            .load_recent("channel", "#Main", 10)
            .expect("load after");
        let row_a = rows_after
            .iter()
            .find(|r| r.sender_peer_full == full_a)
            .expect("A");
        let row_b = rows_after
            .iter()
            .find(|r| r.sender_peer_full == full_b)
            .expect("B");
        assert!(row_a.is_deleted);
        assert!(!row_b.is_deleted);
        assert_eq!(row_b.body, "Mensaje de Bob");

        let reactions_after = store
            .load_reactions_for_scope("channel", "#Main", "alice")
            .expect("reactions after");
        assert!(lookup_reactions(&reactions_after, full_a, "aaaa0000", 500).is_empty());
        assert_eq!(
            lookup_reactions(&reactions_after, full_b, "bbbb0000", 500)
                .first()
                .map(|r| r.emoji.as_str()),
            Some("👍")
        );
    }

    #[test]
    fn migrates_legacy_v1_schema_preserving_messages_and_reactions() {
        let conn = Connection::open_in_memory().expect("mem db");
        conn.execute_batch(
            "
            CREATE TABLE messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                scope_type TEXT NOT NULL,
                scope_name TEXT NOT NULL,
                sender_peer_id TEXT NOT NULL,
                sender_nick TEXT NOT NULL,
                body TEXT NOT NULL,
                is_system INTEGER NOT NULL,
                timestamp_unix_ms INTEGER NOT NULL,
                wire_msg_id INTEGER NOT NULL DEFAULT 0,
                is_edited INTEGER NOT NULL DEFAULT 0,
                is_pinned INTEGER NOT NULL DEFAULT 0,
                is_deleted INTEGER NOT NULL DEFAULT 0,
                delivery_status INTEGER NOT NULL DEFAULT 1
            );
            CREATE TABLE message_reactions (
                scope_type TEXT NOT NULL,
                scope_name TEXT NOT NULL,
                wire_msg_id INTEGER NOT NULL,
                sender_peer_id TEXT NOT NULL,
                emoji TEXT NOT NULL,
                PRIMARY KEY (scope_type, scope_name, wire_msg_id, sender_peer_id, emoji)
            );
            INSERT INTO messages (
                scope_type, scope_name, sender_peer_id, sender_nick, body, is_system, timestamp_unix_ms, wire_msg_id
            ) VALUES ('channel', '#Main', 'legacy01', 'LegacyUser', 'Hola desde v1', 0, 12345, 77);
            INSERT INTO message_reactions (
                scope_type, scope_name, wire_msg_id, sender_peer_id, emoji
            ) VALUES ('channel', '#Main', 77, 'legacy01', '🎉');
            ",
        )
        .expect("seed v1");

        HistoryStore::init_schema(&conn).expect("migrate v1 -> v2");
        let store = HistoryStore {
            conn: Some(Arc::new(Mutex::new(conn))),
            max_messages: 100,
        };

        let msgs = store.load_recent("channel", "#Main", 10).expect("load v2");
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].body, "Hola desde v1");
        assert_eq!(msgs[0].sender_peer_id, "legacy01");
        assert_eq!(msgs[0].sender_peer_full, "");

        assert!(
            store
                .has_message_by_wire("channel", "#Main", "legacy01_full", "legacy01", 77)
                .expect("legacy dedup")
        );

        let reactions = store
            .load_reactions_for_scope("channel", "#Main", "legacy01")
            .expect("load reactions v2");
        assert_eq!(
            lookup_reactions(&reactions, "", "legacy01", 77)
                .first()
                .map(|r| r.emoji.as_str()),
            Some("🎉")
        );
        assert!(!msgs[0].is_starred);
        store
            .set_message_starred(msgs[0].id, true)
            .expect("star legacy msg");
        let reloaded = store.load_recent("channel", "#Main", 10).expect("reload");
        assert!(reloaded[0].is_starred);
        store
            .set_message_starred_by_wire("channel", "#Main", "", "legacy01", 77, false)
            .expect("unstar by wire");
        let reloaded2 = store.load_recent("channel", "#Main", 10).expect("reload 2");
        assert!(!reloaded2[0].is_starred);
    }

    #[test]
    fn remote_audit_log_records_escalates_finishes_and_rotates() {
        let store = HistoryStore::open_in_memory(100).expect("db");
        let row_id = store
            .record_remote_session_start(&RemoteAuditEntry {
                id: 0,
                session_id: 7,
                peer_id_full: "abcd123400000000000000000000000000000000000000000000000000000001"
                    .to_string(),
                peer_short_id: "abcd1234".to_string(),
                peer_nick: "Lenovo".to_string(),
                role: "sharer".to_string(),
                access_level: "view_only".to_string(),
                allow_input: false,
                allow_clipboard: false,
                started_at_ms: 10_000,
                ended_at_ms: None,
                duration_secs: 0,
                stop_reason: String::new(),
            })
            .expect("insert audit");
        assert!(row_id > 0);

        // Escalado a control remoto persiste ambos flags y nivel de acceso.
        store
            .update_remote_session_permissions(row_id, "control_input", true, false)
            .expect("escalate input");
        store
            .update_remote_session_permissions(row_id, "control_input_clipboard", true, true)
            .expect("escalate clipboard");
        store
            .finish_remote_session(row_id, 75_000, 65, "detenida con Ctrl+Alt+Fin")
            .expect("finish audit");

        let rows = store.load_recent_remote_audit(10).expect("load audit");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].peer_nick, "Lenovo");
        assert_eq!(rows[0].peer_short_id, "abcd1234");
        assert_eq!(rows[0].role, "sharer");
        assert_eq!(rows[0].access_level, "control_input_clipboard");
        assert!(rows[0].allow_input);
        assert!(rows[0].allow_clipboard);
        assert_eq!(rows[0].ended_at_ms, Some(75_000));
        assert_eq!(rows[0].duration_secs, 65);
        assert_eq!(rows[0].stop_reason, "detenida con Ctrl+Alt+Fin");

        // Verificar rotación automática en MAX_REMOTE_AUDIT_ENTRIES.
        for i in 0..MAX_REMOTE_AUDIT_ENTRIES + 5 {
            store
                .record_remote_session_start(&RemoteAuditEntry {
                    id: 0,
                    session_id: i as u64,
                    peer_id_full: format!("full_{i}"),
                    peer_short_id: format!("p{i:04}"),
                    peer_nick: format!("Equipo {i}"),
                    role: "viewer".to_string(),
                    access_level: "view_only".to_string(),
                    allow_input: false,
                    allow_clipboard: false,
                    started_at_ms: 100_000 + i as u64,
                    ended_at_ms: Some(105_000 + i as u64),
                    duration_secs: 5,
                    stop_reason: "finalizada por el usuario".to_string(),
                })
                .expect("rotate insert");
        }
        let all = store
            .load_recent_remote_audit(MAX_REMOTE_AUDIT_ENTRIES + 50)
            .expect("load rotated");
        assert_eq!(all.len(), MAX_REMOTE_AUDIT_ENTRIES);
        assert_eq!(
            all[0].peer_nick,
            format!("Equipo {}", MAX_REMOTE_AUDIT_ENTRIES + 4)
        );
    }
}
