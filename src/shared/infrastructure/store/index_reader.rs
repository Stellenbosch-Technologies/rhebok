use super::{as_i64, as_string, first_i64, first_string, string_pairs, NoIndex};
use anyhow::{Context, Result};
use lbug::Value;
use std::path::Path;

// Spike 1: the database path is a single FILE, not a directory. `remove_dir_all`
// silently no-ops on it; cleanup uses `remove_file`.
//
// Adaptation from the brief: `IndexWriter::open`'s `path` argument is the store's
// *data directory* (this is what `Config::db_path()` returns, and what
// `tests/it/store.rs` passes as `dir.path()` from `tempfile::tempdir()` — an
// already-existing directory). Passing that directory straight to
// `lbug::Database::new` fails at runtime with "Database path cannot be a
// directory", which is exactly the single-file constraint the spike found.
// So `path` is created as a directory and the actual lbug file lives at a
// fixed name inside it (`DB_FILE`), keeping the single-file constraint while
// giving callers a stable, directory-shaped path to point config/backup
// tooling at.
const DB_FILE: &str = "graph.kz";

const MAX_DB_BYTES: u64 = 1 << 40;

pub(super) fn system_config() -> lbug::SystemConfig {
    lbug::SystemConfig::default().max_db_size(MAX_DB_BYTES)
}

// Adaptation from the brief: `lbug::Connection<'a>` borrows from `&'a Database`,
// which makes `{ _db: Database, conn: Connection }` self-referential and
// unrepresentable in safe Rust (E0106 missing lifetime specifier when compiled
// against real lbug 0.19.1). Fixed by heap-allocating the Database in a `Box`
// (a stable address that survives the IndexReader being moved) and extending the
// borrow to `'static` with a documented unsafe block.
//
// A safe self-referential wrapper (`self_cell`/`ouroboros`) was evaluated and
// rejected: both would force `IndexReader::exec` to stop returning
// `lbug::QueryResult<'static>` and instead hand results out only through a
// `with_dependent`-style closure, because `lbug::Connection<'a>` holds its FFI
// handle in an `UnsafeCell`, which makes it *invariant* over `'a`, not
// covariant — `self_cell`'s `#[covariant]` compile-time check
// (`_assert_covariance`) would reject it outright, and the `not_covariant`
// fallback cannot let a `QueryResult<'a>` escape its closure at all. Since
// every one of Tasks 15-23 calls `exec` expecting today's signature, that
// rewrite would ripple through every query method in this file for no
// soundness gain: no safe wrapper can manufacture an actually-`'static`
// borrow from a non-'static owner either — that's the same lifetime-extension
// this `unsafe` performs, just relocated.
//
// So the `unsafe` stays, and what used to be a comment-enforced invariant is
// now structurally enforced instead: both fields are wrapped in
// `ManuallyDrop` and dropped explicitly, in the required order, in `Drop`
// below. Drop order in Rust is normally *declaration order*, which a future
// field reorder could silently change with no compiler complaint. Routing
// both drops through an explicit `Drop` impl removes that dependency
// entirely — reordering the fields below can no longer change which one is
// dropped first, because nothing about drop order is derived from their
// declaration position anymore.
pub struct IndexReader {
    conn: std::mem::ManuallyDrop<lbug::Connection<'static>>,
    _db: std::mem::ManuallyDrop<Box<lbug::Database>>,
    pub(super) commits: CommitLedger,
    statements: std::sync::Mutex<std::collections::HashMap<String, CachedStatement>>,
}

#[derive(Default)]
pub(super) struct CommitLedger {
    pub(super) inside_explicit_transaction: std::sync::atomic::AtomicBool,
    autocommitted_writes: std::sync::atomic::AtomicU64,
    prepares: std::sync::atomic::AtomicU64,
}

fn is_cacheable(cypher: &str) -> bool {
    let head = cypher.trim_start().to_ascii_uppercase();
    ![
        "CALL",
        "CREATE NODE TABLE",
        "CREATE REL TABLE",
        "INSTALL",
        "LOAD",
    ]
    .iter()
    .any(|bound_at_prepare| head.starts_with(bound_at_prepare))
}

struct CachedStatement(lbug::PreparedStatement);

unsafe impl Send for CachedStatement {}

