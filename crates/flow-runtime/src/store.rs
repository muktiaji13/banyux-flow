use std::collections::BTreeMap;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection as SqlConnection};
use serde::{Deserialize, Serialize};

use flow_core::config::default_data_dir;
use flow_core::schema::{redact_secrets_in_text, WorkflowDocument};
use flow_core::types::NodeExecStatus;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeRunSummary {
    pub node_id: String,
    pub status: NodeExecStatus,
    pub duration_ms: u64,
    pub input_json: String,
    pub output_json: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionHistoryRecord {
    pub run_id: String,
    pub workflow_id: String,
    pub workflow_name: String,
    pub mode: String,
    pub status: String,
    pub started_at_epoch_ms: u64,
    pub duration_ms: u64,
    pub node_summaries: BTreeMap<String, NodeRunSummary>,
    pub logs: Vec<String>,
    pub error_summary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryWorkflowEntry {
    pub id: String,
    pub name: String,
    pub category_group: String,
    pub enabled: bool,
    pub file_path: String,
    pub updated_at_epoch_ms: u64,
}

pub struct FlowSqliteStore {
    db_path: PathBuf,
    conn: SqlConnection,
}

impl FlowSqliteStore {
    pub fn open_default() -> Result<Self, String> {
        let path = default_data_dir().join("flow.db");
        Self::open_at(&path)
    }

    pub fn open_at(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create SQLite directory: {e}"))?;
                #[cfg(unix)]
                let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
            }
        }
        let conn = SqlConnection::open(path)
            .map_err(|e| format!("Failed to open SQLite database {}: {e}", path.display()))?;
        #[cfg(unix)]
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS workflows_meta (
                 id TEXT PRIMARY KEY,
                 name TEXT NOT NULL,
                 category_group TEXT NOT NULL,
                 enabled INTEGER NOT NULL DEFAULT 1,
                 file_path TEXT NOT NULL,
                 updated_at_ms INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS execution_runs (
                 run_id TEXT PRIMARY KEY,
                 workflow_id TEXT NOT NULL,
                 workflow_name TEXT NOT NULL,
                 mode TEXT NOT NULL,
                 status TEXT NOT NULL,
                 started_at_ms INTEGER NOT NULL,
                 duration_ms INTEGER NOT NULL,
                 node_summaries_json TEXT NOT NULL,
                 logs_json TEXT NOT NULL,
                 error_summary TEXT
             );
             CREATE INDEX IF NOT EXISTS idx_runs_started ON execution_runs(started_at_ms DESC);
             CREATE INDEX IF NOT EXISTS idx_runs_wf ON execution_runs(workflow_id);",
        )
        .map_err(|e| format!("Failed to initialize SQLite schema: {e}"))?;

        Ok(Self {
            db_path: path.to_path_buf(),
            conn,
        })
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn upsert_workflow_meta(
        &self,
        doc: &WorkflowDocument,
        file_path: &Path,
        now_ms: u64,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO workflows_meta (id, name, category_group, enabled, file_path, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    category_group = excluded.category_group,
                    enabled = excluded.enabled,
                    file_path = excluded.file_path,
                    updated_at_ms = excluded.updated_at_ms;",
                params![
                    doc.id,
                    doc.name,
                    doc.category_group,
                    i32::from(doc.enabled),
                    file_path.to_string_lossy().as_ref(),
                    now_ms as i64
                ],
            )
            .map_err(|e| format!("Failed to upsert workflow metadata: {e}"))?;
        Ok(())
    }

    pub fn remove_workflow_meta(&self, workflow_id: &str) -> Result<(), String> {
        self.conn
            .execute(
                "DELETE FROM workflows_meta WHERE id = ?1;",
                params![workflow_id],
            )
            .map_err(|e| format!("Failed to delete workflow metadata: {e}"))?;
        Ok(())
    }

    pub fn list_workflows(&self) -> Result<Vec<LibraryWorkflowEntry>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, name, category_group, enabled, file_path, updated_at_ms
                 FROM workflows_meta
                 ORDER BY category_group ASC, name ASC;",
            )
            .map_err(|e| format!("Failed to query workflows_meta: {e}"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok(LibraryWorkflowEntry {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    category_group: row.get(2)?,
                    enabled: row.get::<_, i32>(3)? != 0,
                    file_path: row.get(4)?,
                    updated_at_epoch_ms: row.get::<_, i64>(5)?.max(0) as u64,
                })
            })
            .map_err(|e| format!("Failed to iterate workflows_meta: {e}"))?;

        let mut out = Vec::new();
        for entry in rows.flatten() {
            out.push(entry);
        }
        Ok(out)
    }

    pub fn record_execution_run(
        &self,
        rec: &ExecutionHistoryRecord,
        secrets: &[String],
        max_retained_runs: usize,
    ) -> Result<(), String> {
        let summaries_raw =
            serde_json::to_string(&rec.node_summaries).unwrap_or_else(|_| "{}".to_string());
        let summaries_redacted = redact_secrets_in_text(&summaries_raw, secrets);

        let redacted_logs: Vec<String> = rec
            .logs
            .iter()
            .take(500)
            .map(|l| redact_secrets_in_text(l, secrets))
            .collect();
        let logs_json = serde_json::to_string(&redacted_logs).unwrap_or_else(|_| "[]".to_string());
        let err_redacted = rec
            .error_summary
            .as_deref()
            .map(|e| redact_secrets_in_text(e, secrets));

        self.conn
            .execute(
                "INSERT OR REPLACE INTO execution_runs (
                    run_id, workflow_id, workflow_name, mode, status,
                    started_at_ms, duration_ms, node_summaries_json, logs_json, error_summary
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10);",
                params![
                    rec.run_id,
                    rec.workflow_id,
                    rec.workflow_name,
                    rec.mode,
                    rec.status,
                    rec.started_at_epoch_ms as i64,
                    rec.duration_ms as i64,
                    summaries_redacted,
                    logs_json,
                    err_redacted
                ],
            )
            .map_err(|e| format!("Failed to store execution run: {e}"))?;

        let keep = max_retained_runs.clamp(10, 5_000) as i64;
        let _ = self.conn.execute(
            "DELETE FROM execution_runs WHERE run_id NOT IN (
                 SELECT run_id FROM execution_runs ORDER BY started_at_ms DESC LIMIT ?1
             );",
            params![keep],
        );
        Ok(())
    }

    pub fn recent_runs(&self, limit: usize) -> Result<Vec<ExecutionHistoryRecord>, String> {
        let lim = limit.clamp(1, 500) as i64;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT run_id, workflow_id, workflow_name, mode, status,
                        started_at_ms, duration_ms, node_summaries_json, logs_json, error_summary
                 FROM execution_runs
                 ORDER BY started_at_ms DESC
                 LIMIT ?1;",
            )
            .map_err(|e| format!("Failed to query execution_runs: {e}"))?;

        let rows = stmt
            .query_map(params![lim], |row| {
                let summaries_str: String = row.get(7)?;
                let logs_str: String = row.get(8)?;
                let node_summaries: BTreeMap<String, NodeRunSummary> =
                    serde_json::from_str(&summaries_str).unwrap_or_default();
                let logs: Vec<String> = serde_json::from_str(&logs_str).unwrap_or_default();
                Ok(ExecutionHistoryRecord {
                    run_id: row.get(0)?,
                    workflow_id: row.get(1)?,
                    workflow_name: row.get(2)?,
                    mode: row.get(3)?,
                    status: row.get(4)?,
                    started_at_epoch_ms: row.get::<_, i64>(5)?.max(0) as u64,
                    duration_ms: row.get::<_, i64>(6)?.max(0) as u64,
                    node_summaries,
                    logs,
                    error_summary: row.get(9)?,
                })
            })
            .map_err(|e| format!("Failed to read execution_runs: {e}"))?;

        let mut out = Vec::new();
        for r in rows.flatten() {
            out.push(r);
        }
        Ok(out)
    }
}
