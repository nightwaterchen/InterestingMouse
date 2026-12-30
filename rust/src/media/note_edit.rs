//! Inline document, caret, selection, and undo/redo state for the desktop paper note.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LineKind {
    Plain,
    Todo { checked: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct NoteLine {
    pub(super) kind: LineKind,
    pub(super) text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(super) struct Cursor {
    pub(super) line: usize,
    pub(super) byte: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ParsedLine<'a> {
    Plain(&'a str),
    Todo { checked: bool, text: &'a str },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CharClass {
    Space,
    WordAscii,
    Cjk,
    Punct,
}

fn char_class(ch: char) -> CharClass {
    if ch.is_whitespace() {
        CharClass::Space
    } else if ch.is_ascii_alphanumeric() || ch == '_' {
        CharClass::WordAscii
    } else if ('\u{4E00}'..='\u{9FFF}').contains(&ch)
        || ('\u{3400}'..='\u{4DBF}').contains(&ch)
        || ('\u{3040}'..='\u{30FF}').contains(&ch)
        || ('\u{AC00}'..='\u{D7AF}').contains(&ch)
    {
        CharClass::Cjk
    } else if ch.is_alphanumeric() {
        CharClass::WordAscii
    } else {
        CharClass::Punct
    }
}

pub(super) fn parse_line(line: &str) -> ParsedLine<'_> {
    let trimmed = line.trim_start();
    for (prefix, checked) in [
        ("- [ ] ", false),
        ("- [x] ", true),
        ("- [X] ", true),
        ("* [ ] ", false),
        ("* [x] ", true),
        ("* [X] ", true),
        ("[ ] ", false),
        ("[x] ", true),
        ("[X] ", true),
        ("☐ ", false),
        ("☑ ", true),
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return ParsedLine::Todo {
                checked,
                text: rest,
            };
        }
    }
    match trimmed {
        "- [ ]" | "* [ ]" | "[ ]" | "☐" => ParsedLine::Todo {
            checked: false,
            text: "",
        },
        "- [x]" | "- [X]" | "* [x]" | "* [X]" | "[x]" | "[X]" | "☑" => ParsedLine::Todo {
            checked: true,
            text: "",
        },
        _ => ParsedLine::Plain(line),
    }
}

pub(super) fn parse_document(raw: &str) -> Vec<NoteLine> {
    let normalized = raw.replace("\r\n", "\n");
    if normalized.is_empty() {
        return vec![NoteLine {
            kind: LineKind::Plain,
            text: String::new(),
        }];
    }
    normalized
        .split('\n')
        .map(|raw_line| match parse_line(raw_line) {
            ParsedLine::Plain(text) => NoteLine {
                kind: LineKind::Plain,
                text: text.to_owned(),
            },
            ParsedLine::Todo { checked, text } => NoteLine {
                kind: LineKind::Todo { checked },
                text: text.to_owned(),
            },
        })
        .collect()
}

pub(super) fn serialize_document(lines: &[NoteLine]) -> String {
    if lines.is_empty()
        || (lines.len() == 1 && lines[0].kind == LineKind::Plain && lines[0].text.is_empty())
    {
        return String::new();
    }
    let mut out = String::new();
    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        match line.kind {
            LineKind::Plain => out.push_str(&line.text),
            LineKind::Todo { checked: false } => {
                out.push_str("- [ ] ");
                out.push_str(&line.text);
            }
            LineKind::Todo { checked: true } => {
                out.push_str("- [x] ");
                out.push_str(&line.text);
            }
        }
    }
    out
}

fn prev_char_boundary(s: &str, byte: usize) -> usize {
    let byte = byte.min(s.len());
    if byte == 0 {
        return 0;
    }
    let mut i = byte - 1;
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn next_char_boundary(s: &str, byte: usize) -> usize {
    let byte = byte.min(s.len());
    if byte >= s.len() {
        return s.len();
    }
    let mut i = byte + 1;
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

fn word_range_at(s: &str, byte: usize) -> (usize, usize) {
    if s.is_empty() {
        return (0, 0);
    }
    let mut probe = byte.min(s.len());
    while probe > 0 && !s.is_char_boundary(probe) {
        probe -= 1;
    }
    if probe == s.len() {
        probe = prev_char_boundary(s, probe);
    }
    let Some(ch) = s[probe..].chars().next() else {
        return (0, 0);
    };
    let target = char_class(ch);
    let mut start = probe;
    while start > 0 {
        let prev = prev_char_boundary(s, start);
        if let Some(pch) = s[prev..start].chars().next() {
            if char_class(pch) == target {
                start = prev;
                continue;
            }
        }
        break;
    }
    let mut end = probe + ch.len_utf8();
    while end < s.len() {
        if let Some(nch) = s[end..].chars().next() {
            if char_class(nch) == target {
                end += nch.len_utf8();
                continue;
            }
        }
        break;
    }
    (start, end)
}

fn prev_word_byte(s: &str, byte: usize) -> usize {
    let mut pos = byte.min(s.len());
    while pos > 0 && !s.is_char_boundary(pos) {
        pos -= 1;
    }
    // Skip trailing spaces first.
    while pos > 0 {
        let prev = prev_char_boundary(s, pos);
        if s[prev..pos]
            .chars()
            .next()
            .is_some_and(|ch| char_class(ch) == CharClass::Space)
        {
            pos = prev;
        } else {
            break;
        }
    }
    if pos == 0 {
        return 0;
    }
    let first_prev = prev_char_boundary(s, pos);
    let target = s[first_prev..pos]
        .chars()
        .next()
        .map(char_class)
        .unwrap_or(CharClass::Punct);
    pos = first_prev;
    while pos > 0 {
        let prev = prev_char_boundary(s, pos);
        if s[prev..pos]
            .chars()
            .next()
            .is_some_and(|ch| char_class(ch) == target)
        {
            pos = prev;
        } else {
            break;
        }
    }
    pos
}

fn next_word_byte(s: &str, byte: usize) -> usize {
    let mut pos = byte.min(s.len());
    while pos < s.len() && !s.is_char_boundary(pos) {
        pos += 1;
    }
    if pos >= s.len() {
        return s.len();
    }
    let target = s[pos..]
        .chars()
        .next()
        .map(char_class)
        .unwrap_or(CharClass::Punct);
    while pos < s.len() {
        if let Some(ch) = s[pos..].chars().next() {
            if char_class(ch) == target {
                pos += ch.len_utf8();
                continue;
            }
        }
        break;
    }
    if target != CharClass::Space {
        while pos < s.len() {
            if let Some(ch) = s[pos..].chars().next() {
                if char_class(ch) == CharClass::Space {
                    pos += ch.len_utf8();
                    continue;
                }
            }
            break;
        }
    }
    pos
}

#[derive(Clone, Debug)]
struct UndoSnapshot {
    lines: Vec<NoteLine>,
    caret: Cursor,
    anchor: Cursor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditBurst {
    None,
    Typing { line: usize },
}

const MAX_UNDO_STEPS: usize = 128;
const UNDO_COALESCE_SECONDS: f64 = 1.2;

#[derive(Clone, Debug)]
pub(super) struct NoteEditorState {
    pub(super) active: bool,
    pub(super) lines: Vec<NoteLine>,
    pub(super) caret: Cursor,
    pub(super) anchor: Cursor,
    pub(super) ime_preedit: String,
    pub(super) ime_cursor: usize,
    pub(super) preferred_x: Option<f32>,
    pub(super) blink_epoch: f64,
    pub(super) caret_pixel: Option<(f32, f32, f32)>,
    pub(super) scroll_to_caret: bool,
    pub(super) revision: u64,
    whole_lines: bool,
    undo: Vec<UndoSnapshot>,
    redo: Vec<UndoSnapshot>,
    last_burst: EditBurst,
    last_edit_time: f64,
}

impl Default for NoteEditorState {
    fn default() -> Self {
        Self {
            active: false,
            lines: vec![NoteLine {
                kind: LineKind::Plain,
                text: String::new(),
            }],
            caret: Cursor::default(),
            anchor: Cursor::default(),
            ime_preedit: String::new(),
            ime_cursor: 0,
            preferred_x: None,
            blink_epoch: 0.0,
            caret_pixel: None,
            scroll_to_caret: false,
            revision: 1,
            whole_lines: false,
            undo: Vec::new(),
            redo: Vec::new(),
            last_burst: EditBurst::None,
            last_edit_time: -10.0,
        }
    }
}

impl NoteEditorState {
    pub(super) fn from_text(raw: &str) -> Self {
        let mut state = Self::default();
        state.sync_from_text(raw);
        state
    }

    pub(super) fn sync_from_text(&mut self, raw: &str) {
        let parsed = parse_document(raw);
        if parsed != self.lines {
            self.whole_lines = false;
            self.lines = parsed;
            self.clamp_cursors();
            self.ime_preedit.clear();
            self.ime_cursor = 0;
            self.last_burst = EditBurst::None;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub(super) fn serialize(&self) -> String {
        serialize_document(&self.lines)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.lines.len() == 1
            && self.lines[0].kind == LineKind::Plain
            && self.lines[0].text.is_empty()
            && self.ime_preedit.is_empty()
    }

    pub(super) fn clamp_cursors(&mut self) {
        if self.lines.is_empty() {
            self.lines.push(NoteLine {
                kind: LineKind::Plain,
                text: String::new(),
            });
        }
        let clamp = |c: Cursor, lines: &[NoteLine]| -> Cursor {
            let line = c.line.min(lines.len() - 1);
            let text = &lines[line].text;
            let mut byte = c.byte.min(text.len());
            while byte > 0 && !text.is_char_boundary(byte) {
                byte -= 1;
            }
            Cursor { line, byte }
        };
        self.caret = clamp(self.caret, &self.lines);
        self.anchor = clamp(self.anchor, &self.lines);
    }

    pub(super) fn has_selection(&self) -> bool {
        self.caret != self.anchor
            || (self.whole_lines && self.lines[self.caret.line].kind != LineKind::Plain)
    }

    pub(super) fn ordered_selection(&self) -> (Cursor, Cursor) {
        if self.caret <= self.anchor {
            (self.caret, self.anchor)
        } else {
            (self.anchor, self.caret)
        }
    }

    pub(super) fn caret_visible(&self, now: f64) -> bool {
        if !self.active {
            return false;
        }
        let dt = (now - self.blink_epoch).max(0.0);
        if dt < 0.55 {
            return true;
        }
        (((dt - 0.55) / 0.53).floor() as u64) % 2 == 1
    }

    fn snapshot(&self) -> UndoSnapshot {
        UndoSnapshot {
            lines: self.lines.clone(),
            caret: self.caret,
            anchor: self.anchor,
        }
    }

    fn push_undo_with_burst(&mut self, burst: EditBurst, now: f64) {
        let coalesce = matches!(burst, EditBurst::Typing { .. })
            && self.last_burst == burst
            && !self.undo.is_empty()
            && (now - self.last_edit_time).abs() <= UNDO_COALESCE_SECONDS;
        if !coalesce {
            if self.undo.len() >= MAX_UNDO_STEPS {
                self.undo.remove(0);
            }
            self.undo.push(self.snapshot());
        }
        self.redo.clear();
        self.last_burst = burst;
        self.last_edit_time = now;
    }

    fn push_undo(&mut self, now: f64) {
        self.push_undo_with_burst(EditBurst::None, now);
    }

    fn break_undo_burst(&mut self) {
        self.last_burst = EditBurst::None;
    }

    fn touch(&mut self, now: f64, changed: bool) {
        self.whole_lines = false;
        self.blink_epoch = now;
        self.scroll_to_caret = true;
        if changed {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub(super) fn focus_end(&mut self, now: f64) {
        self.active = true;
        self.break_undo_burst();
        self.clamp_cursors();
        let last = self.lines.len() - 1;
        let end = Cursor {
            line: last,
            byte: self.lines[last].text.len(),
        };
        self.caret = end;
        self.anchor = end;
        self.preferred_x = None;
        self.touch(now, false);
    }

    pub(super) fn begin_at(&mut self, cursor: Cursor, extend_selection: bool, now: f64) {
        self.active = true;
        self.break_undo_burst();
        self.ime_preedit.clear();
        self.ime_cursor = 0;
        self.caret = cursor;
        if !extend_selection {
            self.anchor = cursor;
        }
        self.clamp_cursors();
        self.preferred_x = None;
        self.touch(now, false);
    }

    pub(super) fn select_word_at(&mut self, cursor: Cursor, now: f64) {
        self.active = true;
        self.break_undo_burst();
        self.ime_preedit.clear();
        self.ime_cursor = 0;
        self.clamp_cursors();
        let line_idx = cursor.line.min(self.lines.len() - 1);
        let (start, end) = word_range_at(&self.lines[line_idx].text, cursor.byte);
        self.anchor = Cursor {
            line: line_idx,
            byte: start,
        };
        self.caret = Cursor {
            line: line_idx,
            byte: end,
        };
        self.preferred_x = None;
        self.touch(now, false);
    }

    pub(super) fn select_line(&mut self, line_index: usize, now: f64) {
        self.active = true;
        self.break_undo_burst();
        self.ime_preedit.clear();
        self.ime_cursor = 0;
        self.clamp_cursors();
        let line_idx = line_index.min(self.lines.len() - 1);
        self.anchor = Cursor {
            line: line_idx,
            byte: 0,
        };
        self.caret = Cursor {
            line: line_idx,
            byte: self.lines[line_idx].text.len(),
        };
        self.preferred_x = None;
        self.touch(now, false);
        self.whole_lines = true;
    }

    pub(super) fn drag_select_to(&mut self, cursor: Cursor, now: f64) {
        if !self.active {
            return;
        }
        self.break_undo_burst();
        self.caret = cursor;
        self.clamp_cursors();
        self.preferred_x = None;
        self.touch(now, false);
    }

    pub(super) fn end_edit(&mut self) -> bool {
        let was_active = self.active || !self.ime_preedit.is_empty();
        self.active = false;
        self.whole_lines = false;
        self.break_undo_burst();
        self.anchor = self.caret;
        self.ime_preedit.clear();
        self.ime_cursor = 0;
        self.preferred_x = None;
        self.caret_pixel = None;
        self.scroll_to_caret = false;
        was_active
    }

    pub(super) fn toggle_todo(&mut self, line_index: usize, now: f64) -> Option<String> {
        let line = self.lines.get(line_index)?;
        match &line.kind {
            LineKind::Todo { .. } => {
                self.push_undo(now);
                if let Some(LineKind::Todo { checked }) =
                    self.lines.get_mut(line_index).map(|l| &mut l.kind)
                {
                    *checked = !*checked;
                }
                self.blink_epoch = now;
                self.revision = self.revision.wrapping_add(1);
                Some(self.serialize())
            }
            LineKind::Plain => None,
        }
    }

    pub(super) fn add_todo_and_focus(&mut self, now: f64) -> String {
        self.push_undo(now);
        self.ime_preedit.clear();
        self.ime_cursor = 0;
        self.clamp_cursors();
        let target_line = if self.active {
            let cur = &mut self.lines[self.caret.line];
            if cur.kind == LineKind::Plain && cur.text.trim().is_empty() {
                cur.kind = LineKind::Todo { checked: false };
                cur.text.clear();
                self.caret.line
            } else {
                let next = self.caret.line + 1;
                self.lines.insert(
                    next,
                    NoteLine {
                        kind: LineKind::Todo { checked: false },
                        text: String::new(),
                    },
                );
                next
            }
        } else if self.lines.len() == 1
            && self.lines[0].kind == LineKind::Plain
            && self.lines[0].text.trim().is_empty()
        {
            self.lines[0].kind = LineKind::Todo { checked: false };
            self.lines[0].text.clear();
            0
        } else {
            self.lines.push(NoteLine {
                kind: LineKind::Todo { checked: false },
                text: String::new(),
            });
            self.lines.len() - 1
        };
        self.active = true;
        self.caret = Cursor {
            line: target_line,
            byte: 0,
        };
        self.anchor = self.caret;
        self.preferred_x = None;
        self.touch(now, true);
        self.serialize()
    }

    fn delete_selection_inner(&mut self) -> bool {
        if !self.has_selection() {
            return false;
        }
        let (start, end) = self.ordered_selection();
        if start.byte == 0
            && (self.whole_lines
                || start.line != end.line
                || end.byte == self.lines[start.line].text.len())
        {
            self.lines[start.line].kind =
                if self.whole_lines || end.byte == self.lines[end.line].text.len() {
                    LineKind::Plain
                } else {
                    self.lines[end.line].kind
                };
        }
        if start.line == end.line {
            self.lines[start.line]
                .text
                .replace_range(start.byte..end.byte, "");
        } else {
            let tail = self.lines[end.line].text[end.byte..].to_owned();
            self.lines[start.line].text.truncate(start.byte);
            self.lines[start.line].text.push_str(&tail);
            self.lines.drain((start.line + 1)..=end.line);
        }
        self.caret = start;
        self.anchor = start;
        true
    }

    pub(super) fn insert_text(&mut self, text: &str, now: f64) -> bool {
        if text.is_empty() {
            return false;
        }
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let parts: Vec<&str> = normalized.split('\n').collect();
        let simple_typing = parts.len() == 1
            && !self.has_selection()
            && !parts[0].chars().any(|ch| ch.is_whitespace());
        if simple_typing {
            self.push_undo_with_burst(
                EditBurst::Typing {
                    line: self.caret.line,
                },
                now,
            );
        } else {
            self.push_undo(now);
        }
        self.ime_preedit.clear();
        self.ime_cursor = 0;
        self.delete_selection_inner();
        if parts.len() == 1 {
            let line = &mut self.lines[self.caret.line];
            if line.kind == LineKind::Plain && line.text.is_empty() {
                if let ParsedLine::Todo { checked, text } = parse_line(parts[0]) {
                    line.kind = LineKind::Todo { checked };
                    line.text.push_str(text);
                    self.caret.byte = text.len();
                    self.anchor = self.caret;
                    self.preferred_x = None;
                    self.touch(now, true);
                    return true;
                }
            }
            line.text.insert_str(self.caret.byte, parts[0]);
            self.caret.byte += parts[0].len();
            // Auto-convert markdown checkbox prefix typed inline on a plain line.
            if line.kind == LineKind::Plain && parts[0] == " " {
                let prefix = &line.text[..self.caret.byte];
                let converted = match prefix {
                    "- [ ] " | "* [ ] " | "[ ] " => Some(false),
                    "- [x] " | "- [X] " | "* [x] " | "* [X] " | "[x] " | "[X] " => Some(true),
                    _ => None,
                };
                if let Some(checked) = converted {
                    line.text.replace_range(..self.caret.byte, "");
                    line.kind = LineKind::Todo { checked };
                    self.caret.byte = 0;
                    self.break_undo_burst();
                }
            }
        } else {
            let tail = self.lines[self.caret.line].text[self.caret.byte..].to_owned();
            self.lines[self.caret.line].text.truncate(self.caret.byte);
            let first = parts[0];
            if self.lines[self.caret.line].kind == LineKind::Plain
                && self.lines[self.caret.line].text.is_empty()
            {
                match parse_line(first) {
                    ParsedLine::Todo { checked, text } => {
                        self.lines[self.caret.line].kind = LineKind::Todo { checked };
                        self.lines[self.caret.line].text.push_str(text);
                    }
                    ParsedLine::Plain(text) => self.lines[self.caret.line].text.push_str(text),
                }
            } else {
                self.lines[self.caret.line].text.push_str(first);
            }
            let mut insert_at = self.caret.line + 1;
            for (idx, part) in parts[1..].iter().enumerate() {
                let is_last = idx + 1 == parts.len() - 1;
                let mut parsed = match parse_line(part) {
                    ParsedLine::Todo { checked, text } => NoteLine {
                        kind: LineKind::Todo { checked },
                        text: text.to_owned(),
                    },
                    ParsedLine::Plain(text) => NoteLine {
                        kind: LineKind::Plain,
                        text: text.to_owned(),
                    },
                };
                let end_byte = parsed.text.len();
                if is_last {
                    parsed.text.push_str(&tail);
                    self.caret = Cursor {
                        line: insert_at,
                        byte: end_byte,
                    };
                }
                self.lines.insert(insert_at, parsed);
                insert_at += 1;
            }
        }
        self.anchor = self.caret;
        self.preferred_x = None;
        self.touch(now, true);
        true
    }

    pub(super) fn indent(&mut self, now: f64) -> bool {
        let (start, end) = self.ordered_selection();
        if start.line != end.line {
            self.push_undo(now);
            self.ime_preedit.clear();
            self.ime_cursor = 0;
            for idx in start.line..=end.line {
                self.lines[idx].text.insert_str(0, "    ");
            }
            self.anchor.byte += 4;
            self.caret.byte += 4;
            self.preferred_x = None;
            self.touch(now, true);
            true
        } else {
            self.insert_text("    ", now)
        }
    }

    pub(super) fn outdent(&mut self, now: f64) -> bool {
        let (start, end) = self.ordered_selection();
        let mut any = false;
        for idx in start.line..=end.line {
            if self.lines[idx].text.starts_with(' ') || self.lines[idx].text.starts_with('\t') {
                any = true;
                break;
            }
        }
        if !any {
            return false;
        }
        self.push_undo(now);
        self.ime_preedit.clear();
        self.ime_cursor = 0;
        for idx in start.line..=end.line {
            let line = &mut self.lines[idx].text;
            let remove = if line.starts_with('\t') {
                1
            } else {
                line.bytes().take(4).take_while(|&b| b == b' ').count()
            };
            if remove > 0 {
                line.replace_range(..remove, "");
                if self.caret.line == idx {
                    self.caret.byte = self.caret.byte.saturating_sub(remove);
                }
                if self.anchor.line == idx {
                    self.anchor.byte = self.anchor.byte.saturating_sub(remove);
                }
            }
        }
        self.clamp_cursors();
        self.preferred_x = None;
        self.touch(now, true);
        true
    }

    pub(super) fn enter(&mut self, now: f64) -> bool {
        self.push_undo(now);
        self.ime_preedit.clear();
        self.ime_cursor = 0;
        self.delete_selection_inner();
        let current = &mut self.lines[self.caret.line];
        if matches!(current.kind, LineKind::Todo { .. }) && current.text.trim().is_empty() {
            current.kind = LineKind::Plain;
            current.text.clear();
            self.caret.byte = 0;
            self.anchor = self.caret;
            self.preferred_x = None;
            self.touch(now, true);
            return true;
        }
        let next_kind = match current.kind {
            LineKind::Todo { .. } => LineKind::Todo { checked: false },
            LineKind::Plain => LineKind::Plain,
        };
        let tail = current.text[self.caret.byte..].to_owned();
        current.text.truncate(self.caret.byte);
        let next_line = self.caret.line + 1;
        self.lines.insert(
            next_line,
            NoteLine {
                kind: next_kind,
                text: tail,
            },
        );
        self.caret = Cursor {
            line: next_line,
            byte: 0,
        };
        self.anchor = self.caret;
        self.preferred_x = None;
        self.touch(now, true);
        true
    }

    pub(super) fn backspace(&mut self, now: f64) -> bool {
        self.ime_preedit.clear();
        self.ime_cursor = 0;
        if self.has_selection() {
            self.push_undo(now);
            self.delete_selection_inner();
            self.preferred_x = None;
            self.touch(now, true);
            return true;
        }
        if self.caret.byte > 0 {
            self.push_undo(now);
            let line = &mut self.lines[self.caret.line];
            let prev = prev_char_boundary(&line.text, self.caret.byte);
            line.text.replace_range(prev..self.caret.byte, "");
            self.caret.byte = prev;
            self.anchor = self.caret;
            self.preferred_x = None;
            self.touch(now, true);
            return true;
        }
        if matches!(self.lines[self.caret.line].kind, LineKind::Todo { .. }) {
            self.push_undo(now);
            self.lines[self.caret.line].kind = LineKind::Plain;
            self.preferred_x = None;
            self.touch(now, true);
            return true;
        }
        if self.caret.line > 0 {
            self.push_undo(now);
            let removed = self.lines.remove(self.caret.line);
            self.caret.line -= 1;
            let join_byte = self.lines[self.caret.line].text.len();
            self.lines[self.caret.line].text.push_str(&removed.text);
            self.caret.byte = join_byte;
            self.anchor = self.caret;
            self.preferred_x = None;
            self.touch(now, true);
            return true;
        }
        false
    }

    pub(super) fn delete_forward(&mut self, now: f64) -> bool {
        self.ime_preedit.clear();
        self.ime_cursor = 0;
        if self.has_selection() {
            self.push_undo(now);
            self.delete_selection_inner();
            self.preferred_x = None;
            self.touch(now, true);
            return true;
        }
        let line_len = self.lines[self.caret.line].text.len();
        if self.caret.byte < line_len {
            self.push_undo(now);
            let line = &mut self.lines[self.caret.line];
            let next = next_char_boundary(&line.text, self.caret.byte);
            line.text.replace_range(self.caret.byte..next, "");
            self.preferred_x = None;
            self.touch(now, true);
            return true;
        }
        if self.caret.line + 1 < self.lines.len() {
            self.push_undo(now);
            let next = self.lines.remove(self.caret.line + 1);
            self.lines[self.caret.line].text.push_str(&next.text);
            self.preferred_x = None;
            self.touch(now, true);
            return true;
        }
        false
    }

    pub(super) fn move_left(&mut self, extend: bool, by_word: bool, now: f64) {
        self.break_undo_burst();
        if !extend && self.has_selection() {
            let (start, _) = self.ordered_selection();
            self.caret = start;
            self.anchor = start;
        } else if self.caret.byte > 0 {
            let text = &self.lines[self.caret.line].text;
            self.caret.byte = if by_word {
                prev_word_byte(text, self.caret.byte)
            } else {
                prev_char_boundary(text, self.caret.byte)
            };
            if !extend {
                self.anchor = self.caret;
            }
        } else if self.caret.line > 0 {
            self.caret.line -= 1;
            self.caret.byte = self.lines[self.caret.line].text.len();
            if !extend {
                self.anchor = self.caret;
            }
        }
        self.preferred_x = None;
        self.touch(now, false);
    }

    pub(super) fn move_right(&mut self, extend: bool, by_word: bool, now: f64) {
        self.break_undo_burst();
        if !extend && self.has_selection() {
            let (_, end) = self.ordered_selection();
            self.caret = end;
            self.anchor = end;
        } else if self.caret.byte < self.lines[self.caret.line].text.len() {
            let text = &self.lines[self.caret.line].text;
            self.caret.byte = if by_word {
                next_word_byte(text, self.caret.byte)
            } else {
                next_char_boundary(text, self.caret.byte)
            };
            if !extend {
                self.anchor = self.caret;
            }
        } else if self.caret.line + 1 < self.lines.len() {
            self.caret.line += 1;
            self.caret.byte = 0;
            if !extend {
                self.anchor = self.caret;
            }
        }
        self.preferred_x = None;
        self.touch(now, false);
    }

    pub(super) fn move_home(&mut self, extend: bool, whole_doc: bool, now: f64) {
        self.break_undo_burst();
        if whole_doc {
            self.caret = Cursor { line: 0, byte: 0 };
        } else {
            self.caret.byte = 0;
        }
        if !extend {
            self.anchor = self.caret;
        }
        self.preferred_x = None;
        self.touch(now, false);
    }

    pub(super) fn move_end(&mut self, extend: bool, whole_doc: bool, now: f64) {
        self.break_undo_burst();
        if whole_doc {
            let last = self.lines.len() - 1;
            self.caret = Cursor {
                line: last,
                byte: self.lines[last].text.len(),
            };
        } else {
            self.caret.byte = self.lines[self.caret.line].text.len();
        }
        if !extend {
            self.anchor = self.caret;
        }
        self.preferred_x = None;
        self.touch(now, false);
    }

    pub(super) fn select_all(&mut self, now: f64) {
        self.break_undo_burst();
        let last = self.lines.len() - 1;
        self.anchor = Cursor { line: 0, byte: 0 };
        self.caret = Cursor {
            line: last,
            byte: self.lines[last].text.len(),
        };
        self.preferred_x = None;
        self.touch(now, false);
        self.whole_lines = true;
    }

    pub(super) fn selected_text(&self) -> Option<String> {
        if !self.has_selection() {
            return None;
        }
        let (start, end) = self.ordered_selection();
        // Text-only selections inside a row do not implicitly select its checkbox.
        let mut selected = self.lines[start.line..=end.line].to_vec();
        let last = selected.last_mut().unwrap();
        last.text.truncate(end.byte);
        if !self.whole_lines && end.byte == 0 {
            last.kind = LineKind::Plain;
        }
        selected[0].text.drain(..start.byte);
        if start.byte != 0
            || (!self.whole_lines
                && start.line == end.line
                && end.byte < self.lines[start.line].text.len())
        {
            selected[0].kind = LineKind::Plain;
        }
        Some(serialize_document(&selected))
    }

    pub(super) fn cut_selection(&mut self, now: f64, write: impl FnOnce(&str) -> bool) -> bool {
        let Some(text) = self.selected_text() else {
            return false;
        };
        if !write(&text) {
            return false;
        }
        self.push_undo(now);
        self.delete_selection_inner();
        self.preferred_x = None;
        self.touch(now, true);
        true
    }

    pub(super) fn undo(&mut self, now: f64) -> bool {
        let Some(prev) = self.undo.pop() else {
            return false;
        };
        if self.redo.len() >= MAX_UNDO_STEPS {
            self.redo.remove(0);
        }
        self.redo.push(self.snapshot());
        self.lines = prev.lines;
        self.caret = prev.caret;
        self.anchor = prev.anchor;
        self.ime_preedit.clear();
        self.ime_cursor = 0;
        self.preferred_x = None;
        self.break_undo_burst();
        self.clamp_cursors();
        self.touch(now, true);
        true
    }

    pub(super) fn redo(&mut self, now: f64) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        if self.undo.len() >= MAX_UNDO_STEPS {
            self.undo.remove(0);
        }
        self.undo.push(self.snapshot());
        self.lines = next.lines;
        self.caret = next.caret;
        self.anchor = next.anchor;
        self.ime_preedit.clear();
        self.ime_cursor = 0;
        self.preferred_x = None;
        self.break_undo_burst();
        self.clamp_cursors();
        self.touch(now, true);
        true
    }

    pub(super) fn set_ime_preedit(&mut self, text: String, cursor: usize, now: f64) {
        self.ime_preedit = text;
        self.ime_cursor = cursor;
        self.touch(now, false);
    }

    pub(super) fn clear_ime(&mut self) -> bool {
        if self.ime_preedit.is_empty() {
            return false;
        }
        self.ime_preedit.clear();
        self.ime_cursor = 0;
        true
    }
}

#[cfg(test)]
mod transfer_tests {
    use super::*;
    #[test]
    fn clipboard_commit_precedes_selection_deletion() {
        for text in [
            "普通文字",
            "- [x] first",
            "- [ ] ",
            "- [x] first\n- [ ] second",
            "- [ ] 开头\n中文\n- [x] ",
        ] {
            let mut editor = NoteEditorState::from_text(text);
            editor.focus_end(0.);
            editor.select_all(0.);
            assert!(!editor.cut_selection(0.1, |_| false));
            assert_eq!(editor.serialize(), text);
            assert_eq!(editor.selected_text().as_deref(), Some(text));
            assert!(!editor.undo(0.2));
            assert!(editor.cut_selection(0.3, |s| s == text));
            assert_eq!(editor.serialize(), "");
            assert!(editor.undo(0.4));
            assert_eq!(editor.serialize(), text);
            assert!(editor.redo(0.5));
            assert!(editor.insert_text(text, 0.6));
            assert_eq!(editor.serialize(), text);
        }
    }
    #[test]
    fn partial_text_does_not_take_checkbox() {
        let mut editor = NoteEditorState::from_text("- [x] abc");
        editor.begin_at(Cursor { line: 0, byte: 2 }, true, 0.);
        assert!(editor.cut_selection(0.1, |s| s == "ab"));
        assert_eq!(editor.serialize(), "- [x] c");
    }
}
