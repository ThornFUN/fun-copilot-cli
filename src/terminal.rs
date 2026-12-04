use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use egui::Color32;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::model::SessionMode;

pub struct TerminalSession {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send>,
    reader: Receiver<Vec<u8>>,
    parser: vt100::Parser,
    size: (u16, u16),
    started_at: Instant,
    last_submit_at: Option<Instant>,
    last_typing_at: Option<Instant>,
    last_output_at: Option<Instant>,
    active_since: Option<Instant>,
    exit_status: Option<String>,
}

impl TerminalSession {
    pub fn spawn(directory: &Path) -> Result<Self, String> {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
        let size = PtySize {
            rows: 30,
            cols: 100,
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = native_pty_system()
            .openpty(size)
            .map_err(|error| format!("打开终端设备失败：{error}"))?;

        let mut command = CommandBuilder::new(shell);
        command.arg("-l");
        if directory.is_dir() {
            command.cwd(directory);
        }
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|error| format!("启动 Shell 失败：{error}"))?;
        drop(pair.slave);

        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| format!("打开终端读取器失败：{error}"))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|error| format!("打开终端写入器失败：{error}"))?;
        let (sender, receiver) = mpsc::channel();
        thread::Builder::new()
            .name("fun-copilot-cli-pty-reader".to_string())
            .spawn(move || {
                let mut buffer = [0; 8192];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(size) => {
                            if sender.send(buffer[..size].to_vec()).is_err() {
                                break;
                            }
                        }
                    }
                }
            })
            .map_err(|error| format!("启动终端读取线程失败：{error}"))?;

        Ok(Self {
            master: pair.master,
            writer,
            child,
            reader: receiver,
            parser: vt100::Parser::new(
                NonZeroU16::new(size.rows).expect("PTY rows are non-zero"),
                NonZeroU16::new(size.cols).expect("PTY columns are non-zero"),
                2_000,
            ),
            size: (size.cols, size.rows),
            started_at: Instant::now(),
            last_submit_at: None,
            last_typing_at: None,
            last_output_at: None,
            active_since: None,
            exit_status: None,
        })
    }

    pub fn launch_copilot(
        &mut self,
        mode: SessionMode,
        initial_prompt: Option<&str>,
    ) -> Result<(), String> {
        let cmd = build_copilot_launch_command(mode, initial_prompt);
        let mut bytes = cmd.into_bytes();
        bytes.push(b'\r');
        self.send(&bytes)
    }

    pub fn poll(&mut self) -> Result<bool, String> {
        let mut bytes_received = 0usize;
        while let Ok(bytes) = self.reader.try_recv() {
            bytes_received += bytes.len();
            self.parser.process(&bytes);
        }
        let received = bytes_received > 0;

        let now = Instant::now();
        // Only treat output as "Processing" when a command/prompt has been submitted (Enter)
        // and the user is not currently typing interactive characters (whose echo should stay Ready).
        let typing_after_submit = match (self.last_typing_at, self.last_submit_at) {
            (Some(t), Some(s)) => t > s,
            (Some(_), None) => true,
            _ => false,
        };
        let has_submitted = self.last_submit_at.is_some();

        if received
            && has_submitted
            && !typing_after_submit
            && now.duration_since(self.started_at) > Duration::from_millis(1_200)
        {
            self.last_output_at = Some(now);
            self.active_since.get_or_insert(now);
        } else if let Some(last) = self.last_output_at
            && now.duration_since(last) > Duration::from_millis(1_500)
        {
            self.active_since = None;
        }

        if self.exit_status.is_none()
            && let Some(status) = self
                .child
                .try_wait()
                .map_err(|error| format!("检查 Shell 状态失败：{error}"))?
        {
            self.exit_status = Some(status.to_string());
            self.active_since = None;
        }
        Ok(received)
    }

    pub fn is_active(&self) -> bool {
        if self.exit_status.is_some() {
            return false;
        }
        self.active_since.is_some()
            && self
                .last_output_at
                .is_some_and(|t| t.elapsed() < Duration::from_millis(1_500))
    }

    pub fn activity_progress(&self) -> u8 {
        let Some(since) = self.active_since else {
            return 100;
        };
        let elapsed_ms = since.elapsed().as_millis() as u64;
        let pct = 18 + ((elapsed_ms / 180) % 76);
        pct.min(95) as u8
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<(), String> {
        let cols = cols.clamp(20, 500);
        let rows = rows.clamp(5, 200);
        if self.size == (cols, rows) {
            return Ok(());
        }

        self.master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| format!("调整终端尺寸失败：{error}"))?;
        self.parser.set_size(
            NonZeroU16::new(rows).expect("PTY rows are non-zero"),
            NonZeroU16::new(cols).expect("PTY columns are non-zero"),
        );
        self.size = (cols, rows);
        Ok(())
    }

    pub fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        let now = Instant::now();
        if bytes.contains(&b'\r') || bytes.contains(&b'\n') {
            self.last_submit_at = Some(now);
        } else if !bytes.is_empty() {
            self.last_typing_at = Some(now);
            self.active_since = None;
            self.last_output_at = None;
        }
        self.writer
            .write_all(bytes)
            .and_then(|_| self.writer.flush())
            .map_err(|error| format!("向 Shell 写入失败：{error}"))
    }

    pub fn cols(&self) -> u16 {
        self.size.0
    }

    pub fn rows(&self) -> u16 {
        self.size.1
    }

    pub fn mouse_protocol(&self) -> (vt100::MouseProtocolMode, vt100::MouseProtocolEncoding) {
        let screen = self.parser.screen();
        (screen.mouse_protocol_mode(), screen.mouse_protocol_encoding())
    }

    pub fn formatted_contents(&self) -> String {
        self.parser.screen().contents_formatted_basic()
    }

    pub fn plain_contents(&self) -> String {
        self.parser.screen().contents()
    }

    pub fn selected_text(&self, start: (u16, u16), end: (u16, u16)) -> String {
        let ((r0, c0), (r1, c1)) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        let end_col = c1.saturating_add(1).min(self.size.0);
        self.parser.screen().contents_between(r0, c0, r1, end_col)
    }

    pub fn selection_delete_bytes(&self, start: (u16, u16), end: (u16, u16)) -> Option<Vec<u8>> {
        let cursor = self.cursor_position()?;
        let plain = self.plain_contents();
        let lines: Vec<&str> = plain.split('\n').collect();
        build_selection_delete_bytes(&lines, cursor, start, end)
    }

    pub fn cursor_position(&self) -> Option<(u16, u16)> {
        let screen = self.parser.screen();
        if screen.hide_cursor() {
            return None;
        }
        Some(screen.cursor_position())
    }

    #[allow(dead_code)]
    pub fn exit_status(&self) -> Option<&str> {
        self.exit_status.as_deref()
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        if self.exit_status.is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub fn build_copilot_launch_command(mode: SessionMode, initial_prompt: Option<&str>) -> String {
    let mut parts = vec!["copilot".to_string()];
    if mode.autopilot {
        parts.push("--autopilot".to_string());
    }
    if mode.allow_all {
        parts.push("--allow-all".to_string());
    }
    if let Some(prompt) = initial_prompt.map(str::trim).filter(|s| !s.is_empty()) {
        let escaped = prompt.replace('\'', "'\\''");
        parts.push("-i".to_string());
        parts.push(format!("'{escaped}'"));
    }
    parts.join(" ")
}

pub fn terminal_key_bytes(key: egui::Key, modifiers: egui::Modifiers) -> Option<Vec<u8>> {
    if modifiers.ctrl {
        let control = match key {
            egui::Key::A => 0x01,
            egui::Key::B => 0x02,
            egui::Key::C => 0x03,
            egui::Key::D => 0x04,
            egui::Key::E => 0x05,
            egui::Key::F => 0x06,
            egui::Key::G => 0x07,
            egui::Key::H => 0x08,
            egui::Key::I => 0x09,
            egui::Key::J => 0x0a,
            egui::Key::K => 0x0b,
            egui::Key::L => 0x0c,
            egui::Key::M => 0x0d,
            egui::Key::N => 0x0e,
            egui::Key::O => 0x0f,
            egui::Key::P => 0x10,
            egui::Key::Q => 0x11,
            egui::Key::R => 0x12,
            egui::Key::S => 0x13,
            egui::Key::T => 0x14,
            egui::Key::U => 0x15,
            egui::Key::V => 0x16,
            egui::Key::W => 0x17,
            egui::Key::X => 0x18,
            egui::Key::Y => 0x19,
            egui::Key::Z => 0x1a,
            _ => return None,
        };
        return Some(vec![control]);
    }
    let sequence = match key {
        egui::Key::Enter => "\r",
        egui::Key::Backspace => "\x7f",
        egui::Key::Tab if modifiers.shift => "\x1b[Z",
        egui::Key::Tab => "\t",
        egui::Key::Escape => "\x1b",
        egui::Key::ArrowUp => "\x1b[A",
        egui::Key::ArrowDown => "\x1b[B",
        egui::Key::ArrowRight => "\x1b[C",
        egui::Key::ArrowLeft => "\x1b[D",
        egui::Key::Home => "\x1b[H",
        egui::Key::End => "\x1b[F",
        egui::Key::Delete => "\x1b[3~",
        egui::Key::PageUp => "\x1b[5~",
        egui::Key::PageDown => "\x1b[6~",
        _ => return None,
    };
    Some(sequence.as_bytes().to_vec())
}

pub fn build_selection_delete_bytes(
    lines: &[&str],
    cursor: (u16, u16),
    sel_start: (u16, u16),
    sel_end: (u16, u16),
) -> Option<Vec<u8>> {
    let ((r0, mut c0), (r1, c1)) = if sel_start <= sel_end {
        (sel_start, sel_end)
    } else {
        (sel_end, sel_start)
    };

    let min_r = r0.min(cursor.0) as usize;
    let max_r = r1.max(cursor.0) as usize;
    if max_r.saturating_sub(min_r) > 12 || max_r >= lines.len() {
        return None;
    }

    // Reject if a horizontal divider separates the selection from the cursor's input box
    for line in &lines[min_r..=max_r] {
        let rule_chars = line
            .chars()
            .filter(|ch| matches!(ch, '─' | '━' | '═'))
            .count();
        if rule_chars >= 8 {
            return None;
        }
    }

    // Detect prompt gutter (e.g. "> " on first input line and "  " on wrapped lines)
    let first_line = lines.get(min_r).copied().unwrap_or("");
    let has_prompt_prefix = first_line.starts_with("> ") || first_line.starts_with("❯ ");
    let gutter: u16 = if min_r < max_r {
        if has_prompt_prefix
            && lines[(min_r + 1)..=max_r]
                .iter()
                .all(|l| l.is_empty() || l.starts_with("  "))
        {
            2
        } else {
            0
        }
    } else {
        if has_prompt_prefix && cursor.1 >= 2 && c0 < 2 {
            c0 = 2;
        }
        0
    };

    let mut cells: Vec<(u16, u16, u16)> = Vec::new();
    for (r, &raw_line) in lines.iter().enumerate().take(max_r + 1).skip(min_r) {
        let row_u16 = r as u16;
        let line = raw_line.trim_end_matches(' ');
        let mut col = 0u16;
        for ch in line.chars() {
            let w = char_display_width(ch) as u16;
            let end_col = col.saturating_add(w.saturating_sub(1));
            if col >= gutter {
                cells.push((row_u16, col, end_col));
            }
            col = col.saturating_add(w);
        }
        // Preserve trailing spaces up to cursor when cursor sits after trailing spaces
        if row_u16 == cursor.0 && cursor.1 > col {
            while col < cursor.1 {
                if col >= gutter {
                    cells.push((row_u16, col, col));
                }
                col += 1;
            }
        }
    }

    if cells.is_empty() {
        return None;
    }

    let cursor_idx = cells
        .iter()
        .take_while(|&&(r, start_c, _)| r < cursor.0 || (r == cursor.0 && start_c < cursor.1))
        .count();

    let sel_start_idx = cells
        .iter()
        .position(|&(r, _, end_c)| r > r0 || (r == r0 && end_c >= c0))?;
    let sel_end_idx = cells
        .iter()
        .rposition(|&(r, start_c, _)| r < r1 || (r == r1 && start_c <= c1))
        .map(|i| i + 1)?;

    if sel_end_idx <= sel_start_idx {
        return None;
    }

    let delete_count = sel_end_idx - sel_start_idx;
    let move_delta = sel_end_idx.abs_diff(cursor_idx);
    if move_delta + delete_count > 2000 {
        return None;
    }

    let mut bytes = Vec::with_capacity(move_delta * 3 + delete_count);
    if sel_end_idx > cursor_idx {
        for _ in 0..(sel_end_idx - cursor_idx) {
            bytes.extend_from_slice(b"\x1b[C");
        }
    } else if sel_end_idx < cursor_idx {
        for _ in 0..(cursor_idx - sel_end_idx) {
            bytes.extend_from_slice(b"\x1b[D");
        }
    }
    bytes.resize(bytes.len() + delete_count, 0x7f);
    Some(bytes)
}

fn char_display_width(ch: char) -> usize {
    let cp = ch as u32;
    if (0x1100..=0x115F).contains(&cp)
        || (0x2E80..=0xA4CF).contains(&cp)
        || (0xAC00..=0xD7A3).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0xFE10..=0xFE19).contains(&cp)
        || (0xFE30..=0xFE6F).contains(&cp)
        || (0xFF00..=0xFF60).contains(&cp)
        || (0xFFE0..=0xFFE6).contains(&cp)
        || (0x20000..=0x2FFFD).contains(&cp)
    {
        2
    } else {
        1
    }
}

