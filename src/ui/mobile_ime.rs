use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use egui::{Color32, CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke, Ui, vec2};

use crate::theme;
use crate::ui::macos_ime;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ImeLayout {
    Chinese9,
    Chinese26,
    English,
    Numbers,
    Symbols,
}

impl ImeLayout {
    pub fn is_chinese(self) -> bool {
        matches!(self, Self::Chinese9 | Self::Chinese26)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShiftState {
    Off,
    Once,
    Caps,
}

pub enum ImeEvent {
    InsertText(String),
    Backspace,
    Newline,
    Submit,
    HideKeyboard,
}

pub struct MobileImeState {
    pub layout: ImeLayout,
    pub last_alpha_layout: ImeLayout,
    pub last_cn_layout: ImeLayout,
    pub shift: ShiftState,
    pub pinyin: String,
    pub t9_digits: String,
    pub t9_syllable_filter: Option<&'static str>,
    pub show_phrases: bool,
    pub candidates_expanded: bool,
    user_freq: HashMap<String, Vec<String>>,
    cached_key: Option<(ImeLayout, String, Option<&'static str>)>,
    cached_candidates: Vec<(String, usize)>,
    cached_preview: String,
    backspace_hold_since: Option<f64>,
    backspace_last_repeat: Option<f64>,
    backspace_pressed: bool,
}

impl Default for MobileImeState {
    fn default() -> Self {
        Self {
            layout: ImeLayout::Chinese9,
            last_alpha_layout: ImeLayout::Chinese9,
            last_cn_layout: ImeLayout::Chinese9,
            shift: ShiftState::Off,
            pinyin: String::new(),
            t9_digits: String::new(),
            t9_syllable_filter: None,
            show_phrases: false,
            candidates_expanded: false,
            user_freq: HashMap::new(),
            cached_key: None,
            cached_candidates: Vec::new(),
            cached_preview: String::new(),
            backspace_hold_since: None,
            backspace_last_repeat: None,
            backspace_pressed: false,
        }
    }
}

impl MobileImeState {
    pub fn clear_composing(&mut self) {
        self.pinyin.clear();
        self.t9_digits.clear();
        self.t9_syllable_filter = None;
        self.candidates_expanded = false;
        self.cached_key = None;
        self.cached_candidates.clear();
        self.cached_preview.clear();
    }

    pub fn is_composing(&self) -> bool {
        match self.layout {
            ImeLayout::Chinese9 => !self.t9_digits.is_empty(),
            ImeLayout::Chinese26 => !self.pinyin.is_empty(),
            _ => false,
        }
    }

    fn current_cache_key(&self) -> (ImeLayout, String, Option<&'static str>) {
        let buf = match self.layout {
            ImeLayout::Chinese9 => self.t9_digits.clone(),
            ImeLayout::Chinese26 => self.pinyin.clone(),
            _ => String::new(),
        };
        let filter = if self.layout == ImeLayout::Chinese9 {
            self.t9_syllable_filter
        } else {
            None
        };
        (self.layout, buf, filter)
    }

    fn ensure_cache(&mut self) {
        let key = self.current_cache_key();
        if self.cached_key.as_ref() == Some(&key) {
            return;
        }
        let (mut cands, preview_override) = match self.layout {
            ImeLayout::Chinese9 => {
                lookup_t9_candidates_with_preview(&self.t9_digits, self.t9_syllable_filter)
            }
            ImeLayout::Chinese26 => (lookup_pinyin_candidates(&self.pinyin), None),
            _ => (Vec::new(), None),
        };
        self.apply_user_freq_boost(&key.1, &mut cands);
        self.cached_preview = preview_override.unwrap_or_else(|| self.composing_preview());
        self.cached_candidates = cands;
        self.cached_key = Some(key);
    }

    fn apply_user_freq_boost(&self, raw_buf: &str, cands: &mut Vec<(String, usize)>) {
        if raw_buf.is_empty() || cands.len() <= 1 {
            return;
        }
        let norm_key = raw_buf.replace('\'', "").to_ascii_lowercase();
        let Some(preferred) = self.user_freq.get(&norm_key) else {
            return;
        };
        let mut insert_at = 0usize;
        for word in preferred {
            if let Some(pos) = cands.iter().position(|(w, _)| w == word) {
                if pos > insert_at {
                    let item = cands.remove(pos);
                    cands.insert(insert_at, item);
                }
                insert_at += 1;
            }
        }
    }

    fn record_user_choice(&mut self, consumed_raw: &str, word: &str) {
        let norm_key = consumed_raw.replace('\'', "").to_ascii_lowercase();
        if norm_key.is_empty() || word.is_empty() {
            return;
        }
        if self.user_freq.len() >= 256 && !self.user_freq.contains_key(&norm_key) {
            // Keep memory bounded without complex LRU structures.
            if let Some(first_key) = self.user_freq.keys().next().cloned() {
                self.user_freq.remove(&first_key);
            }
        }
        let entry = self.user_freq.entry(norm_key).or_default();
        if let Some(pos) = entry.iter().position(|w| w == word) {
            entry.remove(pos);
        }
        entry.insert(0, word.to_string());
        if entry.len() > 8 {
            entry.truncate(8);
        }
    }

    pub fn candidates_cached(&mut self) -> &[(String, usize)] {
        self.ensure_cache();
        &self.cached_candidates
    }

    pub fn composing_preview_cached(&mut self) -> &str {
        self.ensure_cache();
        &self.cached_preview
    }

    /// Commits any pending pinyin or top T9 candidate as text before switching mode/submitting.
    pub fn flush_raw_pinyin(&mut self) -> Option<String> {
        self.candidates_expanded = false;
        if !self.pinyin.is_empty() {
            self.cached_key = None;
            return Some(std::mem::take(&mut self.pinyin));
        }
        if !self.t9_digits.is_empty() {
            let top = self.candidates_cached().first().map(|(w, _)| w.clone());
            self.cached_key = None;
            if let Some(word) = top {
                self.t9_digits.clear();
                self.t9_syllable_filter = None;
                return Some(word);
            }
            self.t9_syllable_filter = None;
            return Some(std::mem::take(&mut self.t9_digits).replace('\'', ""));
        }
        self.cached_key = None;
        None
    }

    /// Returns a human-readable segmented pinyin preview (e.g. `ni'zhi'dao` for `64944326`).
    pub fn composing_preview(&self) -> String {
        match self.layout {
            ImeLayout::Chinese9 => {
                if let Some(preview) =
                    format_t9_pinyin_preview(&self.t9_digits, self.t9_syllable_filter)
                {
                    preview
                } else if let Some(syl) = self.t9_syllable_filter {
                    format!("{syl}·{}", self.t9_digits)
                } else {
                    self.t9_digits.clone()
                }
            }
            ImeLayout::Chinese26 => {
                format_26_pinyin_preview(&self.pinyin).unwrap_or_else(|| self.pinyin.clone())
            }
            _ => String::new(),
        }
    }

    pub fn apply_candidate(&mut self, text: &str, consumed_len: usize) -> String {
        let consumed_raw = match self.layout {
            ImeLayout::Chinese9 => {
                let rest_start = consumed_len.min(self.t9_digits.len());
                let taken = self.t9_digits[..rest_start].to_string();
                self.t9_digits = self.t9_digits[rest_start..]
                    .trim_start_matches('\'')
                    .to_string();
                self.t9_syllable_filter = None;
                taken
            }
            ImeLayout::Chinese26 => {
                let rest_start = consumed_len.min(self.pinyin.len());
                let taken = self.pinyin[..rest_start].to_string();
                self.pinyin = self.pinyin[rest_start..]
                    .trim_start_matches('\'')
                    .to_string();
                taken
            }
            _ => String::new(),
        };
        self.record_user_choice(&consumed_raw, text);
        self.candidates_expanded = false;
        self.cached_key = None;
        text.to_string()
    }
}

pub const QUICK_PHRASES: &[&str] = &[
    "继续",
    "帮我检查一下",
    "修复这个报错",
    "运行测试验证",
    "解释一下原因",
    "优化一下代码",
    "提交代码",
    "不用了",
];

const QUICK_SLASH_CHIPS: &[&str] = &["/plan", "/compact", "/clear", "/model", "/help"];

const ROW_QWERTY_1: &[&str] = &["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"];
const ROW_QWERTY_2: &[&str] = &["a", "s", "d", "f", "g", "h", "j", "k", "l"];
const ROW_QWERTY_3: &[&str] = &["z", "x", "c", "v", "b", "n", "m"];

const ROW_NUM_1: &[&str] = &["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"];
const ROW_NUM_2: &[&str] = &["-", "/", ":", ";", "(", ")", "$", "&", "@", "\""];
const ROW_NUM_3: &[&str] = &[".", ",", "?", "!", "'", "_", "~"];

const ROW_SYM_1: &[&str] = &["[", "]", "{", "}", "#", "%", "^", "*", "+", "="];
const ROW_SYM_2: &[&str] = &["_", "\\", "|", "~", "<", ">", "`", "!", "?", ":"];
const ROW_SYM_3: &[&str] = &[".", ",", "/", "-", "\"", "'", "$"];

const T9_KEYS: &[(&str, &str, &str)] = &[
    ("1", "分词", "'"),
    ("2", "ABC", "2"),
    ("3", "DEF", "3"),
    ("4", "GHI", "4"),
    ("5", "JKL", "5"),
    ("6", "MNO", "6"),
    ("7", "PQRS", "7"),
    ("8", "TUV", "8"),
    ("9", "WXYZ", "9"),
];

const CN_LEFT_PUNCT: &[&str] = &["，", "。", "？", "！"];

/// Renders the built-in portrait soft keyboard docked at the bottom of the mobile screen.
pub fn render_mobile_keyboard(
    ui: &mut Ui,
    ime: &mut MobileImeState,
    submit_label: &str,
) -> Vec<ImeEvent> {
    let mut events = Vec::new();
    let total_w = ui.available_width();
    let key_gap = 4.0;
    let key_h = 40.0;

    Frame::new()
        .fill(theme::bg_inset())
        .stroke(Stroke::new(1.0, theme::border_strong()))
        .inner_margin(Margin {
            left: 5,
            right: 5,
            top: 6,
            bottom: 8,
        })
        .show(ui, |ui| {
            ui.set_width(total_w - 10.0);
            ui.spacing_mut().item_spacing = vec2(key_gap, 5.0);

            // Top bar: Pinyin/T9 candidates (when composing) OR quick phrases / slash chips
            if !ime.layout.is_chinese() || !ime.is_composing() {
                ime.candidates_expanded = false;
            }
            render_candidate_or_quick_bar(ui, ime, &mut events);

            if ime.candidates_expanded && ime.layout.is_chinese() && ime.is_composing() {
                let grid_h = if ime.layout == ImeLayout::Chinese9 {
                    46.0 * 3.0 + key_gap * 2.0
                } else {
                    key_h * 3.0 + 5.0 * 2.0
                };
                render_expanded_candidates_panel(ui, ime, grid_h, &mut events);
            } else {
                match ime.layout {
                    ImeLayout::Chinese9 => {
                        render_chinese_t9_body(ui, ime, key_gap, &mut events);
                    }
                    ImeLayout::Chinese26 | ImeLayout::English => {
                        let is_cn = ime.layout == ImeLayout::Chinese26;
                        let upper = !is_cn && ime.shift != ShiftState::Off;

                        // Row 1: q..p (10 keys)
                        render_alpha_row(ui, ROW_QWERTY_1, upper, key_gap, key_h, |ch| {
                            handle_alpha_key(ime, ch, &mut events);
                        });

                        // Row 2: a..l (9 keys, slightly inset)
                        let row_w = ui.available_width();
                        let inset = (row_w / 20.0).min(18.0);
                        ui.horizontal(|ui| {
                            ui.add_space(inset);
                            ui.spacing_mut().item_spacing.x = key_gap;
                            let inner_w = (row_w - inset * 2.0).max(120.0);
                            let kw = ((inner_w - key_gap * 8.0) / 9.0).max(24.0);
                            for &key in ROW_QWERTY_2 {
                                let label = if upper {
                                    key.to_ascii_uppercase()
                                } else {
                                    key.to_string()
                                };
                                if key_button(ui, &label, vec2(kw, key_h), KeyStyle::Letter).clicked() {
                                    handle_alpha_key(ime, key, &mut events);
                                }
                            }
                        });

                        // Row 3: Shift/分词 + z..m + Backspace
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = key_gap;
                            let avail = ui.available_width();
                            let side_w = (avail * 0.135).clamp(44.0, 58.0);
                            let letters_w = (avail - side_w * 2.0 - key_gap * 8.0).max(140.0);
                            let kw = (letters_w / 7.0).max(24.0);

                            let shift_label = match (is_cn, ime.shift) {
                                (true, _) => "分词",
                                (false, ShiftState::Off) => "⇧",
                                (false, ShiftState::Once) => "⬆",
                                (false, ShiftState::Caps) => "⇪",
                            };
                            let shift_style = if !is_cn && ime.shift != ShiftState::Off {
                                KeyStyle::Active
                            } else {
                                KeyStyle::Special
                            };
                            if key_button(ui, shift_label, vec2(side_w, key_h), shift_style).clicked() {
                                if is_cn {
                                    if !ime.pinyin.is_empty() && !ime.pinyin.ends_with('\'') {
                                        ime.pinyin.push('\'');
                                    }
                                } else {
                                    ime.shift = match ime.shift {
                                        ShiftState::Off => ShiftState::Once,
                                        ShiftState::Once => ShiftState::Caps,
                                        ShiftState::Caps => ShiftState::Off,
                                    };
                                }
                            }

                            for &key in ROW_QWERTY_3 {
                                let label = if upper {
                                    key.to_ascii_uppercase()
                                } else {
                                    key.to_string()
                                };
                                if key_button(ui, &label, vec2(kw, key_h), KeyStyle::Letter).clicked() {
                                    handle_alpha_key(ime, key, &mut events);
                                }
                            }

                            handle_backspace_button(ui, vec2(side_w, key_h), ime, &mut events);
                        });
                    }
                    ImeLayout::Numbers | ImeLayout::Symbols => {
                        let is_num = ime.layout == ImeLayout::Numbers;
                        let r1 = if is_num { ROW_NUM_1 } else { ROW_SYM_1 };
                        let r2 = if is_num { ROW_NUM_2 } else { ROW_SYM_2 };
                        let r3 = if is_num { ROW_NUM_3 } else { ROW_SYM_3 };

                        render_alpha_row(ui, r1, false, key_gap, key_h, |ch| {
                            events.push(ImeEvent::InsertText(ch.to_string()));
                        });
                        render_alpha_row(ui, r2, false, key_gap, key_h, |ch| {
                            events.push(ImeEvent::InsertText(ch.to_string()));
                        });

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = key_gap;
                            let avail = ui.available_width();
                            let side_w = (avail * 0.145).clamp(46.0, 62.0);
                            let mid_w = (avail - side_w * 2.0 - key_gap * 8.0).max(140.0);
                            let kw = (mid_w / 7.0).max(24.0);

                            let toggle_label = if is_num { "#+=" } else { "123" };
                            if key_button(ui, toggle_label, vec2(side_w, key_h), KeyStyle::Special)
                                .clicked()
                            {
                                ime.layout = if is_num {
                                    ImeLayout::Symbols
                                } else {
                                    ImeLayout::Numbers
                                };
                            }

                            for &sym in r3 {
                                if key_button(ui, sym, vec2(kw, key_h), KeyStyle::Letter).clicked() {
                                    events.push(ImeEvent::InsertText(sym.to_string()));
                                }
                            }

                            handle_backspace_button(ui, vec2(side_w, key_h), ime, &mut events);
                        });
                    }
                }
            }

            // Row 4: [123/ABC] [9键/26键 when CN] [中/英] [空格/选词] [换行 when !CN9] [发送]
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = key_gap;
                let avail = ui.available_width();
                let is_cn = ime.layout.is_chinese();
                let num_w = (avail * 0.135).clamp(44.0, 58.0);
                let layout_w = if is_cn {
                    (avail * 0.135).clamp(44.0, 58.0)
                } else {
                    0.0
                };
                let lang_w = (avail * 0.135).clamp(44.0, 58.0);
                let nl_w = if ime.layout == ImeLayout::Chinese9 {
                    0.0
                } else {
                    (avail * 0.125).clamp(40.0, 54.0)
                };
                let send_w = (avail * 0.19).clamp(62.0, 82.0);
                let extra_gaps = (if layout_w > 0.0 { 1.0 } else { 0.0 })
                    + (if nl_w > 0.0 { 1.0 } else { 0.0 });
                let space_w = (avail
                    - num_w
                    - layout_w
                    - lang_w
                    - nl_w
                    - send_w
                    - key_gap * (3.0 + extra_gaps))
                    .max(56.0);

                let num_label = match ime.layout {
                    ImeLayout::Numbers | ImeLayout::Symbols => "返回",
                    _ => "123",
                };
                if key_button(ui, num_label, vec2(num_w, key_h), KeyStyle::Special).clicked() {
                    if let Some(raw) = ime.flush_raw_pinyin() {
                        events.push(ImeEvent::InsertText(raw));
                    }
                    ime.layout = match ime.layout {
                        ImeLayout::Numbers | ImeLayout::Symbols => ime.last_alpha_layout,
                        _ => ImeLayout::Numbers,
                    };
                }

                if layout_w > 0.0 {
                    let mode_label = if ime.layout == ImeLayout::Chinese9 {
                        "26键"
                    } else {
                        "9键"
                    };
                    if key_button(ui, mode_label, vec2(layout_w, key_h), KeyStyle::Special)
                        .clicked()
                    {
                        if let Some(raw) = ime.flush_raw_pinyin() {
                            events.push(ImeEvent::InsertText(raw));
                        }
                        ime.layout = if ime.layout == ImeLayout::Chinese9 {
                            ImeLayout::Chinese26
                        } else {
                            ImeLayout::Chinese9
                        };
                        ime.last_cn_layout = ime.layout;
                        ime.last_alpha_layout = ime.layout;
                    }
                }

                let lang_label = if is_cn { "英" } else { "中" };
                let lang_style = if is_cn {
                    KeyStyle::Active
                } else {
                    KeyStyle::Special
                };
                if key_button(ui, lang_label, vec2(lang_w, key_h), lang_style).clicked() {
                    if let Some(raw) = ime.flush_raw_pinyin() {
                        events.push(ImeEvent::InsertText(raw));
                    }
                    ime.layout = if is_cn {
                        ime.last_alpha_layout = ImeLayout::English;
                        ImeLayout::English
                    } else {
                        ime.last_alpha_layout = ime.last_cn_layout;
                        ime.last_cn_layout
                    };
                }

                let space_label = if is_cn && ime.is_composing() {
                    "选词"
                } else if is_cn {
                    "空格"
                } else {
                    "Space"
                };
                if key_button(ui, space_label, vec2(space_w, key_h), KeyStyle::Letter).clicked() {
                    if is_cn && ime.is_composing() {
                        let first = ime.candidates_cached().first().cloned();
                        if let Some((word, consumed)) = first {
                            let committed = ime.apply_candidate(&word, consumed);
                            events.push(ImeEvent::InsertText(committed));
                        } else if let Some(raw) = ime.flush_raw_pinyin() {
                            events.push(ImeEvent::InsertText(raw));
                        }
                    } else {
                        events.push(ImeEvent::InsertText(" ".to_string()));
                    }
                }

                if nl_w > 0.0
                    && key_button(ui, "换行", vec2(nl_w, key_h), KeyStyle::Special).clicked()
                {
                    if let Some(raw) = ime.flush_raw_pinyin() {
                        events.push(ImeEvent::InsertText(raw));
                    }
                    events.push(ImeEvent::Newline);
                }

                if key_button(ui, submit_label, vec2(send_w, key_h), KeyStyle::Primary).clicked() {
                    if let Some(raw) = ime.flush_raw_pinyin() {
                        events.push(ImeEvent::InsertText(raw));
                    }
                    events.push(ImeEvent::Submit);
                }
            });
        });

    events
}

