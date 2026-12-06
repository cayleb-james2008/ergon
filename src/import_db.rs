//! Read-only connections to the databases a company used before: Postgres, MySQL/MariaDB,
//! SQL Server, SQLite files and Access files. Every source is spooled to a temporary CSV
//! file and then read back a row at a time, so a big table never sits in memory.

use crate::import::{dir, open_csv, Row, Table};
use crate::secret_store::get_secret;
use serde_json::Value;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static SPOOL_SEQ: AtomicU64 = AtomicU64::new(0);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// The temporary CSV is deleted when the table has been read (or dropped).
struct Guarded { rows: Box<dyn Iterator<Item = Row>>, path: PathBuf }
impl Iterator for Guarded { type Item = Row; fn next(&mut self) -> Option<Row> { self.rows.next() } }
impl Drop for Guarded { fn drop(&mut self) { let _ = std::fs::remove_file(&self.path); } }

fn spool(root: &Path, fill: impl FnOnce(&mut BufWriter<std::fs::File>) -> Result<(), String>) -> Result<Table, String> {
    std::fs::create_dir_all(dir(root)).map_err(|e| e.to_string())?;
    let path = dir(root).join(format!(".spool-{}-{}.csv", std::process::id(), SPOOL_SEQ.fetch_add(1, Ordering::Relaxed)));
    let res = (|| {
        let mut w = BufWriter::new(std::fs::File::create(&path).map_err(|e| e.to_string())?);
        #[cfg(unix)]
        { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)); }
        fill(&mut w)?;
        w.flush().map_err(|e| e.to_string())?;
        open_csv(&path, b',')
    })();
    match res {
        Ok(t) => Ok(Table { columns: t.columns, rows: Box::new(Guarded { rows: t.rows, path }) }),
        Err(e) => { let _ = std::fs::remove_file(&path); Err(e) }
    }
}

fn put(w: &mut impl Write, cells: &[String]) -> Result<(), String> {
    let line: Vec<String> = cells.iter().map(|c| {
        if c.contains([',', '"', '\n', '\r']) { format!("\"{}\"", c.replace('"', "\"\"")) } else { c.clone() }
    }).collect();
    writeln!(w, "{}", line.join(",")).map_err(|e| e.to_string())
}

/// A custom query must be a single SELECT (or WITH ... SELECT): reading is all this ever does.
fn read_only(q: &str) -> Result<String, String> {
    let q = q.trim().trim_end_matches(';').trim();
    let l = q.to_ascii_lowercase();
    if q.contains(';') || !(l.starts_with("select") || l.starts_with("with")) {
        return Err("the query must be one SELECT statement".into());
    }
    Ok(q.to_string())
}

pub(crate) fn secret(root: &Path, def: &Value) -> Result<String, String> {
    let key = def["secret"].as_str().ok_or("this source has no saved connection")?;
    get_secret(root, key)?.ok_or_else(|| "the saved connection is missing; enter it again".to_string())
}

fn quote(kind: &str, name: &str) -> String {
    match kind {
        "mysql" => format!("`{}`", name.replace('`', "``")),
        "sqlserver" => format!("[{}]", name.replace(']', "]]")),
        _ => format!("\"{}\"", name.replace('"', "\"\"")),
    }
}

fn workspace_file(root: &Path, def: &Value) -> Result<PathBuf, String> {
    let rel = def["file"].as_str().ok_or("name the file")?;
    crate::tools::sandbox_path(&root.join("workspace"), &crate::tables::validate_workspace_rel_path(rel)?)
}

