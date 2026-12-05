use std::collections::VecDeque;
use std::sync::Arc;

use image::RgbaImage;

use crate::errors::Result;
use crate::session::RecordingSession;
use crate::timeline::{ActiveFrameSpan, TimelineState};

pub const DEFAULT_FRAME_CACHE_CAPACITY: usize = 30;
pub const MIN_PLAYBACK_FRAME_MS: u64 = 16;

/// Bounded Least-Recently-Used (LRU) decoded RGBA frame cache (default capacity: 30 frames)
/// keeping preview RAM bounded on 8 GB machines while avoiding redundant disk PNG decodes.
#[derive(Debug, Clone)]
pub struct FrameCache {
    capacity: usize,
    entries: VecDeque<(usize, Arc<RgbaImage>)>,
}

impl Default for FrameCache {
    fn default() -> Self {
        Self::new(DEFAULT_FRAME_CACHE_CAPACITY)
    }
}

impl FrameCache {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            capacity: cap,
            entries: VecDeque::with_capacity(cap),
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn contains(&self, frame_index: usize) -> bool {
        self.entries.iter().any(|(idx, _)| *idx == frame_index)
    }

    /// Returns cached frame indices ordered from Least-Recently-Used (front) to Most-Recently-Used (back).
    pub fn lru_order(&self) -> Vec<usize> {
        self.entries.iter().map(|(idx, _)| *idx).collect()
    }

    /// Retrieves a cached frame and promotes it to Most-Recently-Used.
    pub fn get(&mut self, frame_index: usize) -> Option<Arc<RgbaImage>> {
        let pos = self
            .entries
            .iter()
            .position(|(idx, _)| *idx == frame_index)?;
        let (idx, img) = self.entries.remove(pos)?;
        let out = Arc::clone(&img);
        self.entries.push_back((idx, img));
        Some(out)
    }

    /// Inserts or updates a decoded frame as Most-Recently-Used, evicting the oldest entry when full.
    pub fn insert(&mut self, frame_index: usize, image: RgbaImage) -> Arc<RgbaImage> {
        if let Some(pos) = self.entries.iter().position(|(idx, _)| *idx == frame_index) {
            self.entries.remove(pos);
        } else if self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }

        let arc_img = Arc::new(image);
        self.entries.push_back((frame_index, Arc::clone(&arc_img)));
        arc_img
    }

    /// Loads `frame_index` from the cache on hit, or decodes the PNG from `session` on miss.
    pub fn get_or_load(
        &mut self,
        session: &RecordingSession,
        frame_index: usize,
    ) -> Result<Arc<RgbaImage>> {
        if let Some(cached) = self.get(frame_index) {
            return Ok(cached);
        }
        let decoded = session.load_frame(frame_index)?;
        Ok(self.insert(frame_index, decoded))
    }
}

/// Loop-capable preview playback controller operating non-destructively over [`TimelineState`].
///
/// Enforces `max(16, duration_ms)` minimum display step per active span and automatically pauses
/// (`is_playing = false`) immediately if loading a frame from disk fails (ref. B-004).
#[derive(Debug, Clone)]
pub struct PlaybackController {
    cache: FrameCache,
    is_playing: bool,
    effective_pos_ms: u64,
    span_elapsed_ms: u64,
    current_frame_index: Option<usize>,
}

impl Default for PlaybackController {
    fn default() -> Self {
        Self::new()
    }
}

impl PlaybackController {
    pub fn new() -> Self {
        Self::with_cache_capacity(DEFAULT_FRAME_CACHE_CAPACITY)
    }

    pub fn with_cache_capacity(capacity: usize) -> Self {
        Self {
            cache: FrameCache::new(capacity),
            is_playing: false,
            effective_pos_ms: 0,
            span_elapsed_ms: 0,
            current_frame_index: None,
        }
    }

    pub fn is_playing(&self) -> bool {
        self.is_playing
    }

    pub fn effective_pos_ms(&self) -> u64 {
        self.effective_pos_ms
    }

    pub fn current_frame_index(&self) -> Option<usize> {
        self.current_frame_index
    }

    pub fn cache(&self) -> &FrameCache {
        &self.cache
    }