pub fn encode_mouse_event(
    mode: vt100::MouseProtocolMode,
    encoding: vt100::MouseProtocolEncoding,
    button_code: u8,
    col_1based: u16,
    row_1based: u16,
    pressed: bool,
) -> Option<Vec<u8>> {
    if mode == vt100::MouseProtocolMode::None {
        return None;
    }
    if !pressed && mode == vt100::MouseProtocolMode::Press {
        return None;
    }

    let col = col_1based.max(1);
    let row = row_1based.max(1);

    match encoding {
        vt100::MouseProtocolEncoding::Sgr => {
            let suffix = if pressed { 'M' } else { 'm' };
            Some(format!("\x1b[<{button_code};{col};{row}{suffix}").into_bytes())
        }
        vt100::MouseProtocolEncoding::Default => {
            let cb = if pressed { button_code } else { 3 };
            let cx = col.min(223) as u8;
            let cy = row.min(223) as u8;
            Some(vec![0x1b, b'[', b'M', cb.saturating_add(32), cx + 32, cy + 32])
        }
        vt100::MouseProtocolEncoding::Utf8 => {
            let cb = if pressed { button_code } else { 3 };
            let mut out = String::from("\x1b[M");
            out.push(char::from_u32(u32::from(cb) + 32)?);
            out.push(char::from_u32(u32::from(col.min(2015)) + 32)?);
            out.push(char::from_u32(u32::from(row.min(2015)) + 32)?);
            Some(out.into_bytes())
        }
    }
}

