//! The open contract an Anemnez extension is written against (`docs/specs/CONTRACT.md`).
//!
//! An extension offers three things: **calls**, described by its own proto with the options in
//! `crates/anemnez-extension/proto/anemnez/extension/v1/options.proto`; **events**, one resumable stream; and **health**,
//! state with parts. Nothing here knows a platform: no Fabric, no swarm, no launchd. Hosted on the
//! Anemnez platform an extension gains more faces and reach; on its own it is a complete program.
//!
//! These are plain Rust types for the contract's vocabulary. The protos are the source of truth,
//! and a test holds every enum here to its proto, name for name.

pub mod at_most;
pub mod caller;
pub mod carried;
pub mod catalog;
pub mod cursor;
pub mod describe;
pub mod described;
pub mod descriptor;
pub mod egress;
pub mod exposure;
pub mod filled;
pub mod flight;
pub mod frame;
pub mod health;
pub mod label;
pub mod mcp;
pub mod media;
pub mod options;
pub mod peer;
pub mod resource_from;
pub mod said;
pub mod signed;
pub mod teaching;
pub mod visible;

/// The response header an Events read names where it read with, `<node>@<committed end>` (D m/42395, M m/42499): the
/// one name every face sends and every bridge reads.
pub const READ_AT_METADATA: &str = "anemnez-read-at";

/// The proto files, for a build that compiles them (`prost`, `tonic`) or a tool that reads them.
pub mod protos {
    pub const OPTIONS: &str = include_str!("../proto/anemnez/extension/v1/options.proto");
    pub const EVENTS: &str = include_str!("../proto/anemnez/extension/v1/events.proto");
    pub const HEALTH: &str = include_str!("../proto/anemnez/extension/v1/health.proto");
    pub const TEACHING: &str = include_str!("../proto/anemnez/extension/v1/teaching.proto");
    /// The cursor face (CONTRACT.md §2a): offered only where a product declares it.
    pub const CURSOR: &str = include_str!("../proto/anemnez/extension/v1/cursor.proto");
    /// The configuration capability (anemnez-service CONFIG_STANDARD §2c): served only where a product states
    /// `config_served`.
    pub const CONFIG: &str = include_str!("../proto/anemnez/extension/v1/config.proto");
    /// A product's own long calls held as jobs (CONTRACT.md §7, D m/87209): served only where a product states
    /// `jobs_served`.
    pub const JOBS: &str = include_str!("../proto/anemnez/extension/v1/jobs.proto");
    /// An instance's own logs, a page at a time (CONTRACT.md §2b, D m/87899): served only where a product states
    /// `logs_served`.
    pub const LOGS: &str = include_str!("../proto/anemnez/extension/v1/logs.proto");
    /// What an instance's stores hold on its host's volumes (CONTRACT.md §2c, D m/90577): served only where a product
    /// states `resources_served`.
    pub const RESOURCES: &str = include_str!("../proto/anemnez/extension/v1/resources.proto");

    /// Where each proto sits under an include root, as `import` names it.
    pub const FILES: [(&str, &str); 9] = [
        ("anemnez/extension/v1/options.proto", OPTIONS),
        ("anemnez/extension/v1/events.proto", EVENTS),
        ("anemnez/extension/v1/health.proto", HEALTH),
        ("anemnez/extension/v1/teaching.proto", TEACHING),
        ("anemnez/extension/v1/cursor.proto", CURSOR),
        ("anemnez/extension/v1/config.proto", CONFIG),
        ("anemnez/extension/v1/jobs.proto", JOBS),
        ("anemnez/extension/v1/logs.proto", LOGS),
        ("anemnez/extension/v1/resources.proto", RESOURCES),
    ];

    /// Write every proto under `root` (`root/anemnez/extension/v1/…`), for a build script that
    /// compiles an extension's own proto: add `root` as an include path, and the version of this
    /// crate you depend on IS the contract you compile against, with no copy in your repository.
    ///
    /// ```no_run
    /// // build.rs
    /// let root = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("proto");
    /// anemnez_extension::protos::write_all(&root).unwrap();
    /// // then: tonic_build / prost_build with `root` among the include paths
    /// ```
    pub fn write_all(root: &std::path::Path) -> std::io::Result<()> {
        write_files(root, &FILES)
    }

