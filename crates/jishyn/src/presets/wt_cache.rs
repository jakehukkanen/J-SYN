//! Bounded in-memory cache for custom `.wav` wavetables keyed by `(PathBuf, len, mtime)`.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use jishyn_dsp::Wavetable;

const MAX_CACHED_WAVETABLES: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
struct WavetableCacheKey {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
}

struct WavetableCache {
    entries: VecDeque<(WavetableCacheKey, Arc<Wavetable>)>,
}

impl WavetableCache {
    fn new() -> Self {
        Self {
            entries: VecDeque::with_capacity(MAX_CACHED_WAVETABLES),
        }
    }

    fn get(&mut self, key: &WavetableCacheKey) -> Option<Arc<Wavetable>> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(pos)?;
        let wt = Arc::clone(&entry.1);
        self.entries.push_back(entry);
        Some(wt)
    }

    fn insert(&mut self, key: WavetableCacheKey, wt: Arc<Wavetable>) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(pos);
        } else if self.entries.len() >= MAX_CACHED_WAVETABLES {
            self.entries.pop_front();
        }
        self.entries.push_back((key, wt));
    }
}

fn wavetable_cache() -> &'static Mutex<WavetableCache> {
    static CACHE: OnceLock<Mutex<WavetableCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(WavetableCache::new()))
}

fn wavetable_cache_key(path: &Path) -> Option<WavetableCacheKey> {
    let meta = std::fs::metadata(path).ok()?;
    Some(WavetableCacheKey {
        path: path.to_path_buf(),
        len: meta.len(),
        modified: meta.modified().ok(),
    })
}

/// Looks up a custom `.wav` wavetable in the bounded in-memory cache without touching audio decoding.
pub fn lookup_wavetable_cached(path: &Path) -> Option<Arc<Wavetable>> {
    let key = wavetable_cache_key(path)?;
    wavetable_cache().lock().ok()?.get(&key)
}

/// Loads a custom `.wav` wavetable, returning a cached `Arc<Wavetable>` when unchanged on disk.
pub fn load_wavetable_cached(path: &Path) -> Result<Arc<Wavetable>, String> {
    let key = wavetable_cache_key(path);
    if let Some(ref k) = key {
        if let Ok(mut guard) = wavetable_cache().lock() {
            if let Some(hit) = guard.get(k) {
                return Ok(hit);
            }
        }
    }
    let wt = Arc::new(Wavetable::load_from_wav(path)?);
    if let Some(k) = key {
        if let Ok(mut guard) = wavetable_cache().lock() {
            guard.insert(k, Arc::clone(&wt));
        }
    }
    Ok(wt)
}
