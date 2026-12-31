//! Native GTK 4 + Cairo zero-copy VT100 / xterm-256color / 24-bit truecolor terminal canvas
//! driving either `tb-pty::LocalPtySession` or `runtime::LiveSshHandle` over `tb_term::TerminalEmulator`.
//! Matches `apple/Sources/TermBaseMac/NativeTerminalCanvas.swift` and `windows/TermBase.WinUI/Controls/NativeTerminalCanvas.cs` 1:1.

#![cfg(feature = "gtk4-ui")]

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gtk4::cairo;
use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use tb_core::{Protocol, ThemeVariant};
use tb_pty::LocalPtySession;
use tb_term::{TerminalDimensions, TerminalEmulator, cell_flags, color_mode};

use crate::runtime::LiveSshHandle;

const ANSI_16: [u32; 16] = [
    0x001E_1E1E,
    0x00E5_484D,
    0x0022_C55E,
    0x00D9_7706,
    0x003B_82F6,
    0x00A8_55F7,
    0x0006_B6D4,
    0x00D4_D4D4,
    0x0066_6666,
    0x00FF_6B6E,
    0x004A_DE80,
    0x00FB_BF24,
    0x0060_A5FA,
    0x00C0_84FC,
    0x0022_D3EE,
    0x00FF_FFFF,
];

// Match macOS & Windows 1:1 (13.0px monospace, 18.5px line height, 12x10 padding)
const FONT_SIZE_PX: f64 = 13.0;
const CELL_H: f64 = 18.5;
const PAD_X: f64 = 12.0;
const PAD_Y: f64 = 10.0;

/// Live I/O backend behind a GTK 4 terminal pane.
enum LinuxTerminalBackend {
    LocalPty(LocalPtySession),
    Ssh(LiveSshHandle),
    NoticeOnly,
}

impl LinuxTerminalBackend {
    pub fn read_chunk(&self, buf: &mut [u8]) -> usize {
        match self {
            Self::LocalPty(pty) => pty.read_nonblocking(buf).unwrap_or(0),
            Self::Ssh(ssh) => ssh.read_nonblocking(buf),
            Self::NoticeOnly => 0,
        }
    }

    pub fn write(&self, data: &[u8]) {
        match self {
            Self::LocalPty(pty) => {
                let _ = pty.write_all(data);
            }
            Self::Ssh(ssh) => ssh.write(data),
            Self::NoticeOnly => {}
        }
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        match self {
            Self::LocalPty(pty) => {
                let _ = pty.resize(cols, rows);
            }
            Self::Ssh(ssh) => ssh.resize(cols, rows),
            Self::NoticeOnly => {}
        }
    }

    pub fn close(&self) {
        if let Self::Ssh(ssh) = self {
            ssh.close();
        }
    }
}

/// Interactive GTK 4 terminal pane widget with Cairo cell-grid rendering and full VT100 keyboard input.
#[derive(Clone)]
pub struct NativeTerminalPane {
    pub widget: gtk4::DrawingArea,
    backend: Rc<LinuxTerminalBackend>,
    theme: Rc<Cell<ThemeVariant>>,
    alive: Rc<Cell<bool>>,
}

