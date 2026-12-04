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
    shell_name: String,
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
        let shell_name = Path::new(&shell)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "zsh".to_string());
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
            .name("agent-console-pty-reader".to_string())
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
            shell_name,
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

    pub fn shell_name(&self) -> &str {
        &self.shell_name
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

    pub fn rows(&self) -> u16 {
        self.size.1
    }

    pub fn formatted_contents(&self) -> String {
        self.parser.screen().contents_formatted_basic()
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
            egui::Key::C => 0x03,
            egui::Key::D => 0x04,
            egui::Key::Z => 0x1a,
            egui::Key::L => 0x0c,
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
        TerminalSession, ansi_segments, build_copilot_launch_command, terminal_key_bytes,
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