impl Drop for IndexReader {
    fn drop(&mut self) {
        // SAFETY: `conn` borrows from `_db` via the `'static` lifetime
        // manufactured in `connect` below, so `conn` must be dropped before
        // `_db`. Each field is wrapped in `ManuallyDrop`, so the compiler does
        // not auto-drop them (in whatever order it likes) after this method
        // returns; dropping them explicitly, in this order, here, is the only
        // place drop order is decided. `conn` must stay first in this list.
        self.statements
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        unsafe {
            std::mem::ManuallyDrop::drop(&mut self.conn);
            std::mem::ManuallyDrop::drop(&mut self._db);
        }
    }
}

pub struct SummaryFlag {
    pub uri: String,
    pub summarized: bool,
    pub chunks: usize,
}

impl IndexReader {
    /// Open an index that already exists, creating nothing.
    ///
    /// Every reader must use this. `reindex_swap` renames the live directory
    /// away and back, and in that window `IndexWriter::open`'s `create_dir_all` left
    /// an empty database at the live path — which then made the swap's second
    /// rename fail with ENOTEMPTY, aborting it and leaving that empty database
    /// AS the live index. Readers now get a plain error and degrade to no
    /// results, which is what the hook already does with one.
    ///
    /// The existence check narrows the window rather than closing it outright;
    /// `reindex_swap` retries the rename to cover whatever still loses the race.
    ///
    /// This deliberately does NOT call `IndexWriter::open`. A reader has no business running
    /// `create_dir_all`, `INSTALL`, or the 12 `CREATE ... IF NOT EXISTS`
    /// statements in `schema::ddl` — those are write-side setup, they cost
    /// ~21ms of every hook invocation, and DDL executed by a reader is a write
    /// against a database the reader does not hold the `IndexLock` for.
    pub fn open(path: &Path, dims: usize) -> Result<IndexReader> {
        // `dims` is unused on the read path and the parameter is kept only so
        // readers and writers open with the same signature. Nothing here
        // validates it: `check_model` folds dims into `model_id` and would
        // reject a mismatch, but its only caller is `Indexer::index_documents`
        // — the WRITE path. A reader opened against an index built at other
        // dimensions has no vector search of its own left to get wrong — that
        // now lives entirely in the pack, whose manifest check refuses a
        // dimension mismatch before any file is opened.
        let _ = dims;
        if !path.join(DB_FILE).exists() {
            return Err(NoIndex {
                path: path.to_path_buf(),
            }
            .into());
        }
        Self::opened(path, system_config().read_only(true))
    }

    pub(super) fn opened(path: &Path, config: lbug::SystemConfig) -> Result<IndexReader> {
        let db = Box::new(
            lbug::Database::new(path.join(DB_FILE), config).context("open ladybug database")?,
        );
        let conn = IndexReader::connect(&db).context("open connection")?;
        Ok(IndexReader {
            conn: std::mem::ManuallyDrop::new(conn),
            _db: std::mem::ManuallyDrop::new(db),
            commits: CommitLedger::default(),
            statements: Default::default(),
        })
    }