impl NativeTerminalPane {
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        clippy::similar_names
    )]
    pub fn new(
        rt: &tokio::runtime::Runtime,
        proto: Protocol,
        address: &str,
        port: u16,
        username: &str,
        password: Option<String>,
        key_pem: Option<String>,
        kh_path: PathBuf,
        initial_theme: ThemeVariant,
        on_fingerprint: Rc<dyn Fn(String)>,
        on_dims: Rc<dyn Fn(u16, u16)>,
        on_closed: Rc<dyn Fn(Option<String>)>,
    ) -> Self {
        let initial_dims = TerminalDimensions::new(100, 32).unwrap_or(TerminalDimensions {
            cols: 100,
            rows: 32,
        });
        let mut emulator = TerminalEmulator::new(initial_dims);

        let backend = match proto {
            Protocol::LocalPty => match LocalPtySession::spawn(None, 100, 32) {
                Ok(pty) => LinuxTerminalBackend::LocalPty(pty),
                Err(err) => {
                    emulator.feed(
                        format!("\x1B[38;2;229;72;77mFailed to spawn local PTY: {err}\r\n\x1B[0m")
                            .as_bytes(),
                    );
                    LinuxTerminalBackend::NoticeOnly
                }
            },
            Protocol::Ssh => {
                let eff_port = if port == 0 { 22 } else { port };
                let eff_user = if username.trim().is_empty() {
                    std::env::var("USER").unwrap_or_else(|_| "root".to_owned())
                } else {
                    username.to_owned()
                };
                emulator.feed(
                    format!(
                        "\x1B[38;2;142;142;142mConnecting SSHv2 to {eff_user}@{address}:{eff_port}…\r\n\x1B[0m"
                    )
                    .as_bytes(),
                );
                LinuxTerminalBackend::Ssh(LiveSshHandle::open(
                    rt,
                    address.to_owned(),
                    eff_port,
                    eff_user,
                    password,
                    key_pem,
                    100,
                    32,
                    kh_path,
                ))
            }
            other => {
                emulator.feed(
                    format!(
                        "\x1B[38;2;217;119;6mProtocol {other:?} configured for {address}.\r\nUse `termbase` CLI for external SSM/kubectl/Mosh/Serial attach.\r\n\x1B[0m"
                    )
                    .as_bytes(),
                );
                LinuxTerminalBackend::NoticeOnly
            }
        };

        let backend = Rc::new(backend);
        let emu = Rc::new(RefCell::new(emulator));
        let theme = Rc::new(Cell::new(initial_theme));
        let alive = Rc::new(Cell::new(true));
        let dims = Rc::new(Cell::new((100u16, 32u16)));
        let cell_w_rc = Rc::new(Cell::new(7.8_f64));
        let sel_start: Rc<Cell<Option<(usize, usize)>>> = Rc::new(Cell::new(None));
        let sel_end: Rc<Cell<Option<(usize, usize)>>> = Rc::new(Cell::new(None));

        let area = gtk4::DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .focusable(true)
            .can_focus(true)
            .build();

        // Draw cell grid via Cairo (crisp subpixel/slight-hinted 13.0px monospace, exact measured cell advance)
        {
            let emu_d = Rc::clone(&emu);
            let bk_d = Rc::clone(&backend);
            let dims_d = Rc::clone(&dims);
            let on_dims_d = Rc::clone(&on_dims);
            let cell_w_d = Rc::clone(&cell_w_rc);
            let theme_d = Rc::clone(&theme);
            let sel_s = Rc::clone(&sel_start);
            let sel_e = Rc::clone(&sel_end);
            area.set_draw_func(move |widget, cr, width, height| {
                let is_dark = theme_d.get() == ThemeVariant::Dark;
                let (bg_r, bg_g, bg_b) = if is_dark {
                    (30.0 / 255.0, 30.0 / 255.0, 30.0 / 255.0)
                } else {
                    (1.0, 1.0, 1.0)
                };
                let default_fg = if is_dark { 0x00E5_E5E5 } else { 0x001A_1A1A };
                let default_bg = if is_dark { 0x001E_1E1E } else { 0x00FF_FFFF };

                cr.set_source_rgb(bg_r, bg_g, bg_b);
                let _ = cr.paint();

                if let Ok(mut fopts) = cairo::FontOptions::new() {
                    fopts.set_antialias(cairo::Antialias::Subpixel);
                    fopts.set_hint_style(cairo::HintStyle::Slight);
                    cr.set_font_options(&fopts);
                }

                // Measure true glyph advance of the resolved monospace font at 13.0px (matches macOS & Windows 1:1)
                cr.select_font_face(
                    "monospace",
                    cairo::FontSlant::Normal,
                    cairo::FontWeight::Normal,
                );
                cr.set_font_size(FONT_SIZE_PX);
                let measured_w = cr
                    .text_extents("MMMMMMMMMM")
                    .ok()
                    .map_or(7.8, |te| (te.x_advance() / 10.0).max(6.5));
                let text_baseline = cr.font_extents().ok().map_or(13.5, |fe| {
                    ((CELL_H - fe.height()).max(0.0) * 0.5) + fe.ascent()
                });
                let prev_w = cell_w_d.get();
                if (measured_w - prev_w).abs() > 0.05 {
                    cell_w_d.set(measured_w);
                    let uw = (f64::from(width) - PAD_X * 2.0).max(20.0);
                    let uh = (f64::from(height) - PAD_Y * 2.0).max(20.0);
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let new_cols = ((uw / measured_w) as u16).clamp(20, 400);
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let new_rows = ((uh / CELL_H) as u16).clamp(6, 160);
                    if dims_d.get() != (new_cols, new_rows) {
                        dims_d.set((new_cols, new_rows));
                        if let Ok(nd) = TerminalDimensions::new(new_cols, new_rows) {
                            emu_d.borrow_mut().resize(nd);
                        }
                        bk_d.resize(new_cols, new_rows);
                        on_dims_d(new_cols, new_rows);
                    }
                }
                let cell_w = cell_w_d.get();

                // Check if bold advance differs from regular so bold runs NEVER drift/overlap!
                cr.select_font_face(
                    "monospace",
                    cairo::FontSlant::Normal,
                    cairo::FontWeight::Bold,
                );
                cr.set_font_size(FONT_SIZE_PX);
                let bold_w = cr
                    .text_extents("MMMMMMMMMM")
                    .ok()
                    .map_or(cell_w, |te| te.x_advance() / 10.0);
                let bold_needs_per_cell = (bold_w - cell_w).abs() > 0.05;

                let focused = widget.has_focus();
                let norm_sel = match (sel_s.get(), sel_e.get()) {
                    (Some(a), Some(b)) if a != b => {
                        if a.0 < b.0 || (a.0 == b.0 && a.1 <= b.1) {
                            Some((a, b))
                        } else {
                            Some((b, a))
                        }
                    }
                    _ => None,
                };

                let e = emu_d.borrow();
                let d = e.dimensions();
                let cursor = e.cursor();
                let cols = usize::from(d.cols);
                let rows = usize::from(d.rows);
                let cells = e.cells();
                let h_f = f64::from(height);
                let w_f = f64::from(width);

                for r in 0..rows {
                    #[allow(clippy::cast_precision_loss)]
                    let y = PAD_Y + (r as f64) * CELL_H;
                    if y > h_f {
                        break;
                    }
                    let row_base = r * cols;
                    if row_base + cols > cells.len() {
                        break;
                    }

                    // Cell backgrounds, selection highlight, and emerald cursor
                    for c in 0..cols {
                        #[allow(clippy::cast_precision_loss)]
                        let x = PAD_X + (c as f64) * cell_w;
                        if x > w_f {
                            break;
                        }
                        let cell = cells[row_base + c];
                        let is_cursor = cursor.visible
                            && r == usize::from(cursor.row)
                            && c == usize::from(cursor.col);
                        let is_sel = norm_sel.is_some_and(|(s, en)| {
                            !(r < s.0
                                || r > en.0
                                || (r == s.0 && c < s.1)
                                || (r == en.0 && c >= en.1))
                        });

                        if is_cursor {
                            if focused {
                                cr.set_source_rgba(34.0 / 255.0, 197.0 / 255.0, 94.0 / 255.0, 0.85);
                                cr.rectangle(x, y + 1.0, cell_w, CELL_H - 2.0);
                                let _ = cr.fill();
                            } else {
                                cr.set_source_rgba(34.0 / 255.0, 197.0 / 255.0, 94.0 / 255.0, 0.65);
                                cr.set_line_width(1.0);
                                cr.rectangle(x + 0.5, y + 1.5, cell_w - 1.0, CELL_H - 3.0);
                                let _ = cr.stroke();
                            }
                        } else if is_sel {
                            let gray = if is_dark { 0.35 } else { 0.78 };
                            cr.set_source_rgba(gray, gray, gray, 0.65);
                            cr.rectangle(x, y, cell_w, CELL_H);
                            let _ = cr.fill();
                        } else {
                            let bg_mode = color_mode::bg(cell.color_mode);
                            if bg_mode != color_mode::DEFAULT {
                                let (rr, gg, bb) =
                                    rgb_tuple(resolve_rgb(cell.bg_rgb, bg_mode, default_bg));
                                cr.set_source_rgb(rr, gg, bb);
                                cr.rectangle(x, y, cell_w + 0.5, CELL_H);
                                let _ = cr.fill();
                            }
                        }
                    }

                    // Contiguous styled text runs (exact measured advance; per-cell fallback if bold differs)
                    let mut c_idx = 0;
                    while c_idx < cols {
                        let first = cells[row_base + c_idx];
                        let fg_mode = color_mode::fg(first.color_mode);
                        let bold = (first.flags & cell_flags::BOLD) != 0;
                        let mut run = String::new();
                        let mut end_idx = c_idx;
                        while end_idx < cols {
                            let cur = cells[row_base + end_idx];
                            if color_mode::fg(cur.color_mode) != fg_mode
                                || cur.fg_rgb != first.fg_rgb
                                || ((cur.flags & cell_flags::BOLD) != 0) != bold
                            {
                                break;
                            }
                            let ch = char::from_u32(cur.codepoint).unwrap_or(' ');
                            run.push(if ch.is_control() { ' ' } else { ch });
                            end_idx += 1;
                        }
                        let trimmed = run.trim_end();
                        if !trimmed.is_empty() {
                            let (rr, gg, bb) =
                                rgb_tuple(resolve_rgb(first.fg_rgb, fg_mode, default_fg));
                            cr.set_source_rgb(rr, gg, bb);
                            cr.select_font_face(
                                "monospace",
                                cairo::FontSlant::Normal,
                                if bold {
                                    cairo::FontWeight::Bold
                                } else {
                                    cairo::FontWeight::Normal
                                },
                            );
                            cr.set_font_size(FONT_SIZE_PX);
                            if bold && bold_needs_per_cell {
                                let mut buf = [0u8; 4];
                                for (offset, ch) in trimmed.chars().enumerate() {
                                    if ch == ' ' {
                                        continue;
                                    }
                                    #[allow(clippy::cast_precision_loss)]
                                    let gx = PAD_X + ((c_idx + offset) as f64) * cell_w;
                                    cr.move_to(gx, y + text_baseline);
                                    let _ = cr.show_text(ch.encode_utf8(&mut buf));
                                }
                            } else {
                                #[allow(clippy::cast_precision_loss)]
                                let tx = PAD_X + (c_idx as f64) * cell_w;
                                cr.move_to(tx, y + text_baseline);
                                let _ = cr.show_text(trimmed);
                            }
                        }
                        c_idx = end_idx;
                    }
                }
            });
        }

        // Dynamic resize -> tb_term + PTY/SSH resize
        {
            let emu_r = Rc::clone(&emu);
            let bk_r = Rc::clone(&backend);
            let dims_r = Rc::clone(&dims);
            let cw_r = Rc::clone(&cell_w_rc);
            area.connect_resize(move |a, width, height| {
                let cw = cw_r.get().max(6.5);
                let uw = (f64::from(width) - PAD_X * 2.0).max(20.0);
                let uh = (f64::from(height) - PAD_Y * 2.0).max(20.0);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let cols = ((uw / cw) as u16).clamp(20, 400);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let rows = ((uh / CELL_H) as u16).clamp(6, 160);
                if dims_r.get() != (cols, rows) {
                    dims_r.set((cols, rows));
                    if let Ok(nd) = TerminalDimensions::new(cols, rows) {
                        emu_r.borrow_mut().resize(nd);
                    }
                    bk_r.resize(cols, rows);
                    on_dims(cols, rows);
                    a.queue_draw();
                }
            });
        }

        // Mouse click focus + drag selection
        {
            let click = gtk4::GestureClick::new();
            let area_c = area.clone();
            let sel_s = Rc::clone(&sel_start);
            let sel_e = Rc::clone(&sel_end);
            let cw_c = Rc::clone(&cell_w_rc);
            click.connect_pressed(move |_, _, x, y| {
                area_c.grab_focus();
                let cw = cw_c.get().max(6.5);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let col = ((x - PAD_X).max(0.0) / cw) as usize;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let row = ((y - PAD_Y).max(0.0) / CELL_H) as usize;
                sel_s.set(Some((row, col)));
                sel_e.set(Some((row, col)));
                area_c.queue_draw();
            });
            area.add_controller(click);

            let drag = gtk4::GestureDrag::new();
            let area_d = area.clone();
            let sel_s2 = Rc::clone(&sel_start);
            let sel_e2 = Rc::clone(&sel_end);
            let cw_d = Rc::clone(&cell_w_rc);
            drag.connect_drag_update(move |_, ox, oy| {
                if let Some((sr, sc)) = sel_s2.get() {
                    let cw = cw_d.get().max(6.5);
                    #[allow(clippy::cast_precision_loss)]
                    let base_x = PAD_X + (sc as f64) * cw;
                    #[allow(clippy::cast_precision_loss)]
                    let base_y = PAD_Y + (sr as f64) * CELL_H;
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let col = ((base_x + ox - PAD_X).max(0.0) / cw) as usize;
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let row = ((base_y + oy - PAD_Y).max(0.0) / CELL_H) as usize;
                    sel_e2.set(Some((row, col)));
                    area_d.queue_draw();
                }
            });
            area.add_controller(drag);
        }

        // Keyboard controller (VT100/xterm sequences + Ctrl+A..Z + Ctrl+Shift+C/V + UTF-8)
        {
            let key_ctrl = gtk4::EventControllerKey::new();
            let bk_k = Rc::clone(&backend);
            let emu_k = Rc::clone(&emu);
            let sel_s = Rc::clone(&sel_start);
            let sel_e = Rc::clone(&sel_end);
            let area_k = area.clone();
            key_ctrl.connect_key_pressed(move |_, key, _, mods| {
                let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
                let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);

                if ctrl && shift && (key == gdk::Key::C || key == gdk::Key::c) {
                    if let (Some(a), Some(b)) = (sel_s.get(), sel_e.get())
                        && a != b
                    {
                        let (s, e) = if a.0 < b.0 || (a.0 == b.0 && a.1 <= b.1) {
                            (a, b)
                        } else {
                            (b, a)
                        };
                        let lines = emu_k.borrow().visible_lines();
                        let mut out = Vec::new();
                        for (r, line) in lines.iter().enumerate() {
                            if r < s.0 || r > e.0 {
                                continue;
                            }
                            let chars: Vec<char> = line.chars().collect();
                            let ci0 = if r == s.0 { s.1.min(chars.len()) } else { 0 };
                            let ci1 = if r == e.0 {
                                e.1.min(chars.len())
                            } else {
                                chars.len()
                            };
                            if ci0 <= ci1 {
                                out.push(chars[ci0..ci1].iter().collect::<String>());
                            }
                        }
                        let text = out.join("\n");
                        if !text.is_empty() {
                            area_k.clipboard().set_text(&text);
                        }
                    }
                    return glib::Propagation::Stop;
                }

                if ctrl && shift && (key == gdk::Key::V || key == gdk::Key::v) {
                    let bk_paste = Rc::clone(&bk_k);
                    area_k
                        .clipboard()
                        .read_text_async(gtk4::gio::Cancellable::NONE, move |res| {
                            if let Ok(Some(txt)) = res
                                && !txt.is_empty()
                            {
                                bk_paste.write(txt.as_bytes());
                            }
                        });
                    return glib::Propagation::Stop;
                }

                let seq: Option<&[u8]> = match key {
                    gdk::Key::Up => Some(b"\x1B[A"),
                    gdk::Key::Down => Some(b"\x1B[B"),
                    gdk::Key::Right => Some(b"\x1B[C"),
                    gdk::Key::Left => Some(b"\x1B[D"),
                    gdk::Key::Escape => Some(b"\x1B"),
                    gdk::Key::Tab | gdk::Key::ISO_Left_Tab => Some(b"\t"),
                    gdk::Key::BackSpace => Some(b"\x7F"),
                    gdk::Key::Delete => Some(b"\x1B[3~"),
                    gdk::Key::Home => Some(b"\x1B[H"),
                    gdk::Key::End => Some(b"\x1B[F"),
                    gdk::Key::Page_Up => Some(b"\x1B[5~"),
                    gdk::Key::Page_Down => Some(b"\x1B[6~"),
                    gdk::Key::Return | gdk::Key::KP_Enter => Some(b"\r"),
                    _ => None,
                };
                if let Some(bytes) = seq {
                    bk_k.write(bytes);
                    return glib::Propagation::Stop;
                }

                if ctrl
                    && !shift
                    && let Some(ch) = key.to_unicode()
                {
                    let lower = ch.to_ascii_lowercase();
                    if lower.is_ascii_lowercase() && !matches!(lower, 'k' | 'b' | 't' | 'n' | 'w') {
                        let ctrl_byte = (lower as u8).saturating_sub(b'a') + 1;
                        bk_k.write(&[ctrl_byte]);
                        return glib::Propagation::Stop;
                    }
                    return glib::Propagation::Proceed;
                }

                if let Some(ch) = key.to_unicode()
                    && !ch.is_control()
                {
                    let mut ubuf = [0u8; 4];
                    let s = ch.encode_utf8(&mut ubuf);
                    bk_k.write(s.as_bytes());
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            area.add_controller(key_ctrl);
        }

        // 16ms non-blocking pump loop
        {
            let bk_p = Rc::clone(&backend);
            let emu_p = Rc::clone(&emu);
            let alive_p = Rc::clone(&alive);
            let area_p = area.clone();
            let reported_closed = Rc::new(Cell::new(false));
            let last_fp: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));

            glib::timeout_add_local(Duration::from_millis(16), move || {
                if !alive_p.get() {
                    return glib::ControlFlow::Break;
                }
                let mut buf = [0u8; 16_384];
                let mut got_any = false;
                for _ in 0..4 {
                    let n = bk_p.read_chunk(&mut buf);
                    if n == 0 {
                        break;
                    }
                    emu_p.borrow_mut().feed(&buf[..n]);
                    got_any = true;
                }
                if got_any {
                    area_p.queue_draw();
                }

                match bk_p.as_ref() {
                    LinuxTerminalBackend::LocalPty(pty) => {
                        if pty.is_closed() && !reported_closed.get() {
                            let n = bk_p.read_chunk(&mut buf);
                            if n > 0 {
                                emu_p.borrow_mut().feed(&buf[..n]);
                            }
                            reported_closed.set(true);
                            alive_p.set(false);
                            on_closed(None);
                            return glib::ControlFlow::Break;
                        }
                    }
                    LinuxTerminalBackend::Ssh(ssh) => {
                        let (closed, fp, err) = ssh.status();
                        if let Some(f) = fp
                            && last_fp.borrow().as_deref() != Some(f.as_str())
                        {
                            *last_fp.borrow_mut() = Some(f.clone());
                            on_fingerprint(f);
                        }
                        if closed && !reported_closed.get() {
                            reported_closed.set(true);
                            alive_p.set(false);
                            if let Some(ref e) = err {
                                emu_p.borrow_mut().feed(
                                    format!("\r\n\x1B[38;2;229;72;77m[SSH closed: {e}]\x1B[0m\r\n")
                                        .as_bytes(),
                                );
                                area_p.queue_draw();
                            }
                            on_closed(err);
                            return glib::ControlFlow::Break;
                        }
                    }
                    LinuxTerminalBackend::NoticeOnly => {}
                }

                glib::ControlFlow::Continue
            });
        }

        Self {
            widget: area,
            backend,
            theme,
            alive,
        }
    }

    pub fn update_theme(&self, variant: ThemeVariant) {
        self.theme.set(variant);
        self.widget.queue_draw();
    }

    pub fn write_str(&self, text: &str) {
        self.backend.write(text.as_bytes());
    }

    pub fn shutdown(&self) {
        self.alive.set(false);
        self.backend.close();
    }
}

fn resolve_rgb(val: u32, mode: u8, fallback: u32) -> u32 {
    if mode == color_mode::TRUECOLOR {
        return val & 0x00FF_FFFF;
    }
    if mode == color_mode::INDEXED {
        let idx = (val & 0xFF) as usize;
        if idx < 16 {
            return ANSI_16[idx];
        }
        if idx < 232 {
            let n = idx - 16;
            let r = n / 36;
            let g = (n % 36) / 6;
            let b = n % 6;
            let conv = |v: usize| -> u32 {
                if v == 0 {
                    0
                } else {
                    u32::try_from(55 + v * 40).unwrap_or(255)
                }
            };
            return (conv(r) << 16) | (conv(g) << 8) | conv(b);
        }
        let gray = u32::try_from(8 + (idx - 232) * 10).unwrap_or(255);
        return (gray << 16) | (gray << 8) | gray;
    }
    fallback
}

fn rgb_tuple(rgb: u32) -> (f64, f64, f64) {
    let r = f64::from((rgb >> 16) & 0xFF) / 255.0;
    let g = f64::from((rgb >> 8) & 0xFF) / 255.0;
    let b = f64::from(rgb & 0xFF) / 255.0;
    (r, g, b)
}