/// Every table the source has (also proves the connection works).
pub fn tables(root: &Path, def: &Value) -> Result<Vec<String>, String> {
    match def["kind"].as_str().unwrap_or("") {
        "sqlite" => {
            let c = sqlite(root, def)?;
            names(&c, "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        }
        "postgres" => {
            let mut c = pg(root, def)?;
            let rows = c.query("SELECT CASE WHEN table_schema='public' THEN table_name ELSE table_schema||'.'||table_name END FROM information_schema.tables WHERE table_type='BASE TABLE' AND table_schema NOT IN ('pg_catalog','information_schema') ORDER BY 1", &[]).map_err(|e| e.to_string())?;
            Ok(rows.iter().map(|r| r.get::<_, String>(0)).collect())
        }
        "mysql" => {
            use mysql::prelude::Queryable;
            let mut c = my(root, def)?;
            c.query::<String, _>("SELECT table_name FROM information_schema.tables WHERE table_type='BASE TABLE' AND table_schema=DATABASE() ORDER BY 1").map_err(|e| e.to_string())
        }
        "sqlserver" => {
            let rows = mssql(root, def, "SELECT TABLE_SCHEMA + '.' + TABLE_NAME FROM INFORMATION_SCHEMA.TABLES WHERE TABLE_TYPE='BASE TABLE' ORDER BY 1", None)?;
            Ok(rows.into_iter().map(|r| r[0].strip_prefix("dbo.").unwrap_or(&r[0]).to_string()).collect())
        }
        "access" => {
            let out = std::process::Command::new("mdb-tables").arg("-1").arg(workspace_file(root, def)?).output()
                .map_err(|_| "Access files need mdbtools on the Ergon box (apt install mdbtools). On a Windows PC, export the tables to CSV from Access instead.".to_string())?;
            if !out.status.success() { return Err(String::from_utf8_lossy(&out.stderr).trim().to_string()); }
            Ok(String::from_utf8_lossy(&out.stdout).lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect())
        }
        k => Err(format!("unknown source kind '{k}'")),
    }
}

/// One table (`table`) or the saved `query`, as rows.
pub fn fetch(root: &Path, def: &Value, table: Option<&str>) -> Result<Table, String> {
    let kind = def["kind"].as_str().unwrap_or("");
    let sql = match table {
        Some(t) if kind == "postgres" && t.contains('.') => t.split('.').map(|p| quote(kind, p)).collect::<Vec<_>>().join("."),
        Some(t) if kind == "sqlserver" && t.contains('.') => t.split('.').map(|p| quote(kind, p)).collect::<Vec<_>>().join("."),
        Some(t) => quote(kind, t),
        None => String::new(),
    };
    let select = match table { Some(_) => format!("SELECT * FROM {sql}"), None => read_only(def["query"].as_str().ok_or("this source needs a query or all tables")?)? };
    match kind {
        "sqlite" => {
            let c = sqlite(root, def)?;
            let mut st = c.prepare(&select).map_err(|e| e.to_string())?;
            let cols: Vec<String> = st.column_names().into_iter().map(|s| s.to_string()).collect();
            spool(root, |w| {
                put(w, &cols)?;
                let mut rows = st.query([]).map_err(|e| e.to_string())?;
                while let Some(r) = rows.next().map_err(|e| e.to_string())? {
                    use rusqlite::types::ValueRef::*;
                    let cells: Vec<String> = (0..cols.len()).map(|i| match r.get_ref(i) {
                        Ok(Integer(n)) => n.to_string(), Ok(Real(f)) => f.to_string(),
                        Ok(Text(t)) => String::from_utf8_lossy(t).into_owned(),
                        Ok(Blob(b)) => format!("[binary, {} bytes]", b.len()), _ => String::new(),
                    }).collect();
                    put(w, &cells)?;
                }
                Ok(())
            })
        }
        "postgres" => {
            let mut c = pg(root, def)?;
            spool(root, |w| {
                let mut r = c.copy_out(format!("COPY ({select}) TO STDOUT WITH (FORMAT csv, HEADER true)").as_str()).map_err(|e| e.to_string())?;
                std::io::copy(&mut r, w).map(drop).map_err(|e| e.to_string())
            })
        }
        "mysql" => {
            use mysql::{prelude::Queryable, Value::*};
            let mut c = my(root, def)?;
            spool(root, |w| {
                let mut res = c.query_iter(&select).map_err(|e| e.to_string())?;
                let cols: Vec<String> = res.columns().as_ref().iter().map(|c| c.name_str().to_string()).collect();
                put(w, &cols)?;
                for r in res.by_ref() {
                    let cells: Vec<String> = r.map_err(|e| e.to_string())?.unwrap().into_iter().map(|v| match v {
                        NULL => String::new(), Bytes(b) => String::from_utf8_lossy(&b).into_owned(),
                        Int(n) => n.to_string(), UInt(n) => n.to_string(), Float(f) => f.to_string(), Double(f) => f.to_string(),
                        Date(y, m, d, 0, 0, 0, 0) => format!("{y:04}-{m:02}-{d:02}"),
                        Date(y, m, d, h, i, s, _) => format!("{y:04}-{m:02}-{d:02} {h:02}:{i:02}:{s:02}"),
                        Time(neg, d, h, i, s, _) => format!("{}{:02}:{i:02}:{s:02}", if neg { "-" } else { "" }, d * 24 + u32::from(h)),
                    }).collect();
                    put(w, &cells)?;
                }
                Ok(())
            })
        }
        "sqlserver" => {
            // Table mode names the columns so dates and numbers come out as plain text.
            let sql = match table {
                Some(t) => {
                    let cols = mssql(root, def, &format!("SELECT COLUMN_NAME, DATA_TYPE FROM INFORMATION_SCHEMA.COLUMNS WHERE TABLE_NAME = '{}' ORDER BY ORDINAL_POSITION", t.rsplit('.').next().unwrap_or(t).replace('\'', "''")), None)?;
                    let list: Vec<String> = cols.iter().map(|c| match c[..] {
                        [ref n, ref ty] if ["binary", "varbinary", "image", "timestamp", "geography", "geometry", "xml"].contains(&ty.as_str()) => format!("'[{ty}]' AS {}", quote(kind, n)),
                        [ref n, _] => format!("CAST({} AS nvarchar(max)) AS {}", quote(kind, n), quote(kind, n)),
                        _ => String::new(),
                    }).collect();
                    format!("SELECT {} FROM {sql}", list.join(", "))
                }
                None => select,
            };
            spool(root, |w| mssql(root, def, &sql, Some(w)).map(drop))
        }
        "access" => {
            let t = table.ok_or("Access sources import all tables")?;
            if t.starts_with('-') { return Err("odd table name".into()); }
            let file = workspace_file(root, def)?;
            spool(root, |w| {
                let out = std::process::Command::new("mdb-export").arg(&file).arg(t).output().map_err(|e| e.to_string())?;
                if !out.status.success() { return Err(String::from_utf8_lossy(&out.stderr).trim().to_string()); }
                w.write_all(&out.stdout).map_err(|e| e.to_string())
            })
        }
        k => Err(format!("unknown source kind '{k}'")),
    }
}

fn sqlite(root: &Path, def: &Value) -> Result<rusqlite::Connection, String> {
    rusqlite::Connection::open_with_flags(workspace_file(root, def)?, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|e| format!("could not open the database file: {e}"))
}

fn names(c: &rusqlite::Connection, sql: &str) -> Result<Vec<String>, String> {
    let mut st = c.prepare(sql).map_err(|e| e.to_string())?;
    let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

fn pg(root: &Path, def: &Value) -> Result<postgres::Client, String> {
    let mut cfg: postgres::Config = secret(root, def)?.parse().map_err(|e: postgres::Error| format!("connection text: {e}"))?;
    cfg.connect_timeout(CONNECT_TIMEOUT);
    let mut c = if cfg.get_ssl_mode() == postgres::config::SslMode::Disable {
        cfg.connect(postgres::NoTls)
    } else {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let tls = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions().map_err(|e| e.to_string())?
            .with_root_certificates(roots).with_no_client_auth();
        cfg.connect(tokio_postgres_rustls::MakeRustlsConnect::new(tls))
    }.map_err(|e| format!("could not connect: {e}"))?;
    c.batch_execute("SET default_transaction_read_only = on; SET statement_timeout = '1h'").map_err(|e| e.to_string())?;
    Ok(c)
}

fn my(root: &Path, def: &Value) -> Result<mysql::Conn, String> {
    use mysql::prelude::Queryable;
    let opts = mysql::Opts::from_url(&secret(root, def)?).map_err(|e| format!("connection text: {e}"))?;
    let mut c = mysql::Conn::new(mysql::OptsBuilder::from_opts(opts).tcp_connect_timeout(Some(CONNECT_TIMEOUT))).map_err(|e| format!("could not connect: {e}"))?;
    c.query_drop("SET SESSION TRANSACTION READ ONLY").map_err(|e| e.to_string())?;
    Ok(c)
}

/// Runs `sql` on SQL Server. With a writer, rows are written as CSV; without one they are returned (for listings). shortcut: no TLS, so only servers that allow
/// unencrypted connections work (typical for older on-site servers); add TLS if one needs it.
fn mssql(root: &Path, def: &Value, sql: &str, w: Option<&mut BufWriter<std::fs::File>>) -> Result<Vec<Vec<String>>, String> {
    use futures_util::TryStreamExt;
    use tiberius::{Client, ColumnData, Config};
    use tokio_util::compat::TokioAsyncWriteCompatExt;
    let ado = secret(root, def)?;
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    rt.block_on(async {
        let cfg = Config::from_ado_string(&ado).map_err(|e| format!("connection text: {e}"))?;
        let tcp = tokio::time::timeout(CONNECT_TIMEOUT, tokio::net::TcpStream::connect(cfg.get_addr())).await
            .map_err(|_| "could not connect: timed out".to_string())?.map_err(|e| format!("could not connect: {e}"))?;
        let mut client = Client::connect(cfg, tcp.compat_write()).await.map_err(|e| match e.to_string() {
            m if m.contains("No more packets") || m.contains("encrypt") => "could not sign in. If the server forces encrypted connections, Ergon cannot connect yet: ask for unencrypted logins on the private network, or export the tables to CSV".to_string(),
            m => format!("could not sign in: {m}"),
        })?;
        let mut stream = client.query(sql, &[]).await.map_err(|e| e.to_string())?;
        let cols: Vec<String> = stream.columns().await.map_err(|e| e.to_string())?.map(|c| c.iter().map(|c| c.name().to_string()).collect()).unwrap_or_default();
        let mut w = w;
        if let Some(w) = w.as_deref_mut() { put(w, &cols)?; }
        let mut kept = Vec::new();
        let mut rows = stream.into_row_stream();
        while let Some(row) = rows.try_next().await.map_err(|e| e.to_string())? {
            let cells: Vec<String> = row.into_iter().map(|v| match v {
                ColumnData::String(Some(s)) => s.into_owned(),
                ColumnData::I16(Some(n)) => n.to_string(), ColumnData::I32(Some(n)) => n.to_string(), ColumnData::I64(Some(n)) => n.to_string(),
                ColumnData::U8(Some(n)) => n.to_string(), ColumnData::F32(Some(n)) => n.to_string(), ColumnData::F64(Some(n)) => n.to_string(),
                ColumnData::Bit(Some(b)) => (b as u8).to_string(), ColumnData::Guid(Some(g)) => g.to_string(), ColumnData::Numeric(Some(n)) => n.to_string(),
                ColumnData::Binary(Some(b)) => format!("[binary, {} bytes]", b.len()),
                other if format!("{other:?}").ends_with("(None)") => String::new(),
                other => format!("{other:?}"),
            }).collect();
            match w.as_deref_mut() { Some(w) => put(w, &cells)?, None => kept.push(cells) }
        }
        Ok(kept)
    })
}