/// Renders the classic Chinese 9-key (九宫格 T9) main grid:
/// Left column (punctuation when idle / syllable filter when composing) +
/// Center 3×3 large T9 keys + Right column (⌫ / 重输 / 换行).
fn render_chinese_t9_body(
    ui: &mut Ui,
    ime: &mut MobileImeState,
    key_gap: f32,
    events: &mut Vec<ImeEvent>,
) {
    let avail = ui.available_width();
    let left_w = (avail * 0.145).clamp(48.0, 62.0);
    let right_w = (avail * 0.165).clamp(56.0, 72.0);
    let center_w = (avail - left_w - right_w - key_gap * 2.0).max(160.0);
    let cell_w = ((center_w - key_gap * 2.0) / 3.0).max(48.0);
    let cell_h = 46.0;
    let total_grid_h = cell_h * 3.0 + key_gap * 2.0;

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = key_gap;

        // Left column: syllable filter when composing, or common Chinese punctuation when idle
        ui.allocate_ui_with_layout(
            vec2(left_w, total_grid_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.y = key_gap;
                if !ime.t9_digits.is_empty() {
                    let syllables = lookup_t9_prefix_syllables(&ime.t9_digits);
                    let row_h = ((total_grid_h - key_gap * 3.0) / 4.0).max(28.0);
                    ScrollArea::vertical()
                        .id_salt("mobile-ime-t9-syllables")
                        .max_height(total_grid_h)
                        .scroll_bar_visibility(
                            egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                        )
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = key_gap;
                            if syllables.is_empty() {
                                ui.add_sized(
                                    vec2(left_w, row_h),
                                    egui::Label::new(
                                        RichText::new("拼音")
                                            .size(12.0)
                                            .color(theme::text_muted()),
                                    ),
                                );
                            } else {
                                for syl in syllables.into_iter().take(12) {
                                    let active = ime.t9_syllable_filter == Some(syl);
                                    let style = if active {
                                        KeyStyle::Active
                                    } else {
                                        KeyStyle::Special
                                    };
                                    if key_button(ui, syl, vec2(left_w, row_h), style).clicked() {
                                        ime.t9_syllable_filter =
                                            if active { None } else { Some(syl) };
                                    }
                                }
                            }
                        });
                } else {
                    let punct_h = ((total_grid_h - key_gap * 3.0) / 4.0).max(28.0);
                    for &p in CN_LEFT_PUNCT {
                        if key_button(ui, p, vec2(left_w, punct_h), KeyStyle::Special).clicked() {
                            events.push(ImeEvent::InsertText(p.to_string()));
                        }
                    }
                }
            },
        );

        // Center 3x3 T9 keypad
        ui.allocate_ui_with_layout(
            vec2(center_w, total_grid_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.y = key_gap;
                for row in 0..3 {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = key_gap;
                        for col in 0..3 {
                            let (digit, letters, token) = T9_KEYS[row * 3 + col];
                            let is_key1 = digit == "1";
                            let top_label = if is_key1 && ime.t9_digits.is_empty() {
                                "，。？"
                            } else {
                                letters
                            };
                            if t9_key_button(ui, top_label, digit, vec2(cell_w, cell_h)).clicked() {
                                if is_key1 {
                                    if ime.t9_digits.is_empty() {
                                        events.push(ImeEvent::InsertText("，".to_string()));
                                    } else if !ime.t9_digits.ends_with('\'') {
                                        ime.t9_digits.push('\'');
                                        ime.t9_syllable_filter = None;
                                    }
                                } else {
                                    ime.t9_digits.push_str(token);
                                    ime.t9_syllable_filter = None;
                                }
                            }
                        }
                    });
                }
            },
        );

        // Right column: Backspace, 重输/清空, 换行
        ui.allocate_ui_with_layout(
            vec2(right_w, total_grid_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.y = key_gap;
                handle_backspace_button(ui, vec2(right_w, cell_h), ime, events);

                let mid_label = if !ime.t9_digits.is_empty() {
                    "重输"
                } else {
                    "、"
                };
                if key_button(ui, mid_label, vec2(right_w, cell_h), KeyStyle::Special).clicked() {
                    if !ime.t9_digits.is_empty() {
                        ime.t9_digits.clear();
                        ime.t9_syllable_filter = None;
                    } else {
                        events.push(ImeEvent::InsertText("、".to_string()));
                    }
                }

                if key_button(ui, "换行", vec2(right_w, cell_h), KeyStyle::Special).clicked() {
                    if let Some(raw) = ime.flush_raw_pinyin() {
                        events.push(ImeEvent::InsertText(raw));
                    }
                    events.push(ImeEvent::Newline);
                }
            },
        );
    });
}

fn t9_key_button(ui: &mut Ui, letters: &str, digit: &str, size: egui::Vec2) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if resp.is_pointer_button_down_on() {
            theme::accent_bg()
        } else if resp.hovered() {
            theme::bg_hover()
        } else {
            theme::bg_surface()
        };
        let stroke_color = if resp.is_pointer_button_down_on() {
            theme::accent()
        } else {
            theme::border_strong()
        };
        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(theme::RADIUS_SM),
            fill,
            Stroke::new(1.0, stroke_color),
            egui::StrokeKind::Inside,
        );
        p.text(
            egui::pos2(rect.center().x, rect.center().y - 5.0),
            egui::Align2::CENTER_CENTER,
            letters,
            egui::FontId::proportional(15.5),
            theme::text_primary(),
        );
        p.text(
            egui::pos2(rect.center().x, rect.bottom() - 9.0),
            egui::Align2::CENTER_CENTER,
            digit,
            egui::FontId::proportional(10.5),
            theme::text_muted(),
        );
    }
    resp
}

fn format_compact_preview(preview_text: &str) -> String {
    let chars: Vec<char> = preview_text.chars().collect();
    if chars.len() > 14 {
        let tail: String = chars[chars.len() - 12..].iter().collect();
        format!("…{tail}")
    } else {
        preview_text.to_string()
    }
}

fn render_candidate_or_quick_bar(
    ui: &mut Ui,
    ime: &mut MobileImeState,
    events: &mut Vec<ImeEvent>,
) {
    let bar_h = 34.0;
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), bar_h),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;

            if ime.layout.is_chinese() && ime.is_composing() {
                // Tappable composing preview pill (compact so more candidates fit on 390pt screens)
                let preview_text = ime.composing_preview_cached().to_string();
                let preview_display = format_compact_preview(&preview_text);
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(&preview_display)
                                .size(12.5)
                                .strong()
                                .color(theme::accent()),
                        )
                        .fill(theme::accent_bg())
                        .stroke(Stroke::new(1.0, theme::accent_border()))
                        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                        .min_size(vec2(32.0, 30.0)),
                    )
                    .clicked()
                {
                    if ime.layout == ImeLayout::Chinese26 {
                        let raw_text = ime.pinyin.replace('\'', "");
                        ime.clear_composing();
                        events.push(ImeEvent::InsertText(raw_text));
                    } else {
                        ime.t9_syllable_filter = None;
                    }
                    return;
                }

                let expand_w = 32.0;
                let scroll_w = (ui.available_width() - expand_w - 6.0).max(80.0);
                let cands: Vec<(String, usize)> = ime.candidates_cached().iter().take(28).cloned().collect();
                let mut picked: Option<(String, usize)> = None;

                ui.allocate_ui_with_layout(
                    vec2(scroll_w, bar_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ScrollArea::horizontal()
                            .id_salt("mobile-ime-candidates")
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                            )
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    for (idx, (word, consumed)) in cands.into_iter().enumerate() {
                                        let is_first = idx == 0;
                                        let fill = if is_first {
                                            theme::accent()
                                        } else {
                                            theme::bg_surface()
                                        };
                                        let fg = if is_first {
                                            Color32::WHITE
                                        } else {
                                            theme::text_primary()
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(&word).size(15.0).color(fg),
                                                )
                                                .fill(fill)
                                                .stroke(Stroke::new(
                                                    1.0,
                                                    if is_first {
                                                        theme::accent()
                                                    } else {
                                                        theme::border()
                                                    },
                                                ))
                                                .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                                                .min_size(vec2(34.0, 30.0)),
                                            )
                                            .clicked()
                                        {
                                            picked = Some((word, consumed));
                                            break;
                                        }
                                    }
                                });
                            });
                    },
                );

                if let Some((word, consumed)) = picked {
                    let committed = ime.apply_candidate(&word, consumed);
                    events.push(ImeEvent::InsertText(committed));
                    return;
                }

                let expand_label = if ime.candidates_expanded { "∧" } else { "∨" };
                let expand_fill = if ime.candidates_expanded {
                    theme::accent_bg()
                } else {
                    theme::bg_surface()
                };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(expand_label)
                                .size(14.5)
                                .strong()
                                .color(if ime.candidates_expanded {
                                    theme::accent()
                                } else {
                                    theme::text_secondary()
                                }),
                        )
                        .fill(expand_fill)
                        .stroke(Stroke::new(
                            1.0,
                            if ime.candidates_expanded {
                                theme::accent_border()
                            } else {
                                theme::border()
                            },
                        ))
                        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                        .min_size(vec2(expand_w, 30.0)),
                    )
                    .clicked()
                {
                    ime.candidates_expanded = !ime.candidates_expanded;
                }
            } else {
                // Quick bar: toggle phrases vs slash chips + hide keyboard button
                let phrase_btn_fill = if ime.show_phrases {
                    theme::accent_bg()
                } else {
                    theme::bg_surface()
                };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(if ime.show_phrases { "命令" } else { "短语" })
                                .size(12.5)
                                .strong()
                                .color(theme::accent()),
                        )
                        .fill(phrase_btn_fill)
                        .stroke(Stroke::new(1.0, theme::accent_border()))
                        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                        .min_size(vec2(42.0, 30.0)),
                    )
                    .clicked()
                {
                    ime.show_phrases = !ime.show_phrases;
                }

                let hide_w = 34.0;
                let scroll_w = (ui.available_width() - hide_w - 6.0).max(80.0);
                ui.allocate_ui_with_layout(
                    vec2(scroll_w, bar_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ScrollArea::horizontal()
                            .id_salt("mobile-ime-quickbar")
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                            )
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    let items = if ime.show_phrases {
                                        QUICK_PHRASES
                                    } else {
                                        QUICK_SLASH_CHIPS
                                    };
                                    for &item in items {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(item)
                                                        .size(13.0)
                                                        .color(theme::text_primary()),
                                                )
                                                .fill(theme::bg_surface())
                                                .stroke(Stroke::new(1.0, theme::border()))
                                                .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                                                .min_size(vec2(36.0, 30.0)),
                                            )
                                            .clicked()
                                        {
                                            events.push(ImeEvent::InsertText(item.to_string()));
                                        }
                                    }
                                });
                            });
                    },
                );

                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("⌄")
                                .size(16.0)
                                .strong()
                                .color(theme::text_secondary()),
                        )
                        .fill(theme::bg_surface())
                        .stroke(Stroke::new(1.0, theme::border()))
                        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                        .min_size(vec2(hide_w, 30.0)),
                    )
                    .clicked()
                {
                    events.push(ImeEvent::HideKeyboard);
                }
            }
        },
    );
}