    /// SAFETY: `db` is a `Box<Database>` owned by the `IndexReader` being constructed
    /// and never reallocated (Box contents are heap-stable across moves of the
    /// Box itself). The returned `Connection<'static>` is stored in the same
    /// `IndexReader` and, by field declaration order, is always dropped before `_db`
    /// — so the borrow this transmute manufactures is never actually
    /// outlived by its referent.
    fn connect(db: &lbug::Database) -> Result<lbug::Connection<'static>, lbug::Error> {
        let db_static: &'static lbug::Database = unsafe { &*(db as *const lbug::Database) };
        lbug::Connection::new(db_static)
    }

    /// THE query entrypoint. Every value reaches Cypher through `params`, never
    /// through `format!`. `cypher` must be a literal or built only from
    /// compile-time constants.
    pub(super) fn exec(
        &self,
        cypher: &str,
        params: Vec<(&str, Value)>,
    ) -> Result<lbug::QueryResult<'static>> {
        if !is_cacheable(cypher) {
            let mut stmt = self
                .conn
                .prepare(cypher)
                .with_context(|| format!("prepare failed: {cypher}"))?;
            self.commits
                .prepares
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.count_if_autocommitted_write(&stmt);
            return self
                .conn
                .execute(&mut stmt, params)
                .with_context(|| format!("execute failed: {cypher}"));
        }
        let mut statements = self
            .statements
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !statements.contains_key(cypher) {
            let stmt = self
                .conn
                .prepare(cypher)
                .with_context(|| format!("prepare failed: {cypher}"))?;
            self.commits
                .prepares
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            statements.insert(cypher.to_string(), CachedStatement(stmt));
        }
        let stmt = &mut statements
            .get_mut(cypher)
            .expect("prepared and inserted above")
            .0;
        self.count_if_autocommitted_write(stmt);
        self.conn
            .execute(stmt, params)
            .with_context(|| format!("execute failed: {cypher}"))
    }

    /// `CALL DROP_VECTOR_INDEX(...)` (like `CALL CREATE_VECTOR_INDEX(...)`
    /// before it) fails through `Connection::prepare` with "Connection
    /// Exception: We do not support prepare multiple statements", confirmed
    /// against real lbug 0.19.1 — `conn.query()` on the identical string
    /// succeeds. The `&'static str` parameter keeps this to callers passing a
    /// literal or a module constant, which is what every current caller does.
    pub(super) fn exec_literal(&self, cypher: &'static str) -> Result<lbug::QueryResult<'static>> {
        self.conn
            .query(cypher)
            .with_context(|| format!("query failed: {cypher}"))
    }

    pub fn statements_prepared(&self) -> u64 {
        self.commits
            .prepares
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn autocommitted_writes(&self) -> u64 {
        self.commits
            .autocommitted_writes
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    fn count_if_autocommitted_write(&self, stmt: &lbug::PreparedStatement) {
        let inside = self
            .commits
            .inside_explicit_transaction
            .load(std::sync::atomic::Ordering::Relaxed);
        if !inside && !stmt.is_read_only() {
            self.commits
                .autocommitted_writes
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Whether `chunk_vec` is on the `Chunk` table right now.
    ///
    /// Answered by `CALL SHOW_INDEXES()`, whose columns were verified against
    /// real lbug 0.19.1: `[table, index_name, type, properties, ...]`. Not
    /// cached — this runs at most once per `IndexWriter::open`, not once per write.
    pub fn has_legacy_vector_index(&self) -> Result<bool> {
        let mut rows = self.exec("CALL SHOW_INDEXES() RETURN *", vec![])?;
        Ok(rows.any(|row| {
            row.first().and_then(as_string).as_deref() == Some("Chunk")
                && row.get(1).and_then(as_string).as_deref() == Some("chunk_vec")
        }))
    }

    pub fn doc_hash(&self, id: &str) -> Result<Option<String>> {
        let r = self.exec(
            "MATCH (d:Document {id: $id}) RETURN d.content_hash",
            vec![("id", Value::String(id.to_string()))],
        )?;
        Ok(first_string(r))
    }

    /// Every document's content hash, in one query.
    ///
    /// The indexer needs this for all documents before it can decide which to
    /// skip. Asking per document (`doc_hash`) forced that decision onto the
    /// thread that owns the store, which serialised the whole pipeline behind
    /// a lookup that is one query for the entire corpus.
    pub fn all_doc_hashes(&self) -> Result<std::collections::HashMap<String, String>> {
        let mut out = std::collections::HashMap::new();
        let rows = match self.exec("MATCH (d:Document) RETURN d.id, d.content_hash", vec![]) {
            Ok(r) => r,
            Err(_) => return Ok(out),
        };
        for row in rows {
            if let (Some(id), Some(h)) = (
                row.first().and_then(as_string),
                row.get(1).and_then(as_string),
            ) {
                out.insert(id, h);
            }
        }
        Ok(out)
    }

    pub fn summary_flags(&self) -> Result<std::collections::HashMap<String, SummaryFlag>> {
        let mut out = std::collections::HashMap::new();
        let rows = match self.exec(
            "MATCH (d:Document)-[:HAS_CHUNK]->(c:Chunk) \
             WHERE d.source_type <> 'transcript' AND d.source_type <> 'memory' \
             RETURN d.id, d.uri, d.meta, count(c)",
            vec![],
        ) {
            Ok(r) => r,
            Err(_) => return Ok(out),
        };
        for row in rows {
            let (Some(id), Some(uri)) = (
                row.first().and_then(as_string),
                row.get(1).and_then(as_string),
            ) else {
                continue;
            };
            let summarized = row
                .get(2)
                .and_then(as_string)
                .and_then(|m| serde_json::from_str::<serde_json::Value>(&m).ok())
                .is_some_and(|m| {
                    m[crate::shared::domain::model::SUMMARIZED_KEY] == serde_json::Value::Bool(true)
                });
            let chunks = row.get(3).and_then(as_i64).unwrap_or(0).max(0) as usize;
            out.insert(
                id,
                SummaryFlag {
                    uri,
                    summarized,
                    chunks,
                },
            );
        }
        Ok(out)
    }

    pub fn all_doc_uris(&self) -> Result<Vec<(String, String)>> {
        let r = self.exec("MATCH (d:Document) RETURN d.id, d.uri", vec![])?;
        Ok(string_pairs(r))
    }

    /// Every indexed document's `(id, title, uri)`, for building the wikilink
    /// lookup in `Indexer::resolve_links` from the whole corpus rather than from
    /// whatever slice the caller happened to pass. Takes no parameters, but still
    /// goes through `exec` like every other query.
    pub fn all_doc_keys(&self) -> Result<Vec<(String, String, String)>> {
        let r = self.exec("MATCH (d:Document) RETURN d.id, d.title, d.uri", vec![])?;
        Ok(r.filter_map(|row| {
            Some((
                as_string(row.first()?)?,
                as_string(row.get(1)?)?,
                as_string(row.get(2)?)?,
            ))
        })
        .collect())
    }

    pub fn next_chunk(&self, chunk_id: &str) -> Result<Option<String>> {
        let r = self.exec(
            "MATCH (:Chunk {id: $id})-[:NEXT_CHUNK]->(n:Chunk) RETURN n.id",
            vec![("id", Value::String(chunk_id.to_string()))],
        )?;
        Ok(first_string(r))
    }

    pub fn get_meta(&self, k: &str) -> Result<Option<String>> {
        let r = self.exec(
            "MATCH (m:IndexMeta {key: $k}) RETURN m.value",
            vec![("k", Value::String(k.to_string()))],
        )?;
        Ok(first_string(r))
    }

    pub fn count_documents(&self) -> Result<i64> {
        Ok(first_i64(self.exec("MATCH (d:Document) RETURN count(d)", vec![])?).unwrap_or(0))
    }

    pub fn count_chunks(&self) -> Result<i64> {
        Ok(first_i64(self.exec("MATCH (c:Chunk) RETURN count(c)", vec![])?).unwrap_or(0))
    }

    /// Documents this one links to, for ONE edge kind.
    ///
    /// `kind` is required rather than defaulted because the question is
    /// genuinely ambiguous now: `LINKS_TO` carries prose wikilinks and the
    /// lifecycle relations the loader materialises, and a caller that does not
    /// say which it means is asking a question with two answers. Before those
    /// relations existed this took no parameter and eleven assertions in
    /// `tests/it/index_graph.rs` read "A links to B" — true then, and quietly
    /// wrong afterwards.
    ///
    /// No production caller today; this is test surface, and the reason to fix
    /// it anyway is that a test asserting the wrong thing is worse than no
    /// test. `inbound_link_counts` settled the same question the same way for
    /// the reader that IS on the retrieval path.
    pub fn linked_docs(&self, id: &str, kind: &str) -> Result<Vec<String>> {
        let r = self.exec(
            "MATCH (:Document {id: $id})-[r:LINKS_TO]->(b:Document) \
             WHERE r.kind = $kind RETURN b.id",
            vec![
                ("id", Value::String(id.to_string())),
                ("kind", Value::String(kind.to_string())),
            ],
        )?;
        Ok(r.filter_map(|row| as_string(row.first()?)).collect())
    }

    pub fn source_domain(&self, doc_id: &str) -> Result<Option<String>> {
        let r = self.exec(
            "MATCH (:Document {id: $id})-[:DERIVED_FROM]->(s:Source) RETURN s.domain",
            vec![("id", Value::String(doc_id.to_string()))],
        )?;
        Ok(first_string(r))
    }
}
