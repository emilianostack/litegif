use serde::{Deserialize, Serialize};

use crate::errors::{LiteGifError, Result};
use crate::session::FrameMeta;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CutRange {
    pub start_ms: u64,
    pub end_ms: u64,
}

impl CutRange {
    /// Creates a normalized cut range (`start_ms < end_ms`), swapping inverted bounds
    /// and rejecting empty selections (`start == end`) with `error.timeline.invalid_selection`.
    pub fn normalized(start_ms: u64, end_ms: u64) -> Result<Self> {
        if start_ms == end_ms {
            return Err(LiteGifError::new(
                "error.timeline.invalid_selection",
                "cut range start and end cannot be equal",
            ));
        }
        let (s, e) = if end_ms < start_ms {
            (end_ms, start_ms)
        } else {
            (start_ms, end_ms)
        };
        Ok(Self {
            start_ms: s,
            end_ms: e,
        })
    }

    pub fn duration_ms(self) -> u64 {
        self.end_ms.saturating_sub(self.start_ms)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveFrameSpan {
    pub frame_index: usize,
    pub filename: String,
    pub source_start_ms: u64,
    pub source_end_ms: u64,
    pub effective_start_ms: u64,
    pub effective_end_ms: u64,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RawFrameWindow {
    frame_index: usize,
    filename: String,
    start_ms: u64,
    end_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct TimelineSnapshot {
    trim_start_ms: u64,
    trim_end_ms: u64,
    cut_ranges: Vec<CutRange>,
}

/// Non-destructive timeline editor supporting start/end trim, merged middle cuts,
/// partial frame duration clipping, unlimited undo stack, and `restore_original`.
#[derive(Debug, Clone)]
pub struct TimelineState {
    frames: Vec<RawFrameWindow>,
    raw_duration_ms: u64,
    trim_start_ms: u64,
    trim_end_ms: u64,
    cut_ranges: Vec<CutRange>,
    undo_stack: Vec<TimelineSnapshot>,
}

impl TimelineState {
    pub fn new(frames: &[FrameMeta]) -> Self {
        let mut cursor = 0_u64;
        let mut windows = Vec::with_capacity(frames.len());
        for (idx, meta) in frames.iter().enumerate() {
            let dur = meta.duration_ms.max(1);
            let start_ms = cursor;
            let end_ms = cursor.saturating_add(dur);
            windows.push(RawFrameWindow {
                frame_index: idx,
                filename: meta.filename.clone(),
                start_ms,
                end_ms,
            });
            cursor = end_ms;
        }

        Self {
            frames: windows,
            raw_duration_ms: cursor,
            trim_start_ms: 0,
            trim_end_ms: cursor,
            cut_ranges: Vec::new(),
            undo_stack: Vec::new(),
        }
    }

    pub fn raw_frame_count(&self) -> usize {
        self.frames.len()
    }

    pub fn raw_duration_ms(&self) -> u64 {
        self.raw_duration_ms
    }

    pub fn trim_start_ms(&self) -> u64 {
        self.trim_start_ms
    }

    pub fn trim_end_ms(&self) -> u64 {
        self.trim_end_ms
    }

    pub fn cut_ranges(&self) -> &[CutRange] {
        &self.cut_ranges
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn undo_depth(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn is_modified(&self) -> bool {
        self.trim_start_ms != 0
            || self.trim_end_ms != self.raw_duration_ms
            || !self.cut_ranges.is_empty()
    }

    fn current_snapshot(&self) -> TimelineSnapshot {
        TimelineSnapshot {
            trim_start_ms: self.trim_start_ms,
            trim_end_ms: self.trim_end_ms,
            cut_ranges: self.cut_ranges.clone(),
        }
    }

    /// Updates `[trim_start_ms, trim_end_ms]`. Rejects with `error.timeline.empty`
    /// if the trim leaves 0 active frames or effective duration `<= 0`.
    pub fn set_trim(&mut self, trim_start_ms: u64, trim_end_ms: u64) -> Result<()> {
        if self.frames.is_empty() {
            return Err(LiteGifError::new(
                "error.timeline.empty",
                "cannot trim an empty recording",
            ));
        }

        let clamped_start = trim_start_ms.min(self.raw_duration_ms);
        let clamped_end = trim_end_ms.min(self.raw_duration_ms);
        if clamped_start >= clamped_end {
            return Err(LiteGifError::new(
                "error.timeline.empty",
                "trim leaves zero remaining duration",
            ));
        }

        let candidate = TimelineSnapshot {
            trim_start_ms: clamped_start,
            trim_end_ms: clamped_end,
            cut_ranges: self.cut_ranges.clone(),
        };

        self.validate_and_commit(candidate)
    }

    pub fn set_trim_start(&mut self, trim_start_ms: u64) -> Result<()> {
        self.set_trim(trim_start_ms, self.trim_end_ms)
    }

    pub fn set_trim_end(&mut self, trim_end_ms: u64) -> Result<()> {
        self.set_trim(self.trim_start_ms, trim_end_ms)
    }

    /// Adds a cut segment `[start_ms, end_ms]` (normalizing `end_ms < start_ms`),
    /// automatically sorting and merging adjacent or overlapping cuts (`start <= prev.end`).
    /// Rejects empty intervals with `error.timeline.invalid_selection` and total-wipe cuts
    /// with `error.timeline.empty`.
    pub fn add_cut_range(&mut self, start_ms: u64, end_ms: u64) -> Result<()> {
        let normalized = CutRange::normalized(start_ms, end_ms)?;

        if self.frames.is_empty() {
            return Err(LiteGifError::new(
                "error.timeline.empty",
                "cannot cut an empty recording",
            ));
        }

        let clamped_start = normalized.start_ms.min(self.raw_duration_ms);
        let clamped_end = normalized.end_ms.min(self.raw_duration_ms);
        if clamped_start >= clamped_end {
            return Err(LiteGifError::new(
                "error.timeline.invalid_selection",
                "cut range falls completely outside recording duration",
            ));
        }

        let mut next_cuts = self.cut_ranges.clone();
        next_cuts.push(CutRange {
            start_ms: clamped_start,
            end_ms: clamped_end,
        });
        let merged_cuts = merge_cut_ranges(next_cuts);

        let candidate = TimelineSnapshot {
            trim_start_ms: self.trim_start_ms,
            trim_end_ms: self.trim_end_ms,
            cut_ranges: merged_cuts,
        };

        self.validate_and_commit(candidate)
    }

    /// H-019: restaura (tira da lista de cortes) o trecho removido de indice `index`, com
    /// desfazer. Usado ao clicar num trecho vermelho da linha do tempo.
    pub fn restore_cut_at(&mut self, index: usize) -> Result<()> {
        if index >= self.cut_ranges.len() {
            return Err(LiteGifError::new(
                "error.timeline.invalid_selection",
                "cut range not found",
            ));
        }
        let mut cut_ranges = self.cut_ranges.clone();
        cut_ranges.remove(index);
        let candidate = TimelineSnapshot {
            trim_start_ms: self.trim_start_ms,
            trim_end_ms: self.trim_end_ms,
            cut_ranges,
        };
        self.validate_and_commit(candidate)
    }

    /// Indice do trecho removido que contem `source_ms`, se houver.
    pub fn cut_index_at(&self, source_ms: u64) -> Option<usize> {
        self.cut_ranges
            .iter()
            .position(|c| source_ms >= c.start_ms && source_ms < c.end_ms)
    }

    /// Junta num unico passo de desfazer todas as alteracoes feitas desde `depth` (valor de
    /// [`Self::undo_depth`] antes de um arrasto). Sem isso, arrastar uma alca de corte criava um
    /// passo por quadro desenhado e "Desfazer" parecia nao fazer nada (H-019).
    pub fn squash_undo_since(&mut self, depth: usize) {
        if self.undo_stack.len() > depth + 1 {
            self.undo_stack.truncate(depth + 1);
        }
    }

    /// Pops the last snapshot from the unlimited undo stack.
    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        self.trim_start_ms = prev.trim_start_ms;
        self.trim_end_ms = prev.trim_end_ms;
        self.cut_ranges = prev.cut_ranges;
        true
    }

    /// Restores full original timeline (`trim = 0..raw_duration_ms`, no cuts).
    /// Also pushes previous edited state to `undo_stack` so `restore_original` is undoable.
    pub fn restore_original(&mut self) -> bool {
        if !self.is_modified() {
            return false;
        }
        self.undo_stack.push(self.current_snapshot());
        self.trim_start_ms = 0;
        self.trim_end_ms = self.raw_duration_ms;
        self.cut_ranges.clear();
        true
    }

    /// Computes active frame spans after applying start/end trims and subtracting all cut ranges.
    pub fn active_frame_spans(&self) -> Vec<ActiveFrameSpan> {
        compute_spans(
            &self.frames,
            self.trim_start_ms,
            self.trim_end_ms,
            &self.cut_ranges,
        )
    }

    pub fn active_frame_count(&self) -> usize {
        self.active_frame_spans().len()
    }

    pub fn effective_duration_ms(&self) -> u64 {
        self.active_frame_spans()
            .iter()
            .map(|s| s.duration_ms)
            .sum()
    }

    /// Maps an effective playback timestamp `[0, effective_duration_ms]` back to the original
    /// source recording timestamp, skipping trimmed regions and cut segments.
    pub fn effective_to_source_ms(&self, effective_ms: u64) -> Option<u64> {
        let spans = self.active_frame_spans();
        let last = spans.last()?;
        if effective_ms >= last.effective_end_ms {
            return Some(last.source_end_ms);
        }

        for span in &spans {
            if effective_ms >= span.effective_start_ms && effective_ms < span.effective_end_ms {
                let offset = effective_ms - span.effective_start_ms;
                return Some(span.source_start_ms + offset);
            }
        }
        Some(last.source_end_ms)
    }

    /// Maps an original source timestamp `[0, raw_duration_ms]` into effective playback time.
    /// Timestamps inside cut segments collapse to the effective boundary right after the cut.
    pub fn source_to_effective_ms(&self, source_ms: u64) -> Option<u64> {
        let spans = self.active_frame_spans();
        let first = spans.first()?;
        let last = spans.last()?;

        if source_ms <= first.source_start_ms {
            return Some(0);
        }

        for span in &spans {
            if source_ms < span.source_start_ms {
                return Some(span.effective_start_ms);
            }
            if source_ms < span.source_end_ms {
                let offset = source_ms - span.source_start_ms;
                return Some(span.effective_start_ms + offset);
            }
        }

        Some(last.effective_end_ms)
    }

    /// Returns the active frame span corresponding to `effective_ms` during preview playback.
    pub fn span_at_effective_ms(&self, effective_ms: u64) -> Option<ActiveFrameSpan> {
        let spans = self.active_frame_spans();
        let last = spans.last()?.clone();
        for span in spans {
            if effective_ms >= span.effective_start_ms && effective_ms < span.effective_end_ms {
                return Some(span);
            }
        }
        Some(last)
    }

    fn validate_and_commit(&mut self, candidate: TimelineSnapshot) -> Result<()> {
        let spans = compute_spans(
            &self.frames,
            candidate.trim_start_ms,
            candidate.trim_end_ms,
            &candidate.cut_ranges,
        );
        let eff_duration: u64 = spans.iter().map(|s| s.duration_ms).sum();

        if spans.is_empty() || eff_duration == 0 {
            return Err(LiteGifError::new(
                "error.timeline.empty",
                "operation would leave zero active frames or zero duration",
            ));
        }

        let current = self.current_snapshot();
        if candidate != current {
            self.undo_stack.push(current);
            self.trim_start_ms = candidate.trim_start_ms;
            self.trim_end_ms = candidate.trim_end_ms;
            self.cut_ranges = candidate.cut_ranges;
        }
        Ok(())
    }
}

pub fn merge_cut_ranges(mut ranges: Vec<CutRange>) -> Vec<CutRange> {
    ranges.retain(|r| r.start_ms < r.end_ms);
    ranges.sort_by_key(|r| (r.start_ms, r.end_ms));

    let mut merged: Vec<CutRange> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(prev) = merged.last_mut() {
            if range.start_ms <= prev.end_ms {
                prev.end_ms = prev.end_ms.max(range.end_ms);
                continue;
            }
        }
        merged.push(range);
    }
    merged
}

fn compute_spans(
    frames: &[RawFrameWindow],
    trim_start_ms: u64,
    trim_end_ms: u64,
    cut_ranges: &[CutRange],
) -> Vec<ActiveFrameSpan> {
    if trim_start_ms >= trim_end_ms || frames.is_empty() {
        return Vec::new();
    }

    let mut spans = Vec::with_capacity(frames.len());
    let mut effective_cursor = 0_u64;

    for frame in frames {
        let base_start = frame.start_ms.max(trim_start_ms);
        let base_end = frame.end_ms.min(trim_end_ms);
        if base_start >= base_end {
            continue;
        }

        let mut remaining = vec![(base_start, base_end)];
        for cut in cut_ranges {
            if cut.end_ms <= base_start || cut.start_ms >= base_end {
                continue;
            }
            let mut next_segments = Vec::with_capacity(remaining.len() + 1);
            for (seg_s, seg_e) in remaining {
                if cut.end_ms <= seg_s || cut.start_ms >= seg_e {
                    next_segments.push((seg_s, seg_e));
                    continue;
                }
                if cut.start_ms > seg_s {
                    next_segments.push((seg_s, cut.start_ms));
                }
                if cut.end_ms < seg_e {
                    next_segments.push((cut.end_ms, seg_e));
                }
            }
            remaining = next_segments;
            if remaining.is_empty() {
                break;
            }
        }

        for (src_s, src_e) in remaining {
            let duration_ms = src_e.saturating_sub(src_s);
            if duration_ms == 0 {
                continue;
            }
            let eff_start = effective_cursor;
            let eff_end = eff_start + duration_ms;
            spans.push(ActiveFrameSpan {
                frame_index: frame.frame_index,
                filename: frame.filename.clone(),
                source_start_ms: src_s,
                source_end_ms: src_e,
                effective_start_ms: eff_start,
                effective_end_ms: eff_end,
                duration_ms,
            });
            effective_cursor = eff_end;
        }
    }

    spans
}
