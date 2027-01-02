//! The watcher infrastructure (spec section 20, L-02, Q27).
//!
//! Native notifications feed a bounded queue. The queue coalesces a burst of
//! events on one path, and when it is full it drops the paths and sets an
//! overflow flag, so the consumer rescans the whole repository instead of
//! missing a change. The watcher respects `.gitignore` and always watches
//! the Git index and the refs.

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct State {
    paths: BTreeSet<PathBuf>,
    overflow: bool,
    /// The time of the last push, for the debounce.
    last_push: Option<Instant>,
}

/// What the consumer takes from the queue.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Batch {
    pub paths: Vec<PathBuf>,
    /// The queue was full. Rescan the whole repository.
    pub overflow: bool,
    /// Nothing happened for the calm period: this batch is only the periodic
    /// reconcile, not a sign that an event was lost.
    pub idle: bool,
}

/// A bounded queue that coalesces repeated paths.
#[derive(Clone)]
pub struct CoalescingQueue {
    capacity: usize,
    state: Arc<(Mutex<State>, Condvar)>,
}

impl CoalescingQueue {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            state: Arc::default(),
        }
    }

    /// Events were lost: ask for a full rescan.
    fn push_overflow(&self) {
        let (lock, cv) = &*self.state;
        let mut s = lock.lock().unwrap();
        s.last_push = Some(Instant::now());
        s.paths.clear();
        s.overflow = true;
        cv.notify_all();
    }

    pub fn push(&self, path: PathBuf) {
        let (lock, cv) = &*self.state;
        let mut s = lock.lock().unwrap();
        s.last_push = Some(Instant::now());
        if s.overflow {
            // Already a full rescan: the path adds nothing.
        } else if s.paths.contains(&path) {
            // Coalesced.
        } else if s.paths.len() >= self.capacity {
            s.paths.clear();
            s.overflow = true;
        } else {
            s.paths.insert(path);
        }
        cv.notify_all();
    }

    /// Take everything, or wait up to `timeout` for the first event.
    pub fn take(&self, timeout: Duration) -> Batch {
        let (lock, cv) = &*self.state;
        let mut s = lock.lock().unwrap();
        if s.paths.is_empty() && !s.overflow {
            s = cv.wait_timeout(s, timeout).unwrap().0;
        }
        let batch = Batch {
            paths: std::mem::take(&mut s.paths).into_iter().collect(),
            overflow: s.overflow,
            idle: false,
        };
        s.overflow = false;
        batch
    }

    /// Wait for a burst to settle, then take it. It returns once no event
    /// arrived for `quiet` (200 to 500 ms), or after `max_wait` since the
    /// first event, so a steady stream still refreshes. If nothing happens for
    /// `reconcile_every`, it returns an overflow batch, so the consumer
    /// reconciles with a full rescan. A burst gives one batch.
    pub fn take_settled(
        &self,
        quiet: Duration,
        max_wait: Duration,
        reconcile_every: Duration,
    ) -> Batch {
        let (lock, cv) = &*self.state;
        let mut s = lock.lock().unwrap();
        let idle_end = Instant::now() + reconcile_every;
        while s.paths.is_empty() && !s.overflow {
            let now = Instant::now();
            if now >= idle_end {
                return Batch {
                    paths: Vec::new(),
                    overflow: true,
                    idle: true,
                };
            }
            s = cv.wait_timeout(s, idle_end - now).unwrap().0;
        }
        let first = Instant::now();
        loop {
            let since_last = s.last_push.map_or(quiet, |t| t.elapsed());
            if since_last >= quiet || first.elapsed() >= max_wait {
                break;
            }
            let wait = (quiet - since_last).min(max_wait.saturating_sub(first.elapsed()));
            s = cv.wait_timeout(s, wait).unwrap().0;
        }
        let batch = Batch {
            paths: std::mem::take(&mut s.paths).into_iter().collect(),
            overflow: s.overflow,
            idle: false,
        };
        s.overflow = false;
        batch
    }
}

