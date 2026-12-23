//! Small fixed-capacity LRU cache for decoded/rasterised images, shared by
//! every pixel surface's `PaintSurface::surface_draw_image`.
//!
//! # Why
//!
//! `Image` deliberately carries no cache itself (see
//! [`crate::primitives::image`]'s module docs) — decoding is a backend
//! concern. Each `surface_draw_image` call decodes `image.source` on demand and caches
//! the result keyed on a cheap hash of the encoded bytes/path, the resolved
//! paint size, and DPI scale. Two calls for the same source at the same size
//! and scale reuse the same decoded value; a cache miss still leaves the
//! `surface_draw_image` implementation to decide what to decode (e.g. GTK can cache
//! the already-scaled `Pixbuf` since `scale_simple` has non-trivial cost).
//!
//! # Shape
//!
//! [`DEFAULT_CAPACITY`] stays small (UI chrome — app icons, toolbar
//! glyphs — not a media gallery): a backend whose `surface_draw_image`
//! still decodes at the *source's* full resolution (caching that single
//! full-size decode under whatever target size it's given, e.g. macOS and
//! Win's current `(0, 0)` key — see each backend's own `surface.rs` docs)
//! must not raise its capacity without first bounding what it decodes, or
//! a gallery-sized grid of large sources turns a gigabyte-scale cache into
//! a double-digit-gigabyte one.
//!
//! A backend whose decode is already bounded to (at or near) its paint
//! size — GTK's `gtk::surface::image` module, TUI's
//! `tui::image_decode` — picks [`TARGET_SIZE_CAPACITY`] instead via
//! [`ImageCache::with_capacity`]: there, an entry's memory footprint is
//! bounded by what's on screen, not by the encoded source's resolution, so
//! a hundred-plus small entries cost a fraction of what a single
//! full-resolution decode of one large source photo would — large enough
//! that a grid of thumbnails bigger than one screen doesn't cycle every
//! entry out on every scroll/repaint. A caller with a different sizing
//! need (very large tiles, a tight memory budget) picks its own capacity
//! via [`ImageCache::with_capacity`] too. Eviction itself is a small
//! linear `Vec` scan/rewrite per lookup — simpler than an intrusive LRU
//! list, and cheap enough at either capacity.
//!
//! Generic over the decoded value type `T` so each backend can plug in
//! its own native type — `gdk_pixbuf::Pixbuf` on GTK, `CGImage` on macOS,
//! `ID2D1Bitmap` on Win — without this module depending on any of them.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use crate::primitives::image::ImageSource;

/// Default capacity for a fresh [`ImageCache`] — see the module docs'
/// "Shape" section. Deliberately small: a backend that decodes at full
/// source resolution (not yet at/near its paint size) uses this via
/// [`ImageCache::default`], so this stays sized for UI chrome rather than
/// a media gallery.
pub const DEFAULT_CAPACITY: usize = 16;

/// Capacity for a backend whose decode is already bounded to (or near) its
/// paint size — see the module docs' "Shape" section. Picked explicitly
/// via [`ImageCache::with_capacity`], not [`ImageCache::default`].
/// Only the GTK and TUI-image backends decode at target size, so this
/// exists only when one of them is built.
#[cfg(any(test, feature = "gtk", feature = "tui-images"))]
pub const TARGET_SIZE_CAPACITY: usize = 256;

/// Cache key: [`ImageSource`]'s content hash plus the target size (in
/// device pixels, already rounded by the caller) and DPI scale a decode
/// was rasterised at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ImageCacheKey {
    source_hash: u64,
    width: u32,
    height: u32,
    /// `scale * 1000`, rounded — `f32` isn't `Hash`/`Eq`, and DPI scale
    /// only ever needs a few decimal digits of precision (real scale
    /// factors are values like `1.0`, `1.25`, `1.5`, `2.0`).
    scale_millis: u32,
}

impl ImageCacheKey {
    fn new(source: &ImageSource, width: u32, height: u32, scale: f32) -> Self {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        source.hash(&mut hasher);
        Self {
            source_hash: hasher.finish(),
            width,
            height,
            scale_millis: (scale.max(0.0) * 1000.0).round() as u32,
        }
    }
}