    /// Write each `(path, text)` of `files` under `root`, only when its bytes differ, stamped with the epoch: the one
    /// writer for every crate that ships its protos as text (anemnez-forge's, anemnez-chat's and anemnez-tracker's
    /// `FILES`, and this crate's own through [`write_all`]), so none keeps a copy and every one gets the stamp below.
    ///
    /// ```no_run
    /// // build.rs: the contract's protos, then forge's beside them.
    /// let root = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("proto");
    /// anemnez_extension::protos::write_all(&root).unwrap();
    /// // anemnez_extension::protos::write_files(&root, &anemnez_forge::protos::FILES).unwrap();
    /// ```
    ///
    /// # Errors
    /// The filesystem's.
    pub fn write_files(root: &std::path::Path, files: &[(&str, &str)]) -> std::io::Result<()> {
        let mut written_into = std::collections::BTreeSet::new();
        for (path, text) in files {
            let file = root.join(path);
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            // Written only when different, so a build script does not re-trigger a rebuild. A file it writes is stamped
            // with the epoch: a fresh OUT_DIR's first write is otherwise newer than the build script's own run, so
            // cargo reads each rerun-if-changed proto as changed on the next build and reruns every consumer's build
            // script once more (C: a second workspace build of 200 to 325 s on every fresh gate tree). Mtime never decides
            // a rebuild here (D, review of 2f2ca61): every caller writes into its own OUT_DIR from its own build.rs and
            // compiles from it in that run. New bytes come only from a new build of this crate, a build dependency of
            // that script, so cargo reruns the script itself, which rewrites the files (their bytes differ) and compiles
            // them then. The stamp only stops the next build reading its own write as a change.
            if std::fs::read_to_string(&file).ok().as_deref() != Some(text) {
                std::fs::write(&file, text)?;
                std::fs::File::options().write(true).open(&file)?.set_modified(std::time::UNIX_EPOCH)?;
                written_into.extend(
                    file.ancestors().skip(1).take_while(|dir| dir.starts_with(root)).map(std::path::Path::to_path_buf),
                );
            }
        }
        // The directories it wrote into are stamped too, root among them (E m/100181): tonic's rerun-if-changed names the
        // include dir, cargo reads a directory's mtime as well as a file's, and a fresh folder is otherwise newer than the
        // build script's run, so every consumer's build script reruns once more after a fresh build. A directory is
        // stamped last and deepest first: making or writing an entry moves its directory's mtime, stamping a child's
        // does not.
        let mut dirs: Vec<_> = written_into.into_iter().collect();
        dirs.sort_by_key(|dir| std::cmp::Reverse(dir.components().count()));
        for dir in dirs {
            std::fs::File::open(&dir)?.set_modified(std::time::UNIX_EPOCH)?;
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use std::time::UNIX_EPOCH;

        /// CONTRACT.md §2a: the cursor face is the contract's, written out with every other proto, so a product's build
        /// compiles it from the version it depends on, never a copy. Its two calls and the refusal names it answers by
        /// are the ones the kernel and its host use. Red with cursor.proto left out of FILES.
        #[test]
        fn the_cursor_face_is_one_of_the_contracts_protos() {
            let (_, text) = super::FILES
                .iter()
                .find(|(path, _)| *path == "anemnez/extension/v1/cursor.proto")
                .expect("cursor.proto is written with the contract's protos");
            assert!(text.contains("service Cursor {"), "the Cursor service");
            for call in ["rpc Next(CursorNextRequest) returns (CursorNextReply)", "rpc Commit(CursorCommitRequest)"] {
                assert!(text.contains(call), "{call}");
            }
            for name in [
                crate::refusal::CURSOR_FACE_UNSERVED,
                crate::refusal::CURSOR_NOT_YOURS,
                crate::refusal::COMMIT_PAST_END,
                crate::refusal::CURSOR_ITEM_UNREADABLE,
                crate::refusal::CURSOR_MARKS_UNREAD,
                crate::refusal::CURSOR_MARK_UNSPECIFIED,
                crate::refusal::CURSOR_SKIP_UNNAMED,
                crate::refusal::CURSOR_SKIP_NOT_UNREADABLE,
                crate::refusal::CURSOR_RANGE_UNREAD,
                crate::refusal::LOG_MOVED,
            ] {
                assert!(text.contains(&format!("`{name}`")), "the face's doc names {name}");
            }
        }

        /// C's ask: every proto write_all writes is stamped with the epoch, so a fresh OUT_DIR's protos never read as
        /// changed after the build script that wrote them. Red without the stamp.
        #[test]
        fn a_written_proto_is_stamped_with_the_epoch() {
            let dir = tempfile::tempdir().expect("a temp dir");
            super::write_all(dir.path()).expect("written");
            for (path, text) in super::FILES {
                let file = dir.path().join(path);
                assert_eq!(std::fs::read_to_string(&file).expect("read"), text, "{path}");
                let modified = std::fs::metadata(&file).expect("its metadata").modified().expect("an mtime");
                assert_eq!(modified, UNIX_EPOCH, "{path}");
            }
        }

        /// E m/100181: every directory write_files wrote into, the root among them, is stamped with the epoch, nested
        /// packages too, so cargo never reads a fresh folder under a rerun-if-changed include dir as changed. SEEN RED
        /// with the dir stamp removed: the root itself held its write time (1797356347 s), never the epoch.
        #[test]
        fn every_directory_written_into_is_stamped_with_the_epoch() {
            let dir = tempfile::tempdir().expect("a temp dir");
            let files = [
                ("a/b/c/deep.proto", "// deep"),
                ("a/b/side.proto", "// side"),
                ("a/top.proto", "// top"),
                ("e/f/g.proto", "// g"),
            ];
            super::write_files(dir.path(), &files).expect("written");
            let mut pending = vec![dir.path().to_path_buf()];
            let mut seen = 0;
            while let Some(at) = pending.pop() {
                let modified = std::fs::metadata(&at).expect("its metadata").modified().expect("an mtime");
                assert_eq!(modified, UNIX_EPOCH, "{}", at.display());
                seen += 1;
                for entry in std::fs::read_dir(&at).expect("listed") {
                    let entry = entry.expect("an entry");
                    if entry.file_type().expect("its type").is_dir() {
                        pending.push(entry.path());
                    }
                }
            }
            assert_eq!(seen, 6, "the walk reached the root, a, a/b, a/b/c, e and e/f");
        }

        /// D, review of 2f2ca61: a proto with stale bytes, an older contract's, is rewritten to this one's, so a build
        /// script that runs (as cargo runs it when this crate changes) compiles the new contract. Red if a differing
        /// file is left as it is.
        #[test]
        fn a_proto_with_stale_bytes_is_rewritten_to_the_contract() {
            let dir = tempfile::tempdir().expect("a temp dir");
            let (path, text) = super::FILES[0];
            let file = dir.path().join(path);
            std::fs::create_dir_all(file.parent().expect("its directory")).expect("made");
            std::fs::write(&file, "// an older contract's options.proto").expect("stale");
            super::write_all(dir.path()).expect("written");
            assert_eq!(std::fs::read_to_string(&file).expect("read"), text, "the contract's bytes, not the stale ones");
        }

        /// A proto whose bytes already match is left as it is, its own mtime kept: only a write is stamped.
        #[test]
        fn a_proto_that_matches_is_not_written_again() {
            let dir = tempfile::tempdir().expect("a temp dir");
            super::write_all(dir.path()).expect("written");
            let (path, text) = super::FILES[0];
            let file = dir.path().join(path);
            std::fs::write(&file, text).expect("rewritten by hand, its mtime now its own");
            let kept = std::fs::metadata(&file).expect("its metadata").modified().expect("an mtime");
            super::write_all(dir.path()).expect("again");
            assert_eq!(std::fs::metadata(&file).expect("its metadata").modified().expect("an mtime"), kept);
            assert_ne!(kept, UNIX_EPOCH, "the hand write gave it a time of its own");
        }
    }
}

/// Named refusals a caller acts on (CONTRACT.md `#a-product-pushes-events-as-a-stream-it-serves`).
pub mod refusal {
    /// What a consumer is told, typed, when a product's `Events/Watch` is unserved (an older producer, or
    /// a Journal): it reads with `Events/Call` instead, never retrying an Unclear (D).
    pub const WATCH_UNSERVED: &str = "watch-unserved";
    /// `Events/Call` or `Events/Watch` on a product whose events are not on its hydramq-events log yet:
    /// read them with `Events/Events` until it moves (CONTRACT.md
    /// `#a-products-events-are-read-through-one-call`).
    pub const EVENTS_CALL_UNSERVED: &str = "events-call-unserved";
    /// An instance-scoped cursor presented to another instance: subscribe afresh, and surface the gap.
    pub const CURSOR_NOT_MINE: &str = "cursor-not-mine";
    /// The stream's principal token ran out: re-mint, and resume from the last cursor.
    pub const EXPIRED: &str = "expired";
    /// The gRPC trailer that types a stream's end, so a consumer never reads it off the message (A m/25170, D
    /// m/25187): a status carrying [`END_METADATA_KEY`] = [`WATCH_RENEW`] is a watch the product ended at its
    /// token's life, to be re-minted, re-opened and resumed from the last cursor. A call's own `expired` (the
    /// Verifier's) never carries it, so the message alone never reads as a renewal.
    pub const END_METADATA_KEY: &str = "anemnez-end";
    /// The [`END_METADATA_KEY`] value of a stream ended at its token's life: renew, never a failure.
    pub const WATCH_RENEW: &str = "watch-renew";
    /// The cursor is older than what the extension still keeps: start fresh at the head, and
    /// surface the gap to the subscriber's owner, never paper over it.
    pub const OUT_OF_RANGE: &str = "out-of-range";
    /// The subscriber fell behind the live stream and events were dropped: the stream ends with this,
    /// never silently; resubscribe from the last cursor seen and surface the gap.
    pub const DATA_LOSS: &str = "data-loss";
    /// The instance is draining: the stream sent every event it held, then ended, retryable. Subscribe afresh at
    /// another instance from your own checkpoint (a cursor is its instance's own, so this one's is `cursor-not-mine`
    /// there) and surface the gap: no lossless resumption is promised (CONTRACT.md §8.3).
    pub const DRAINING: &str = "draining";
    /// `Events/Watch` past the most concurrent watches a product's log face holds (each is a thread of its own):
    /// refused at once, never queued; retry later or read with `Events/Call` (CONTRACT.md, the log face).
    pub const EVENTS_WATCH_BUSY: &str = "events-watch-busy";
    /// `Events/Call` whose read on the product's log didn't answer within the face's bound: Unclear, retry.
    pub const EVENTS_CALL_UNANSWERED: &str = "events-call-unanswered";
    /// `Events/Call` past the most concurrent reads a product's log face holds (each holds a blocking thread
    /// while it reads): refused at once, never queued; retry later (CONTRACT.md, the log face).
    pub const EVENTS_CALL_BUSY: &str = "events-call-busy";
    /// `Events/Call` or `Events/Watch` on a log its product can't open or read (it won't open, its directory can't be
    /// made, its records don't read): never load, so a retry won't read it either (D m/32403, CONTRACT.md, the log
    /// face). The reason follows the name.
    pub const EVENTS_LOG_UNREADABLE: &str = "events-log-unreadable";
    /// The product's own authorization of an `Events/Call` or `Events/Watch` refused it, or didn't answer within
    /// its bound: nothing of the log is served (CONTRACT.md, the log face). The reason follows the name.
    pub const UNAUTHORIZED: &str = "unauthorized";
    /// A read whose cursor is past the replica's committed end, after its wait (ergon:M/log-face-any-replica; D m/42395,
    /// m/43122): Unavailable, this name first, the node and the end in the `anemnez-read-at` header. A router reads it
    /// by this name and tries the next replica. The same words as hydramq-events' `REPLICA_BEHIND`, held to it by a
    /// parity row in -serve, so a reader of this crate never takes hydramq (rule 7: the leaves stay SDK-free).
    pub const REPLICA_BEHIND: &str = "replica-behind";
    /// A descriptor declaring `cursor_scope: INSTANCE` over a log face read from a replica (one that says its committed
    /// end): a replica's cursor resumes at any instance, so its face declares SWARM (ergon:M/log-face-any-replica, D
    /// m/42395). Refused when the faces are built, and every read is refused by it too, so it is never served unsaid.
    pub const REPLICA_NEEDS_SWARM_SCOPE: &str = "replica-needs-swarm-scope";
    /// A keyed-route call carried an empty key: refused by the bridge before the call leaves, since
    /// no holder can be resolved for it.
    pub const NO_KEY: &str = "no-key";
    /// A call whose method declares a route this build doesn't know (a newer descriptor's variant): refused by name,
    /// `route-unknown: <method>`, never sent local-first or any (D m/22441).
    pub const ROUTE_UNKNOWN: &str = "route-unknown";
    /// `Cursor/Next` or `Cursor/Commit` on a product that declares no cursor face (CONTRACT.md §2a): it keeps no
    /// recipient's marks to serve, so a retry won't either.
    pub const CURSOR_FACE_UNSERVED: &str = "cursor-face-unserved";
    /// `Cursor/Next` or `Cursor/Commit` from a caller that is neither the recipient named nor a product on the face's
    /// `callers = PRODUCT` list (CONTRACT.md §2a): another's marks are never read or moved.
    pub const CURSOR_NOT_YOURS: &str = "cursor-not-yours";
    /// A request carrying a value in a field its descriptor says the caller fills (`anemnez_field.filled = CALLER`)
    /// that isn't the caller's own, as its verified principal says (D m/83881 caller-never-trusted): refused on every
    /// face, the field's name following, never its value.
    pub const CALLER_FIELD_NOT_YOURS: &str = "caller-field-not-yours";
    /// A call to a method that names its resource (`resource_from`, CONTRACT.md §1) whose request doesn't fill it: a
    /// field empty, or holding `/`, `:`, a brace or a control character, or bytes that don't read (M m/93708). Refused
    /// before anything judges the call, the field's name following, never its value.
    pub const RESOURCE_UNREAD: &str = "resource-unread";
    /// `Cursor/Commit` through a position past the log's end (CONTRACT.md §2a): no client was handed it, and committing
    /// it would skip the items between for good. The end follows the name.
    pub const COMMIT_PAST_END: &str = "commit-past-end";
    /// `Cursor/Next` met an event at the recipient's next position that the product can't read as an item (M m/58308):
    /// never taken as not the recipient's, which would move the scan past it and lose it silently. The position and
    /// why follow the name; the product says it in its Health.
    pub const CURSOR_ITEM_UNREADABLE: &str = "cursor-item-unreadable";
    /// `Cursor/Next` couldn't read the recipient's marks from the product's store (M m/58308): never read as a fresh
    /// recipient's, which would hand every item again.
    pub const CURSOR_MARKS_UNREAD: &str = "cursor-marks-unread";
    /// `Cursor/Commit` naming no mark (M m/58440): never read as `acked`, which would move the load-bearing mark on a
    /// request that didn't say so.
    pub const CURSOR_MARK_UNSPECIFIED: &str = "cursor-mark-unspecified";
    /// `Cursor/Commit` of `acked` crossing a position the product can't read, without naming it as a skip (D m/58574):
    /// refused, nothing written, naming the position, so no item is lost without a record. Positions below the retained
    /// start (a trim) are not unreadable, and never refused for.
    pub const CURSOR_SKIP_UNNAMED: &str = "cursor-skip-unnamed";
    /// `Cursor/Commit` whose skip names a position the product reads fine (D m/58574): refused, so the skip record only
    /// ever names a real loss.
    pub const CURSOR_SKIP_NOT_UNREADABLE: &str = "cursor-skip-not-unreadable";
    /// `Cursor/Commit` of `acked` whose range couldn't be read within the call's bound (D m/58574, M m/58584): Unclear,
    /// nothing written, naming how far the read got (`read_to`). The client commits through `read_to` first, so the mark
    /// rises in steps and a client back from a long sleep always gets past.
    pub const CURSOR_RANGE_UNREAD: &str = "cursor-range-unread";
    /// `Cursor/Commit` naming a log other than the one the producer keeps now (D's must a-source-is-its-data, m/95927):
    /// the log was wiped or restored since the client read its marks, so nothing is moved. The producer's log id
    /// follows the name; the client treats the source as new.
    pub const LOG_MOVED: &str = "log-moved";
}

/// The principal token (CONTRACT.md `#every-call-carries-its-callers-principal`).
pub mod principal;

#[cfg(test)]
mod parity_tests;