/// Multi-row scrollable candidate grid rendered over the keypad body when expanded (`∨`).
fn render_expanded_candidates_panel(
    ui: &mut Ui,
    ime: &mut MobileImeState,
    panel_h: f32,
    events: &mut Vec<ImeEvent>,
) {
    let cands: Vec<(String, usize)> = ime.candidates_cached().to_vec();
    let mut picked: Option<(String, usize)> = None;

    egui::Frame::NONE
        .fill(theme::bg_surface())
        .stroke(Stroke::new(1.0, theme::border()))
        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
        .inner_margin(Margin::symmetric(6, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(panel_h - 12.0);
            ui.set_max_height(panel_h - 12.0);

            ScrollArea::vertical()
                .id_salt("mobile-ime-expanded-candidates")
                .max_height(panel_h - 12.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for (idx, (word, consumed)) in cands.into_iter().enumerate() {
                            let is_first = idx == 0;
                            let fill = if is_first {
                                theme::accent()
                            } else {
                                theme::bg_elevated()
                            };
                            let fg = if is_first {
                                Color32::WHITE
                            } else {
                                theme::text_primary()
                            };
                            let stroke = if is_first {
                                theme::accent()
                            } else {
                                theme::border()
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(&word).size(15.5).color(fg),
                                    )
                                    .fill(fill)
                                    .stroke(Stroke::new(1.0, stroke))
                                    .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                                    .min_size(vec2(44.0, 34.0)),
                                )
                                .clicked()
                            {
                                picked = Some((word, consumed));
                                break;
                            }
                        }
                    });
                });
        });

    if let Some((word, consumed)) = picked {
        let committed = ime.apply_candidate(&word, consumed);
        events.push(ImeEvent::InsertText(committed));
    }
}

fn render_alpha_row(
    ui: &mut Ui,
    keys: &[&str],
    upper: bool,
    key_gap: f32,
    key_h: f32,
    mut on_key: impl FnMut(&str),
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = key_gap;
        let avail = ui.available_width();
        let count = keys.len() as f32;
        let kw = ((avail - key_gap * (count - 1.0)) / count).max(24.0);
        for &k in keys {
            let label = if upper {
                k.to_ascii_uppercase()
            } else {
                k.to_string()
            };
            if key_button(ui, &label, vec2(kw, key_h), KeyStyle::Letter).clicked() {
                on_key(k);
            }
        }
    });
}

fn handle_alpha_key(ime: &mut MobileImeState, key: &str, events: &mut Vec<ImeEvent>) {
    if ime.layout == ImeLayout::Chinese26 {
        ime.pinyin.push_str(key);
    } else {
        let out = if ime.shift != ShiftState::Off {
            key.to_ascii_uppercase()
        } else {
            key.to_string()
        };
        if ime.shift == ShiftState::Once {
            ime.shift = ShiftState::Off;
        }
        events.push(ImeEvent::InsertText(out));
    }
}

#[derive(Clone, Copy)]
enum KeyStyle {
    Letter,
    Special,
    Active,
    Primary,
}

fn fire_single_backspace(ime: &mut MobileImeState, events: &mut Vec<ImeEvent>) {
    match ime.layout {
        ImeLayout::Chinese9 if !ime.t9_digits.is_empty() => {
            ime.t9_digits.pop();
            ime.t9_syllable_filter = None;
            if ime.t9_digits.is_empty() {
                ime.candidates_expanded = false;
            }
        }
        ImeLayout::Chinese26 if !ime.pinyin.is_empty() => {
            ime.pinyin.pop();
            if ime.pinyin.is_empty() {
                ime.candidates_expanded = false;
            }
        }
        _ => {
            events.push(ImeEvent::Backspace);
        }
    }
}

/// Renders the `⌫` delete key with iOS-style press-and-hold rapid repeat:
/// - Immediate 1-char delete on press-down (no duplicate delete on release).
/// - After 350ms hold, repeats every 60ms (~16 chars/s), accelerating to 32ms (~31 chars/s) after 1.4s.
fn handle_backspace_button(
    ui: &mut Ui,
    size: egui::Vec2,
    ime: &mut MobileImeState,
    events: &mut Vec<ImeEvent>,
) {
    const INITIAL_HOLD_DELAY_SECS: f64 = 0.35;
    const REPEAT_INTERVAL_SECS: f64 = 0.06;
    const FAST_HOLD_THRESHOLD_SECS: f64 = 1.40;
    const FAST_REPEAT_INTERVAL_SECS: f64 = 0.032;

    let resp = key_button(ui, "⌫", size, KeyStyle::Special);
    let now = ui.input(|i| i.time);

    if resp.is_pointer_button_down_on() {
        match ime.backspace_hold_since {
            None => {
                // First frame pressed: fire once immediately so tapping feels instant.
                fire_single_backspace(ime, events);
                ime.backspace_hold_since = Some(now);
                ime.backspace_last_repeat = None;
                ime.backspace_pressed = true;
            }
            Some(since) => {
                let held = (now - since).max(0.0);
                if held >= INITIAL_HOLD_DELAY_SECS {
                    let interval = if held >= FAST_HOLD_THRESHOLD_SECS {
                        FAST_REPEAT_INTERVAL_SECS
                    } else {
                        REPEAT_INTERVAL_SECS
                    };
                    let last = ime
                        .backspace_last_repeat
                        .unwrap_or(since + INITIAL_HOLD_DELAY_SECS - interval);
                    if now - last >= interval {
                        fire_single_backspace(ime, events);
                        // Advance by exact interval to avoid frame-quantization slowdown.
                        ime.backspace_last_repeat = Some((last + interval).max(now - interval));
                    }
                }
            }
        }
        // Keep repainting smoothly while held even if the pointer does not move.
        ui.ctx().request_repaint_after(Duration::from_millis(25));
    } else {
        // Fallback for non-pointer click activation (e.g. keyboard/accessibility).
        if resp.clicked() && !ime.backspace_pressed {
            fire_single_backspace(ime, events);
        }
        ime.backspace_hold_since = None;
        ime.backspace_last_repeat = None;
        ime.backspace_pressed = false;
    }
}

fn key_button(ui: &mut Ui, label: &str, size: egui::Vec2, style: KeyStyle) -> egui::Response {
    let (fill, stroke, fg) = match style {
        KeyStyle::Letter => (theme::bg_surface(), theme::border_strong(), theme::text_primary()),
        KeyStyle::Special => (theme::bg_hover(), theme::border(), theme::text_primary()),
        KeyStyle::Active => (theme::accent_bg(), theme::accent_border(), theme::accent()),
        KeyStyle::Primary => (theme::accent(), theme::accent(), Color32::WHITE),
    };
    let font_size = if label.chars().count() == 1 { 16.5 } else { 13.5 };
    ui.add(
        egui::Button::new(RichText::new(label).size(font_size).color(fg))
            .fill(fill)
            .stroke(Stroke::new(1.0, stroke))
            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
            .min_size(size),
    )
}

/// Maps a lowercase ASCII letter to its standard phone T9 digit ('2'..='9').
pub fn char_to_t9_digit(c: char) -> Option<char> {
    match c.to_ascii_lowercase() {
        'a' | 'b' | 'c' => Some('2'),
        'd' | 'e' | 'f' => Some('3'),
        'g' | 'h' | 'i' => Some('4'),
        'j' | 'k' | 'l' => Some('5'),
        'm' | 'n' | 'o' => Some('6'),
        'p' | 'q' | 'r' | 's' => Some('7'),
        't' | 'u' | 'v' => Some('8'),
        'w' | 'x' | 'y' | 'z' => Some('9'),
        _ => None,
    }
}

/// Converts a Pinyin string into its T9 digit sequence (e.g. "nihao" -> "64426").
pub fn pinyin_to_t9_digits(py: &str) -> String {
    py.chars().filter_map(char_to_t9_digit).collect()
}

struct PhraseEntry {
    py: &'static str,
    t9: String,
    words: Vec<&'static str>,
    char_count: usize,
}

struct SyllableEntry {
    syl: &'static str,
    t9: String,
    chars: &'static str,
    top_char: &'static str,
    freq_score: i32,
}

struct ImeIndex {
    phrases: Vec<PhraseEntry>,
    syllables: Vec<SyllableEntry>,
}

fn ime_index() -> &'static ImeIndex {
    static INDEX: OnceLock<ImeIndex> = OnceLock::new();
    INDEX.get_or_init(|| {
        let phrases = PINYIN_PHRASES
            .iter()
            .map(|&(py, words_str)| {
                let words: Vec<&'static str> =
                    words_str.split(' ').filter(|w| !w.is_empty()).collect();
                let char_count = words.first().map(|w| w.chars().count()).unwrap_or(2);
                PhraseEntry {
                    py,
                    t9: pinyin_to_t9_digits(py),
                    words,
                    char_count,
                }
            })
            .collect();

        let use_macos_weights = macos_ime::is_available();
        let mut syllables: Vec<SyllableEntry> = PINYIN_SYLLABLES
            .iter()
            .map(|&(syl, chars)| {
                let top_char = chars
                    .char_indices()
                    .next()
                    .map(|(i, c)| &chars[i..i + c.len_utf8()])
                    .unwrap_or("");
                let freq_score = if use_macos_weights {
                    macos_ime::syllable_top_weight(syl)
                        .map(|w| ((13_000 - w).clamp(50, 7_000)) / 50)
                        .unwrap_or_else(|| syllable_freq_score(syl))
                } else {
                    syllable_freq_score(syl)
                };
                SyllableEntry {
                    syl,
                    t9: pinyin_to_t9_digits(syl),
                    chars,
                    top_char,
                    freq_score,
                }
            })
            .collect();
        // Sort syllables by descending frequency so high-frequency syllables (ni, wo, de, shi...)
        // naturally rank ahead of rare syllables (mi, o, yo...) when T9 digits collide!
        syllables.sort_by_key(|s| std::cmp::Reverse(s.freq_score));

        ImeIndex { phrases, syllables }
    })
}

/// Frequency tier score for Mandarin syllables so T9 collisions pick natural words
/// (e.g. `64` -> `ni` "你" beats `mi` "密"; `96` -> `wo` "我" beats `yo` "哟").
fn syllable_freq_score(syl: &str) -> i32 {
    match syl {
        "de" | "wo" | "ni" | "shi" | "bu" | "le" | "zhe" | "ge" | "you" | "zai" | "yi" | "ta"
        | "men" | "he" | "dao" | "shuo" | "yao" | "jiu" | "hui" | "ke" | "neng" | "hao" | "lai"
        | "qu" | "kan" | "zuo" | "xiang" | "zhi" | "shen" | "me" | "zen" | "na" | "hai" | "ye"
        | "dou" | "wei" | "gei" | "ba" | "ma" | "ne" | "a" | "da" | "xiao" | "zhong" | "shang"
        | "xia" | "ren" | "zi" | "yong" | "wen" | "ti" | "xuan" | "jian" | "shou" | "ji" => 90,
        "xian" | "jing" | "ying" | "gai" | "xu" | "ru" | "guo" | "dan" | "yin" | "suo" | "huo"
        | "duo" | "shao" | "hen" | "tai" | "zui" | "geng" | "bi" | "jiao" | "cong" | "dui"
        | "bei" | "rang" | "qing" | "bang" | "xie" | "du" | "ting" | "shan" | "zeng" | "jia"
        | "cha" | "zhao" | "yun" | "xing" | "ce" | "xiu" | "fu" | "dai" | "tu" | "biao"
        | "kuang" | "tan" | "chuang" | "dian" | "an" | "niu" | "lian" | "qi" | "kai" | "guan"
        | "chu" | "jin" | "fa" | "song" | "shu" | "mo" | "ze" | "fang" | "ju" | "se" | "kuan"
        | "gao" | "chang" | "duan" | "kuai" | "man" | "xin" | "zheng" | "cuo" | "zhen" | "quan"
        | "ban" | "mei" | "liang" | "san" | "si" | "wu" | "liu" | "bai" | "qian" | "wan"
        | "ling" => 70,
        _ => 40,
    }
}

#[derive(Clone)]
struct BeamHyp {
    score: i32,
    text: String,
    segs: Vec<&'static str>,
}

/// Extracts normalized input tokens + explicit `'` boundary positions + byte-offset helper.
fn extract_clean_and_boundaries(raw: &str, is_t9: bool) -> (String, Vec<bool>, Vec<usize>) {
    let mut clean = String::new();
    // boundary_before[i] is true if there was an explicit `'` right before clean char i
    let mut boundary_before = Vec::new();
    // raw_end_after[i] is the byte offset in `raw` immediately after clean char i (including trailing `'`)
    let mut raw_end_after = Vec::new();
    let mut saw_sep = false;

    for (idx, ch) in raw.char_indices() {
        if ch == '\'' {
            if !clean.is_empty() {
                saw_sep = true;
                if let Some(last) = raw_end_after.last_mut() {
                    *last = idx + 1;
                }
            }
            continue;
        }
        let valid = if is_t9 {
            ('2'..='9').contains(&ch)
        } else {
            ch.is_ascii_alphabetic()
        };
        if valid {
            clean.push(ch.to_ascii_lowercase());
            boundary_before.push(saw_sep);
            raw_end_after.push(idx + ch.len_utf8());
            saw_sep = false;
        }
    }

    (clean, boundary_before, raw_end_after)
}