    pub fn cache_mut(&mut self) -> &mut FrameCache {
        &mut self.cache
    }

    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }

    pub fn reset(&mut self) {
        self.is_playing = false;
        self.effective_pos_ms = 0;
        self.span_elapsed_ms = 0;
        self.current_frame_index = None;
        self.cache.clear();
    }

    pub fn source_pos_ms(&self, timeline: &TimelineState) -> u64 {
        timeline
            .effective_to_source_ms(self.effective_pos_ms)
            .unwrap_or(0)
    }

    pub fn current_span(&self, timeline: &TimelineState) -> Option<ActiveFrameSpan> {
        let spans = timeline.active_frame_spans();
        if spans.is_empty() {
            return None;
        }
        let clamped = self
            .effective_pos_ms
            .min(timeline.effective_duration_ms().saturating_sub(1));
        timeline.span_at_effective_ms(clamped)
    }

    /// Returns `(1-based current active span ordinal, total active spans)` for UI frame counters.
    pub fn active_frame_progress(&self, timeline: &TimelineState) -> (usize, usize) {
        let spans = timeline.active_frame_spans();
        if spans.is_empty() {
            return (0, 0);
        }
        let clamped = self
            .effective_pos_ms
            .min(timeline.effective_duration_ms().saturating_sub(1));
        let idx = spans
            .iter()
            .position(|s| clamped >= s.effective_start_ms && clamped < s.effective_end_ms)
            .unwrap_or(spans.len() - 1);
        (idx + 1, spans.len())
    }

    pub fn play(&mut self, timeline: &TimelineState) {
        if timeline.active_frame_count() > 0 && timeline.effective_duration_ms() > 0 {
            self.clamp_to_timeline(timeline);
            self.is_playing = true;
        } else {
            self.is_playing = false;
        }
    }

    pub fn pause(&mut self) {
        self.is_playing = false;
    }

    pub fn toggle_play(&mut self, timeline: &TimelineState) -> bool {
        if self.is_playing {
            self.pause();
        } else {
            self.play(timeline);
        }
        self.is_playing
    }

    /// Keeps `effective_pos_ms` within valid active spans after timeline edits (trims/cuts/undo).
    pub fn clamp_to_timeline(&mut self, timeline: &TimelineState) {
        let eff_dur = timeline.effective_duration_ms();
        if eff_dur == 0 {
            self.effective_pos_ms = 0;
            self.span_elapsed_ms = 0;
            self.current_frame_index = None;
            self.is_playing = false;
            return;
        }

        if self.effective_pos_ms >= eff_dur {
            self.effective_pos_ms = eff_dur - 1;
        }

        if let Some(span) = timeline.span_at_effective_ms(self.effective_pos_ms) {
            let derived = self
                .effective_pos_ms
                .saturating_sub(span.effective_start_ms);
            let play_dur = span.duration_ms.max(MIN_PLAYBACK_FRAME_MS);
            // Preserve elapsed hold time beyond the span's real duration (spans shorter than
            // MIN_PLAYBACK_FRAME_MS are clamped in position but must still be displayed 16 ms).
            let keeps_hold = self.current_frame_index == Some(span.frame_index)
                && self.span_elapsed_ms >= derived
                && self.span_elapsed_ms < play_dur
                && derived == span.duration_ms.saturating_sub(1).min(self.span_elapsed_ms);
            if !keeps_hold {
                self.span_elapsed_ms = derived;
            }
            self.current_frame_index = Some(span.frame_index);
        }
    }

    pub fn seek_effective_ms(&mut self, timeline: &TimelineState, target_effective_ms: u64) -> u64 {
        let eff_dur = timeline.effective_duration_ms();
        if eff_dur == 0 {
            self.effective_pos_ms = 0;
            self.span_elapsed_ms = 0;
            self.current_frame_index = None;
            return 0;
        }

        let clamped = target_effective_ms.min(eff_dur - 1);
        self.effective_pos_ms = clamped;
        if let Some(span) = timeline.span_at_effective_ms(clamped) {
            self.span_elapsed_ms = clamped.saturating_sub(span.effective_start_ms);
            self.current_frame_index = Some(span.frame_index);
        }
        self.effective_pos_ms
    }

    pub fn seek_source_ms(&mut self, timeline: &TimelineState, source_ms: u64) -> u64 {
        let Some(eff_ms) = timeline.source_to_effective_ms(source_ms) else {
            return self.seek_effective_ms(timeline, 0);
        };
        self.seek_effective_ms(timeline, eff_ms)
    }

    /// Loads the active frame at the current playback position using [`FrameCache`].
    ///
    /// Ref. B-004: if loading the PNG from disk fails, immediately sets `is_playing = false`
    /// and returns `error.editor.frame_load_failed` so UI loops never spin infinitely on errors.
    pub fn load_current_frame(
        &mut self,
        session: &RecordingSession,
        timeline: &TimelineState,
    ) -> Result<Option<(ActiveFrameSpan, Arc<RgbaImage>)>> {
        if session.frame_count() == 0 || timeline.effective_duration_ms() == 0 {
            self.is_playing = false;
            self.current_frame_index = None;
            return Ok(None);
        }

        self.clamp_to_timeline(timeline);
        let Some(span) = timeline.span_at_effective_ms(self.effective_pos_ms) else {
            self.is_playing = false;
            self.current_frame_index = None;
            return Ok(None);
        };

        match self.cache.get_or_load(session, span.frame_index) {
            Ok(img) => {
                self.current_frame_index = Some(span.frame_index);
                Ok(Some((span, img)))
            }
            Err(err) => {
                // Ref. B-004: auto-pause immediately on disk/decode error.
                self.is_playing = false;
                Err(err)
            }
        }
    }

    /// Advances loop playback by `delta_ms` when playing (honoring `max(16, duration_ms)` per span)
    /// and loads the resulting frame via [`FrameCache`], auto-pausing on error (ref. B-004).
    pub fn tick(
        &mut self,
        delta_ms: u64,
        session: &RecordingSession,
        timeline: &TimelineState,
    ) -> Result<Option<(ActiveFrameSpan, Arc<RgbaImage>)>> {
        if session.frame_count() == 0 || timeline.effective_duration_ms() == 0 {
            self.is_playing = false;
            self.current_frame_index = None;
            return Ok(None);
        }

        let spans = timeline.active_frame_spans();
        if spans.is_empty() {
            self.is_playing = false;
            self.current_frame_index = None;
            return Ok(None);
        }

        self.clamp_to_timeline(timeline);

        if self.is_playing && delta_ms > 0 {
            self.advance_across_spans(&spans, delta_ms);
        }

        self.load_current_frame(session, timeline)
    }

    fn advance_across_spans(&mut self, spans: &[ActiveFrameSpan], delta_ms: u64) {
        if spans.is_empty() {
            return;
        }

        let total_play_ms: u64 = spans
            .iter()
            .map(|s| s.duration_ms.max(MIN_PLAYBACK_FRAME_MS))
            .sum();
        if total_play_ms == 0 {
            return;
        }

        let mut idx = spans
            .iter()
            .position(|s| {
                self.effective_pos_ms >= s.effective_start_ms
                    && self.effective_pos_ms < s.effective_end_ms
            })
            .unwrap_or(spans.len() - 1);

        let initial_play_dur = spans[idx].duration_ms.max(MIN_PLAYBACK_FRAME_MS);
        let mut span_elapsed = self.span_elapsed_ms.min(initial_play_dur.saturating_sub(1));
        let mut remaining = delta_ms % total_play_ms;
        if remaining == 0 && delta_ms >= total_play_ms {
            // Exact full-cycle multiple wraps back to identical position.
            self.current_frame_index = Some(spans[idx].frame_index);
            return;
        }

        while remaining > 0 {
            let play_dur = spans[idx].duration_ms.max(MIN_PLAYBACK_FRAME_MS);
            let left_in_span = play_dur.saturating_sub(span_elapsed);

            if remaining < left_in_span {
                span_elapsed += remaining;
                remaining = 0;
            } else {
                remaining -= left_in_span;
                idx = (idx + 1) % spans.len();
                span_elapsed = 0;
            }
        }

        let target_span = &spans[idx];
        let max_offset = target_span.duration_ms.saturating_sub(1);
        self.span_elapsed_ms = span_elapsed;
        self.effective_pos_ms = target_span.effective_start_ms + span_elapsed.min(max_offset);
        self.current_frame_index = Some(target_span.frame_index);
    }
}
