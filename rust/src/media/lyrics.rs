//! Timed lyrics and the original 0.68 second, centre-anchored scrolling model.
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct TimedLyric {
    pub seconds: f64,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct LyricsState {
    pub track_key: String,
    pub lines: Arc<Vec<TimedLyric>>,
    pub position_seconds: f64,
    pub playing: bool,
}

/// Parse timed LRC only. A positive file offset advances the displayed sentence.
pub fn parse_lrc(text: &str) -> Vec<TimedLyric> {
    if text.len() > 512 * 1024 {
        return vec![];
    }
    let lower = text.to_ascii_lowercase();
    let offset = lower
        .find("[offset:")
        .and_then(|at| lower[at + 8..].split(']').next())
        .and_then(|v| v.trim().parse::<i32>().ok())
        .unwrap_or(0) as f64
        / 1000.0;
    let mut lines = vec![];
    for row in text.lines() {
        let mut stamps = vec![];
        let mut rest = row;
        let mut content_at = 0;
        while let Some(open) = rest.find('[') {
            let Some(close) = rest[open + 1..].find(']') else {
                break;
            };
            let stamp = &rest[open + 1..open + 1 + close];
            if let Some((m, tail)) = stamp.split_once(':') {
                let (s, fract) = tail.split_once(['.', ':']).unwrap_or((tail, ""));
                if (1..=3).contains(&m.len())
                    && m.bytes().all(|b| b.is_ascii_digit())
                    && s.len() == 2
                    && s.bytes().all(|b| b.is_ascii_digit())
                    && fract.len() <= 3
                    && fract.bytes().all(|b| b.is_ascii_digit())
                {
                    if let (Ok(min), Ok(sec)) = (m.parse::<u32>(), s.parse::<u32>()) {
                        if sec < 60 {
                            let fraction = if fract.is_empty() {
                                0.0
                            } else {
                                fract.parse::<u32>().unwrap_or(0) as f64
                                    / 10f64.powi(fract.len() as i32)
                            };
                            stamps.push(
                                (min as f64 * 60.0 + sec as f64 + fraction - offset).max(0.0),
                            );
                            content_at = row.len() - rest.len() + open + close + 2;
                        }
                    }
                }
            }
            rest = &rest[open + close + 2..];
        }
        for seconds in stamps {
            lines.push(TimedLyric {
                seconds,
                text: row[content_at..].trim().to_owned(),
            });
        }
    }
    if !lines.iter().any(|line| !line.text.is_empty()) {
        return vec![];
    }
    lines.sort_by(|a, b| a.seconds.total_cmp(&b.seconds));
    let mut merged: Vec<TimedLyric> = vec![];
    for line in lines {
        if let Some(last) = merged
            .last_mut()
            .filter(|last| last.seconds == line.seconds)
        {
            if !line.text.is_empty() && !last.text.split("  ").any(|s| s == line.text) {
                if !last.text.is_empty() {
                    last.text.push_str("  ");
                }
                last.text.push_str(&line.text);
            }
        } else {
            merged.push(line);
        }
    }
    merged
}

#[derive(Clone, Default, Debug)]
pub struct PlaybackClock {
    position: f64,
    anchored: f64,
    duration: f64,
    rate: f64,
    published_at: i64,
    published_position: f64,
    has_published: bool,
    wait_for_change: bool,
    pub valid: bool,
    pub playing: bool,
}
impl PlaybackClock {
    pub fn position(&self, now: f64) -> f64 {
        if !self.valid {
            return 0.0;
        }
        (self.position
            + if self.playing {
                (now - self.anchored).max(0.0) * self.rate
            } else {
                0.0
            })
        .clamp(0.0, self.duration)
    }
    pub fn reset(&mut self) {
        self.valid = false;
        self.playing = false;
        self.wait_for_change = false;
        self.has_published = false;
    }
    pub fn start_track(&mut self) {
        self.valid = false;
        self.playing = false;
        self.wait_for_change = self.has_published;
    }
    /// `published_at` and `utc_now` are Windows 100 ns ticks since 1601.
    pub fn update(
        &mut self,
        position: f64,
        duration: f64,
        published_at: i64,
        playing: bool,
        rate: f64,
        utc_now: i64,
        now: f64,
    ) {
        if !position.is_finite()
            || !duration.is_finite()
            || position < 0.0
            || duration <= 0.0
            || position > duration + 1.0
            || published_at < 125_911_584_000_000_000
        {
            self.valid = false;
            self.playing = false;
            return;
        }
        if self.wait_for_change
            && self.published_at == published_at
            && self.published_position == position
            && self.duration == duration
        {
            return;
        }
        self.wait_for_change = false;
        let rate = if rate.is_finite() && rate > 0.0 {
            rate
        } else {
            1.0
        };
        if !self.valid || self.published_at != published_at || self.published_position != position {
            self.position = (position
                + if playing {
                    ((utc_now - published_at) as f64 / 1e7).max(0.0) * rate
                } else {
                    0.0
                })
            .clamp(0.0, duration);
        } else {
            self.position = self.position(now);
        }
        self.anchored = now;
        self.duration = duration;
        self.rate = rate;
        self.published_at = published_at;
        self.published_position = position;
        self.has_published = true;
        self.playing = playing;
        self.valid = true;
    }
}

pub fn current_line(lines: &[TimedLyric], position: f64) -> isize {
    lines.partition_point(|line| line.seconds <= position) as isize - 1
}

#[derive(Default, Debug)]
pub struct LyricsScroll {
    track: String,
    lines: Arc<Vec<TimedLyric>>,
    from: f64,
    started: f64,
    last_now: f64,
    last_position: f64,
    pub current_index: isize,
    pub scroll_position: f64,
    pub animating: bool,
}
impl LyricsScroll {
    pub fn advance(&mut self, state: &LyricsState, now: f64) -> bool {
        let prev_index = self.current_index;
        let prev_pos = self.scroll_position;
        let prev_animating = self.animating;
        let mut changed = false;
        let target = current_line(&state.lines, state.position_seconds);
        if self.track != state.track_key || !Arc::ptr_eq(&self.lines, &state.lines) {
            self.track.clone_from(&state.track_key);
            self.lines = state.lines.clone();
            self.current_index = target;
            self.scroll_position = target.max(0) as f64;
            self.from = self.scroll_position;
            self.started = now;
            self.animating = false;
            changed = true;
        } else {
            if self.animating {
                let t = ((now - self.started) / 0.68).clamp(0.0, 1.0);
                self.scroll_position = self.from
                    + (self.current_index.max(0) as f64 - self.from) * t * t * (3.0 - 2.0 * t);
                self.animating = t < 1.0;
            }
            let elapsed = (now - self.last_now).max(0.0);
            let seek = (state.position_seconds
                - self.last_position
                - if state.playing { elapsed } else { 0.0 })
            .abs()
                > 1.5;
            if seek || elapsed > 1.0 {
                self.current_index = target;
                self.scroll_position = target.max(0) as f64;
                self.from = self.scroll_position;
                self.animating = false;
            } else if target != self.current_index {
                self.from = self.scroll_position;
                self.started = now;
                self.current_index = target;
                self.animating = true;
            }
        }
        self.last_now = now;
        self.last_position = state.position_seconds;
        changed
            || self.current_index != prev_index
            || (self.scroll_position - prev_pos).abs() > 1e-6
            || self.animating != prev_animating
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LyricRow {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub font_size: f32,
    pub opacity: f32,
    pub blur: f32,
    pub emphasis: f32,
}
pub fn measure_row(side: f32, offset: f32, active: bool) -> LyricRow {
    let outward = (offset.abs() / 4.0).clamp(0.0, 1.0);
    let curve = outward.powf(1.55);
    let width = side * if active { 0.94 } else { 0.52 + 0.38 * curve };
    let height = side * if active { 0.18 } else { 0.095 };
    let y = side / 2.0
        + if active {
            0.0
        } else {
            offset * side * 0.108 + offset.clamp(-1.0, 1.0) * side * 0.023
        };
    LyricRow {
        x: (side - width) / 2.0,
        y: y - height / 2.0,
        width,
        height,
        font_size: side * if active { 0.119 } else { 0.057 + 0.021 * curve },
        opacity: (if active {
            1.0
        } else {
            0.76 - 0.36 * outward * outward
        }) * ((4.7 - offset.abs()) / 0.6).clamp(0.0, 1.0),
        blur: if active { 0.0 } else { outward * outward * 2.0 },
        emphasis: if active { 1.0 } else { 0.0 },
    }
}
pub fn scrolling_row(side: f32, offset: f32, has_current: bool) -> LyricRow {
    let t = offset.abs().clamp(0.0, 1.0);
    let e = if has_current {
        1.0 - t * t * (3.0 - 2.0 * t)
    } else {
        0.0
    };
    let normal = measure_row(side, offset, false);
    let style = if offset.abs() < 1.0 {
        measure_row(side, 1.0, false)
    } else {
        normal
    };
    let active = measure_row(side, 0.0, true);
    let width = style.width + (active.width - style.width) * e;
    let height = style.height + (active.height - style.height) * e;
    LyricRow {
        x: (side - width) / 2.0,
        y: normal.y + normal.height / 2.0 - height / 2.0,
        width,
        height,
        font_size: style.font_size + (active.font_size - style.font_size) * e,
        opacity: style.opacity + (1.0 - style.opacity) * e,
        blur: style.blur * (1.0 - e),
        emphasis: e,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lrc_offset_repetition_and_translation() {
        let parsed =
            parse_lrc("[offset:100]\n[00:01.20][00:03]A\n[00:01.20]译文\n[00:04.50]\nuntimed");
        assert_eq!(parsed.len(), 3);
        assert!((parsed[0].seconds - 1.1).abs() < 1e-8);
        assert_eq!(parsed[0].text, "A  译文");
        assert_eq!(parsed[2].text, "");
        assert!(parse_lrc("unsynchronized").is_empty());
    }
    #[test]
    fn stable_timeline_does_not_double_elapsed() {
        let mut clock = PlaybackClock::default();
        let utc = 134_000_000_000_000_000;
        clock.update(10.0, 100.0, utc, true, 1.0, utc, 0.0);
        clock.update(10.0, 100.0, utc, false, 1.0, utc + 20_000_000, 2.0);
        assert_eq!(clock.position(10.0), 12.0);
        clock.start_track();
        clock.update(10.0, 100.0, utc, true, 1.0, utc, 11.0);
        assert!(!clock.valid);
    }
    #[test]
    fn centre_interpolates_without_jump() {
        let mut state = LyricsState {
            track_key: "a".into(),
            lines: Arc::new(parse_lrc("[00:00]A\n[00:01]B")),
            playing: true,
            ..Default::default()
        };
        let mut scroll = LyricsScroll::default();
        scroll.advance(&state, 0.0);
        state.position_seconds = 1.0;
        scroll.advance(&state, 1.0);
        assert_eq!(scroll.scroll_position, 0.0);
        scroll.advance(&state, 1.34);
        assert!((scroll.scroll_position - 0.5).abs() < 1e-8);
    }
}