fn crosses_boundary(boundary_before: &[bool], start: usize, end: usize) -> bool {
    (start + 1..end).any(|i| boundary_before[i])
}

/// Beam-search DP sentence composer for continuous multi-word typing (连打) in both 9-key & 26-key.
fn compose_sentences(
    clean: &str,
    boundary_before: &[bool],
    is_t9: bool,
    syllable_filter: Option<&str>,
) -> (usize, Vec<BeamHyp>) {
    let n = clean.len();
    if n == 0 {
        return (0, Vec::new());
    }
    let idx = ime_index();
    let beam_k = 6usize;
    let mut dp: Vec<Vec<BeamHyp>> = vec![Vec::new(); n + 1];
    dp[0].push(BeamHyp {
        score: 0,
        text: String::new(),
        segs: Vec::new(),
    });

    for i in 0..n {
        if dp[i].is_empty() {
            continue;
        }
        let parents = dp[i].clone();
        let rest = &clean[i..];

        // 1. Try phrase matches starting at `i`
        for p in &idx.phrases {
            if i == 0
                && let Some(filter) = syllable_filter
                && !p.py.starts_with(filter)
            {
                continue;
            }
            let key = if is_t9 { p.t9.as_str() } else { p.py };
            let len = key.len();
            if len == 0 || i + len > n || !rest.starts_with(key) {
                continue;
            }
            if crosses_boundary(boundary_before, i, i + len) {
                continue;
            }
            // Score proportional to consumed length + multi-char phrase bonus so fewer,
            // longer phrases strongly dominate fragmented single syllables
            let bonus = (len as i32) * 55 + (p.char_count as i32) * 60;
            for (w_rank, &word) in p.words.iter().take(2).enumerate() {
                let word_score = bonus - (w_rank as i32) * 15;
                for parent in &parents {
                    let mut text = String::with_capacity(parent.text.len() + word.len());
                    text.push_str(&parent.text);
                    text.push_str(word);
                    let mut segs = parent.segs.clone();
                    segs.push(p.py);
                    push_beam(
                        &mut dp[i + len],
                        BeamHyp {
                            score: parent.score + word_score,
                            text,
                            segs,
                        },
                        beam_k,
                    );
                }
            }
        }

        // 2. Try single-syllable matches starting at `i`
        for s in &idx.syllables {
            if i == 0
                && let Some(filter) = syllable_filter
                && s.syl != filter
            {
                continue;
            }
            let key = if is_t9 { s.t9.as_str() } else { s.syl };
            let len = key.len();
            if len == 0 || i + len > n || !rest.starts_with(key) {
                continue;
            }
            if crosses_boundary(boundary_before, i, i + len) {
                continue;
            }
            // Score proportional to consumed length + frequency bonus minus segmentation penalty
            // (with extra penalty on 1-letter bare vowels like a/e/o so they don't hijack words)
            let bare_vowel_penalty = if len == 1 { 40 } else { 0 };
            let syl_score = (len as i32) * 35 + s.freq_score / 2 - 55 - bare_vowel_penalty;
            for parent in &parents {
                let mut text = String::with_capacity(parent.text.len() + s.top_char.len());
                text.push_str(&parent.text);
                text.push_str(s.top_char);
                let mut segs = parent.segs.clone();
                segs.push(s.syl);
                push_beam(
                    &mut dp[i + len],
                    BeamHyp {
                        score: parent.score + syl_score,
                        text,
                        segs,
                    },
                    beam_k,
                );
            }
        }
    }

    // Prefer full-buffer coverage; if mid-syllable at the end, fall back to furthest reachable point
    for end in (1..=n).rev() {
        if !dp[end].is_empty() {
            return (end, std::mem::take(&mut dp[end]));
        }
    }
    (0, Vec::new())
}

fn push_beam(bucket: &mut Vec<BeamHyp>, hyp: BeamHyp, limit: usize) {
    if let Some(existing) = bucket.iter_mut().find(|h| h.text == hyp.text) {
        if hyp.score > existing.score {
            *existing = hyp;
        }
    } else {
        bucket.push(hyp);
    }
    bucket.sort_by_key(|h| std::cmp::Reverse(h.score));
    if bucket.len() > limit {
        bucket.truncate(limit);
    }
}

#[derive(Clone)]
struct T9PinyinPath {
    score: i32,
    segs: Vec<&'static str>,
}

/// Decodes a normalized T9 digit string into Top-K valid Mandarin Pinyin syllable sequences
/// (e.g. `64944326` -> `["ni'zhi'dao", "mi'zhi'dao", ...]`, `5426` -> `["jian", "jiao", "lian", ...]`)
/// so they can be evaluated by the macOS native Mecabra engine.
fn decode_t9_to_pinyin_paths(
    clean: &str,
    boundary_before: &[bool],
    syllable_filter: Option<&str>,
    max_paths: usize,
) -> (usize, Vec<T9PinyinPath>) {
    let n = clean.len();
    if n == 0 || max_paths == 0 {
        return (0, Vec::new());
    }
    let idx = ime_index();
    let beam_k = max_paths.max(64);
    let mut dp: Vec<Vec<T9PinyinPath>> = vec![Vec::new(); n + 1];
    dp[0].push(T9PinyinPath {
        score: 0,
        segs: Vec::new(),
    });

    for i in 0..n {
        if dp[i].is_empty() {
            continue;
        }
        let parents = dp[i].clone();
        let rest = &clean[i..];

        for s in &idx.syllables {
            if i == 0
                && let Some(filter) = syllable_filter
                && s.syl != filter
            {
                continue;
            }
            let len = s.t9.len();
            if len == 0 || i + len > n || !rest.starts_with(&s.t9) {
                continue;
            }
            if crosses_boundary(boundary_before, i, i + len) {
                continue;
            }
            let bare_vowel_penalty = if len == 1 { 65 } else { 0 };
            // Strongly favor fewer/longer syllables (`-95` per segment) and use calibrated
            // syllable frequency (`freq_score / 4`, range ~1..35) to order equal-length paths.
            let step_score = (len as i32) * 50 + (s.freq_score / 4) - 95 - bare_vowel_penalty;
            for parent in &parents {
                let mut segs = parent.segs.clone();
                segs.push(s.syl);
                // Small tie-breaking bonus when the trailing 2 syllables form a known phrase
                // (e.g. `xiu` + `fu` = `xiufu` beats `xiu` + `du` = `xiudu`).
                let phrase_bonus = if segs.len() >= 2 {
                    let tail2 = format!("{}{}", segs[segs.len() - 2], s.syl);
                    if idx.phrases.iter().any(|p| p.py == tail2) {
                        25
                    } else {
                        0
                    }
                } else {
                    0
                };
                let cand = T9PinyinPath {
                    score: parent.score + step_score + phrase_bonus,
                    segs,
                };
                let bucket = &mut dp[i + len];
                if let Some(existing) = bucket.iter_mut().find(|p| p.segs == cand.segs) {
                    if cand.score > existing.score {
                        *existing = cand;
                    }
                } else {
                    bucket.push(cand);
                }
                bucket.sort_by_key(|p| std::cmp::Reverse(p.score));
                if bucket.len() > beam_k {
                    bucket.truncate(beam_k);
                }
            }
        }
    }

    for end in (1..=n).rev() {
        if !dp[end].is_empty() {
            let all_paths = std::mem::take(&mut dp[end]);
            if all_paths.len() <= max_paths || max_paths <= 1 {
                let mut paths = all_paths;
                paths.truncate(max_paths);
                return (end, paths);
            }
            // Diversify across syllable-length segmentation shapes (e.g. [3,2,3] vs [3,3,2]
            // for `42674624`) so one high-fanout shape cannot crowd out real words in another shape.
            let mut groups: Vec<(Vec<usize>, Vec<T9PinyinPath>)> = Vec::new();
            for p in all_paths {
                let shape: Vec<usize> = p.segs.iter().map(|s| s.len()).collect();
                if let Some((_, bucket)) = groups.iter_mut().find(|(sh, _)| *sh == shape) {
                    bucket.push(p);
                } else {
                    groups.push((shape, vec![p]));
                }
            }
            let mut selected = Vec::with_capacity(max_paths);
            let mut round = 0usize;
            while selected.len() < max_paths {
                let mut progressed = false;
                for (_, bucket) in &groups {
                    if let Some(p) = bucket.get(round) {
                        selected.push(p.clone());
                        progressed = true;
                        if selected.len() >= max_paths {
                            break;
                        }
                    }
                }
                if !progressed {
                    break;
                }
                round += 1;
            }
            return (end, selected);
        }
    }
    (0, Vec::new())
}

/// Formats a smart segmented pinyin preview for T9 digits (e.g. "64944326" -> "ni'zhi'dao").
pub fn format_t9_pinyin_preview(raw_digits: &str, syllable_filter: Option<&str>) -> Option<String> {
    let (clean, boundary_before, _) = extract_clean_and_boundaries(raw_digits, true);
    if clean.is_empty() {
        return None;
    }
    let (covered, paths) = decode_t9_to_pinyin_paths(&clean, &boundary_before, syllable_filter, 1);
    if let Some(top) = paths.first() {
        let mut preview = top.segs.join("'");
        if covered < clean.len() {
            preview.push('\'');
            preview.push_str(&clean[covered..]);
        }
        return Some(preview);
    }
    let (covered, hyps) = compose_sentences(&clean, &boundary_before, true, syllable_filter);
    let top = hyps.first()?;
    let mut preview = top.segs.join("'");
    if covered < clean.len() {
        preview.push('\'');
        preview.push_str(&clean[covered..]);
    }
    Some(preview)
}

/// Formats a smart segmented pinyin preview for 26-key input.
pub fn format_26_pinyin_preview(raw_pinyin: &str) -> Option<String> {
    let (clean, boundary_before, _) = extract_clean_and_boundaries(raw_pinyin, false);
    if clean.is_empty() {
        return None;
    }
    let (covered, hyps) = compose_sentences(&clean, &boundary_before, false, None);
    let top = hyps.first()?;
    let mut preview = top.segs.join("'");
    if covered < clean.len() {
        preview.push('\'');
        preview.push_str(&clean[covered..]);
    }
    Some(preview)
}

/// Returns valid Chinese syllables matching a prefix of the current T9 digit buffer,
/// ordered by frequency & longest match (used for the left-side syllable filter bar on the 9-key board).
pub fn lookup_t9_prefix_syllables(raw_digits: &str) -> Vec<&'static str> {
    let clean = raw_digits.trim_start_matches('\'');
    let first_seg: String = clean
        .chars()
        .take_while(|c| *c != '\'')
        .filter(|c| ('2'..='9').contains(c))
        .take(6)
        .collect();
    if first_seg.is_empty() {
        return Vec::new();
    }

    let idx = ime_index();
    let mut exact = Vec::new();
    let mut prefix = Vec::new();
    let mut longer = Vec::new();
    for s in &idx.syllables {
        if s.t9 == first_seg {
            exact.push(s.syl);
        } else if first_seg.starts_with(&s.t9) {
            prefix.push((s.t9.len(), s.freq_score, s.syl));
        } else if s.t9.starts_with(&first_seg) && first_seg.len() <= 3 {
            longer.push((s.t9.len(), s.freq_score, s.syl));
        }
    }
    prefix.sort_by_key(|a| (std::cmp::Reverse(a.1), std::cmp::Reverse(a.0)));
    longer.sort_by_key(|a| (a.0, std::cmp::Reverse(a.1)));

    let mut out = Vec::new();
    for s in exact
        .into_iter()
        .chain(prefix.into_iter().map(|(_, _, s)| s))
        .chain(longer.into_iter().map(|(_, _, s)| s))
    {
        if !out.contains(&s) {
            out.push(s);
            if out.len() >= 12 {
                break;
            }
        }
    }
    out
}

/// Looks up Chinese candidates from a T9 digit sequence (e.g. "64944326" -> "你知道").
/// Uses macOS native `libmecabra.dylib` when available (decoding T9 into top valid Pinyin paths),
/// and falls back seamlessly to the offline engine on other platforms.
#[cfg(test)]
pub fn lookup_t9_candidates(
    raw_digits: &str,
    syllable_filter: Option<&str>,
) -> Vec<(String, usize)> {
    lookup_t9_candidates_with_preview(raw_digits, syllable_filter).0
}

fn lookup_t9_candidates_with_preview(
    raw_digits: &str,
    syllable_filter: Option<&str>,
) -> (Vec<(String, usize)>, Option<String>) {
    let (normalized, boundary_before, raw_end_after) =
        extract_clean_and_boundaries(raw_digits, true);
    if normalized.is_empty() {
        return (Vec::new(), None);
    }

    let raw_offset = |count: usize| -> usize {
        if count == 0 {
            0
        } else {
            raw_end_after
                .get(count - 1)
                .copied()
                .unwrap_or(raw_digits.len())
        }
    };

    if macos_ime::is_available() {
        let (mac_cands, preview) = lookup_t9_candidates_macos(
            &normalized,
            &boundary_before,
            syllable_filter,
            &raw_offset,
        );
        if !mac_cands.is_empty() {
            return (mac_cands, preview);
        }
    }

    (
        lookup_t9_candidates_offline(
            &normalized,
            &boundary_before,
            syllable_filter,
            &raw_offset,
        ),
        None,
    )
}