/// Fixed-capacity LRU cache mapping an `(ImageSource, size, scale)`
/// key to a backend's decoded/rasterised image type `T`. See the module
/// docs.
pub struct ImageCache<T> {
    capacity: usize,
    // Recency order: front = least recently used, back = most recently
    // used. A linear `Vec` scan/rewrite per lookup is cheaper in practice
    // — and much simpler — than an intrusive LRU list at this cache's
    // actual size (see `DEFAULT_CAPACITY`'s doc for that size).
    order: Vec<ImageCacheKey>,
    entries: HashMap<ImageCacheKey, T>,
}

impl<T> ImageCache<T> {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            order: Vec::new(),
            entries: HashMap::new(),
        }
    }

    /// Look up a cached decode for `(source, width, height, scale)`. On a
    /// miss, runs `decode` and caches its result if it returns `Some`; a
    /// `None` result is never cached, so a transient decode failure
    /// doesn't wedge a source out of ever being retried on a later paint
    /// (e.g. a file that doesn't exist yet at first paint but is written
    /// before the next one). Marks the entry most-recently-used on both
    /// a hit and a fresh insert.
    pub fn get_or_decode(
        &mut self,
        source: &ImageSource,
        width: u32,
        height: u32,
        scale: f32,
        decode: impl FnOnce() -> Option<T>,
    ) -> Option<&T> {
        let key = ImageCacheKey::new(source, width, height, scale);
        if self.entries.contains_key(&key) {
            self.touch(key);
            return self.entries.get(&key);
        }
        let value = decode()?;
        self.insert(key, value);
        self.entries.get(&key)
    }

    fn touch(&mut self, key: ImageCacheKey) {
        self.order.retain(|k| *k != key);
        self.order.push(key);
    }

    fn insert(&mut self, key: ImageCacheKey, value: T) {
        if self.entries.len() >= self.capacity {
            // Evict the least-recently-used entry first (front of
            // `order`) to make room.
            if !self.order.is_empty() {
                let oldest = self.order.remove(0);
                self.entries.remove(&oldest);
            }
        }
        self.entries.insert(key, value);
        self.touch(key);
    }

    /// A fresh cache sized via [`TARGET_SIZE_CAPACITY`] for a backend whose
    /// decode is already bounded to (or near) its paint size — see the
    /// module docs' "Shape" section. A one-liner so a backend's
    /// construction site stays as compact as [`ImageCache::default`]'s.
    #[cfg(any(feature = "gtk", feature = "tui-images"))]
    pub fn for_target_size_decode() -> Self {
        Self::with_capacity(TARGET_SIZE_CAPACITY)
    }
}

impl<T> Default for ImageCache<T> {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_CAPACITY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn src(bytes: &[u8]) -> ImageSource {
        ImageSource::Bytes(bytes.to_vec())
    }

    /// A gallery-sized grid (more entries than [`DEFAULT_CAPACITY`]) must
    /// not thrash a backend sized via [`TARGET_SIZE_CAPACITY`]: every one
    /// of a generous screenful of distinct sources stays cached at once.
    #[test]
    fn target_size_capacity_holds_a_screenful_of_distinct_sources() {
        let mut cache: ImageCache<u32> = ImageCache::with_capacity(TARGET_SIZE_CAPACITY);
        const SCREENFUL: u32 = 64;
        for n in 0..SCREENFUL {
            cache.get_or_decode(&src(&n.to_le_bytes()), 1, 1, 1.0, || Some(n));
        }
        for n in 0..SCREENFUL {
            let calls = Cell::new(0);
            let v = cache.get_or_decode(&src(&n.to_le_bytes()), 1, 1, 1.0, || {
                calls.set(calls.get() + 1);
                Some(999)
            });
            assert_eq!(v, Some(&n), "source {n} should still be cached");
            assert_eq!(calls.get(), 0, "source {n} must not need a fresh decode");
        }
    }