/// Is this path one that live mode must see?
fn relevant(root: &Path, ignore: &Gitignore, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return false;
    };
    let mut parts = rel.components().map(|c| c.as_os_str().to_string_lossy());
    if parts.next().as_deref() == Some(".git") {
        // The index, HEAD and the refs. Not the object database.
        let rest: Vec<_> = parts.collect();
        return matches!(
            rest.first().map(|s| &**s),
            Some("index" | "HEAD" | "packed-refs" | "refs")
        );
    }
    !ignore
        .matched_path_or_any_parents(rel, path.is_dir())
        .is_ignore()
}

/// The folders without the ones that are in another one: they are watched with it.
fn outermost<'a>(roots: impl Iterator<Item = &'a Path> + Clone) -> Vec<PathBuf> {
    let set: BTreeSet<&Path> = roots.collect();
    set.iter()
        .filter(|root| !set.iter().any(|o| o != *root && root.starts_with(o)))
        .map(|root| root.to_path_buf())
        .collect()
}

/// Watches worktrees or two folders. Dropping it stops the watcher.
pub struct LiveWatcher {
    _watcher: RecommendedWatcher,
    pub queue: CoalescingQueue,
}

impl LiveWatcher {
    /// Watch the worktree of a repository, without its ignored files. A link in it is
    /// not followed, so nothing outside is watched. When `.git` itself is a link or a
    /// file, the periodic reconcile finds a change of the index and the refs.
    pub fn repository(root: &Path, capacity: usize) -> notify::Result<Self> {
        Self::worktrees(&[root], capacity)
    }

    /// The same for several worktrees.
    pub fn worktrees(roots: &[&Path], capacity: usize) -> notify::Result<Self> {
        let mut watched = Vec::new();
        for root in roots {
            let root = root.canonicalize()?;
            let mut builder = GitignoreBuilder::new(&root);
            for rules in [".gitignore", ".git/info/exclude"] {
                // With no rules, the watcher only sees more changes than it must.
                let _ = crate::folder::add_rules(&mut builder, &root, Path::new(rules));
            }
            let ignore = builder
                .build()
                .map_err(|e| notify::Error::generic(&e.to_string()))?;
            watched.push((root, ignore));
        }
        let roots = outermost(watched.iter().map(|(root, _)| root.as_path()));
        let config = Config::default().with_follow_symlinks(false);
        Self::watch(&roots, config, capacity, move |p| {
            // A worktree can be in an ignored folder of another one.
            watched
                .iter()
                .any(|(root, ignore)| relevant(root, ignore, p))
        })
    }

    /// Watch two folders with everything in them (FD-03, #541). A link in them is
    /// not followed, so a change outside the folders is not seen.
    pub fn folders(base: &Path, head: &Path, capacity: usize) -> notify::Result<Self> {
        let roots = outermost([base, head].into_iter());
        let config = Config::default().with_follow_symlinks(false);
        Self::watch(&roots, config, capacity, |_| true)
    }

    fn watch(
        roots: &[PathBuf],
        config: Config,
        capacity: usize,
        keep: impl Fn(&Path) -> bool + Send + 'static,
    ) -> notify::Result<Self> {
        let queue = CoalescingQueue::new(capacity);
        let q = queue.clone();
        let handler = move |res: notify::Result<Event>| match res {
            // The system dropped events, and does not say for which paths.
            Ok(ev) if ev.need_rescan() => q.push_overflow(),
            Ok(ev) => {
                // Reading a file or the index is not a change. The refresh that
                // a change starts reads them, so counting an access would make
                // each refresh start the next one, for ever.
                if matches!(ev.kind, EventKind::Access(_)) {
                    return;
                }
                for p in ev.paths {
                    if keep(&p) {
                        q.push(p);
                    }
                }
            }
            // A notification error may hide events: ask for a rescan.
            Err(_) => q.push_overflow(),
        };
        let mut watcher = RecommendedWatcher::new(handler, config)?;
        for root in roots {
            watcher.watch(root, RecursiveMode::Recursive)?;
        }
        Ok(Self {
            _watcher: watcher,
            queue,
        })
    }
}