fn lookup_t9_candidates_macos(
    normalized: &str,
    boundary_before: &[bool],
    syllable_filter: Option<&str>,
    raw_offset: &impl Fn(usize) -> usize,
) -> (Vec<(String, usize)>, Option<String>) {
    let max_paths = if syllable_filter.is_some() { 6 } else { 28 };
    let (covered, paths) =
        decode_t9_to_pinyin_paths(normalized, boundary_before, syllable_filter, max_paths);

    let mut queries: Vec<(String, usize, usize)> = Vec::new();
    let mut push_query = |q: String, digit_len: usize, seg_count: usize| {
        if !q.is_empty() && !queries.iter().any(|(existing, _, _)| existing == &q) {
            queries.push((q, digit_len, seg_count));
        }
    };

    if covered == normalized.len() && !paths.is_empty() {
        for p in &paths {
            push_query(p.segs.join("'"), normalized.len(), p.segs.len());
        }
    } else if covered > 0 && !paths.is_empty() {
        // User is mid-syllable at the tail (e.g. `6494` -> `ni` + partial `94`).
        // Try completing the trailing digits with top prefix-matching syllables across top paths.
        let tail = &normalized[covered..];
        let idx = ime_index();
        let tail_syls: Vec<&'static str> = idx
            .syllables
            .iter()
            .filter(|s| s.t9.starts_with(tail))
            .take(4)
            .map(|s| s.syl)
            .collect();
        for best in paths.iter().take(3) {
            for &ts in &tail_syls {
                let mut segs = best.segs.clone();
                segs.push(ts);
                let sc = segs.len();
                push_query(segs.join("'"), normalized.len(), sc);
            }
            push_query(best.segs.join("'"), covered, best.segs.len());
        }
    } else {
        // Entire buffer is a prefix of syllables (e.g. `7` or `94` mid-key).
        let idx = ime_index();
        for s in idx
            .syllables
            .iter()
            .filter(|s| {
                if let Some(f) = syllable_filter
                    && s.syl != f
                {
                    return false;
                }
                s.t9.starts_with(normalized)
            })
            .take(8)
        {
            push_query(s.syl.to_string(), normalized.len(), 1);
        }
    }

    if queries.is_empty() {
        return (Vec::new(), None);
    }

    struct ScoredCand {
        surface: String,
        analysis: String,
        consumed: usize,
        is_full: bool,
        seg_count: usize,
        word_count: usize,
        weight: Option<i32>,
        path_idx: usize,
        rank_in_batch: usize,
    }

    let top_is_single_syl = queries.first().map(|(_, _, sc)| *sc == 1).unwrap_or(false);
    let mut scored: Vec<ScoredCand> = Vec::with_capacity(128);

    for (path_idx, (q, target_digits, seg_count)) in queries.iter().enumerate() {
        let per_query = if queries.len() == 1 {
            72
        } else if path_idx < 3 {
            32
        } else if path_idx < 8 {
            14
        } else {
            6
        };
        let Some(cands) = macos_ime::analyze_pinyin(q, per_query) else {
            continue;
        };
        let q_alpha_len = q.chars().filter(|c| c.is_ascii_alphabetic()).count();
        for (rank_in_batch, c) in cands.into_iter().enumerate() {
            let anal_alpha = c
                .analysis
                .chars()
                .filter(|ch| ch.is_ascii_alphabetic())
                .count();
            let is_full = anal_alpha == 0 || anal_alpha >= q_alpha_len;
            let consumed_digits = if is_full {
                *target_digits
            } else {
                anal_alpha.min(*target_digits)
            };
            let consumed = raw_offset(consumed_digits);
            let analysis = if c.analysis.is_empty() {
                q.clone()
            } else {
                c.analysis
            };
            scored.push(ScoredCand {
                surface: c.surface,
                analysis,
                consumed,
                is_full,
                seg_count: *seg_count,
                word_count: c.word_count,
                weight: c.weight,
                path_idx,
                rank_in_batch,
            });
        }
    }

    // Rank globally using Apple Mecabra's real language-model weight and word count so
    // high-frequency Chinese words (e.g. 如果 > 去过, 高频词 > 好频次, 时候 > 是够, 优化 > 又挂)
    // always surface first even across colliding T9 pinyin paths.
    let rank_key = |c: &ScoredCand| -> (u8, usize, i32, usize, usize, usize) {
        if c.is_full {
            if top_is_single_syl {
                if c.seg_count == 1 {
                    // Single-syllable match first (点/店/电, 你/米), ordered by Apple LM weight.
                    (
                        0,
                        0,
                        c.weight.unwrap_or(i32::MAX),
                        c.path_idx,
                        c.rank_in_batch,
                        0,
                    )
                } else if c.word_count == 1 && c.weight.is_some() {
                    (
                        1,
                        0,
                        c.weight.unwrap_or(i32::MAX),
                        c.path_idx,
                        c.rank_in_batch,
                        0,
                    )
                } else {
                    (
                        2,
                        c.word_count,
                        c.weight.unwrap_or(i32::MAX),
                        c.path_idx,
                        c.rank_in_batch,
                        0,
                    )
                }
            } else if c.word_count == 1 && c.weight.is_some() {
                // Real single lexicon word covering the full T9 buffer: pure Apple LM weight wins!
                (
                    0,
                    0,
                    c.weight.unwrap_or(i32::MAX),
                    c.path_idx,
                    c.rank_in_batch,
                    0,
                )
            } else {
                // Stitched multi-word phrase covering full buffer: fewer words first (e.g. 你好修复 wc=2 > 你好修读 wc=3).
                (
                    1,
                    c.word_count,
                    c.weight.unwrap_or(i32::MAX),
                    c.path_idx,
                    c.rank_in_batch,
                    0,
                )
            }
        } else {
            // Partial-coverage prefixes: longest consumed prefix first, then Apple LM weight.
            (
                3,
                usize::MAX - c.consumed,
                c.weight.unwrap_or(i32::MAX),
                c.path_idx,
                c.rank_in_batch,
                0,
            )
        }
    };

    scored.sort_by_key(rank_key);

    let mut out: Vec<(String, usize)> = Vec::with_capacity(72);
    let mut top_preview: Option<String> = None;
    for c in scored {
        if !out.iter().any(|(w, _)| w == &c.surface) {
            if top_preview.is_none() {
                let mut preview = c.analysis.trim_matches('\'').to_string();
                if covered < normalized.len() && c.consumed < raw_offset(normalized.len()) {
                    preview.push('\'');
                    preview.push_str(&normalized[covered..]);
                }
                if !preview.is_empty() {
                    top_preview = Some(preview);
                }
            }
            out.push((c.surface, c.consumed));
            if out.len() >= 72 {
                break;
            }
        }
    }

    (out, top_preview)
}

fn lookup_t9_candidates_offline(
    normalized: &str,
    boundary_before: &[bool],
    syllable_filter: Option<&str>,
    raw_offset: &impl Fn(usize) -> usize,
) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    let mut push_unique = |word: String, consumed: usize| -> bool {
        if !out.iter().any(|(w, _)| w == &word) {
            out.push((word, consumed));
        }
        out.len() >= 48
    };

    let idx = ime_index();
    let matches_filter = |py: &str| -> bool {
        match syllable_filter {
            Some(syl) => py.starts_with(syl),
            None => true,
        }
    };

    // 1. Exact full-buffer phrase matches (highest priority)
    for p in &idx.phrases {
        if !matches_filter(p.py) {
            continue;
        }
        if p.t9 == normalized && !crosses_boundary(boundary_before, 0, normalized.len()) {
            let consumed = raw_offset(normalized.len());
            for &word in &p.words {
                if push_unique(word.to_string(), consumed) {
                    return out;
                }
            }
        }
    }

    let has_exact_syllable = !crosses_boundary(boundary_before, 0, normalized.len())
        && idx.syllables.iter().any(|s| {
            if let Some(filter) = syllable_filter
                && s.syl != filter
            {
                return false;
            }
            s.t9 == normalized
        });

    // 2. When input is an exact single syllable (e.g. `5426` -> jian/jiao/lian),
    // rank exact single-syllable characters BEFORE multi-syllable composition so
    // nonsense 2-char splits (like ji+an) never hijack single syllables.
    if has_exact_syllable {
        for s in &idx.syllables {
            if let Some(filter) = syllable_filter
                && s.syl != filter
            {
                continue;
            }
            if s.t9 == normalized {
                let consumed = raw_offset(normalized.len());
                for (i, ch) in s.chars.char_indices() {
                    if push_unique(s.chars[i..i + ch.len_utf8()].to_string(), consumed) {
                        return out;
                    }
                }
            }
        }
    }

    // 3. Continuous multi-word sentence composition (连打, e.g. 64944326 -> "你知道")
    let (covered, hyps) = compose_sentences(normalized, boundary_before, true, syllable_filter);
    if covered > 0 {
        let consumed = raw_offset(covered);
        for hyp in hyps {
            if hyp.text.chars().count() >= 2 && push_unique(hyp.text, consumed) {
                return out;
            }
        }
    }

    // 4. Exact full-buffer syllable matches (if not already emitted above)
    if !has_exact_syllable {
        for s in &idx.syllables {
            if let Some(filter) = syllable_filter
                && s.syl != filter
            {
                continue;
            }
            if s.t9 == normalized && !crosses_boundary(boundary_before, 0, normalized.len()) {
                let consumed = raw_offset(normalized.len());
                for (i, ch) in s.chars.char_indices() {
                    if push_unique(s.chars[i..i + ch.len_utf8()].to_string(), consumed) {
                        return out;
                    }
                }
            }
        }
    }

    // 5. Longest-prefix phrase matches (for picking just the first word of a longer sentence)
    let mut prefix_phrases: Vec<(usize, &PhraseEntry)> = Vec::new();
    for p in &idx.phrases {
        if !matches_filter(p.py) {
            continue;
        }
        if p.t9.len() >= 2
            && p.t9.len() < normalized.len()
            && normalized.starts_with(&p.t9)
            && !crosses_boundary(boundary_before, 0, p.t9.len())
        {
            prefix_phrases.push((p.t9.len(), p));
        }
    }
    prefix_phrases.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (len, p) in prefix_phrases.into_iter().take(6) {
        let consumed = raw_offset(len);
        for &word in &p.words {
            if push_unique(word.to_string(), consumed) {
                return out;
            }
        }
    }

    // 6. Frequency-ranked leading syllable characters (so `64` -> 你, 拟, 密, 米...)
    let mut prefix_syllables: Vec<(i32, usize, &SyllableEntry)> = Vec::new();
    for s in &idx.syllables {
        if let Some(filter) = syllable_filter
            && s.syl != filter
        {
            continue;
        }
        if !s.t9.is_empty()
            && s.t9.len() < normalized.len()
            && normalized.starts_with(&s.t9)
            && !crosses_boundary(boundary_before, 0, s.t9.len())
        {
            prefix_syllables.push((s.freq_score, s.t9.len(), s));
        }
    }
    prefix_syllables.sort_by_key(|a| (std::cmp::Reverse(a.0), std::cmp::Reverse(a.1)));
    for (_, len, s) in prefix_syllables.into_iter().take(6) {
        let consumed = raw_offset(len);
        for (i, ch) in s.chars.char_indices().take(6) {
            if push_unique(s.chars[i..i + ch.len_utf8()].to_string(), consumed) {
                return out;
            }
        }
    }

    // 7. Prefix-completion phrase matches (user is mid-word)
    if normalized.len() >= 2 {
        for p in &idx.phrases {
            if !matches_filter(p.py) {
                continue;
            }
            if p.t9.len() > normalized.len() && p.t9.starts_with(normalized) {
                let consumed = raw_offset(normalized.len());
                for &word in &p.words {
                    if push_unique(word.to_string(), consumed) {
                        return out;
                    }
                }
            }
        }
    }

    // 8. Prefix-completion syllable matches
    for s in &idx.syllables {
        if let Some(filter) = syllable_filter
            && s.syl != filter
        {
            continue;
        }
        if s.t9.len() > normalized.len() && s.t9.starts_with(normalized) {
            let consumed = raw_offset(normalized.len());
            for (i, ch) in s.chars.char_indices().take(4) {
                if push_unique(s.chars[i..i + ch.len_utf8()].to_string(), consumed) {
                    return out;
                }
            }
        }
    }

    out
}

/// Looks up Chinese Pinyin candidates for `raw_pinyin` (26-key).
/// Uses macOS native `libmecabra.dylib` when available (full Apple lexicon, sentence conversion,
/// and Jianpin), falling back to the offline engine otherwise.
pub fn lookup_pinyin_candidates(raw_pinyin: &str) -> Vec<(String, usize)> {
    let (normalized, boundary_before, raw_end_after) =
        extract_clean_and_boundaries(raw_pinyin, false);
    if normalized.is_empty() {
        return Vec::new();
    }

    let raw_offset = |count: usize| -> usize {
        if count == 0 {
            0
        } else {
            raw_end_after
                .get(count - 1)
                .copied()
                .unwrap_or(raw_pinyin.len())
        }
    };

    if let Some(mac_cands) = macos_ime::analyze_pinyin(raw_pinyin, 72)
        && !mac_cands.is_empty()
    {
        let mut out: Vec<(String, usize)> = Vec::with_capacity(mac_cands.len());
        for c in mac_cands {
            let anal_alpha = c
                .analysis
                .chars()
                .filter(|ch| ch.is_ascii_alphabetic())
                .count();
            let consumed = if anal_alpha == 0 || anal_alpha >= normalized.len() {
                raw_offset(normalized.len())
            } else {
                raw_offset(anal_alpha)
            };
            if !out.iter().any(|(w, _)| w == &c.surface) {
                out.push((c.surface, consumed));
            }
        }
        if !out.is_empty() {
            return out;
        }
    }

    lookup_pinyin_candidates_offline(&normalized, &boundary_before, &raw_offset)
}

fn lookup_pinyin_candidates_offline(
    normalized: &str,
    boundary_before: &[bool],
    raw_offset: &impl Fn(usize) -> usize,
) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    let mut push_unique = |word: String, consumed: usize| -> bool {
        if !out.iter().any(|(w, _)| w == &word) {
            out.push((word, consumed));
        }
        out.len() >= 48
    };

    let idx = ime_index();

    // 1. Exact full-buffer phrase matches
    for p in &idx.phrases {
        if p.py == normalized && !crosses_boundary(boundary_before, 0, normalized.len()) {
            let consumed = raw_offset(normalized.len());
            for &word in &p.words {
                if push_unique(word.to_string(), consumed) {
                    return out;
                }
            }
        }
    }

    let has_exact_syllable = !crosses_boundary(boundary_before, 0, normalized.len())
        && idx.syllables.iter().any(|s| s.syl == normalized);

    // 2. Exact full-buffer single-syllable matches BEFORE composition so e.g. `kuai` -> 快
    // instead of `ku+ai` -> 库爱!
    if has_exact_syllable {
        for s in &idx.syllables {
            if s.syl == normalized {
                let consumed = raw_offset(normalized.len());
                for (i, ch) in s.chars.char_indices() {
                    if push_unique(s.chars[i..i + ch.len_utf8()].to_string(), consumed) {
                        return out;
                    }
                }
            }
        }
    }

    // 3. Continuous multi-word sentence composition (连打)
    let (covered, hyps) = compose_sentences(normalized, boundary_before, false, None);
    if covered > 0 {
        let consumed = raw_offset(covered);
        for hyp in hyps {
            if hyp.text.chars().count() >= 2 && push_unique(hyp.text, consumed) {
                return out;
            }
        }
    }

    // 4. Prefix matches on phrases (e.g. "nih" -> "你好")
    if normalized.len() >= 2 {
        for p in &idx.phrases {
            if p.py.starts_with(normalized) && p.py != normalized {
                let consumed = raw_offset(normalized.len());
                for &word in &p.words {
                    if push_unique(word.to_string(), consumed) {
                        return out;
                    }
                }
            }
        }
    }

    // 5. Longest leading phrase/syllable match
    let max_prefix = normalized.len().saturating_sub(1);
    for len in (1..=max_prefix).rev() {
        if crosses_boundary(boundary_before, 0, len) {
            continue;
        }
        let prefix = &normalized[..len];
        let mut found = false;
        let consumed = raw_offset(len);
        for p in &idx.phrases {
            if p.py == prefix {
                found = true;
                for &word in &p.words {
                    if push_unique(word.to_string(), consumed) {
                        return out;
                    }
                }
            }
        }
        for s in &idx.syllables {
            if s.syl == prefix {
                found = true;
                for (i, ch) in s.chars.char_indices().take(10) {
                    if push_unique(s.chars[i..i + ch.len_utf8()].to_string(), consumed) {
                        return out;
                    }
                }
            }
        }
        if found {
            break;
        }
    }

    // 6. Prefix matches on single syllables
    for s in &idx.syllables {
        if s.syl.starts_with(normalized) && s.syl != normalized {
            let consumed = raw_offset(normalized.len());
            for (i, ch) in s.chars.char_indices().take(4) {
                if push_unique(s.chars[i..i + ch.len_utf8()].to_string(), consumed) {
                    return out;
                }
            }
        }
    }

    out
}

