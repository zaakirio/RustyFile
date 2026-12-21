use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use deadpool_sqlite::Pool;
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::services::file_ops::FileEntry;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileType {
    File,
    Dir,
    Image,
    Video,
    Audio,
    Document,
}

const DEFAULT_SEARCH_LIMIT: u32 = 50;

/// Content larger than this is not indexed for full-text search (the file
/// itself is still name-indexed).
pub const MAX_CONTENT_INDEX_BYTES: u64 = 1024 * 1024; // 1 MiB

/// A NUL byte within the first chunk marks the file as binary (not indexed).
const BINARY_SNIFF_BYTES: usize = 8 * 1024;

/// Markers wrapped around matched terms in FTS5 snippets. Private-use
/// codepoints so the frontend can split on them and highlight safely
/// without HTML injection.
pub const SNIPPET_START: char = '\u{e000}';
pub const SNIPPET_END: char = '\u{e001}';

/// Number of tokens FTS5 includes in a snippet.
const SNIPPET_TOKENS: u32 = 12;

/// Extensions of text-like files whose content is full-text indexed.
const CONTENT_INDEX_EXTENSIONS: &[&str] = &[
    "txt",
    "md",
    "markdown",
    "rst",
    "json",
    "yaml",
    "yml",
    "toml",
    "xml",
    "html",
    "htm",
    "css",
    "js",
    "mjs",
    "cjs",
    "ts",
    "tsx",
    "jsx",
    "rs",
    "py",
    "go",
    "java",
    "c",
    "cc",
    "cpp",
    "h",
    "hpp",
    "sh",
    "bash",
    "zsh",
    "csv",
    "tsv",
    "log",
    "ini",
    "cfg",
    "conf",
    "sql",
    "env",
    "rb",
    "php",
    "swift",
    "kt",
    "lua",
    "vue",
    "svelte",
    "properties",
    "bat",
    "ps1",
];

fn default_limit() -> u32 {
    DEFAULT_SEARCH_LIMIT
}

/// Escape SQLite LIKE metacharacters. Use with `ESCAPE '\'`.
fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Build an FTS5 MATCH expression treating user input as literal terms with
/// AND semantics. Each whitespace-separated term becomes a quoted phrase
/// (embedded double quotes doubled), so raw input — `OR`, `*`, unbalanced
/// quotes, parentheses — can never produce an FTS5 syntax error.
///
/// Returns `None` when the input contains no terms (whitespace-only).
fn fts5_match_expr(q: &str) -> Option<String> {
    let terms: Vec<String> = q
        .split_whitespace()
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect();
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" "))
    }
}

/// What the query is matched against: file names (default), file contents,
/// or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchScope {
    #[default]
    Names,
    Content,
    Both,
}

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    pub q: String,
    #[serde(default)]
    pub scope: SearchScope,
    #[serde(rename = "type")]
    pub file_type: Option<FileType>,
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    pub after: Option<String>,
    pub before: Option<String>,
    pub path: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: u32,
    #[serde(default)]
    pub offset: u32,
}