    #[test]
    fn repeated_lookup_for_same_key_decodes_once() {
        let mut cache: ImageCache<u32> = ImageCache::with_capacity(4);
        let calls = Cell::new(0);
        let s = src(b"hello");
        for _ in 0..3 {
            let v = cache.get_or_decode(&s, 10, 10, 1.0, || {
                calls.set(calls.get() + 1);
                Some(42)
            });
            assert_eq!(v, Some(&42));
        }
        assert_eq!(calls.get(), 1, "decode should only run on the first miss");
    }

    #[test]
    fn different_size_is_a_distinct_key() {
        let mut cache: ImageCache<u32> = ImageCache::with_capacity(4);
        let calls = Cell::new(0);
        let s = src(b"hello");
        cache.get_or_decode(&s, 10, 10, 1.0, || {
            calls.set(calls.get() + 1);
            Some(1)
        });
        cache.get_or_decode(&s, 20, 20, 1.0, || {
            calls.set(calls.get() + 1);
            Some(2)
        });
        assert_eq!(
            calls.get(),
            2,
            "different target size must not share a cache entry"
        );
    }

    #[test]
    fn different_scale_is_a_distinct_key() {
        let mut cache: ImageCache<u32> = ImageCache::with_capacity(4);
        let calls = Cell::new(0);
        let s = src(b"hello");
        cache.get_or_decode(&s, 10, 10, 1.0, || {
            calls.set(calls.get() + 1);
            Some(1)
        });
        cache.get_or_decode(&s, 10, 10, 2.0, || {
            calls.set(calls.get() + 1);
            Some(2)
        });
        assert_eq!(
            calls.get(),
            2,
            "different scale must not share a cache entry"
        );
    }

    #[test]
    fn different_source_is_a_distinct_key() {
        let mut cache: ImageCache<u32> = ImageCache::with_capacity(4);
        let calls = Cell::new(0);
        cache.get_or_decode(&src(b"a"), 10, 10, 1.0, || {
            calls.set(calls.get() + 1);
            Some(1)
        });
        cache.get_or_decode(&src(b"b"), 10, 10, 1.0, || {
            calls.set(calls.get() + 1);
            Some(2)
        });
        assert_eq!(
            calls.get(),
            2,
            "different source bytes must not share a cache entry"
        );
    }

    #[test]
    fn failed_decode_is_not_cached_and_is_retried() {
        let mut cache: ImageCache<u32> = ImageCache::with_capacity(4);
        let calls = Cell::new(0);
        let s = src(b"hello");
        let v = cache.get_or_decode(&s, 10, 10, 1.0, || {
            calls.set(calls.get() + 1);
            None
        });
        assert_eq!(v, None);
        let v = cache.get_or_decode(&s, 10, 10, 1.0, || {
            calls.set(calls.get() + 1);
            Some(7)
        });
        assert_eq!(v, Some(&7));
        assert_eq!(calls.get(), 2, "a failed decode must not be cached");
    }

    #[test]
    fn eviction_drops_least_recently_used_entry_once_over_capacity() {
        let mut cache: ImageCache<u32> = ImageCache::with_capacity(2);
        let calls = Cell::new(0);
        let mut decode_for = |n: u8| {
            let s = src(&[n]);
            cache.get_or_decode(&s, 1, 1, 1.0, || {
                calls.set(calls.get() + 1);
                Some(n as u32)
            });
        };
        decode_for(1);
        decode_for(2);
        // Capacity is 2; both entries fit. Re-decoding either should not
        // increment `calls`.
        let before = calls.get();
        decode_for(1);
        decode_for(2);
        assert_eq!(calls.get(), before, "both entries should still be cached");

        // A third distinct source evicts the least-recently-used one (1,
        // since 2 was touched more recently just above).
        decode_for(3);
        let calls_before_recheck = calls.get();
        decode_for(2); // still cached
        assert_eq!(
            calls.get(),
            calls_before_recheck,
            "2 should still be cached"
        );
        decode_for(1); // evicted, must re-decode
        assert_eq!(
            calls.get(),
            calls_before_recheck + 1,
            "1 should have been evicted"
        );
    }
}