pub fn ansi_segments(line: &str) -> Vec<(String, Color32)> {
    let mut segments = Vec::new();
    let mut text = String::new();
    let mut color = Color32::LIGHT_GRAY;
    let mut chars = line.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            let mut codes = String::new();
            for code in chars.by_ref() {
                if code == 'm' {
                    break;
                }
                codes.push(code);
            }
            if !text.is_empty() {
                segments.push((std::mem::take(&mut text), color));
            }
            color = update_ansi_color(color, &codes);
        } else {
            text.push(character);
        }
    }
    if !text.is_empty() {
        segments.push((text, color));
    }
    segments
}

fn update_ansi_color(current: Color32, codes: &str) -> Color32 {
    let values = codes
        .split(';')
        .map(|code| code.parse::<u16>().unwrap_or(0))
        .collect::<Vec<_>>();
    let mut color = current;
    let mut index = 0;
    while index < values.len() {
        let value = values[index];
        color = match value {
            0 | 39 => Color32::LIGHT_GRAY,
            30 => Color32::from_rgb(35, 38, 42),
            31 => Color32::from_rgb(220, 70, 70),
            32 => Color32::from_rgb(75, 190, 105),
            33 => Color32::from_rgb(220, 185, 75),
            34 => Color32::from_rgb(90, 145, 230),
            35 => Color32::from_rgb(190, 105, 210),
            36 => Color32::from_rgb(70, 190, 200),
            37 => Color32::LIGHT_GRAY,
            90 => Color32::GRAY,
            91 => Color32::LIGHT_RED,
            92 => Color32::LIGHT_GREEN,
            93 => Color32::YELLOW,
            94 => Color32::LIGHT_BLUE,
            95 => Color32::LIGHT_RED,
            96 => Color32::LIGHT_BLUE,
            97 => Color32::WHITE,
            38 if values.get(index + 1) == Some(&5) => {
                let c = values.get(index + 2).copied().unwrap_or(7).min(255) as u8;
                index += 2;
                indexed_color(c)
            }
            38 if values.get(index + 1) == Some(&2) => {
                let red = values.get(index + 2).copied().unwrap_or(255).min(255) as u8;
                let green = values.get(index + 3).copied().unwrap_or(255).min(255) as u8;
                let blue = values.get(index + 4).copied().unwrap_or(255).min(255) as u8;
                index += 4;
                Color32::from_rgb(red, green, blue)
            }
            _ => color,
        };
        index += 1;
    }
    color
}