/// A single search result: the indexed file entry plus, for content
/// matches, an FTS5 snippet with matched terms wrapped in
/// [`SNIPPET_START`]/[`SNIPPET_END`] markers.
#[derive(Debug, Serialize)]
pub struct SearchHit {
    #[serde(flatten)]
    pub entry: FileEntry,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SearchResults {
    pub results: Vec<SearchHit>,
    pub total: usize,
    pub query: String,
}

#[async_trait::async_trait]
pub trait SearchIndex: Send + Sync {
    async fn search(&self, query: SearchQuery) -> anyhow::Result<SearchResults>;
    async fn full_reindex(&self) -> anyhow::Result<()>;
    async fn upsert(&self, rel_path: &str) -> anyhow::Result<()>;
    async fn remove(&self, rel_path: &str) -> anyhow::Result<()>;
    async fn remove_prefix(&self, prefix: &str) -> anyhow::Result<()>;
    async fn rename_prefix(&self, old_prefix: &str, new_prefix: &str) -> anyhow::Result<()>;
}

#[derive(Clone)]
pub struct SearchIndexer {
    db: Pool,
    canonical_root: Arc<PathBuf>,
    writer: Arc<tokio::sync::Mutex<()>>,
}

/// Read a file's text content for full-text indexing, or `None` when the
/// file is not eligible: extension not text-like, larger than
/// [`MAX_CONTENT_INDEX_BYTES`], binary (NUL byte in the first chunk), or
/// unreadable. Never fails — ineligible files just skip content indexing.
fn read_indexable_content(abs_path: &Path, size: u64, extension: Option<&str>) -> Option<String> {
    let ext = extension?;
    if !CONTENT_INDEX_EXTENSIONS.contains(&ext) {
        return None;
    }
    if size > MAX_CONTENT_INDEX_BYTES {
        tracing::debug!(
            "Content index: skipping oversized file {} ({size} bytes)",
            abs_path.display()
        );
        return None;
    }

    // Enforce the cap on the read as well as the earlier metadata snapshot.
    let mut bytes = Vec::with_capacity(size as usize);
    match std::fs::File::open(abs_path)
        .and_then(|f| f.take(MAX_CONTENT_INDEX_BYTES + 1).read_to_end(&mut bytes))
    {
        Ok(n) if n as u64 > MAX_CONTENT_INDEX_BYTES => return None,
        Ok(_) => {}
        Err(e) => {
            tracing::debug!(
                "Content index: skipping unreadable file {}: {e}",
                abs_path.display()
            );
            return None;
        }
    };

    // Binary sniff: a NUL byte in the first chunk means this is not text.
    let sniff_len = bytes.len().min(BINARY_SNIFF_BYTES);
    if bytes[..sniff_len].contains(&0) {
        tracing::debug!("Content index: skipping binary file {}", abs_path.display());
        return None;
    }

    Some(
        String::from_utf8(bytes)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
    )
}

impl SearchIndexer {
    pub fn new(db: Pool, canonical_root: Arc<PathBuf>) -> Self {
        Self {
            db,
            canonical_root,
            writer: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    /// The watcher can see only the top directory of an imported tree. Replace
    /// that entire prefix, including paths that disappeared since the last scan.
    pub(crate) async fn reconcile(&self, paths: Vec<PathBuf>) -> anyhow::Result<HashSet<String>> {
        let _writer = self.writer.lock().await;
        let root = self.canonical_root.clone();
        let db = self.db.get().await?;
        db.interact(move |conn| -> anyhow::Result<_> {
            // Stage on this connection before acquiring the main database write
            // lock. SQLite can spill the temporary table to disk, keeping only
            // one file's text in the walker and leaving the last good index live.
            let tx = conn.transaction()?;
            tx.execute_batch(
                "CREATE TEMP TABLE pending_index (
                    path TEXT PRIMARY KEY, name TEXT, is_dir INTEGER, size INTEGER,
                    modified TEXT, mime_type TEXT, extension TEXT, content TEXT
                );",
            )?;
            let mut changed_dirs = HashSet::new();
            let full = paths.iter().any(|p| p.as_os_str().is_empty());
            {
                let mut insert = tx.prepare(
                    "INSERT OR REPLACE INTO pending_index VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )?;
                for rel in &paths {
                    if !rel.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
                        anyhow::bail!("Invalid index path: {}", rel.display());
                    }
                    // A queued event can refer to an ancestor that was replaced
                    // by a symlink before the scan started.
                    let path = root.join(rel);
                    if path != *root && path.canonicalize().is_ok_and(|p| p != path) {
                        continue;
                    }
                    scan_path(&root, &path, &mut insert)?;
                }
            }

            if full {
                tx.execute_batch("DELETE FROM file_index; DELETE FROM files_fts;")?;
            } else {
                for rel in &paths {
                    let prefix = index_path(rel);
                    delete_prefix(&tx, &prefix, &mut changed_dirs)?;
                }
                let mut dirs = tx.prepare("SELECT path FROM pending_index WHERE is_dir = 1")?;
                for dir in dirs.query_map([], |row| row.get::<_, String>(0))? {
                    changed_dirs.insert(dir?);
                }
            }
            let count = tx.execute(
                "INSERT INTO file_index (path, name, is_dir, size, modified, mime_type, extension)
                 SELECT path, name, is_dir, size, modified, mime_type, extension FROM pending_index",
                [],
            )?;
            tx.execute_batch(
                "INSERT INTO files_fts (path, content)
                 SELECT path, content FROM pending_index WHERE content IS NOT NULL;
                 DROP TABLE pending_index;",
            )?;
            tx.commit()?;
            if full {
                tracing::info!("Search index: full reindex complete ({count} entries)");
            }
            Ok(changed_dirs)
        }).await.map_err(|e| anyhow::anyhow!("Search index worker: {e}"))?
    }
}

fn index_path(path: &Path) -> String {
    path.iter()
        .map(|s| s.to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

// A literal prefix comparison keeps %, _, non-ASCII and case-distinct names
// separate. SQLite LIKE would fold ASCII case even when its wildcards are escaped.
fn delete_prefix(
    tx: &rusqlite::Transaction<'_>,
    prefix: &str,
    changed_dirs: &mut HashSet<String>,
) -> rusqlite::Result<()> {
    let mut stmt = tx.prepare(
        "DELETE FROM file_index WHERE path = ?1 OR instr(path, ?1 || '/') = 1
         RETURNING CASE WHEN is_dir THEN path END",
    )?;
    for dir in stmt.query_map([prefix], |row| row.get::<_, Option<String>>(0))? {
        changed_dirs.extend(dir?);
    }
    tx.execute(
        "DELETE FROM files_fts WHERE path = ?1 OR instr(path, ?1 || '/') = 1",
        [prefix],
    )?;
    Ok(())
}

#[async_trait::async_trait]
impl SearchIndex for SearchIndexer {
    async fn full_reindex(&self) -> anyhow::Result<()> {
        self.reconcile(vec![PathBuf::new()]).await?;
        Ok(())
    }

    async fn upsert(&self, rel_path: &str) -> anyhow::Result<()> {
        self.reconcile(vec![PathBuf::from(rel_path)]).await?;
        Ok(())
    }

    async fn remove(&self, rel_path: &str) -> anyhow::Result<()> {
        let _writer = self.writer.lock().await;
        let path = rel_path.to_owned();
        crate::db::interact(&self.db, move |conn| {
            let tx = conn.transaction()?;
            tx.execute("DELETE FROM file_index WHERE path = ?1", [&path])?;
            tx.execute("DELETE FROM files_fts WHERE path = ?1", [&path])?;
            tx.commit()
        })
        .await?;
        Ok(())
    }

    async fn remove_prefix(&self, rel_prefix: &str) -> anyhow::Result<()> {
        let _writer = self.writer.lock().await;
        let prefix = rel_prefix.to_owned();
        crate::db::interact(&self.db, move |conn| {
            let tx = conn.transaction()?;
            delete_prefix(&tx, &prefix, &mut HashSet::new())?;
            tx.commit()
        })
        .await?;
        Ok(())
    }

    async fn rename_prefix(&self, old: &str, new: &str) -> anyhow::Result<()> {
        // Either endpoint may have changed again before this background task
        // ran. Read the actual destination so overwrites and type changes also
        // refresh MIME, filename and FTS content.
        self.reconcile(vec![PathBuf::from(old), PathBuf::from(new)])
            .await?;
        Ok(())
    }

    async fn search(&self, query: SearchQuery) -> anyhow::Result<SearchResults> {
        let limit = query.limit.min(200);
        let offset = query.offset;
        let q_text = query.q.clone();

        let escaped_q = escape_like(&query.q);
        let fts_expr = fts5_match_expr(&query.q);

        // A whitespace-only query has no terms to match: content scope
        // matches nothing, and `both` degrades to a name search.
        let scope = match (query.scope, &fts_expr) {
            (SearchScope::Content, None) => {
                return Ok(SearchResults {
                    results: Vec::new(),
                    total: 0,
                    query: q_text,
                });
            }
            (SearchScope::Both, None) => SearchScope::Names,
            (s, _) => s,
        };

        let results = crate::db::interact(&self.db, move |conn| {
            let mut conditions: Vec<String> = Vec::new();
            let mut param_values: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();

            // ?1: query text for the name LIKE filter and prefix-match
            // ordering. Always bound; unused (but harmless) in content scope.
            param_values.push(Box::new(escaped_q));

            let mut next_param = 2u32;

            // Content matches come from a subquery against FTS5, joined on
            // path: INNER JOIN for content scope (FTS is the match), LEFT
            // JOIN for both (name OR content). The count variant skips the
            // snippet computation.
            let (select_join, count_join, snippet_col) = if scope == SearchScope::Names {
                (String::new(), String::new(), "NULL".to_string())
            } else {
                let fts_idx = next_param;
                param_values.push(Box::new(fts_expr.clone().unwrap_or_default()));
                next_param += 1;
                let join_kind = if scope == SearchScope::Content {
                    "JOIN"
                } else {
                    "LEFT JOIN"
                };
                (
                    format!(
                        "{join_kind} (SELECT path, snippet(files_fts, 1, \
                         '{SNIPPET_START}', '{SNIPPET_END}', '…', {SNIPPET_TOKENS}) AS snip, \
                         rank FROM files_fts WHERE files_fts MATCH ?{fts_idx}) s \
                         ON s.path = fi.path"
                    ),
                    format!(
                        "{join_kind} (SELECT path FROM files_fts \
                         WHERE files_fts MATCH ?{fts_idx}) s ON s.path = fi.path"
                    ),
                    "s.snip".to_string(),
                )
            };

            match scope {
                SearchScope::Names => conditions
                    .push("fi.name LIKE ('%' || ?1 || '%') ESCAPE '\\' COLLATE NOCASE".to_string()),
                // The inner join against the MATCH subquery is the filter.
                SearchScope::Content => {}
                SearchScope::Both => conditions.push(
                    "(fi.name LIKE ('%' || ?1 || '%') ESCAPE '\\' COLLATE NOCASE \
                     OR s.path IS NOT NULL)"
                        .to_string(),
                ),
            }

            if let Some(ref ft) = query.file_type {
                match ft {
                    FileType::Image => {
                        conditions.push("mime_type LIKE 'image/%'".to_string());
                    }
                    FileType::Video => {
                        conditions.push("mime_type LIKE 'video/%'".to_string());
                    }
                    FileType::Audio => {
                        conditions.push("mime_type LIKE 'audio/%'".to_string());
                    }
                    FileType::Document => {
                        conditions.push(
                            "extension IN (\
                             'pdf','doc','docx','xls','xlsx','ppt','pptx',\
                             'txt','md','csv','json','xml','yaml','yml','toml')"
                                .to_string(),
                        );
                    }
                    FileType::File => {
                        conditions.push("is_dir = 0".to_string());
                    }
                    FileType::Dir => {
                        conditions.push("is_dir = 1".to_string());
                    }
                }
            }

            if let Some(min) = query.min_size {
                conditions.push(format!("size >= ?{next_param}"));
                param_values.push(Box::new(min as i64));
                next_param += 1;
            }

            if let Some(max) = query.max_size {
                conditions.push(format!("size <= ?{next_param}"));
                param_values.push(Box::new(max as i64));
                next_param += 1;
            }

            if let Some(ref after) = query.after {
                conditions.push(format!("modified >= ?{next_param}"));
                param_values.push(Box::new(after.clone()));
                next_param += 1;
            }

            if let Some(ref before) = query.before {
                conditions.push(format!("modified <= ?{next_param}"));
                param_values.push(Box::new(before.clone()));
                next_param += 1;
            }

            if let Some(ref path_scope) = query.path {
                conditions.push(format!("instr(fi.path, ?{next_param} || '/') = 1"));
                param_values.push(Box::new(path_scope.clone()));
                next_param += 1;
            }

            let where_clause = if conditions.is_empty() {
                "1=1".to_string()
            } else {
                conditions.join(" AND ")
            };

            let count_sql =
                format!("SELECT COUNT(*) FROM file_index fi {count_join} WHERE {where_clause}");

            let params_refs: Vec<&dyn rusqlite::types::ToSql> =
                param_values.iter().map(|p| p.as_ref()).collect();

            let snapshot = conn.transaction()?;
            let total: usize = snapshot.query_row(
                &count_sql,
                rusqlite::params_from_iter(params_refs.iter().copied()),
                |row| row.get::<_, i64>(0),
            )? as usize;

            let limit_param_idx = next_param;
            let offset_param_idx = next_param + 1;

            // Content scope orders by FTS5 relevance; name/both keep the
            // exact-then-prefix-then-substring name ordering (content-only
            // hits in `both` fall into the last bucket).
            let order_clause = if scope == SearchScope::Content {
                "s.rank, fi.name COLLATE NOCASE".to_string()
            } else {
                "CASE \
                   WHEN fi.name = ?1 COLLATE NOCASE THEN 0 \
                   WHEN fi.name LIKE ?1 || '%' ESCAPE '\\' COLLATE NOCASE THEN 1 \
                   ELSE 2 \
                 END, \
                 fi.name COLLATE NOCASE"
                    .to_string()
            };

            let select_sql = format!(
                "SELECT fi.path, fi.name, fi.is_dir, fi.size, fi.modified, \
                        fi.mime_type, fi.extension, {snippet_col} \
                 FROM file_index fi {select_join} \
                 WHERE {where_clause} \
                 ORDER BY {order_clause}, fi.path \
                 LIMIT ?{limit_param_idx} OFFSET ?{offset_param_idx}"
            );

            param_values.push(Box::new(limit as i64));
            param_values.push(Box::new(offset as i64));

            let params_refs2: Vec<&dyn rusqlite::types::ToSql> =
                param_values.iter().map(|p| p.as_ref()).collect();

            let mut stmt = snapshot.prepare(&select_sql)?;
            let rows = stmt.query_map(
                rusqlite::params_from_iter(params_refs2.iter().copied()),
                |row| {
                    let path: String = row.get(0)?;
                    let name: String = row.get(1)?;
                    let is_dir: bool = row.get::<_, i32>(2)? != 0;
                    let size: u64 = row.get::<_, i64>(3)? as u64;
                    let modified_str: String = row.get(4)?;
                    let mime_type: Option<String> = row.get(5)?;
                    let extension: Option<String> = row.get(6)?;
                    let snippet: Option<String> = row.get(7)?;

                    let modified: DateTime<Utc> =
                        modified_str.parse::<DateTime<Utc>>().unwrap_or_default();

                    Ok(SearchHit {
                        entry: FileEntry {
                            name,
                            path,
                            is_dir,
                            size,
                            modified,
                            mime_type,
                            extension,
                        },
                        snippet,
                    })
                },
            )?;

            let results: Vec<SearchHit> = rows.collect::<Result<Vec<_>, _>>()?;

            Ok(SearchResults {
                results,
                total,
                query: q_text,
            })
        })
        .await?;

        Ok(results)
    }
}

fn scan_path(
    root: &Path,
    start: &Path,
    insert: &mut rusqlite::Statement<'_>,
) -> anyhow::Result<()> {
    let mut pending = vec![start.to_path_buf()];
    while let Some(path) = pending.pop() {
        let path = path.as_path();
        let metadata = match std::fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                tracing::warn!("Skipping {}: {e}", path.display());
                continue;
            }
        };
        let is_dir = metadata.is_dir();
        if !is_dir && !metadata.is_file() {
            continue;
        }

        if path != root {
            let modified: DateTime<Utc> =
                metadata.modified().unwrap_or(std::time::UNIX_EPOCH).into();
            let extension = if is_dir {
                None
            } else {
                path.extension()
                    .map(|s| s.to_string_lossy().to_ascii_lowercase())
            };
            let mime = if is_dir {
                None
            } else {
                mime_guess::from_path(path).first().map(|m| m.to_string())
            };
            let content = read_indexable_content(path, metadata.len(), extension.as_deref());
            insert.execute(params![
                index_path(path.strip_prefix(root)?),
                path.file_name().unwrap_or_default().to_string_lossy(),
                is_dir,
                if is_dir { 0 } else { metadata.len() as i64 },
                modified.to_rfc3339(),
                mime,
                extension,
                content
            ])?;
        }

        if is_dir {
            let entries = match std::fs::read_dir(path) {
                Ok(entries) => entries,
                Err(e) => {
                    tracing::warn!("Skipping unreadable directory {}: {e}", path.display());
                    continue;
                }
            };
            for entry in entries {
                match entry {
                    Ok(entry) => pending.push(entry.path()),
                    Err(e) => tracing::warn!("Skipping directory entry: {e}"),
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Guard: the bundled SQLite build must include the FTS5 extension that
    /// migration V5 and content search depend on.
    #[test]
    fn bundled_sqlite_has_fts5() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE VIRTUAL TABLE files_fts \
             USING fts5(path UNINDEXED, content, tokenize='unicode61');",
        )
        .expect("bundled SQLite lacks FTS5");

        conn.execute(
            "INSERT INTO files_fts (path, content) VALUES ('a.md', 'hello world')",
            [],
        )
        .unwrap();

        let n: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM files_fts WHERE files_fts MATCH '\"hello\"'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn fts5_match_expr_quotes_terms() {
        assert_eq!(fts5_match_expr("hello"), Some("\"hello\"".to_string()));
        assert_eq!(
            fts5_match_expr("hello world"),
            Some("\"hello\" \"world\"".to_string())
        );
    }

    #[test]
    fn fts5_match_expr_neutralizes_syntax() {
        // Operators and globs become literal phrases.
        assert_eq!(
            fts5_match_expr("\"foo\" OR bar*"),
            Some("\"\"\"foo\"\"\" \"OR\" \"bar*\"".to_string())
        );
        // Unbalanced quotes are doubled, never left dangling.
        assert_eq!(
            fts5_match_expr("\"unbalanced"),
            Some("\"\"\"unbalanced\"".to_string())
        );
    }

    #[test]
    fn fts5_match_expr_empty_for_whitespace() {
        assert_eq!(fts5_match_expr(""), None);
        assert_eq!(fts5_match_expr("   \t"), None);
    }

    /// Every sanitized expression must parse as valid FTS5, no matter how
    /// hostile the raw input.
    #[test]
    fn fts5_match_expr_never_errors() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE VIRTUAL TABLE f USING fts5(content);")
            .unwrap();

        for raw in [
            "\"foo\" OR bar*",
            "\"unbalanced",
            "(paren AND",
            "NEAR(a b)",
            "col:value",
            "a-b c+d",
            "***",
            "\"\"\"",
        ] {
            let expr = fts5_match_expr(raw).unwrap();
            let result: Result<i64, _> =
                conn.query_row("SELECT COUNT(*) FROM f WHERE f MATCH ?1", [&expr], |row| {
                    row.get(0)
                });
            assert!(
                result.is_ok(),
                "raw query {raw:?} (expr {expr:?}) errored: {result:?}"
            );
        }
    }
}