/// High-frequency multi-syllable Chinese words & software-engineering phrases.
const PINYIN_PHRASES: &[(&str, &str)] = &[
    ("nihao", "你好"),
    ("xiexie", "谢谢"),
    ("zhidao", "知道"),
    ("buzhidao", "不知道"),
    ("keyi", "可以"),
    ("keyima", "可以吗"),
    ("bukeyi", "不可以"),
    ("buxing", "不行"),
    ("nengbuneng", "能不能"),
    ("xuyao", "需要"),
    ("buxuyao", "不需要"),
    ("jixu", "继续"),
    ("bangwo", "帮我"),
    ("qingbangwo", "请帮我"),
    ("yixia", "一下"),
    ("zhege", "这个"),
    ("nage", "那个"),
    ("yige", "一个"),
    ("shenme", "什么"),
    ("zenme", "怎么"),
    ("zenmeyang", "怎么样"),
    ("weishenme", "为什么"),
    ("zheyang", "这样"),
    ("xianzai", "现在"),
    ("ranhou", "然后"),
    ("ruguo", "如果"),
    ("danshi", "但是"),
    ("yinwei", "因为"),
    ("suoyi", "所以"),
    ("meiyou", "没有"),
    ("yijing", "已经"),
    ("haishi", "还是"),
    ("huozhe", "或者"),
    ("yinggai", "应该"),
    ("women", "我们"),
    ("nimen", "你们"),
    ("tamen", "他们"),
    ("ziji", "自己"),
    ("dajia", "大家"),
    ("jintian", "今天"),
    ("mingtian", "明天"),
    ("gangcai", "刚才"),
    ("mashang", "马上"),
    ("yiqi", "一起"),
    ("zhijie", "直接"),
    ("chongxin", "重新"),
    ("zheli", "这里"),
    ("nali", "那里"),
    ("bucuo", "不错"),
    ("henhao", "很好"),
    ("buhao", "不好"),
    ("budui", "不对"),
    ("buduijin", "不对劲"),
    ("hennan", "很难"),
    ("fangbian", "方便"),
    ("jiandan", "简单"),
    ("xiangxi", "详细"),
    ("lianqilai", "连起来"),
    ("dazi", "打字"),
    ("shurufa", "输入法"),
    ("jianpan", "键盘"),
    ("jiujian", "九键"),
    ("tanchuang", "弹窗"),
    ("duihuakuang", "对话框"),
    ("xuanxiang", "选项"),
    ("xuanze", "选择"),
    ("moxing", "模型"),
    ("shouji", "手机"),
    ("diannao", "电脑"),
    ("jiemian", "界面"),
    ("anniu", "按钮"),
    ("buju", "布局"),
    ("wenzi", "文字"),
    ("daxiao", "大小"),
    ("fangxiang", "方向"),
    ("xuanzhuan", "旋转"),
    ("xiaoguo", "效果"),
    ("tiyan", "体验"),
    ("fangan", "方案"),
    ("yuanyin", "原因"),
    ("shuoming", "说明"),
    ("duihua", "对话"),
    ("huihua", "会话"),
    ("queren", "确认"),
    ("quxiao", "取消"),
    ("wancheng", "完成"),
    ("kaishi", "开始"),
    ("jieshu", "结束"),
    ("dakai", "打开"),
    ("guanbi", "关闭"),
    ("huozhe", "或者"),
    ("zhijie", "直接"),
    ("mashang", "马上"),
    ("xiufu", "修复"),
    ("ceshi", "测试"),
    ("daima", "代码"),
    ("tijiao", "提交"),
    ("yunxing", "运行"),
    ("bianyi", "编译"),
    ("baocuo", "报错"),
    ("cuowu", "错误"),
    ("wenti", "问题"),
    ("jiancha", "检查"),
    ("youhua", "优化"),
    ("chonggou", "重构"),
    ("shanchu", "删除"),
    ("xinjian", "新建"),
    ("xiugai", "修改"),
    ("chakan", "查看"),
    ("fangan", "方案"),
    ("shouji", "手机"),
    ("jiemian", "界面"),
    ("xuanzhuan", "旋转"),
    ("shurufa", "输入法"),
    ("jianpan", "键盘"),
    ("zhongduan", "终端"),
    ("xiangmu", "项目"),
    ("huihua", "会话"),
    ("fenzhi", "分支"),
    ("hebing", "合并"),
    ("bushu", "部署"),
    ("rizhi", "日志"),
    ("peizhi", "配置"),
    ("wendang", "文档"),
    ("jiekou", "接口"),
    ("shuju", "数据"),
    ("zujian", "组件"),
    ("yangshi", "样式"),
    ("buju", "布局"),
    ("gongneng", "功能"),
    ("xuqiu", "需求"),
    ("queren", "确认"),
    ("quxiao", "取消"),
    ("wancheng", "完成"),
    ("kaishi", "开始"),
    ("tingzhi", "停止"),
    ("chongshi", "重试"),
    ("chongqi", "重启"),
    ("baocun", "保存"),
    ("fuzhi", "复制"),
    ("zhantie", "粘贴"),
    ("sousuo", "搜索"),
    ("tihuan", "替换"),
    ("gengxin", "更新"),
    ("shengji", "升级"),
    ("anzhuang", "安装"),
    ("xiazai", "下载"),
    ("shangchuan", "上传"),
    ("dakai", "打开"),
    ("guanbi", "关闭"),
    ("qiehuan", "切换"),
    ("fanhui", "返回"),
    ("xiayibu", "下一步"),
    ("shangyibu", "上一步"),
    ("jieshi", "解释"),
    ("yuanyin", "原因"),
    ("yanzheng", "验证"),
    ("shibai", "失败"),
    ("chenggong", "成功"),
    ("zhengchang", "正常"),
    ("yichang", "异常"),
    ("quanping", "全屏"),
    ("shuping", "竖屏"),
    ("hengping", "横屏"),
    ("fangxiang", "方向"),
    ("daxiao", "大小"),
    ("ziti", "字体"),
    ("anniu", "按钮"),
    ("tanchuang", "弹窗"),
    ("xuanxiang", "选项"),
    ("caidan", "菜单"),
    ("shuru", "输入"),
    ("shuchu", "输出"),
    ("wenjian", "文件"),
    ("mulu", "目录"),
    ("lujing", "路径"),
    ("mingling", "命令"),
    ("jiaoben", "脚本"),
    ("fuwu", "服务"),
    ("wangluo", "网络"),
    ("lianjie", "连接"),
    ("yuancheng", "远程"),
    ("kongzhi", "控制"),
    ("caozuo", "操作"),
    ("xiguan", "习惯"),
    ("tiyan", "体验"),
    ("xiaoguo", "效果"),
    ("moshi", "模式"),
    ("zhuomian", "桌面"),
    ("moren", "默认"),
    ("zidingyi", "自定义"),
    ("zidong", "自动"),
    ("shoudong", "手动"),
    ("baogao", "报告"),
    ("fenxi", "分析"),
    ("diaoyan", "调研"),
    ("sheji", "设计"),
    ("shixian", "实现"),
    ("kaifa", "开发"),
    ("tiaoshi", "调试"),
    ("fabu", "发布"),
    ("banben", "版本"),
    ("cangku", "仓库"),
    ("tuisong", "推送"),
    ("laqu", "拉取"),
    ("chongtu", "冲突"),
    ("huigun", "回滚"),
    ("jilu", "记录"),
    ("lishi", "历史"),
    ("zhuangtai", "状态"),
    ("jindu", "进度"),
    ("renwu", "任务"),
    ("jihua", "计划"),
    ("buzhou", "步骤"),
    ("liebiao", "列表"),
    ("xiangqing", "详情"),
    ("shezhi", "设置"),
    ("bangzhu", "帮助"),
    ("guanyu", "关于"),
    ("wode", "我的"),
    ("nide", "你的"),
    ("women", "我们"),
    ("nimen", "你们"),
    ("tamen", "他们"),
    ("suoyou", "所有"),
    ("quanbu", "全部"),
    ("bufen", "部分"),
    ("qita", "其他"),
    ("tongshi", "同时"),
    ("bingqie", "并且"),
    ("bushi", "不是"),
    ("jiushi", "就是"),
    ("kending", "肯定"),
    ("keneng", "可能"),
    ("yinggai", "应该"),
    ("bixu", "必须"),
    ("xiwang", "希望"),
    ("juede", "觉得"),
    ("renwei", "认为"),
    ("zhidao", "知道"),
    ("mingbai", "明白"),
    ("lijie", "理解"),
    ("qingchu", "清楚"),
    ("haode", "好的"),
    ("meiwenti", "没问题"),
    ("buyong", "不用"),
    ("taida", "太大"),
    ("taixiao", "太小"),
    ("heshi", "合适"),
    ("fangbian", "方便"),
    ("buhao", "不好"),
    ("henhao", "很好"),
    ("feichang", "非常"),
    ("tebie", "特别"),
    ("zhengti", "整体"),
    ("dandu", "单独"),
    ("chongxin", "重新"),
    ("zhichi", "支持"),
    ("shipei", "适配"),
    ("pipei", "匹配"),
    ("zidai", "自带"),
    ("neizhi", "内置"),
];

