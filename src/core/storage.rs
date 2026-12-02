use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct StoredMessage {
    pub id: i64,
    pub wire_msg_id: u64,
    pub scope_type: String,
    pub scope_name: String,
    pub sender_peer_id: String,
    pub sender_nick: String,
    pub body: String,
    pub is_system: bool,
    pub is_edited: bool,
    pub timestamp_unix_ms: u64,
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
                is_edited INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_messages_scope
                ON messages (scope_type, scope_name, id);
            ",
        )
        .context("Error inicializando esquema SQLite de historial")?;

        let mut has_wire = false;
        let mut has_edited = false;
        {
            let mut stmt = conn.prepare("PRAGMA table_info(messages)")?;
            let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
            for name in cols.flatten() {
                if name == "wire_msg_id" {
                    has_wire = true;
                } else if name == "is_edited" {
                    has_edited = true;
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
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_messages_wire ON messages (sender_peer_id, wire_msg_id)",
            [],
        )?;
        Ok(())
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
                body, is_system, timestamp_unix_ms, wire_msg_id, is_edited
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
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
            ],
        )?;
        let row_id = guard.last_insert_rowid();

        guard.execute(
            "DELETE FROM messages WHERE id NOT IN (SELECT id FROM messages ORDER BY id DESC LIMIT ?1)",
            params![self.max_messages as i64],
        )?;
        Ok(row_id)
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
                    body, is_system, timestamp_unix_ms, wire_msg_id, is_edited
             FROM (
                 SELECT * FROM messages
                 WHERE scope_type = ?1 AND scope_name = ?2
                 ORDER BY id DESC
                 LIMIT ?3
             )
             ORDER BY id ASC",
        )?;

        let rows = stmt.query_map(params![scope_type, scope_name, limit as i64], |row| {
            let is_sys: i32 = row.get(6)?;
            let ts: i64 = row.get(7)?;
            let wire: i64 = row.get(8)?;
            let edited: i32 = row.get(9)?;
            Ok(StoredMessage {
                id: row.get(0)?,
                scope_type: row.get(1)?,
                scope_name: row.get(2)?,
                sender_peer_id: row.get(3)?,
                sender_nick: row.get(4)?,
                body: row.get(5)?,
                is_system: is_sys != 0,
                timestamp_unix_ms: ts.max(0) as u64,
                wire_msg_id: wire.max(0) as u64,
                is_edited: edited != 0,
            })
        })?;

        let mut result = Vec::new();
        for item in rows {
            result.push(item?);
        }
        Ok(result)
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
        sender_peer_id: &str,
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
             WHERE sender_peer_id = ?2 AND wire_msg_id = ?3",
            params![new_body, sender_peer_id, wire_msg_id as i64],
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

    pub fn delete_message_by_wire(&self, sender_peer_id: &str, wire_msg_id: u64) -> Result<()> {
        let Some(ref mutex) = self.conn else {
            return Ok(());
        };
        let guard = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex de SQLite envenenado"))?;
        guard.execute(
            "DELETE FROM messages WHERE sender_peer_id = ?1 AND wire_msg_id = ?2",
            params![sender_peer_id, wire_msg_id as i64],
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
                    sender_nick: "Nodo1".to_string(),
                    body: format!("msg {i}"),
                    is_system: false,
                    is_edited: false,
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
}
