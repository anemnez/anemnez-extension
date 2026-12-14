//! A carried call's reads of a product's own HTTP routes (ergon:M/carried-http-reads; K m/23): the prefixes a product
//! declares, checked once when its plane is built. Its names are [`super`]'s, re-exported there.

use std::sync::Arc;

/// The prefixes of a product's own HTTP routes a carried GET or HEAD may reach (ergon:M/carried-http-reads; K m/23):
/// declared by the product ([`crate::serve::ProductRoutes::carried_reads`]), read once when the plane is built. A
/// carried call reaches no HTTP route but under one of them, by GET or HEAD alone, on a plain path; anything else stays
/// `carried-write-unbound`. Default none.
#[derive(Clone, Debug, Default)]
pub struct HttpReads(Arc<Vec<String>>);

impl HttpReads {
    /// The prefixes, each checked: a plain path whose first segment is neither empty nor holds a `.`, so none covers
    /// the root, a gRPC service path (`/<package>.<Service>/...`) or a contract face, nor is one of the SDK's own
    /// (`/~`, `/metrics`, `/health`; the web root is closed, D's ruling), so none opens an SDK
    /// route to a carried caller. A trailing `/` is dropped.
    ///
    /// # Errors
    /// The first prefix refused.
    pub fn of<'a>(prefixes: impl IntoIterator<Item = &'a str>) -> Result<HttpReads, &'a str> {
        let mut kept = Vec::new();
        for prefix in prefixes {
            let trimmed = prefix.strip_suffix('/').unwrap_or(prefix);
            let first = trimmed.strip_prefix('/').and_then(|rest| rest.split('/').next());
            if first.is_none_or(|first| first.is_empty() || first.contains('.') || sdk_root(first)) || !plain(trimmed) {
                return Err(prefix);
            }
            kept.push(trimmed.to_owned());
        }
        Ok(HttpReads(Arc::new(kept)))
    }

    /// Whether none is declared.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether a carried call of `method` to `path` is one of these reads: GET or HEAD, a plain path, at a prefix or
    /// under it by whole segments (`/files` covers `/files` and `/files/a`, never `/filesystem`). Pure.
    #[must_use]
    pub fn admits(&self, method: &http::Method, path: &str) -> bool {
        (method == http::Method::GET || method == http::Method::HEAD)
            && plain(path)
            && self.0.iter().any(|prefix| {
                path.strip_prefix(prefix.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
    }
}

/// The web root's first segments the SDK keeps for itself: its routes under `/~/`, and `/metrics` and `/health` (D's
/// ruling, the SDK root is closed). No carried read may be declared under one.
const SDK_ROOT_SEGMENTS: [&str; 3] = ["~", "metrics", "health"];

/// Whether a prefix's first segment is one of `SDK_ROOT_SEGMENTS`, said plainly or percent-encoded, in any case.
fn sdk_root(first: &str) -> bool {
    let lower = first.to_ascii_lowercase().replace("%7e", "~");
    SDK_ROOT_SEGMENTS.contains(&lower.as_str())
}

/// Whether `path` is plain: it begins with `/`, and no segment is `.` or `..`, said plainly or percent-encoded, nor
/// holds a `/` sent encoded, so no carried read climbs out of its prefix however a router reads it. Empty segments are
/// left to the router.
fn plain(path: &str) -> bool {
    path.starts_with('/')
        && path.split('/').all(|segment| {
            let lower = segment.to_ascii_lowercase();
            !lower.contains("%2f") && !matches!(lower.replace("%2e", ".").as_str(), "." | "..")
        })
}
