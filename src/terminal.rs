use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use egui::Color32;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::model::{SessionMode, SessionStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Osc94State {
    Idle,
    Busy,
    Paused,
}

/// Stateful scanner for ConEmu / Windows Terminal / Ghostty `OSC 9;4;<state>[;<progress>]`
/// progress sequences (`BEL` or `ST` terminated) across arbitrary PTY read chunk boundaries.
#[derive(Default)]
pub struct Osc94Scanner {
    phase: Osc94Phase,
    payload: Vec<u8>,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
enum Osc94Phase {
    #[default]
    Ground,
    Esc,
    OscPayload,
    OscEsc,
}

    #[cfg(test)]
impl Osc94Scanner {
        let mut exchange_busy = false;
        self.feed_with_exchange(bytes, &mut exchange_busy).0
    }

    fn feed_with_exchange(
        &mut self,
        bytes: &[u8],
        exchange_busy: &mut bool,
    ) -> (Option<Osc94State>, bool) {
    pub fn feed(&mut self, bytes: &[u8]) -> Option<Osc94State> {
        const MAX_OSC_PAYLOAD: usize = 64;
        let mut exchange_completed = false;
        let mut latest = None;

        for &b in bytes {
            match self.phase {
                Osc94Phase::Ground => {
                    if b == 0x1b {
                        self.phase = Osc94Phase::Esc;
                    }
                }
                Osc94Phase::Esc => {
                    if b == b']' {
                        self.payload.clear();
                        self.phase = Osc94Phase::OscPayload;
                    } else if b == 0x1b {
                        self.phase = Osc94Phase::Esc;
                    } else {
                        self.phase = Osc94Phase::Ground;
                    }
                }
                Osc94Phase::OscPayload => {
                    if b == 0x07 {
                        if let Some(state) = parse_osc94_payload(&self.payload) {
                            track_exchange_state(state, exchange_busy, &mut exchange_completed);
                            latest = Some(state);
                        }
                        self.payload.clear();
                        self.phase = Osc94Phase::Ground;
                    } else if b == 0x1b {
                        self.phase = Osc94Phase::OscEsc;
                    } else if self.payload.len() < MAX_OSC_PAYLOAD {
                        self.payload.push(b);
                    }
                }
                Osc94Phase::OscEsc => {
                    if b == b'\\' {
                        if let Some(state) = parse_osc94_payload(&self.payload) {
                            track_exchange_state(state, exchange_busy, &mut exchange_completed);
                            latest = Some(state);
                        }
                        self.payload.clear();
                        self.phase = Osc94Phase::Ground;
                    } else if b == b']' {
                        self.payload.clear();
                        self.phase = Osc94Phase::OscPayload;
                    } else if b == 0x1b {
                        self.phase = Osc94Phase::Esc;
                    } else {
                        self.payload.clear();
                        self.phase = Osc94Phase::Ground;
                    }
                }
            }
        }

        (latest, exchange_completed)
    }
}

fn track_exchange_state(
    state: Osc94State,
    exchange_busy: &mut bool,
    exchange_completed: &mut bool,
) {
    if matches!(state, Osc94State::Busy | Osc94State::Paused) {
        *exchange_busy = true;
    } else if state == Osc94State::Idle && *exchange_busy {
        *exchange_busy = false;
        *exchange_completed = true;
    }
}
fn is_clear_conversation_command(input: &str) -> bool {
    input.trim() == "/clear"
}


fn parse_osc94_payload(payload: &[u8]) -> Option<Osc94State> {
    let text = std::str::from_utf8(payload).ok()?;
    let rest = text.strip_prefix("9;4;")?;
    let state_str = rest.split(';').next()?.trim();
    match state_str {
        "0" | "2" => Some(Osc94State::Idle),
        "1" | "3" => Some(Osc94State::Busy),
        "4" => Some(Osc94State::Paused),
        _ => None,
    }
}

/// Detects whether the live terminal screen is currently showing an interactive
/// Copilot CLI / TUI selection or confirmation prompt (numbered permission menus,
/// `ask_user` / MCP elicitation forms, freeform input prompts, URL / auth approvals,
/// plan approval dialogs, multi-select lists, etc.).
pub fn detect_selecting_prompt_from_lines(lines: &[String]) -> bool {
    if crate::ui::mobile_ui::detect_prompt_menu_from_lines(lines).is_some() {
        return true;
    }

    let non_empty: Vec<&str> = lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    if non_empty.is_empty() {
        return false;
    }

    let tail_start = non_empty.len().saturating_sub(20);
    let tail = &non_empty[tail_start..];
    let footer_match = tail
        .iter()
        .rev()
        .take(8)
        .find_map(|line| classify_selection_footer_line(line));
    let Some(footer_kind) = footer_match else {
        return false;
    };

    // High-confidence blocking dialog footers (e.g. `enter accept · ctrl+d decline · esc cancel`,
    // `enter to submit · esc to cancel`, `enter Allow · esc Deny`, `enter open · esc cancel`)
    // can appear on freeform text / URL / auth dialogs that have no list pointer.
    if footer_kind == SelectionFooterKind::StrongBlockingDialog && tail.len() >= 2 {
        return true;
    }

    // For navigation/list footers, confirm there is an active pointer, checkbox, or prompt
    // header above the footer so stray text in chat logs never triggers Selecting.
    tail.iter().any(|line| {
        let stripped = line
            .trim_start_matches(['│', '┃', '║', ' '])
            .trim_end_matches(['│', '┃', '║', ' ']);
        let has_pointer = stripped.starts_with("❯ ")
            || stripped.starts_with("› ")
            || stripped.starts_with("▸ ")
            || stripped.starts_with("▶ ")
            || stripped.starts_with("● ")
            || stripped.starts_with("◉ ")
            || stripped.starts_with("○ ")
            || stripped.starts_with("◯ ")
            || stripped.starts_with("> ")
            || stripped.starts_with("☐ ")
            || stripped.starts_with("☑ ")
            || stripped.starts_with("✓ ")
            || stripped.starts_with("• ")
            || stripped.starts_with("[ ] ")
            || stripped.starts_with("[x] ")
            || stripped.starts_with("[X] ");
        let is_prompt_header = stripped.contains("needs information")
            || stripped.contains("Do you want")
            || stripped.contains("Do you trust")
            || stripped.contains("Allow ")
            || stripped.contains("Confirm ")
            || stripped.contains("Select ")
            || stripped.contains("Choose ")
            || stripped.contains("Requested by")
            || stripped.contains("Type here...");
        has_pointer || is_prompt_header
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectionFooterKind {
    ListNavigation,
    StrongBlockingDialog,
}

fn classify_selection_footer_line(line: &str) -> Option<SelectionFooterKind> {
    let lower = line.to_lowercase();
    // Never match Copilot CLI's normal idle composer status bar.
    if lower.contains("switch mode") || (lower.contains("/ commands") && lower.contains("? help")) {
        return None;
    }

    let has_esc = lower.contains("esc");
    let has_enter = lower.contains("enter");

    // Elicitation / ask_user form footer (`ctrl+d decline`) or explicit blocking confirmation
    // (`enter to submit · esc to cancel`, `enter Allow · esc Deny`, `enter open · esc cancel`,
    // `enter to authenticate · esc to cancel`, `enter Save · esc Discard`).
    let has_strong_confirm_action = lower.contains("decline")
        || lower.contains("accept")
        || lower.contains("confirm")
        || lower.contains("submit")
        || lower.contains("allow")
        || lower.contains("deny")
        || lower.contains("authenticate")
        || lower.contains("discard")
        || (lower.contains("open") && lower.contains("cancel"))
        || (lower.contains("save") && lower.contains("cancel"));
    if (lower.contains("ctrl+d") && lower.contains("decline"))
        || (has_enter && has_esc && has_strong_confirm_action)
    {
        return Some(SelectionFooterKind::StrongBlockingDialog);
    }

    let has_nav = lower.contains("↑/↓")
        || lower.contains("↑↓")
        || lower.contains("up/down")
        || lower.contains("←/→")
        || lower.contains("← →")
        || lower.contains("left/right");
    let has_action = lower.contains("select")
        || lower.contains("accept")
        || lower.contains("confirm")
        || lower.contains("choose")
        || lower.contains("decline")
        || lower.contains("navigate")
        || lower.contains(" nav")
        || lower.contains("toggle")
        || lower.contains("submit")
        || lower.contains("edit")
        || lower.contains("configure");

    if (has_nav && has_action) || (has_enter && has_esc && has_action) {
        return Some(SelectionFooterKind::ListNavigation);
    }

    // Number-range action footers such as `1-3 to authenticate · esc to cancel`
    // or `1-3 to delete · esc to cancel`.
    if has_esc
        && (lower.contains("to authenticate") || lower.contains("to delete"))
        && lower.contains("1-")
    {
        return Some(SelectionFooterKind::ListNavigation);
    }

    None
}

/// Detects whether the live terminal screen is currently rendering the Copilot CLI TUI
/// (as opposed to a plain shell). When Copilot CLI is active and `OSC 9;4` is `Idle`,
/// background TUI redraws (e.g. MCP connection updates, status bar refreshes, resize
/// repaints) must not trigger the PTY-bytes `is_active()` heuristic as `Processing`.
pub fn detect_copilot_tui_from_lines(lines: &[String]) -> bool {
    lines.iter().rev().take(12).any(|line| {
        let lower = line.to_lowercase();
        lower.contains("shift+tab switch mode")
            || lower.contains("type @ to mention")
            || (lower.contains("shift+tab") && lower.contains("plan"))
            || (lower.contains("/ commands") && lower.contains("? help"))
            || (lower.contains("@ files") && lower.contains("# issues"))
            || lower.contains("ctrl+c to exit")
            || lower.contains("ctrl+t") && lower.contains("reasoning")
    })
}
pub fn detect_model_name_from_lines(lines: &[String]) -> Option<String> {
    lines.iter().rev().take(8).find_map(|line| {
        let parts: Vec<&str> = line.split('·').map(str::trim).collect();
        if parts.len() < 3 {
            return None;
        }

        let usage = parts[parts.len() - 1];
        let usage = usage.strip_prefix('(')?.strip_suffix(')')?;
        if !usage.ends_with('%') || usage.len() < 2 {
            return None;
        }

        let reasoning = parts[parts.len() - 2].to_ascii_lowercase();
        if !matches!(
            reasoning.as_str(),
            "auto" | "low" | "medium" | "high" | "xhigh" | "extra high" | "minimal" | "max"
        ) {
            return None;
        }

        let model_segment = parts[parts.len() - 3];
        let model = model_segment.rsplit("  ").next().unwrap_or(model_segment).trim();
        if model.is_empty() || model.len() > 64 {
            return None;
        }
        Some(model.split_whitespace().collect::<Vec<_>>().join(" "))
    })
}

#[derive(Default)]
struct InputLineTracker {
    line: Vec<u8>,
    escape: InputEscapeState,
}

#[derive(Clone, Copy, Default)]
enum InputEscapeState {
    #[default]
    Ground,
    Escape,
    Csi,
}

impl InputLineTracker {
    fn feed(&mut self, bytes: &[u8]) -> Option<String> {
        let mut submitted = None;
        for &byte in bytes {
            match self.escape {
                InputEscapeState::Escape => {
                    self.escape = if byte == b'[' {
                        InputEscapeState::Csi
                    } else {
                        InputEscapeState::Ground
                    };
                }
                InputEscapeState::Csi => {
                    if (0x40..=0x7e).contains(&byte) {
                        self.escape = InputEscapeState::Ground;
                    }
                }
                InputEscapeState::Ground => match byte {
                    0x1b => self.escape = InputEscapeState::Escape,
                    b'\r' | b'\n' => {
                        submitted = Some(String::from_utf8_lossy(&self.line).trim().to_string());
                        self.line.clear();
                    }
                    0x03 | 0x15 => self.line.clear(),
                    0x08 | 0x7f => {
                        self.line.pop();
                    }
                    0x20..=0x7e | 0x80..=0xff if self.line.len() < 16 * 1024 => {
                        self.line.push(byte);
                    }
                    0x20..=0x7e | 0x80..=0xff => {}
                    _ => {}
                },
            }
        }
        submitted
    }

    fn clear(&mut self) {
        self.line.clear();
        self.escape = InputEscapeState::Ground;
    }
}


pub struct TerminalSession {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send>,
    reader: Receiver<Vec<u8>>,
    parser: vt100::Parser,
    query_tail: Vec<u8>,
    osc94_scanner: Osc94Scanner,
    osc94_state: Osc94State,
    last_osc94_at: Option<Instant>,
    last_interrupt_at: Option<Instant>,
    has_selecting_prompt: bool,
    is_copilot_tui_active: bool,
    color_scheme_reporting: bool,
    size: (u16, u16),
    started_at: Instant,
    last_submit_at: Option<Instant>,
    last_typing_at: Option<Instant>,
    last_output_at: Option<Instant>,
    active_since: Option<Instant>,
    exchange_busy: bool,
    exchange_completed: bool,
    input_tracker: InputLineTracker,
    pending_paste: Option<String>,
    last_submitted_input: Option<String>,
    conversation_reset_requested: bool,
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
        command.env("TERM_PROGRAM", "ghostty");
        command.env("COLORTERM", "truecolor");
        let colorfgbg = match effective_terminal_theme() {
            crate::model::ThemeMode::Dark => "15;0",
            crate::model::ThemeMode::Light => "0;15",
        };
        command.env("COLORFGBG", colorfgbg);
        if std::env::var_os("LANG").is_none() {
            command.env("LANG", "zh_CN.UTF-8");
        }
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
            query_tail: Vec::new(),
            osc94_scanner: Osc94Scanner::default(),
            osc94_state: Osc94State::Idle,
            last_osc94_at: None,
            last_interrupt_at: None,
            has_selecting_prompt: false,
            is_copilot_tui_active: false,
            color_scheme_reporting: false,
            size: (size.cols, size.rows),
            started_at: Instant::now(),
            last_submit_at: None,
            last_typing_at: None,
            last_output_at: None,
            active_since: None,
            exchange_busy: false,
            exchange_completed: false,
            input_tracker: InputLineTracker::default(),
            pending_paste: None,
            last_submitted_input: None,
            conversation_reset_requested: false,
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
        let result = self.send(&bytes);
        self.clear_title_candidate();
        result
    }

    pub fn notify_theme_changed(&mut self, mode: crate::model::ThemeMode) {
        if !self.color_scheme_reporting {
            return;
        }
        let seq: &[u8] = match mode {
            crate::model::ThemeMode::Dark => b"\x1b[?997;1n",
            crate::model::ThemeMode::Light => b"\x1b[?997;2n",
        };
        let _ = self.writer.write_all(seq);
        let _ = self.writer.flush();
    }

    pub fn poll(&mut self) -> Result<bool, String> {
        const MAX_POLL_BYTES_PER_FRAME: usize = 256 * 1024;
        let mut bytes_received = 0usize;
        let mut osc94_update = None;
        while bytes_received < MAX_POLL_BYTES_PER_FRAME {
            let Ok(bytes) = self.reader.try_recv() else {
                break;
            };
            bytes_received += bytes.len();
            let (latest_state, exchange_completed) = self
                .osc94_scanner
                .feed_with_exchange(&bytes, &mut self.exchange_busy);
            if let Some(state) = latest_state {
                osc94_update = Some(state);
            if exchange_completed {
                self.exchange_completed = true;
            }
            }
            self.parser.process(&bytes);
            let cursor_pos = self.parser.screen().cursor_position();
            let replies = extract_terminal_query_responses(
                &bytes,
                &mut self.query_tail,
                cursor_pos,
                &mut self.color_scheme_reporting,
                effective_terminal_theme(),
            );
            if !replies.is_empty() {
                for reply in replies {
                    let _ = self.writer.write_all(&reply);
                }
                let _ = self.writer.flush();
            }
        }
        let received = bytes_received > 0;

        let now = Instant::now();
        if let Some(state) = osc94_update {
            self.osc94_state = state;
            self.last_osc94_at = Some(now);
        }
        if received {
            self.refresh_selecting_prompt();
        }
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
            self.osc94_state = Osc94State::Idle;
            self.has_selecting_prompt = false;
            self.is_copilot_tui_active = false;
        }
        Ok(received)
    }

    fn refresh_selecting_prompt(&mut self) {
        let saved_scrollback = self.parser.screen().scrollback();
        if saved_scrollback > 0 {
            self.parser.screen_mut().set_scrollback(0);
        }
        let rows = self.size.1;
        let lines: Vec<String> = (0..rows).map(|r| self.row_text(r)).collect();
        if saved_scrollback > 0 {
            self.parser.screen_mut().set_scrollback(saved_scrollback);
        }
        self.has_selecting_prompt = detect_selecting_prompt_from_lines(&lines);
        self.is_copilot_tui_active = detect_copilot_tui_from_lines(&lines);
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

    pub fn session_status(&self) -> SessionStatus {
        if self.exit_status.is_some() {
            return SessionStatus::Ready;
        }
        if self.has_selecting_prompt {
            return SessionStatus::Selecting;
        }
        match self.osc94_state {
            Osc94State::Paused => return SessionStatus::Selecting,
            Osc94State::Busy => {
                // If user sent Ctrl+C and Copilot hasn't refreshed its ~5s OSC 9;4 heartbeat
                // within 6s, assume the process was interrupted without emitting 9;4;0.
                if let Some(int_at) = self.last_interrupt_at
                    && self.last_osc94_at.is_none_or(|osc_at| int_at > osc_at)
                    && int_at.elapsed() >= Duration::from_secs(6)
                {
                    return SessionStatus::Ready;
                }
                const BUSY_STALE_TIMEOUT: Duration = Duration::from_secs(30);
                let fresh_osc = self
                    .last_osc94_at
                    .is_some_and(|t| t.elapsed() < BUSY_STALE_TIMEOUT);
                let fresh_output = self
                    .last_output_at
                    .is_some_and(|t| t.elapsed() < BUSY_STALE_TIMEOUT);
                return if fresh_osc || fresh_output {
                    SessionStatus::Processing
                } else {
                    SessionStatus::Ready
                };
            }
            Osc94State::Idle => {
                // Inside Copilot CLI's TUI, OSC 9;4 is the authoritative busy signal:
                // background status/MCP/git redraws while idle must stay Ready even before
                // the first prompt has ever emitted an OSC 9;4 sequence.
                if self.is_copilot_tui_active {
                    return SessionStatus::Ready;
                }
                // If OSC 9;4;0 explicitly cleared this turn after the last submit, trust it.
                // Otherwise (e.g. plain shell or after exiting Copilot CLI), fall back to is_active().
                if let (Some(osc_at), Some(sub_at)) = (self.last_osc94_at, self.last_submit_at)
                    && osc_at >= sub_at
                {
                    return SessionStatus::Ready;
                }
            }
        }
        if self.is_active() {
            SessionStatus::Processing
        } else {
            SessionStatus::Ready
        }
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
        self.refresh_selecting_prompt();
        Ok(())
    }

    pub fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        if self.pending_paste.is_some() {
            if bytes.contains(&b'\r') || bytes.contains(&b'\n') {
                if let Some(input) = self.pending_paste.take() {
                    self.input_tracker.clear();
                    self.record_submitted_input(input);
                }
            } else if bytes.contains(&0x03) {
                self.pending_paste = None;
                self.input_tracker.clear();
            }
        } else {
            if let Some(input) = self.input_tracker.feed(bytes) {
                self.record_submitted_input(input);
            }
        }
        self.write_bytes(bytes)
    }

    fn record_submitted_input(&mut self, input: String) {
        let input = input.trim();
        if input.is_empty() {
            return;
        }
        if is_clear_conversation_command(input) {
            self.conversation_reset_requested = true;
            self.last_submitted_input = None;
        } else {
            self.last_submitted_input = Some(input.to_string());
        }
    }

    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        if self.parser.screen().scrollback() > 0 {
            self.parser.screen_mut().set_scrollback(0);
        }
        let now = Instant::now();
        if bytes.contains(&0x03) {
            self.last_interrupt_at = Some(now);
        }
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

    pub fn scrollback_offset(&self) -> usize {
        self.parser.screen().scrollback()
    }

    pub fn scroll_lines(&mut self, delta: isize) {
        let current = self.parser.screen().scrollback() as isize;
        let next = (current + delta).clamp(0, 2_000) as usize;
        self.parser.screen_mut().set_scrollback(next);
    }

    pub fn reset_scrollback(&mut self) {
        self.parser.screen_mut().set_scrollback(0);
    }

    pub fn row_text(&self, row: u16) -> String {
        let screen = self.parser.screen();
        let cols = self.size.0;
        let mut out = String::with_capacity(cols as usize);
        for col in 0..cols {
            let Some(cell) = screen.cell(row, col) else {
                break;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            if cell.has_contents() {
                out.push_str(cell.contents());
            } else {
                out.push(' ');
            }
        }
        out
    }
    pub fn current_model_name(&mut self) -> Option<String> {
        let saved_scrollback = self.parser.screen().scrollback();
        if saved_scrollback > 0 {
            self.parser.screen_mut().set_scrollback(0);
        }
        let rows = self.size.1;
        let lines: Vec<String> = (0..rows).map(|row| self.row_text(row)).collect();
        if saved_scrollback > 0 {
            self.parser.screen_mut().set_scrollback(saved_scrollback);
        }
        detect_model_name_from_lines(&lines)
    }


    /// Finds case-insensitive matches on the currently visible screen rows.
    /// Returns `(row, start_col, end_col_exclusive)` in 0-based grid columns.
    pub fn search_visible_matches(&self, query: &str) -> Vec<(u16, u16, u16)> {
        let q = query.trim();
        if q.is_empty() {
            return Vec::new();
        }
        let q_lower = q.to_lowercase();
        let screen = self.parser.screen();
        let cols = self.size.0;
        let rows = self.size.1;
        let mut matches = Vec::new();

        for row in 0..rows {
            // Map each byte offset in the row string to its grid column.
            let mut row_str = String::with_capacity(cols as usize);
            let mut col_for_char: Vec<(u16, u16)> = Vec::with_capacity(cols as usize);
            for col in 0..cols {
                let Some(cell) = screen.cell(row, col) else {
                    break;
                };
                if cell.is_wide_continuation() {
                    continue;
                }
                let span = if cell.is_wide() { 2 } else { 1 };
                let s = if cell.has_contents() {
                    cell.contents()
                } else {
                    " "
                };
                for ch in s.chars() {
                    row_str.push(ch);
                    col_for_char.push((col, col.saturating_add(span)));
                }
            }
            let row_lower = row_str.to_lowercase();
            let row_chars: Vec<char> = row_lower.chars().collect();
            let q_chars: Vec<char> = q_lower.chars().collect();
            if q_chars.is_empty() || q_chars.len() > row_chars.len() {
                continue;
            }
            let mut i = 0;
            while i + q_chars.len() <= row_chars.len() {
                if row_chars[i..i + q_chars.len()] == q_chars[..] {
                    if let (Some(&(start_col, _)), Some(&(_, end_col))) =
                        (col_for_char.get(i), col_for_char.get(i + q_chars.len() - 1))
                    {
                        matches.push((row, start_col, end_col.min(cols)));
                    }
                    i += q_chars.len();
                } else {
                    i += 1;
                }
            }
        }
        matches
    }

    /// Scans scrollback offsets for a match when cycling past the current screen.
    /// `older = true` searches further back in history (larger scrollback offset);
    /// `older = false` searches toward live output (smaller scrollback offset).
    pub fn scroll_to_next_match(&mut self, query: &str, older: bool) -> bool {
        let q = query.trim();
        if q.is_empty() {
            return false;
        }
        let current = self.parser.screen().scrollback();
        let step = (self.size.1 / 2).max(1) as usize;
        if older {
            let mut offset = current.saturating_add(step);
            while offset <= 2_000 {
                self.parser.screen_mut().set_scrollback(offset);
                let actual = self.parser.screen().scrollback();
                if actual == current || actual < offset && offset > step {
                    // Reached top of scrollback buffer; still check once
                    let found = !self.search_visible_matches(q).is_empty();
                    if found {
                        return true;
                    }
                    break;
                }
                if !self.search_visible_matches(q).is_empty() {
                    return true;
                }
                offset = offset.saturating_add(step);
            }
            self.parser.screen_mut().set_scrollback(current);
            false
        } else {
            let mut offset = current;
            while offset > 0 {
                offset = offset.saturating_sub(step);
                self.parser.screen_mut().set_scrollback(offset);
                if !self.search_visible_matches(q).is_empty() {
                    return true;
                }
            }
            self.parser.screen_mut().set_scrollback(current);
            false
        }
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

    pub fn bracketed_paste(&self) -> bool {
        self.parser.screen().bracketed_paste()
    }

    pub fn send_paste(&mut self, text: &str) -> Result<(), String> {
        if text.is_empty() {
            return Ok(());
        }
        let bytes = encode_paste_bytes(text, self.bracketed_paste());
        self.pending_paste = Some(text.to_string());
        match self.write_bytes(&bytes) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.pending_paste = None;
                Err(error)
            }
        }
    }

    pub fn plain_contents(&self) -> String {
        self.parser.screen().contents()
    }
    pub fn take_last_submitted_input(&mut self) -> Option<String> {
        self.last_submitted_input.take()
    }

    pub fn take_conversation_reset_requested(&mut self) -> bool {
        std::mem::take(&mut self.conversation_reset_requested)
    }

    pub fn take_exchange_completed(&mut self) -> bool {
        std::mem::take(&mut self.exchange_completed)
    }

    pub fn clear_title_candidate(&mut self) {
        self.last_submitted_input = None;
    }


    pub fn cell(&self, row: u16, col: u16) -> Option<&vt100::Cell> {
        self.parser.screen().cell(row, col)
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
    if let Some(prompt) = initial_prompt {
        let sanitized: String = prompt
            .chars()
            .filter_map(|c| match c {
                '\r' | '\n' | '\t' => Some(' '),
                c if c.is_control() => None,
                c => Some(c),
            })
            .collect();
        let trimmed = sanitized.trim();
        if !trimmed.is_empty() {
            let escaped = trimmed.replace('\'', "'\\''");
            parts.push("-i".to_string());
            parts.push(format!("'{escaped}'"));
        }
    }
    parts.join(" ")
}

pub fn encode_paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    if !bracketed {
        return text.as_bytes().to_vec();
    }
    let sanitized = text.replace("\x1b[201~", "");
    let mut out = Vec::with_capacity(sanitized.len() + 12);
    out.extend_from_slice(b"\x1b[200~");
    out.extend_from_slice(sanitized.as_bytes());
    out.extend_from_slice(b"\x1b[201~");
    out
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

pub fn char_display_width(ch: char) -> usize {
    let cp = ch as u32;
    let is_wide = matches!(
        cp,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x2FFFD
            | 0x30000..=0x3FFFD
    );
    if is_wide { 2 } else { 1 }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalCellStyle {
    pub foreground: Color32,
    pub background: Color32,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
}

pub fn effective_terminal_theme() -> crate::model::ThemeMode {
    if crate::theme::is_mobile_mode() {
        crate::model::ThemeMode::Dark
    } else {
        crate::theme::current_mode()
    }
}

pub fn terminal_cell_style(
    cell: &vt100::Cell,
    default_foreground: Color32,
    default_background: Color32,
) -> TerminalCellStyle {
    let mut foreground = terminal_color(cell.fgcolor(), default_foreground);
    let mut background = terminal_color(cell.bgcolor(), default_background);
    if cell.inverse() {
        std::mem::swap(&mut foreground, &mut background);
    }
    TerminalCellStyle {
        foreground,
        background,
        bold: cell.bold(),
        dim: cell.dim(),
        italic: cell.italic(),
        underline: cell.underline(),
    }
}

fn extract_terminal_query_responses(
    chunk: &[u8],
    tail: &mut Vec<u8>,
    cursor_pos: (u16, u16),
    color_scheme_reporting: &mut bool,
    mode: crate::model::ThemeMode,
) -> Vec<Vec<u8>> {
    const OSC_10_BEL: &[u8] = b"\x1b]10;?\x07";
    const OSC_10_ST: &[u8] = b"\x1b]10;?\x1b\\";
    const OSC_11_BEL: &[u8] = b"\x1b]11;?\x07";
    const OSC_11_ST: &[u8] = b"\x1b]11;?\x1b\\";
    const DA1_SHORT: &[u8] = b"\x1b[c";
    const DA1_ZERO: &[u8] = b"\x1b[0c";
    const DSR_CURSOR: &[u8] = b"\x1b[6n";
    const DSR_COLOR_SCHEME: &[u8] = b"\x1b[?996n";
    const DECSET_2031: &[u8] = b"\x1b[?2031h";
    const DECRST_2031: &[u8] = b"\x1b[?2031l";
    const DECRQM_2031: &[u8] = b"\x1b[?2031$p";

    const QUERIES: [&[u8]; 11] = [
        OSC_10_ST,
        OSC_10_BEL,
        OSC_11_ST,
        OSC_11_BEL,
        DA1_ZERO,
        DA1_SHORT,
        DSR_CURSOR,
        DSR_COLOR_SCHEME,
        DECSET_2031,
        DECRST_2031,
        DECRQM_2031,
    ];

    let palette = crate::theme::ThemePalette::for_mode(mode);

    let mut buf = Vec::with_capacity(tail.len() + chunk.len());
    buf.extend_from_slice(tail);
    buf.extend_from_slice(chunk);
    tail.clear();

    let mut replies = Vec::new();
    let mut i = 0;
    while i < buf.len() {
        if buf[i] != 0x1b {
            i += 1;
            continue;
        }
        let rest = &buf[i..];
        if rest.starts_with(OSC_10_ST) {
            let fg = palette.text_primary;
            replies.push(
                format!(
                    "\x1b]10;rgb:{:02x}{:02x}/{:02x}{:02x}/{:02x}{:02x}\x1b\\",
                    fg.r(),
                    fg.r(),
                    fg.g(),
                    fg.g(),
                    fg.b(),
                    fg.b()
                )
                .into_bytes(),
            );
            i += OSC_10_ST.len();
        } else if rest.starts_with(OSC_10_BEL) {
            let fg = palette.text_primary;
            replies.push(
                format!(
                    "\x1b]10;rgb:{:02x}{:02x}/{:02x}{:02x}/{:02x}{:02x}\x1b\\",
                    fg.r(),
                    fg.r(),
                    fg.g(),
                    fg.g(),
                    fg.b(),
                    fg.b()
                )
                .into_bytes(),
            );
            i += OSC_10_BEL.len();
        } else if rest.starts_with(OSC_11_ST) {
            let bg = palette.bg_terminal;
            replies.push(
                format!(
                    "\x1b]11;rgb:{:02x}{:02x}/{:02x}{:02x}/{:02x}{:02x}\x1b\\",
                    bg.r(),
                    bg.r(),
                    bg.g(),
                    bg.g(),
                    bg.b(),
                    bg.b()
                )
                .into_bytes(),
            );
            i += OSC_11_ST.len();
        } else if rest.starts_with(OSC_11_BEL) {
            let bg = palette.bg_terminal;
            replies.push(
                format!(
                    "\x1b]11;rgb:{:02x}{:02x}/{:02x}{:02x}/{:02x}{:02x}\x1b\\",
                    bg.r(),
                    bg.r(),
                    bg.g(),
                    bg.g(),
                    bg.b(),
                    bg.b()
                )
                .into_bytes(),
            );
            i += OSC_11_BEL.len();
        } else if rest.starts_with(DA1_ZERO) {
            replies.push(b"\x1b[?62;22c".to_vec());
            i += DA1_ZERO.len();
        } else if rest.starts_with(DA1_SHORT) {
            replies.push(b"\x1b[?62;22c".to_vec());
            i += DA1_SHORT.len();
        } else if rest.starts_with(DSR_CURSOR) {
            let row = u32::from(cursor_pos.0) + 1;
            let col = u32::from(cursor_pos.1) + 1;
            replies.push(format!("\x1b[{row};{col}R").into_bytes());
            i += DSR_CURSOR.len();
        } else if rest.starts_with(DSR_COLOR_SCHEME) {
            let reply = match mode {
                crate::model::ThemeMode::Dark => b"\x1b[?997;1n".to_vec(),
                crate::model::ThemeMode::Light => b"\x1b[?997;2n".to_vec(),
            };
            replies.push(reply);
            i += DSR_COLOR_SCHEME.len();
        } else if rest.starts_with(DECSET_2031) {
            *color_scheme_reporting = true;
            i += DECSET_2031.len();
        } else if rest.starts_with(DECRST_2031) {
            *color_scheme_reporting = false;
            i += DECRST_2031.len();
        } else if rest.starts_with(DECRQM_2031) {
            let reply = if *color_scheme_reporting {
                b"\x1b[?2031;1$y".to_vec()
            } else {
                b"\x1b[?2031;2$y".to_vec()
            };
            replies.push(reply);
            i += DECRQM_2031.len();
        } else if QUERIES
            .iter()
            .any(|pattern| rest.len() < pattern.len() && pattern.starts_with(rest))
        {
            tail.extend_from_slice(rest);
            break;
        } else {
            i += 1;
        }
    }

    replies
}

fn terminal_color(color: vt100::Color, default: Color32) -> Color32 {
    match color {
        vt100::Color::Default => default,
        vt100::Color::Idx(index) => indexed_color(index),
        vt100::Color::Rgb(red, green, blue) => Color32::from_rgb(red, green, blue),
    }
}

fn indexed_color(index: u8) -> Color32 {
    if index < 16 {
        const DARK_COLORS: [Color32; 16] = [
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
        // Apple macOS soft-light terminal ANSI palette tuned for #f6f6f8 canvas
        const LIGHT_COLORS: [Color32; 16] = [
            Color32::from_rgb(24, 25, 28),
            Color32::from_rgb(196, 44, 38),
            Color32::from_rgb(28, 128, 52),
            Color32::from_rgb(148, 92, 0),
            Color32::from_rgb(0, 96, 196),
            Color32::from_rgb(128, 58, 162),
            Color32::from_rgb(10, 114, 130),
            Color32::from_rgb(104, 107, 117),
            Color32::from_rgb(85, 88, 97),
            Color32::from_rgb(212, 58, 50),
            Color32::from_rgb(38, 148, 64),
            Color32::from_rgb(174, 106, 0),
            Color32::from_rgb(0, 114, 240),
            Color32::from_rgb(154, 78, 190),
            Color32::from_rgb(16, 138, 158),
            Color32::from_rgb(52, 54, 61),
        ];
        let palette = match effective_terminal_theme() {
            crate::model::ThemeMode::Dark => &DARK_COLORS,
            crate::model::ThemeMode::Light => &LIGHT_COLORS,
        };
        return palette[index as usize];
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
        InputLineTracker, Osc94Scanner, Osc94State, TerminalSession, build_copilot_launch_command,
        detect_model_name_from_lines,
        build_selection_delete_bytes, detect_copilot_tui_from_lines,
        detect_selecting_prompt_from_lines, encode_mouse_event, extract_terminal_query_responses,
        is_clear_conversation_command, terminal_cell_style, terminal_key_bytes,
    };
    use crate::model::SessionMode;
    #[test]
    fn input_line_tracker_captures_prompts_and_slash_clear() {
        let mut tracker = InputLineTracker::default();
        assert_eq!(
            tracker.feed(b"fix the login flow\r"),
            Some("fix the login flow".to_string())
        );

        assert_eq!(
            tracker.feed(b"\x1b[200~/clear\x1b[201~\r"),
            Some("/clear".to_string())
        );
        assert_eq!(tracker.feed(b"/cler\x7far\r"), Some("/clear".to_string()));
    }

    #[test]
    fn osc_progress_marks_exchange_complete_even_when_signals_share_a_chunk() {
        let mut scanner = Osc94Scanner::default();
        let mut exchange_busy = false;
        let (latest, completed) = scanner.feed_with_exchange(
            b"\x1b]9;4;1\x07response\x1b]9;4;0\x07",
            &mut exchange_busy,
        );

        assert_eq!(latest, Some(Osc94State::Idle));
        assert!(completed);
        assert!(!exchange_busy);
    }

    #[test]
    fn detects_only_the_copilot_clear_command() {
        assert!(is_clear_conversation_command("  /clear  "));
        assert!(!is_clear_conversation_command("/clear now"));
        assert!(!is_clear_conversation_command("clear"));
    }

    #[test]
    fn extracts_model_name_from_copilot_status_footer() {
        let footer = vec![
            " Assistant response".to_string(),
            " ← open sidebar · Interactive · Manual Approval   GPT-6 Luna · Medium · (0%)"
                .to_string(),
        ];
        assert_eq!(
            detect_model_name_from_lines(&footer).as_deref(),
            Some("GPT-6 Luna")
        );

        let footer = vec![
            " ┃ ".to_string(),
            " Autopilot · Allow All · ◉ Working   Gemini 4 Neon · High · (58%)".to_string(),
        ];
        assert_eq!(
            detect_model_name_from_lines(&footer).as_deref(),
            Some("Gemini 4 Neon")
        );
    }

    #[test]

    #[test]
    fn detects_ask_user_unnumbered_selection_prompt_and_ignores_idle_prompt() {
        let ask_user_screen: Vec<String> = vec![
            "────────────────────────────────────────────────────────".into(),
            "Copilot needs information.".into(),
            "为了按你的目标制定计划，请先选产品方向和首发平台。".into(),
            "".into(),
            "软件类型  首发平台  核心需求".into(),
            "".into(),
            "软件类型：".into(),
            "❯ 问卷调研：创建问卷、收集回答、查看统计".into(),
            "  研究工作台：收集资料、整理分析、输出报告".into(),
            "  其他，请说明".into(),
            "  Other (type your answer)".into(),
            "".into(),
            "↑/↓ select · enter accept · tab next · ctrl+d decline · esc cancel".into(),
            "────────────────────────────────────────────────────────".into(),
        ];
        assert!(detect_selecting_prompt_from_lines(&ask_user_screen));

        let idle_screen: Vec<String> = vec![
            "Done! Everything is updated.".into(),
            "────────────────────────────────────────────────────────".into(),
            "❯  Type @ to mention files, # for issues/PRs, / for commands".into(),
            "────────────────────────────────────────────────────────".into(),
            " shift+tab switch mode · ctrl+c to exit".into(),
        ];
        assert!(!detect_selecting_prompt_from_lines(&idle_screen));
        assert!(detect_copilot_tui_from_lines(&idle_screen));

        let plain_shell: Vec<String> = vec![
            "sm4884@mac wave-native % cargo build".into(),
            "   Compiling fun-copilot-cli v0.1.1".into(),
        ];
        assert!(!detect_copilot_tui_from_lines(&plain_shell));

        let numbered_permission: Vec<String> = vec![
            "Allow running command `cargo test`?".into(),
            "❯ 1. Yes".into(),
            "  2. Yes, and approve for this session".into(),
            "  3. No".into(),
        ];
        assert!(detect_selecting_prompt_from_lines(&numbered_permission));

        let multiselect_with_status_footer: Vec<String> = vec![
            "Select target platforms:".into(),
            "❯ ☑ macOS".into(),
            "  ☐ Windows".into(),
            "  ☐ Linux".into(),
            "↑/↓ navigate · space toggle · enter submit · esc cancel".into(),
            "────────────────────────────────────────────────────────".into(),
            "~/AIProjects/aaaaaa [main]".into(),
            "claude-sonnet-4 · 12% context".into(),
        ];
        assert!(detect_selecting_prompt_from_lines(
            &multiselect_with_status_footer
        ));

        // Freeform MCP elicitation / ask_user text input (no list pointer, custom server name)
        let freeform_elicitation: Vec<String> = vec![
            "GitHub needs information.".into(),
            "Enter the target repository name:".into(),
            "│ my-repo█".into(),
            "enter accept · ctrl+d decline · esc cancel".into(),
        ];
        assert!(detect_selecting_prompt_from_lines(&freeform_elicitation));

        // URL / OAuth confirmation dialog
        let url_open_dialog: Vec<String> = vec![
            "Open browser to authenticate with Figma?".into(),
            "https://www.figma.com/oauth".into(),
            "enter open · esc cancel".into(),
        ];
        assert!(detect_selecting_prompt_from_lines(&url_open_dialog));

        // Direct Allow / Deny confirmation popup
        let allow_deny_dialog: Vec<String> = vec![
            "bash: npm install".into(),
            "Requested by agent".into(),
            "enter Allow · esc Deny".into(),
        ];
        assert!(detect_selecting_prompt_from_lines(&allow_deny_dialog));

        // Horizontal arrow selector + Copilot's ✓/• checkbox glyphs
        let horizontal_and_check_list: Vec<String> = vec![
            "Select an IDE workspace to connect to:".into(),
            "✓ wave-native".into(),
            "• other-workspace".into(),
            "←/→ to navigate · enter to select · esc to cancel".into(),
        ];
        assert!(detect_selecting_prompt_from_lines(
            &horizontal_and_check_list
        ));
    }

    #[test]
    fn parses_osc_9_4_progress_sequences_across_chunks() {
        let mut scanner = Osc94Scanner::default();

        // Non-9;4 OSC sequences (e.g. window title) are ignored
        assert_eq!(scanner.feed(b"\x1b]0;GitHub Copilot\x07"), None);

        // BEL-terminated indeterminate busy (Copilot CLI processing)
        assert_eq!(scanner.feed(b"hello\x1b]9;4;3;0\x07world"), Some(Osc94State::Busy));

        // ST-terminated cleared (Copilot CLI ready)
        assert_eq!(scanner.feed(b"\x1b]9;4;0;0\x1b\\"), Some(Osc94State::Idle));

        // Split across multiple PTY read chunks
        assert_eq!(scanner.feed(b"prefix\x1b]9;"), None);
        assert_eq!(scanner.feed(b"4;4;50"), None);
        assert_eq!(scanner.feed(b"\x1b"), None);
        assert_eq!(scanner.feed(b"\\suffix"), Some(Osc94State::Paused));

        // Multiple sequences in one chunk yield the latest state
        assert_eq!(
            scanner.feed(b"\x1b]9;4;1;40\x07\x1b]9;4;0;0\x07"),
            Some(Osc94State::Idle)
        );
    }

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

        let sanitized = build_copilot_launch_command(
            SessionMode::default(),
            Some("line1\r\nline2\x03\x1b[31m"),
        );
        assert_eq!(sanitized, "copilot --autopilot --allow-all -i 'line1  line2[31m'");
    }

    #[test]
    fn maps_vt100_foreground_background_and_text_attributes() {
        let mut parser = vt100::Parser::new(
            std::num::NonZeroU16::new(1).unwrap(),
            std::num::NonZeroU16::new(4).unwrap(),
            0,
        );
        parser.process(b"\x1b[38;2;12;34;56;48;5;160;1;3;4mX");
        let cell = parser.screen().cell(0, 0).unwrap();
        let style = terminal_cell_style(cell, Color32::WHITE, Color32::BLACK);

        assert_eq!(style.foreground, Color32::from_rgb(12, 34, 56));
        assert_eq!(style.background, Color32::from_rgb(215, 0, 0));
        assert!(style.bold);
        assert!(style.italic);
        assert!(style.underline);
    }

    #[test]
    fn inverse_video_swaps_default_foreground_and_background() {
        let mut parser = vt100::Parser::new(
            std::num::NonZeroU16::new(1).unwrap(),
            std::num::NonZeroU16::new(4).unwrap(),
            0,
        );
        parser.process(b"\x1b[7mX");
        let style = terminal_cell_style(
            parser.screen().cell(0, 0).unwrap(),
            Color32::WHITE,
            Color32::BLACK,
        );

        assert_eq!(style.foreground, Color32::BLACK);
        assert_eq!(style.background, Color32::WHITE);
    }

    #[test]
    fn responds_to_osc_color_da1_and_dsr_queries_across_chunks() {
        let mut tail = Vec::new();
        let mut reporting = false;
        let replies = extract_terminal_query_responses(
            b"\x1b]10;?\x07\x1b]11;?\x1b\\\x1b[c\x1b[?2031$p\x1b[?2031h\x1b[?996n\x1b[6",
            &mut tail,
            (4, 9),
            &mut reporting,
            crate::model::ThemeMode::Dark,
        );
        assert!(reporting);
        assert_eq!(
            replies,
            vec![
                b"\x1b]10;rgb:e8e8/eaea/eded\x1b\\".to_vec(),
                b"\x1b]11;rgb:0c0c/0d0d/0f0f\x1b\\".to_vec(),
                b"\x1b[?62;22c".to_vec(),
                b"\x1b[?2031;2$y".to_vec(),
                b"\x1b[?997;1n".to_vec(),
            ]
        );
        assert_eq!(tail, b"\x1b[6");

        let replies2 = extract_terminal_query_responses(
            b"n\x1b[?2031$p\x1b[?996n",
            &mut tail,
            (4, 9),
            &mut reporting,
            crate::model::ThemeMode::Light,
        );
        assert_eq!(
            replies2,
            vec![
                b"\x1b[5;10R".to_vec(),
                b"\x1b[?2031;1$y".to_vec(),
                b"\x1b[?997;2n".to_vec(),
            ]
        );
        assert!(tail.is_empty());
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
            if terminal.plain_contents().contains("WAVE_NATIVE_PTY_OK") {
                assert!(terminal.cursor_position().is_some());
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }

        panic!("shell output did not reach the terminal screen");
    }
}