fn indexed_color(index: u8) -> Color32 {
    if index < 16 {
        const COLORS: [Color32; 16] = [
            Color32::from_rgb(0, 0, 0),
            Color32::from_rgb(205, 49, 49),
            Color32::from_rgb(13, 188, 121),
            Color32::from_rgb(229, 229, 16),
            Color32::from_rgb(36, 114, 200),
            Color32::from_rgb(188, 63, 188),
            Color32::from_rgb(17, 168, 205),
            Color32::from_rgb(229, 229, 229),
            Color32::from_rgb(102, 102, 102),
            Color32::from_rgb(241, 76, 76),
            Color32::from_rgb(35, 209, 139),
            Color32::from_rgb(245, 245, 67),
            Color32::from_rgb(59, 142, 234),
            Color32::from_rgb(214, 112, 214),
            Color32::from_rgb(41, 184, 219),
            Color32::from_rgb(255, 255, 255),
        ];
        return COLORS[index as usize];
    }
    let value = index.saturating_sub(16);
    if value < 216 {
        let red = value / 36;
        let green = (value % 36) / 6;
        let blue = value % 6;
        return Color32::from_rgb(
            if red == 0 { 0 } else { 55 + red * 40 },
            if green == 0 { 0 } else { 55 + green * 40 },
            if blue == 0 { 0 } else { 55 + blue * 40 },
        );
    }
    let gray = 8 + (value.saturating_sub(216).min(23) * 10);
    Color32::from_gray(gray)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::thread;
    use std::time::Duration;

    use egui::{Color32, Key, Modifiers};

    use super::{
        TerminalSession, ansi_segments, build_copilot_launch_command,
        build_selection_delete_bytes, encode_mouse_event, terminal_key_bytes,
    };
    use crate::model::SessionMode;

    #[test]
    fn builds_copilot_command_with_mode_flags_and_escaped_prompt() {
        let cmd = build_copilot_launch_command(
            SessionMode {
                autopilot: true,
                allow_all: true,
            },
            Some("check 'main.rs'"),
        );
        assert_eq!(cmd, "copilot --autopilot --allow-all -i 'check '\\''main.rs'\\'''");

        let manual = build_copilot_launch_command(
            SessionMode {
                autopilot: false,
                allow_all: false,
            },
            None,
        );
        assert_eq!(manual, "copilot");
    }

    #[test]
    fn parses_ansi_foreground_colors() {
        let segments = ansi_segments("\u{1b}[31mred\u{1b}[0m plain");
        assert_eq!(
            segments[0],
            ("red".to_string(), Color32::from_rgb(220, 70, 70))
        );
        assert_eq!(segments[1], (" plain".to_string(), Color32::LIGHT_GRAY));
    }

    #[test]
    fn maps_terminal_control_keys() {
        assert_eq!(
            terminal_key_bytes(Key::ArrowUp, Modifiers::default()),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            terminal_key_bytes(
                Key::C,
                Modifiers {
                    ctrl: true,
                    ..Default::default()
                }
            ),
            Some(vec![0x03])
        );
        assert_eq!(
            terminal_key_bytes(Key::Tab, Modifiers::default()),
            Some(b"\t".to_vec())
        );
        assert_eq!(
            terminal_key_bytes(
                Key::Tab,
                Modifiers {
                    shift: true,
                    ..Default::default()
                }
            ),
            Some(b"\x1b[Z".to_vec())
        );
        assert_eq!(
            terminal_key_bytes(
                Key::E,
                Modifiers {
                    ctrl: true,
                    ..Default::default()
                }
            ),
            Some(vec![0x05])
        );
    }

    #[test]
    fn encodes_sgr_and_default_mouse_events() {
        assert_eq!(
            encode_mouse_event(
                vt100::MouseProtocolMode::None,
                vt100::MouseProtocolEncoding::Sgr,
                0,
                10,
                2,
                true,
            ),
            None
        );
        assert_eq!(
            encode_mouse_event(
                vt100::MouseProtocolMode::PressRelease,
                vt100::MouseProtocolEncoding::Sgr,
                0,
                15,
                1,
                true,
            ),
            Some(b"\x1b[<0;15;1M".to_vec())
        );
        assert_eq!(
            encode_mouse_event(
                vt100::MouseProtocolMode::PressRelease,
                vt100::MouseProtocolEncoding::Sgr,
                0,
                15,
                1,
                false,
            ),
            Some(b"\x1b[<0;15;1m".to_vec())
        );
        assert_eq!(
            encode_mouse_event(
                vt100::MouseProtocolMode::PressRelease,
                vt100::MouseProtocolEncoding::Default,
                0,
                1,
                1,
                true,
            ),
            Some(vec![0x1b, b'[', b'M', 32, 33, 33])
        );
    }

    #[test]
    fn extracts_selected_text_between_cells() {
        let mut parser = vt100::Parser::new(
            std::num::NonZeroU16::new(10).unwrap(),
            std::num::NonZeroU16::new(40).unwrap(),
            0,
        );
        parser.process(b"hello world\r\nsecond line");
        let text = parser.screen().contents_between(0, 6, 0, 11);
        assert_eq!(text, "world");
        let multi = parser.screen().contents_between(0, 6, 1, 6);
        assert_eq!(multi, "world\nsecond");
    }

    #[test]
    fn builds_delete_sequence_for_middle_selection_on_input_line() {
        // "> abcdefgh" -> cursor at end (col 10), select "cde" (cols 4..=6)
        let lines = vec!["> abcdefgh"];
        let bytes = build_selection_delete_bytes(&lines, (0, 10), (0, 4), (0, 6))
            .expect("should build delete bytes");
        // Move left 3 times (past f, g, h), then backspace 3 times (e, d, c)
        assert_eq!(bytes, b"\x1b[D\x1b[D\x1b[D\x7f\x7f\x7f");

        // Multi-line wrapped input with "> " and "  " gutter
        let wrapped = vec!["> hello ", "  world!"];
        // Cursor at end of line 1 (col 8), select "lo " on line 0 (cols 5..=7) -> "lo" (trimmed)
        let bytes = build_selection_delete_bytes(&wrapped, (1, 8), (0, 5), (0, 6))
            .expect("should handle wrapped input");
        // Move left 6 times (past '!', 'd', 'l', 'r', 'o', 'w'), then backspace 2 times ('o', 'l')
        assert_eq!(bytes, b"\x1b[D\x1b[D\x1b[D\x1b[D\x1b[D\x1b[D\x7f\x7f");

        // Selection separated by horizontal divider is rejected
        let separated = vec!["output text", "──────────────", "> prompt"];
        assert_eq!(
            build_selection_delete_bytes(&separated, (2, 8), (0, 0), (0, 5)),
            None
        );
    }

    #[test]
    fn interactive_shell_accepts_commands() {
        let directory = std::env::current_dir().expect("working directory should exist");
        let mut terminal =
            TerminalSession::spawn(Path::new(&directory)).expect("interactive shell should start");
        terminal
            .send(b"printf 'WAVE_NATIVE_PTY_OK\\n'\r")
            .expect("shell should accept input");

        for _ in 0..100 {
            terminal.poll().expect("shell status should be readable");
            if terminal.formatted_contents().contains("WAVE_NATIVE_PTY_OK") {
                assert!(terminal.cursor_position().is_some());
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }

        panic!("shell output did not reach the terminal screen");
    }
}
