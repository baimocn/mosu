//! Hardware-enforced read-only SQL sandbox for AI agents.
//!
//! Security layers (defense in depth):
//! 1. Opens SQLite with `SQLITE_OPEN_READ_ONLY`.
//! 2. Sets `PRAGMA query_only = ON`.
//! 3. Installs a SQLite `authorizer` hook allowing ONLY `Select`, `Read`,
//!    `Function` (excluding `load_extension`), and `Recursive`. Every mutating,
//!    DDL, `ATTACH`/`DETACH`, `PRAGMA`, and `TRANSACTION` action is denied.
//! 4. Rejects multi-statement SQL strings before preparation.

use std::path::Path;
use std::time::Instant;

use mosu_model::{MosuError, Result};
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};

use crate::schema::db_err;

/// Metadata for a single column in a read-only table or view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnSchema {
    pub name: String,
    pub data_type: String,
    pub not_null: bool,
    pub primary_key: bool,
}

/// Metadata for a single table or view exposed by [`ReadOnlySqlSandbox::describe_schema`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableSchema {
    pub name: String,
    pub kind: String,
    pub columns: Vec<ColumnSchema>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create_sql: Option<String>,
}

/// Full schema overview returned by [`ReadOnlySqlSandbox::describe_schema`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SchemaDescription {
    pub tables: Vec<TableSchema>,
}

/// Structured output of [`ReadOnlySqlSandbox::execute_readonly_sql`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SqlQueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    pub row_count: usize,
    pub truncated: bool,
    pub elapsed_ms: u64,
}

/// Read-only SQLite execution sandbox for IM assistant agents.
pub struct ReadOnlySqlSandbox {
    conn: Connection,
    schema: SchemaDescription,
}

impl ReadOnlySqlSandbox {
    /// Opens an existing SQLite index database in strict read-only sandbox mode.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(path.as_ref(), flags).map_err(db_err)?;

        // Layer 2: enforce SQLite query-only mode before locking down PRAGMA via authorizer.
        conn.pragma_update(None, "query_only", "ON")
            .map_err(db_err)?;

        // Snapshot schema metadata while still read-only, prior to disabling PRAGMA.
        let schema = introspect_schema(&conn)?;

        // Layer 3: install strict SQLite authorizer hook.
        conn.authorizer(Some(|ctx: AuthContext<'_>| -> Authorization {
            match ctx.action {
                AuthAction::Select | AuthAction::Read { .. } | AuthAction::Recursive => {
                    Authorization::Allow
                }
                AuthAction::Function { function_name } => {
                    if function_name.eq_ignore_ascii_case("load_extension") {
                        Authorization::Deny
                    } else {
                        Authorization::Allow
                    }
                }
                _ => Authorization::Deny,
            }
        }));

        Ok(Self { conn, schema })
    }

    /// Returns the read-only schema description (all tables, views, and columns).
    #[must_use]
    pub fn describe_schema(&self) -> &SchemaDescription {
        &self.schema
    }

    /// Executes a single read-only SQL statement and returns at most `max_rows` rows.
    ///
    /// Any write, DDL, `ATTACH`, `DETACH`, `PRAGMA`, `TRANSACTION`, or multi-statement
    /// SQL is strictly rejected.
    pub fn execute_readonly_sql(&self, sql: &str, max_rows: usize) -> Result<SqlQueryResult> {
        let trimmed = sql.trim();
        if trimmed.is_empty() {
            return Err(MosuError::InvalidArgument(
                "SQL query cannot be empty".to_string(),
            ));
        }

        if has_multiple_statements(trimmed) {
            return Err(MosuError::InvalidArgument(
                "multiple SQL statements are not permitted in read-only sandbox".to_string(),
            ));
        }

        let started = Instant::now();
        let mut stmt = self.conn.prepare(trimmed).map_err(db_err)?;
        let columns: Vec<String> = stmt
            .column_names()
            .into_iter()
            .map(ToOwned::to_owned)
            .collect();
        let col_count = columns.len();

        let mut rows_iter = stmt.query([]).map_err(db_err)?;
        let mut rows = Vec::with_capacity(max_rows.min(1024));
        let mut truncated = false;

        while let Some(row) = rows_iter.next().map_err(db_err)? {
            if rows.len() >= max_rows {
                truncated = true;
                break;
            }
            let mut values = Vec::with_capacity(col_count);
            for idx in 0..col_count {
                let raw = row.get_ref(idx).map_err(db_err)?;
                values.push(value_ref_to_json(raw));
            }
            rows.push(values);
        }

        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let row_count = rows.len();

        Ok(SqlQueryResult {
            columns,
            rows,
            row_count,
            truncated,
            elapsed_ms,
        })
    }
}