/// Core Mandarin Pinyin syllable-to-character table covering all common syllables.
const PINYIN_SYLLABLES: &[(&str, &str)] = &[
    ("a", "啊阿呵吖"),
    ("ai", "爱哎哀挨矮艾"),
    ("an", "安按案暗岸氨"),
    ("ang", "昂"),
    ("ao", "奥熬傲凹"),
    ("ba", "把吧八爸拔巴罢霸"),
    ("bai", "白百摆败拜"),
    ("ban", "版办半班板搬伴般"),
    ("bang", "帮棒绑旁"),
    ("bao", "包报保宝暴薄饱抱爆"),
    ("bei", "被北备倍背杯悲贝"),
    ("ben", "本奔苯"),
    ("beng", "崩蹦"),
    ("bi", "比必笔闭避币壁毕"),
    ("bian", "变边编便遍辩辨"),
    ("biao", "表标"),
    ("bie", "别憋"),
    ("bin", "宾滨"),
    ("bing", "并病冰兵饼"),
    ("bo", "波播博拨伯薄玻"),
    ("bu", "不部步补布捕怖"),
    ("ca", "擦"),
    ("cai", "才采彩菜猜裁财"),
    ("can", "参残餐惨"),
    ("cang", "仓藏舱"),
    ("cao", "操草槽"),
    ("ce", "测策侧册厕"),
    ("ceng", "层曾"),
    ("cha", "查差插茶察叉"),
    ("chai", "拆柴"),
    ("chan", "产单缠"),
    ("chang", "长常场厂唱尝畅"),
    ("chao", "超朝抄潮吵炒"),
    ("che", "车撤彻扯"),
    ("chen", "沉陈称趁晨尘"),
    ("cheng", "成程称城承诚乘撑"),
    ("chi", "吃持迟池尺齿"),
    ("chong", "重充冲虫崇"),
    ("chou", "抽愁丑臭筹"),
    ("chu", "出初处除触储础"),
    ("chuan", "传穿船串川"),
    ("chuang", "窗创床闯"),
    ("chui", "吹垂锤"),
    ("chun", "春纯唇"),
    ("chuo", "戳"),
    ("ci", "次此词辞磁刺慈"),
    ("cong", "从聪匆"),
    ("cou", "凑"),
    ("cu", "粗促醋"),
    ("cuan", "窜"),
    ("cui", "催脆翠"),
    ("cun", "存村寸"),
    ("cuo", "错措搓"),
    ("da", "大打达答搭"),
    ("dai", "代带待袋戴呆贷"),
    ("dan", "但单弹担淡蛋胆诞"),
    ("dang", "当挡党档荡"),
    ("dao", "到道导倒刀岛盗"),
    ("de", "的地得德"),
    ("deng", "等登灯"),
    ("di", "的地第低底抵递帝滴"),
    ("dian", "点电店典垫"),
    ("diao", "调掉吊雕钓"),
    ("die", "跌叠碟"),
    ("ding", "定顶订钉"),
    ("diu", "丢"),
    ("dong", "动东懂冬洞冻"),
    ("dou", "都斗豆抖"),
    ("du", "度读独都毒堵肚"),
    ("duan", "段断端短"),
    ("dui", "对队堆兑"),
    ("dun", "顿盾吨蹲"),
    ("duo", "多夺躲朵"),
    ("e", "额俄恶饿哦"),
    ("en", "嗯恩"),
    ("er", "而二儿尔耳"),
    ("fa", "发法罚乏阀"),
    ("fan", "反返翻范犯繁饭"),
    ("fang", "方放防房访仿"),
    ("fei", "非费飞废肥肺"),
    ("fen", "分份粉纷奋愤"),
    ("feng", "风封峰丰疯逢"),
    ("fo", "佛"),
    ("fou", "否"),
    ("fu", "复服副付负附符福父夫扶"),
    ("ga", "嘎"),
    ("gai", "改该概盖"),
    ("gan", "感干敢赶甘肝"),
    ("gang", "刚钢港纲岗"),
    ("gao", "高告搞稿糕"),
    ("ge", "个各格歌割哥隔"),
    ("gei", "给"),
    ("gen", "跟根"),
    ("geng", "更耕"),
    ("gong", "工共公功攻供宫"),
    ("gou", "构够购沟狗钩"),
    ("gu", "固古故估股谷鼓顾"),
    ("gua", "挂刮瓜寡"),
    ("guai", "怪乖拐"),
    ("guan", "关管观官惯馆"),
    ("guang", "光广逛"),
    ("gui", "规贵归轨柜鬼"),
    ("gun", "滚棍"),
    ("guo", "过国果锅郭"),
    ("ha", "哈"),
    ("hai", "还海害孩"),
    ("han", "含汉寒喊汗"),
    ("hang", "行航"),
    ("hao", "好号毫耗豪"),
    ("he", "和合何核河喝盒贺"),
    ("hei", "黑嘿"),
    ("hen", "很狠恨痕"),
    ("heng", "横恒衡"),
    ("hong", "红宏洪轰"),
    ("hou", "后候厚猴喉"),
    ("hu", "护互呼户乎忽湖虎"),
    ("hua", "化花画话划滑华"),
    ("huai", "坏怀"),
    ("huan", "换还环缓欢患"),
    ("huang", "黄慌皇晃荒"),
    ("hui", "会回恢汇灰挥毁"),
    ("hun", "混婚魂"),
    ("huo", "或活火获货伙"),
    ("ji", "机及级集记计基极即既技继几己寄击"),
    ("jia", "加家价假架夹甲"),
    ("jian", "建见件间简检减键兼尖渐"),
    ("jiang", "将讲降奖江"),
    ("jiao", "交教角较叫脚胶焦"),
    ("jie", "接解结节界借街介阶截"),
    ("jin", "进今金近仅紧尽禁"),
    ("jing", "经精境静景镜警竞"),
    ("jiong", "窘"),
    ("jiu", "就旧久九救究纠"),
    ("ju", "局具据句举距聚居拒"),
    ("juan", "卷捐"),
    ("jue", "决觉绝掘"),
    ("jun", "均军君"),
    ("ka", "卡咖"),
    ("kai", "开凯"),
    ("kan", "看刊砍堪"),
    ("kang", "抗康"),
    ("kao", "考靠烤"),
    ("ke", "可科客刻课克颗壳"),
    ("ken", "肯恳"),
    ("keng", "坑"),
    ("kong", "空控恐孔"),
    ("kou", "口扣"),
    ("ku", "库苦哭酷裤"),
    ("kua", "跨夸"),
    ("kuai", "快块"),
    ("kuan", "宽款"),
    ("kuang", "框况矿狂"),
    ("kui", "亏愧"),
    ("kun", "困昆"),
    ("kuo", "扩括"),
    ("la", "拉啦辣"),
    ("lai", "来赖"),
    ("lan", "蓝栏览懒烂"),
    ("lang", "浪朗狼"),
    ("lao", "老劳牢"),
    ("le", "了乐"),
    ("lei", "类累雷泪"),
    ("leng", "冷愣"),
    ("li", "理力里立利例历离丽"),
    ("lia", "俩"),
    ("lian", "连联练脸链"),
    ("liang", "量两亮良凉粮"),
    ("liao", "了料聊疗"),
    ("lie", "列烈裂猎"),
    ("lin", "临林邻淋"),
    ("ling", "令另领零灵龄"),
    ("liu", "流留六刘"),
    ("long", "龙隆笼"),
    ("lou", "楼漏露"),
    ("lu", "路录陆露炉"),
    ("lv", "率绿滤旅履"),
    ("luan", "乱"),
    ("lue", "略"),
    ("lun", "论轮"),
    ("luo", "落逻罗络"),
    ("ma", "吗嘛码妈马麻"),
    ("mai", "买麦卖脉迈"),
    ("man", "满慢漫"),
    ("mang", "忙盲茫"),
    ("mao", "毛冒贸猫帽"),
    ("me", "么"),
    ("mei", "没每美媒妹"),
    ("men", "们门闷"),
    ("meng", "梦猛蒙盟"),
    ("mi", "密米迷秘"),
    ("mian", "面免棉眠"),
    ("miao", "描秒妙苗"),
    ("mie", "灭"),
    ("min", "民敏"),
    ("ming", "明名命鸣"),
    ("miu", "谬"),
    ("mo", "模默末磨抹莫"),
    ("mou", "某谋"),
    ("mu", "目木母幕"),
    ("na", "那拿哪纳"),
    ("nai", "耐奶乃"),
    ("nan", "难南男"),
    ("nang", "囊"),
    ("nao", "脑闹"),
    ("ne", "呢"),
    ("nei", "内"),
    ("nen", "嫩"),
    ("neng", "能"),
    ("ni", "你拟逆泥"),
    ("nian", "年念粘"),
    ("niang", "娘"),
    ("niao", "鸟"),
    ("nie", "捏"),
    ("nin", "您"),
    ("ning", "宁凝"),
    ("niu", "牛扭"),
    ("nong", "弄农浓"),
    ("nu", "努怒"),
    ("nv", "女"),
    ("nuan", "暖"),
    ("nuo", "诺挪"),
    ("o", "哦噢"),
    ("ou", "偶欧"),
    ("pa", "怕爬趴"),
    ("pai", "排派拍牌"),
    ("pan", "判盘盼攀"),
    ("pang", "旁胖"),
    ("pao", "跑抛泡炮"),
    ("pei", "配培陪赔"),
    ("pen", "喷盆"),
    ("peng", "碰朋膨"),
    ("pi", "批匹皮疲"),
    ("pian", "片偏篇骗"),
    ("piao", "票漂"),
    ("pie", "撇"),
    ("pin", "品拼频贫"),
    ("ping", "平屏评凭瓶"),
    ("po", "破迫坡"),
    ("pou", "剖"),
    ("pu", "普铺扑谱"),
    ("qi", "其起期器气七启奇企弃齐"),
    ("qia", "恰卡"),
    ("qian", "前千签浅欠迁钱"),
    ("qiang", "强抢墙枪"),
    ("qiao", "桥巧敲悄"),
    ("qie", "切且"),
    ("qin", "亲勤侵"),
    ("qing", "请清轻情青庆"),
    ("qiong", "穷"),
    ("qiu", "求球秋"),
    ("qu", "去取区曲趋趣"),
    ("quan", "全权圈劝"),
    ("que", "确缺却"),
    ("qun", "群"),
    ("ran", "然染燃"),
    ("rang", "让"),
    ("rao", "绕扰"),
    ("re", "热惹"),
    ("ren", "人任认忍"),
    ("reng", "仍扔"),
    ("ri", "日"),
    ("rong", "容融荣"),
    ("rou", "肉柔"),
    ("ru", "如入乳"),
    ("ruan", "软"),
    ("rui", "锐瑞"),
    ("run", "润"),
    ("ruo", "若弱"),
    ("sa", "撒洒"),
    ("sai", "赛塞"),
    ("san", "三散"),
    ("sang", "丧"),
    ("sao", "扫骚"),
    ("se", "色涩"),
    ("sen", "森"),
    ("sha", "杀沙傻"),
    ("shai", "筛晒"),
    ("shan", "删闪山善"),
    ("shang", "上商伤尚"),
    ("shao", "少烧稍哨"),
    ("she", "设社涉射舍"),
    ("shen", "什深申身神审"),
    ("sheng", "生升声胜省剩"),
    ("shi", "是时使实事十市式示试视师始"),
    ("shou", "手收受首售守"),
    ("shu", "数输书属树熟术"),
    ("shua", "刷耍"),
    ("shuai", "帅摔"),
    ("shuan", "栓"),
    ("shuang", "双爽"),
    ("shui", "水谁睡税"),
    ("shun", "顺瞬"),
    ("shuo", "说硕"),
    ("si", "思四司死私似丝"),
    ("song", "送松"),
    ("sou", "搜"),
    ("su", "速素诉宿苏"),
    ("suan", "算酸"),
    ("sui", "随虽岁碎"),
    ("sun", "损孙"),
    ("suo", "所缩锁索"),
    ("ta", "他她它塔踏"),
    ("tai", "太台态抬"),
    ("tan", "谈探弹碳"),
    ("tang", "躺堂糖汤"),
    ("tao", "套讨逃"),
    ("te", "特"),
    ("teng", "腾疼"),
    ("ti", "提体题替梯"),
    ("tian", "天添田甜填"),
    ("tiao", "条调跳挑"),
    ("tie", "贴铁"),
    ("ting", "停听厅挺"),
    ("tong", "同通统痛"),
    ("tou", "头投透偷"),
    ("tu", "图突土涂吐"),
    ("tuan", "团"),
    ("tui", "推退"),
    ("tun", "吞"),
    ("tuo", "托拖脱"),
    ("wa", "挖哇瓦"),
    ("wai", "外歪"),
    ("wan", "完万晚玩弯"),
    ("wang", "网往望忘王"),
    ("wei", "为位未维微围委尾味"),
    ("wen", "文问稳温闻"),
    ("weng", "翁"),
    ("wo", "我握卧"),
    ("wu", "无五物误务屋午舞"),
    ("xi", "系西息细习喜洗吸稀"),
    ("xia", "下夏吓狭"),
    ("xian", "现先线限显险鲜"),
    ("xiang", "想向项相象像详响"),
    ("xiao", "小效消校笑销"),
    ("xie", "写些协谢斜卸"),
    ("xin", "新心信薪"),
    ("xing", "行性型兴形星醒"),
    ("xiong", "兄胸雄"),
    ("xiu", "修休秀"),
    ("xu", "需续序许虚"),
    ("xuan", "选旋宣悬"),
    ("xue", "学雪血"),
    ("xun", "寻训讯迅循"),
    ("ya", "压呀亚押"),
    ("yan", "验研严言延演眼沿"),
    ("yang", "样阳养扬"),
    ("yao", "要药摇咬"),
    ("ye", "也业页夜"),
    ("yi", "一以已意移易义异议依宜益"),
    ("yin", "因引印音隐银"),
    ("ying", "应影硬营迎赢"),
    ("yo", "哟"),
    ("yong", "用永拥勇"),
    ("you", "有又由优右游油友"),
    ("yu", "与于语预余遇域育鱼"),
    ("yuan", "原元远院源员圆"),
    ("yue", "月越约阅"),
    ("yun", "运云允"),
    ("za", "杂砸"),
    ("zai", "在再载灾"),
    ("zan", "暂赞咱"),
    ("zang", "脏葬"),
    ("zao", "早造遭"),
    ("ze", "则责择"),
    ("zei", "贼"),
    ("zen", "怎"),
    ("zeng", "增曾"),
    ("zha", "扎炸"),
    ("zhai", "窄摘债"),
    ("zhan", "展站占战粘"),
    ("zhang", "长张章涨掌"),
    ("zhao", "找照招着"),
    ("zhe", "这着者折遮"),
    ("zhen", "真针阵镇诊"),
    ("zheng", "正整证争政症"),
    ("zhi", "只之知直制指值支止质至执"),
    ("zhong", "中重种终钟"),
    ("zhou", "周轴洲"),
    ("zhu", "主注住助驻逐"),
    ("zhua", "抓"),
    ("zhuai", "拽"),
    ("zhuan", "转专赚"),
    ("zhuang", "装状撞"),
    ("zhui", "追"),
    ("zhun", "准"),
    ("zhuo", "桌捉"),
    ("zi", "自字资子紫"),
    ("zong", "总纵宗"),
    ("zou", "走"),
    ("zu", "组足阻祖"),
    ("zuan", "钻"),
    ("zui", "最嘴罪"),
    ("zun", "尊遵"),
    ("zuo", "做作左坐座"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinyin_lookup_matches_phrases_syllables_and_continuous_sentences() {
        let nihao = lookup_pinyin_candidates("nihao");
        assert_eq!(nihao.first().map(|(w, len)| (w.as_str(), *len)), Some(("你好", 5)));

        let xiufu = lookup_pinyin_candidates("xiufu");
        assert_eq!(xiufu.first().map(|(w, len)| (w.as_str(), *len)), Some(("修复", 5)));

        // Continuous multi-word typing: "nihaoxiufu" composes "你好修复" consuming all 10 bytes!
        let combo = lookup_pinyin_candidates("nihaoxiufu");
        assert_eq!(
            combo.first().map(|(w, len)| (w.as_str(), *len)),
            Some(("你好修复", 10))
        );

        let mut ime = MobileImeState {
            layout: ImeLayout::Chinese26,
            pinyin: "nihaoxiufu".to_string(),
            ..Default::default()
        };
        let committed = ime.apply_candidate("你好", 5);
        assert_eq!(committed, "你好");
        assert_eq!(ime.pinyin, "xiufu");
    }

    #[test]
    fn pinyin_lookup_handles_syllable_separator_apostrophe() {
        let cands = lookup_pinyin_candidates("ni'hao");
        assert_eq!(cands.first().map(|(w, len)| (w.as_str(), *len)), Some(("你好", 6)));
    }

    #[test]
    fn t9_lookup_composes_continuous_sentences_and_ranks_common_syllables_first() {
        assert_eq!(pinyin_to_t9_digits("nihao"), "64426");
        let nihao = lookup_t9_candidates("64426", None);
        assert_eq!(
            nihao.first().map(|(w, len)| (w.as_str(), *len)),
            Some(("你好", 5))
        );

        // User's exact screenshot test: 64944326 (ni + zhi + dao) -> "你知道" consuming all 8 digits!
        let nizhidao = lookup_t9_candidates("64944326", None);
        assert_eq!(
            nizhidao.first().map(|(w, len)| (w.as_str(), *len)),
            Some(("你知道", 8))
        );
        let preview = format_t9_pinyin_preview("64944326", None).unwrap_or_default();
        assert_eq!(preview.replace('\'', ""), "nizhidao");

        // Continuous multi-phrase typing: "6442694838" (nihao + xiufu) -> "你好修复"
        let combo = lookup_t9_candidates("6442694838", None);
        assert_eq!(
            combo.first().map(|(w, len)| (w.as_str(), *len)),
            Some(("你好修复", 10))
        );

        // Frequency ranking: "64" ranks "ni" ("你") ahead of "mi" ("密")
        let syls = lookup_t9_prefix_syllables("64");
        assert_eq!(syls.first().copied(), Some("ni"));
        assert!(syls.contains(&"mi"));

        let filtered = lookup_t9_candidates("64", Some("ni"));
        assert!(filtered.iter().any(|(w, _)| w == "你"));

        let mut ime = MobileImeState {
            layout: ImeLayout::Chinese9,
            t9_digits: "6442694838".to_string(),
            ..Default::default()
        };
        let committed = ime.apply_candidate("你好", 5);
        assert_eq!(committed, "你好");
        assert_eq!(ime.t9_digits, "94838");
    }

    #[test]
    fn offline_fallback_prefers_exact_single_syllable_over_nonsense_split() {
        let identity = |n: usize| n;
        let kuai = lookup_pinyin_candidates_offline("kuai", &[false; 4], &identity);
        assert_eq!(kuai.first().map(|(w, l)| (w.as_str(), *l)), Some(("快", 4)));

        let dian = lookup_pinyin_candidates_offline("dian", &[false; 4], &identity);
        assert_eq!(dian.first().map(|(w, l)| (w.as_str(), *l)), Some(("点", 4)));

        let guan = lookup_pinyin_candidates_offline("guan", &[false; 4], &identity);
        assert_eq!(guan.first().map(|(w, l)| (w.as_str(), *l)), Some(("关", 4)));
    }

    #[test]
    fn user_freq_boost_and_cache_invalidation_work() {
        let mut ime = MobileImeState {
            layout: ImeLayout::Chinese26,
            pinyin: "kuai".to_string(),
            ..Default::default()
        };
        let initial = ime.candidates_cached().to_vec();
        assert!(!initial.is_empty());
        // Pick "块" once; next time "kuai" is typed it should be boosted to #1
        let committed = ime.apply_candidate("块", 4);
        assert_eq!(committed, "块");
        assert!(ime.pinyin.is_empty());
        assert!(!ime.candidates_expanded);

        ime.pinyin = "kuai".to_string();
        let boosted = ime.candidates_cached();
        assert_eq!(boosted.first().map(|(w, _)| w.as_str()), Some("块"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_mecabra_handles_sentences_jianpin_and_t9() {
        assert!(
            super::macos_ime::is_available(),
            "macOS libmecabra should load cleanly"
        );

        // Full sentences (26-key)
        let s1 = lookup_pinyin_candidates("bangwojianchayixia");
        assert_eq!(s1.first().map(|(w, _)| w.as_str()), Some("帮我检查一下"));

        let s2 = lookup_pinyin_candidates("woxiangyongshenme");
        assert!(
            s2.first().map(|(w, _)| w.starts_with("我想用")).unwrap_or(false),
            "expected sentence starting with 我想用, got: {:?}",
            &s2[..s2.len().min(5)]
        );

        // Exact single syllables (no ku+ai mis-splitting)
        let kuai = lookup_pinyin_candidates("kuai");
        assert_eq!(kuai.first().map(|(w, _)| w.as_str()), Some("快"));

        // Jianpin (initials)
        let nh = lookup_pinyin_candidates("nh");
        assert!(nh.iter().take(5).any(|(w, _)| w == "你好"));
        let srf = lookup_pinyin_candidates("srf");
        assert!(srf.iter().take(5).any(|(w, _)| w == "输入法"));

        // 9-key T9 + Mecabra common single syllables & multi-char words
        let t9_jian = lookup_t9_candidates("5426", None);
        assert!(
            t9_jian.iter().take(8).any(|(w, _)| w == "见" || w == "建" || w == "件"),
            "5426 should surface jian characters, got: {:?}",
            &t9_jian[..t9_jian.len().min(8)]
        );
        let t9_dian = lookup_t9_candidates("3426", None);
        assert!(
            t9_dian.iter().take(8).any(|(w, _)| w == "点" || w == "电"),
            "3426 should surface dian characters, got: {:?}",
            &t9_dian[..t9_dian.len().min(8)]
        );
        let t9_srf = lookup_t9_candidates("7487832", None);
        assert!(
            t9_srf.iter().take(5).any(|(w, _)| w == "输入法"),
            "7487832 (shurufa) should surface 输入法, got: {:?}",
            &t9_srf[..t9_srf.len().min(5)]
        );
    }

    #[test]
    fn case1_apostrophe_disambiguation_and_partial_commit() {
        // xi'an should disambiguate to 西安 (not 先)
        let xian_split = lookup_pinyin_candidates("xi'an");
        assert_eq!(
            xian_split.first().map(|(w, l)| (w.as_str(), *l)),
            Some(("西安", 5))
        );

        // Partial commit on apostrophe-separated 26-key buffer must not leave leading `'`
        let mut ime26 = MobileImeState {
            layout: ImeLayout::Chinese26,
            pinyin: "ni'hao'shi'jie".to_string(),
            ..Default::default()
        };
        let cands26 = ime26.candidates_cached().to_vec();
        assert_eq!(
            cands26.first().map(|(w, l)| (w.as_str(), *l)),
            Some(("你好世界", 14))
        );
        // Simulate committing just the first two syllables ("ni'hao", 6 bytes)
        ime26.apply_candidate("你好", 6);
        assert!(
            !ime26.pinyin.starts_with('\''),
            "remaining 26-key buffer should not start with apostrophe, got: {:?}",
            ime26.pinyin
        );
        assert_eq!(ime26.pinyin, "shi'jie");

        // Partial commit on apostrophe-separated 9-key buffer must not leave leading `'`
        let mut ime9 = MobileImeState {
            layout: ImeLayout::Chinese9,
            t9_digits: "64'426".to_string(),
            ..Default::default()
        };
        ime9.apply_candidate("你", 2);
        assert!(
            !ime9.t9_digits.starts_with('\''),
            "remaining T9 buffer should not start with apostrophe, got: {:?}",
            ime9.t9_digits
        );
        assert_eq!(ime9.t9_digits, "426");
    }

    #[test]
    fn case2_t9_mid_syllable_and_edge_inputs() {
        // Mid-syllable prefixes while typing continuously
        for prefix in ["6", "64", "649", "6494", "7487", "74878"] {
            let cands = lookup_t9_candidates(prefix, None);
            assert!(
                !cands.is_empty(),
                "mid-syllable T9 prefix {prefix} should still return candidates"
            );
            for (_, consumed) in &cands {
                assert!(
                    *consumed > 0 && *consumed <= prefix.len(),
                    "invalid consumed length {consumed} for prefix {prefix}"
                );
            }
        }

        // Edge inputs: empty, apostrophes only, invalid digits
        assert!(lookup_t9_candidates("", None).is_empty());
        assert!(lookup_t9_candidates("'''", None).is_empty());
        assert!(lookup_t9_candidates("01", None).is_empty());
        let noisy = lookup_t9_candidates("64''426", None);
        assert_eq!(
            noisy.first().map(|(w, l)| (w.as_str(), *l)),
            Some(("你好", 7))
        );
    }

    #[test]
    fn case3_t9_syllable_filter_focuses_candidates_and_updates_cache() {
        let mut ime = MobileImeState {
            layout: ImeLayout::Chinese9,
            t9_digits: "5426".to_string(),
            ..Default::default()
        };
        let unfiltered = ime.candidates_cached().to_vec();
        assert!(!unfiltered.is_empty());

        // Lock syllable filter to "lian" -> cache must invalidate and return lian chars (连/联/脸/练)
        ime.t9_syllable_filter = Some("lian");
        let lian_cands = ime.candidates_cached().to_vec();
        assert!(
            lian_cands
                .iter()
                .take(5)
                .any(|(w, _)| matches!(w.as_str(), "连" | "联" | "脸" | "练" | "恋")),
            "filter Some(\"lian\") on 5426 should surface lian chars, got: {:?}",
            &lian_cands[..lian_cands.len().min(6)]
        );
        assert_eq!(ime.composing_preview_cached(), "lian");

        // Switch filter to "jiao" -> cache must invalidate again
        ime.t9_syllable_filter = Some("jiao");
        let jiao_cands = ime.candidates_cached().to_vec();
        assert!(
            jiao_cands
                .iter()
                .take(5)
                .any(|(w, _)| matches!(w.as_str(), "叫" | "教" | "交" | "角" | "脚" | "较")),
            "filter Some(\"jiao\") on 5426 should surface jiao chars, got: {:?}",
            &jiao_cands[..jiao_cands.len().min(6)]
        );
    }

    #[test]
    fn case4_flush_raw_pinyin_respects_user_freq_and_resets_state() {
        let mut ime = MobileImeState {
            layout: ImeLayout::Chinese9,
            t9_digits: "3426".to_string(),
            candidates_expanded: true,
            ..Default::default()
        };
        // Boost "店" for 3426
        ime.apply_candidate("店", 4);
        assert!(!ime.candidates_expanded);

        // Type 3426 again and flush directly (e.g. tapping Send while composing)
        ime.t9_digits = "3426".to_string();
        ime.candidates_expanded = true;
        let flushed = ime.flush_raw_pinyin();
        assert_eq!(flushed.as_deref(), Some("店"));
        assert!(!ime.is_composing());
        assert!(!ime.candidates_expanded);
    }

    #[test]
    fn case5_is_composing_and_layout_switch_cache_isolation() {
        let mut ime = MobileImeState::default();
        assert_eq!(ime.layout, ImeLayout::Chinese9);
        assert!(!ime.is_composing());

        ime.t9_digits = "64426".to_string();
        assert!(ime.is_composing());
        assert_eq!(
            ime.candidates_cached().first().map(|(w, _)| w.as_str()),
            Some("你好")
        );

        // Switching layout to English must report not composing and empty candidates
        ime.layout = ImeLayout::English;
        assert!(!ime.is_composing());
        assert!(ime.candidates_cached().is_empty());

        // Switching to Chinese26 with pinyin buffer works independently
        ime.layout = ImeLayout::Chinese26;
        ime.pinyin = "xiufu".to_string();
        assert!(ime.is_composing());
        assert_eq!(
            ime.candidates_cached().first().map(|(w, _)| w.as_str()),
            Some("修复")
        );
    }

    #[test]
    fn case6_preview_truncation_handles_multibyte_utf8_safely() {
        // Test multiple lengths around 14 bytes/chars so the slice boundary would have
        // landed inside the 2-byte UTF-8 `·` character with naive byte slicing.
        for len in 10..=15 {
            let mut ime = MobileImeState {
                layout: ImeLayout::Chinese9,
                t9_digits: "0".repeat(len),
                t9_syllable_filter: Some("zh"),
                ..Default::default()
            };
            let preview = ime.composing_preview_cached().to_string();
            assert!(
                preview.contains('·'),
                "expected middle-dot preview, got {preview:?}"
            );
            let truncated = format_compact_preview(&preview);
            assert!(truncated.chars().count() <= 14);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn case7_t9_high_frequency_words_ranked_by_macos_lm_weight() {
        let cases: &[(&str, &str)] = &[
            ("78486", "如果"),    // ru'guo beats qu'guo (去过)
            ("42674624", "高频词"), // gao'pin'ci beats hao'pin'ci (好频次)
            ("744468", "时候"),   // shi'hou beats shi'gou (是够)
            ("968482", "优化"),   // you'hua beats you'gua (又挂)
            ("5394", "可以"),     // ke'yi beats le'yi (乐意)
            ("96636", "我们"),    // wo'men beats yo'men
            ("634968", "没有"),   // mei'you
            ("28744", "不是"),    // bu'shi
            ("93663", "怎么"),    // zen'me
            ("93684", "问题"),    // wen'ti
            ("746854", "手机"),   // shou'ji
            ("7487832", "输入法"), // shu'ru'fa
            ("32462", "代码"),    // dai'ma
            ("58333", "觉得"),    // jue'de
            ("5468426", "今天"),  // jin'tian
            ("946934", "因为"),   // yin'wei
            ("64944326", "你知道"), // ni'zhi'dao
            ("64", "你"),         // ni beats mi
            ("96", "我"),         // wo beats yo
            ("3426", "点"),       // dian beats di'an
        ];
        for &(digits, expected) in cases {
            let cands = lookup_t9_candidates(digits, None);
            let top1 = cands.first().map(|(w, _)| w.as_str());
            assert_eq!(
                top1,
                Some(expected),
                "T9 {digits} expected #1={expected}, got top 5: {:?}",
                &cands[..cands.len().min(5)]
            );
        }

        // Verify preview syncs with the winning candidate's real Pinyin analysis (ru'guo, not qu'guo)
        let mut ime = MobileImeState {
            layout: ImeLayout::Chinese9,
            t9_digits: "78486".to_string(),
            ..Default::default()
        };
        assert_eq!(
            ime.candidates_cached().first().map(|(w, _)| w.as_str()),
            Some("如果")
        );
        assert_eq!(ime.composing_preview_cached(), "ru'guo");
    }

    #[test]
    fn case8_long_press_backspace_rapidly_deletes_text() {
        let ctx = egui::Context::default();
        let mut ime = MobileImeState {
            layout: ImeLayout::Chinese9,
            t9_digits: "64".to_string(),
            ..Default::default()
        };
        let mut committed = String::from("你好世界测试删除");

        let run_frame = |ime: &mut MobileImeState,
                         committed: &mut String,
                         time: f64,
                         pointer_events: Vec<egui::Event>|
         -> egui::Rect {
            let mut btn_rect = egui::Rect::NOTHING;
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    vec2(200.0, 120.0),
                )),
                time: Some(time),
                events: pointer_events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let mut events = Vec::new();
                    let start_pos = ui.cursor().min;
                    handle_backspace_button(ui, vec2(60.0, 44.0), ime, &mut events);
                    btn_rect = egui::Rect::from_min_size(start_pos, vec2(60.0, 44.0));
                    for ev in events {
                        if matches!(ev, ImeEvent::Backspace) {
                            committed.pop();
                        }
                    }
                });
            });
            out.textures_delta.clear();
            btn_rect
        };

        // Frame 0: initial layout to locate the backspace button
        let rect = run_frame(&mut ime, &mut committed, 0.0, vec![]);
        let center = rect.center();

        // Short tap: press at t=1.0, release at t=1.05 -> should pop ONLY 1 T9 digit ("64" -> "6")
        run_frame(
            &mut ime,
            &mut committed,
            1.0,
            vec![
                egui::Event::PointerMoved(center),
                egui::Event::PointerButton {
                    pos: center,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(ime.t9_digits, "6");
        assert_eq!(committed, "你好世界测试删除");

        run_frame(
            &mut ime,
            &mut committed,
            1.05,
            vec![egui::Event::PointerButton {
                pos: center,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        // Release must NOT trigger a second duplicate delete
        assert_eq!(ime.t9_digits, "6");
        assert_eq!(committed, "你好世界测试删除");

        // Long press starting at t=2.0: immediate delete pops remaining "6", then rapid repeat deletes committed chars
        run_frame(
            &mut ime,
            &mut committed,
            2.0,
            vec![egui::Event::PointerButton {
                pos: center,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(ime.t9_digits.is_empty());
        assert_eq!(committed, "你好世界测试删除");

        // Hold across 2.05..2.95 in 50ms steps -> should rapidly delete committed text
        let mut t = 2.05;
        while t <= 2.95 {
            run_frame(&mut ime, &mut committed, t, vec![]);
            t += 0.05;
        }
        assert!(
            committed.chars().count() <= 2,
            "long-press backspace should have rapidly deleted most committed chars, remaining: {committed:?}"
        );

        // Release stops deleting immediately
        let after_hold = committed.clone();
        run_frame(
            &mut ime,
            &mut committed,
            3.0,
            vec![egui::Event::PointerButton {
                pos: center,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        run_frame(&mut ime, &mut committed, 3.1, vec![]);
        assert_eq!(committed, after_hold);
    }
}