fn introspect_schema(conn: &Connection) -> Result<SchemaDescription> {
    let mut stmt = conn
        .prepare(
            "SELECT name, type, sql \
             FROM sqlite_master \
             WHERE type IN ('table', 'view') \
               AND name NOT LIKE 'sqlite_%' \
             ORDER BY type ASC, name ASC",
        )
        .map_err(db_err)?;

    let raw_tables = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })
        .map_err(db_err)?;

    let mut tables = Vec::new();
    for item in raw_tables {
        let (name, kind, create_sql) = item.map_err(db_err)?;
        if is_fts5_internal_table(&name) {
            continue;
        }
        let columns = introspect_columns(conn, &name)?;
        tables.push(TableSchema {
            name,
            kind,
            columns,
            create_sql,
        });
    }

    Ok(SchemaDescription { tables })
}

fn introspect_columns(conn: &Connection, table_name: &str) -> Result<Vec<ColumnSchema>> {
    let escaped = table_name.replace('"', "\"\"");
    let pragma_sql = format!("PRAGMA table_info(\"{escaped}\")");
    let mut stmt = conn.prepare(&pragma_sql).map_err(db_err)?;
    let rows = stmt
        .query_map([], |row| {
            let name: String = row.get(1)?;
            let data_type: String = row.get(2)?;
            let not_null_int: i64 = row.get(3)?;
            let pk_int: i64 = row.get(5)?;
            Ok(ColumnSchema {
                name,
                data_type,
                not_null: not_null_int != 0,
                primary_key: pk_int != 0,
            })
        })
        .map_err(db_err)?;

    let mut columns = Vec::new();
    for col in rows {
        columns.push(col.map_err(db_err)?);
    }
    Ok(columns)
}

fn is_fts5_internal_table(name: &str) -> bool {
    name == "messages_fts" || name.starts_with("messages_fts_")
}

fn value_ref_to_json(val: ValueRef<'_>) -> Value {
    match val {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => Value::Number(Number::from(i)),
        ValueRef::Real(f) => Number::from_f64(f).map_or(Value::Null, Value::Number),
        ValueRef::Text(bytes) => Value::String(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(bytes) => {
            let mut hex = String::with_capacity(2 + bytes.len() * 2);
            hex.push_str("0x");
            for b in bytes {
                use std::fmt::Write as _;
                let _ = write!(hex, "{b:02x}");
            }
            Value::String(hex)
        }
    }
}

/// Detects whether a SQL string contains more than one top-level statement.
/// Allows a single trailing semicolon followed only by whitespace or comments.
fn has_multiple_statements(sql: &str) -> bool {
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut in_single_quote = false;
    let mut in_double_quote = false;
    let mut in_line_comment = false;
    let mut in_block_comment = false;
    let mut saw_semicolon = false;

    while i < len {
        let b = bytes[i];
        let next = bytes.get(i + 1).copied();

        if in_line_comment {
            if b == b'\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }

        if in_block_comment {
            if b == b'*' && next == Some(b'/') {
                in_block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }

        if in_single_quote {
            if b == b'\'' {
                if next == Some(b'\'') {
                    i += 2;
                    continue;
                }
                in_single_quote = false;
            }
            i += 1;
            continue;
        }

        if in_double_quote {
            if b == b'"' {
                if next == Some(b'"') {
                    i += 2;
                    continue;
                }
                in_double_quote = false;
            }
            i += 1;
            continue;
        }

        if b == b'-' && next == Some(b'-') {
            in_line_comment = true;
            i += 2;
            continue;
        }

        if b == b'/' && next == Some(b'*') {
            in_block_comment = true;
            i += 2;
            continue;
        }

        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }

        if saw_semicolon {
            return true;
        }

        match b {
            b'\'' => in_single_quote = true,
            b'"' => in_double_quote = true,
            b';' => saw_semicolon = true,
            _ => {}
        }
        i += 1;
    }

    false
}
