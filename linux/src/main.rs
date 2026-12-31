//! Native Linux GTK 4 + libadwaita TermBase workbench directly linked against `termbase-core`.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod runtime;
mod state;
#[cfg(feature = "gtk4-ui")]
mod terminal_canvas;
mod theme;
mod updater;

use std::process::ExitCode;

use state::LinuxWorkbenchState;
use tb_core::{CORE_VERSION, ThemeVariant};
#[cfg(any(feature = "gtk4-ui", test))]
use tb_core::{EnvironmentTier, SafeModeLevel};
#[cfg(not(feature = "gtk4-ui"))]
use tb_term::{TerminalDimensions, TerminalEmulator};

fn main() -> ExitCode {
    #[cfg(feature = "gtk4-ui")]
    {
        launch_gtk_app()
    }
    #[cfg(not(feature = "gtk4-ui"))]
    {
        let wb = LinuxWorkbenchState::load(LinuxWorkbenchState::default_vault_path());
        let css = theme::build_gtk_css(ThemeVariant::Dark);
        if let Ok(dims) = TerminalDimensions::new(120, 36) {
            let mut emu = TerminalEmulator::new(dims);
            emu.feed(b"TermBase Linux Native Core Ready\r\n");
        }
        let ports = tb_serial::list_ports().map_or(0, |p| p.len());
        println!(
            "TermBase Linux {CORE_VERSION} · {} saved host(s) · {ports} serial port(s) · RDP port {} · CSS {} bytes (build with --features gtk4-ui on Linux with libgtk-4-dev & libadwaita-1-dev)",
            wb.doc.hosts.len(),
            tb_rdp::DEFAULT_RDP_PORT,
            css.len()
        );
        ExitCode::SUCCESS
    }
}

#[cfg(feature = "gtk4-ui")]
#[allow(
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::items_after_statements
)]
fn launch_gtk_app() -> ExitCode {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::rc::Rc;

    use gtk4::prelude::*;
    use libadwaita as adw;
    use libadwaita::prelude::{AdwDialogExt, AlertDialogExt};
    use runtime::{HookLedger, LiveTunnelHandle};
    use state::{DuplicateTargetGroup, SidebarSection};
    use tb_core::{Host, PaneNode, Protocol, TunnelDirection, TunnelRule};
    use terminal_canvas::NativeTerminalPane;

    type HostRenderFn = Rc<dyn Fn(&str)>;
    type HostEditorFn = Rc<dyn Fn(Option<Host>, Protocol)>;
    type RefreshFn = Rc<dyn Fn()>;
    type OpenTermTabFn = Rc<dyn Fn(Option<Host>, Option<Host>, Option<String>)>;
    type DispatchCmdFn = Rc<dyn Fn(String)>;
    type ToastFn = Rc<dyn Fn(&str)>;

    #[derive(Clone)]
    struct OpenLinuxTab {
        id: String,
        title: String,
        env: EnvironmentTier,
        safe_mode: SafeModeLevel,
        is_remote: bool,
        primary_pane: NativeTerminalPane,
        split_pane: Rc<RefCell<Option<NativeTerminalPane>>>,
        split_toggle: RefreshFn,
        page_widget: gtk4::Box,
    }

    let app = adw::Application::builder()
        .application_id("app.termbase.TermBase")
        .build();

    app.connect_activate(|app| {
        let state = Rc::new(RefCell::new(LinuxWorkbenchState::load(
            LinuxWorkbenchState::default_vault_path(),
        )));

        let initial_theme = state.borrow().theme;
        adw::StyleManager::default().set_color_scheme(if initial_theme == ThemeVariant::Dark {
            adw::ColorScheme::ForceDark
        } else {
            adw::ColorScheme::ForceLight
        });
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(&theme::build_gtk_css(initial_theme));
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        // Top Horizontal Tab Strip (sidebar toggle + pinned Vaults + dynamic session tabs + Local Shell '+' + AI + Palette + Theme)
        let tab_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        tab_bar.add_css_class("tb-tab-strip");
        let sidebar_toggle_btn = gtk4::Button::from_icon_name("sidebar-show-symbolic");
        sidebar_toggle_btn.set_tooltip_text(Some("Toggle Side Panel (Ctrl+B)"));
        sidebar_toggle_btn.add_css_class("tb-tab");
        tab_bar.append(&sidebar_toggle_btn);

        let vaults_tab_btn = gtk4::Button::with_label("Vaults");
        vaults_tab_btn.set_tooltip_text(Some("Vaults Launcher (Ctrl+1)"));
        vaults_tab_btn.add_css_class("tb-tab");
        vaults_tab_btn.add_css_class("tb-tab-active");
        tab_bar.append(&vaults_tab_btn);

        let session_tabs_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        let session_tabs_scroll = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Automatic)
            .vscrollbar_policy(gtk4::PolicyType::Never)
            .hexpand(true)
            .child(&session_tabs_box)
            .build();
        tab_bar.append(&session_tabs_scroll);

        let new_shell_btn = gtk4::Button::from_icon_name("list-add-symbolic");
        new_shell_btn.set_tooltip_text(Some("New Local Shell Tab (Ctrl+T)"));
        new_shell_btn.add_css_class("tb-tab");
        tab_bar.append(&new_shell_btn);

        let ai_btn = gtk4::Button::from_icon_name("starred-symbolic");
        ai_btn.set_tooltip_text(Some("Inline AI Shell Composer (Ctrl+Shift+K)"));
        ai_btn.add_css_class("tb-btn-ai");
        let mcp_btn = gtk4::Button::from_icon_name("network-workgroup-symbolic");
        mcp_btn.set_tooltip_text(Some("AI Agents & MCP Server (Zero Keychain Access)"));
        mcp_btn.add_css_class("tb-tab");
        let palette_btn = gtk4::Button::from_icon_name("system-search-symbolic");
        palette_btn.set_tooltip_text(Some("Command Palette (Ctrl+K)"));
        palette_btn.add_css_class("tb-tab");
        let theme_btn = gtk4::Button::from_icon_name(if initial_theme == ThemeVariant::Dark {
            "weather-clear-symbolic"
        } else {
            "weather-clear-night-symbolic"
        });
        theme_btn.set_tooltip_text(Some("Toggle Pure-Neutral Dark / Light Theme"));
        theme_btn.add_css_class("tb-tab");
        tab_bar.append(&ai_btn);
        tab_bar.append(&mcp_btn);
        tab_bar.append(&palette_btn);
        tab_bar.append(&theme_btn);

        let header = adw::HeaderBar::new();
        header.set_title_widget(Some(&tab_bar));

        // Auto-dismissing emerald status toast bar
        let toast_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        toast_bar.add_css_class("tb-toast");
        toast_bar.set_visible(false);
        let toast_lbl = gtk4::Label::new(None);
        toast_lbl.set_xalign(0.0);
        toast_bar.append(&toast_lbl);
        let show_toast: ToastFn = {
            let tb = toast_bar.clone();
            let tl = toast_lbl.clone();
            Rc::new(move |msg: &str| {
                tl.set_text(msg);
                tb.set_visible(true);
                let tb_hide = tb.clone();
                gtk4::glib::timeout_add_local_once(std::time::Duration::from_secs(3), move || {
                    tb_hide.set_visible(false);
                });
            })
        };

        // Shared runtime ledgers & multi-tab state
        let open_tabs: Rc<RefCell<Vec<OpenLinuxTab>>> = Rc::new(RefCell::new(Vec::new()));
        let active_tab_id: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let local_shell_counter: Rc<Cell<u32>> = Rc::new(Cell::new(0));
        let broadcast_enabled: Rc<Cell<bool>> = Rc::new(Cell::new(false));
        let hook_ledger: Rc<RefCell<HookLedger>> = Rc::new(RefCell::new(HookLedger::default()));
        let active_tunnels: Rc<RefCell<HashMap<String, LiveTunnelHandle>>> =
            Rc::new(RefCell::new(HashMap::new()));
        let open_term_tab_slot: Rc<RefCell<Option<OpenTermTabFn>>> = Rc::new(RefCell::new(None));
        let dispatch_cmd_slot: Rc<RefCell<Option<DispatchCmdFn>>> = Rc::new(RefCell::new(None));
        let rebuild_tabs_slot: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
        let open_ai_slot: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
        let last_rdp_host: Rc<RefCell<Option<Host>>> = Rc::new(RefCell::new(None));
        let rdp_nla_override: Rc<Cell<Option<bool>>> = Rc::new(Cell::new(None));

        // Center ViewStack
        let stack = gtk4::Stack::new();
        stack.set_hexpand(true);
        stack.set_vexpand(true);

        // Hosts page (Termius-style Groups + Host Cards Grid, Icon-Only Actions with Tooltips)
        let hosts_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let hosts_toolbar = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        hosts_toolbar.add_css_class("tb-toolbar");
        let filter_entry = gtk4::SearchEntry::new();
        filter_entry.set_hexpand(true);
        filter_entry.set_placeholder_text(Some("Filter hosts, groups, tags…"));
        let new_group_btn = gtk4::Button::from_icon_name("folder-new-symbolic");
        new_group_btn.set_tooltip_text(Some("New Group"));
        new_group_btn.add_css_class("tb-btn-neutral");
        let import_btn = gtk4::Button::from_icon_name("document-open-symbolic");
        import_btn.set_tooltip_text(Some("Import Connections…"));
        import_btn.add_css_class("tb-btn-neutral");
        let new_rdp_btn = gtk4::Button::from_icon_name("video-display-symbolic");
        new_rdp_btn.set_tooltip_text(Some("New RDP Host"));
        new_rdp_btn.add_css_class("tb-btn-neutral");
        let new_host_btn = gtk4::Button::from_icon_name("list-add-symbolic");
        new_host_btn.set_tooltip_text(Some("New Host Connection"));
        new_host_btn.add_css_class("tb-btn-primary");
        hosts_toolbar.append(&filter_entry);
        hosts_toolbar.append(&new_group_btn);
        hosts_toolbar.append(&import_btn);
        hosts_toolbar.append(&new_rdp_btn);
        hosts_toolbar.append(&new_host_btn);
        hosts_box.append(&hosts_toolbar);

        let breadcrumb_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        breadcrumb_bar.add_css_class("tb-toolbar");
        breadcrumb_bar.set_visible(false);
        hosts_box.append(&breadcrumb_bar);

        let hosts_canvas = gtk4::Box::new(gtk4::Orientation::Vertical, 14);
        hosts_canvas.set_margin_top(14);
        hosts_canvas.set_margin_bottom(14);
        hosts_canvas.set_margin_start(14);
        hosts_canvas.set_margin_end(14);

        let groups_hdr = gtk4::Label::new(Some("GROUPS"));
        groups_hdr.set_xalign(0.0);
        groups_hdr.add_css_class("tb-section-hdr");
        let groups_flow = gtk4::FlowBox::new();
        groups_flow.set_selection_mode(gtk4::SelectionMode::None);
        groups_flow.set_column_spacing(12);
        groups_flow.set_row_spacing(12);
        groups_flow.set_homogeneous(true);
        groups_flow.set_max_children_per_line(4);
        groups_flow.set_min_children_per_line(1);

        let hosts_hdr = gtk4::Label::new(Some("HOSTS"));
        hosts_hdr.set_xalign(0.0);
        hosts_hdr.add_css_class("tb-section-hdr");
        let host_flow = gtk4::FlowBox::new();
        host_flow.set_selection_mode(gtk4::SelectionMode::None);
        host_flow.set_column_spacing(12);
        host_flow.set_row_spacing(12);
        host_flow.set_homogeneous(true);
        host_flow.set_max_children_per_line(4);
        host_flow.set_min_children_per_line(1);

        hosts_canvas.append(&groups_hdr);
        hosts_canvas.append(&groups_flow);
        hosts_canvas.append(&hosts_hdr);
        hosts_canvas.append(&host_flow);

        let host_scroll = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .child(&hosts_canvas)
            .build();
        // Right-click empty-area context menu on the Hosts & Groups canvas
        {
            let ctx_click = gtk4::GestureClick::new();
            ctx_click.set_button(3);
            let scroll_parent = host_scroll.clone();
            let new_host_b = new_host_btn.clone();
            let new_rdp_b = new_rdp_btn.clone();
            let new_grp_b = new_group_btn.clone();
            let imp_b = import_btn.clone();
            let open_term_tab_slot = Rc::clone(&open_term_tab_slot);
            ctx_click.connect_pressed(move |_, _, x, y| {
                let pop = gtk4::Popover::new();
                pop.set_parent(&scroll_parent);
                #[allow(clippy::cast_possible_truncation)]
                pop.set_pointing_to(Some(&gtk4::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                pop.set_has_arrow(false);
                let menu_box = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
                let actions: [(&str, gtk4::Button); 4] = [
                    ("New Connection…", new_host_b.clone()),
                    ("New Folder / Group…", new_grp_b.clone()),
                    ("New RDP Host…", new_rdp_b.clone()),
                    ("Import Connections…", imp_b.clone()),
                ];
                for (title, target_btn) in actions {
                    let b = gtk4::Button::with_label(title);
                    b.add_css_class("flat");
                    let p_ref = pop.clone();
                    b.connect_clicked(move |_| {
                        p_ref.popdown();
                        target_btn.emit_clicked();
                    });
                    menu_box.append(&b);
                }
                let term_btn = gtk4::Button::with_label("Open Local Shell");
                term_btn.add_css_class("flat");
                {
                    let p_ref = pop.clone();
                    let open_t = Rc::clone(&open_term_tab_slot);
                    term_btn.connect_clicked(move |_| {
                        p_ref.popdown();
                        if let Some(f) = open_t.borrow().as_ref() {
                            f(None, None, None);
                        }
                    });
                }
                menu_box.append(&term_btn);
                pop.set_child(Some(&menu_box));
                pop.connect_closed(WidgetExt::unparent);
                pop.popup();
            });
            hosts_canvas.add_controller(ctx_click);
        }
        hosts_box.append(&host_scroll);
        stack.add_named(&hosts_box, Some("Hosts"));

        // Native RDP RGBA32 Framebuffer page (pure-Rust tb-rdp via gdk::MemoryTexture + Reconnect / Retry without NLA toolbar)
        let rdp_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let rdp_hdr_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        rdp_hdr_bar.add_css_class("tb-env-stg");
        let rdp_banner = gtk4::Label::new(Some("RDP · TLS + NLA · TOFU SHA-256"));
        rdp_banner.set_xalign(0.0);
        rdp_banner.set_hexpand(true);
        let rdp_no_nla_btn = gtk4::Button::with_label("Retry without NLA");
        rdp_no_nla_btn.add_css_class("tb-btn-neutral");
        let rdp_reconnect_btn = gtk4::Button::with_label("Reconnect");
        rdp_reconnect_btn.add_css_class("tb-btn-neutral");
        let rdp_close_btn = gtk4::Button::with_label("Close");
        rdp_close_btn.add_css_class("tb-btn-neutral");
        rdp_hdr_bar.append(&rdp_banner);
        rdp_hdr_bar.append(&rdp_no_nla_btn);
        rdp_hdr_bar.append(&rdp_reconnect_btn);
        rdp_hdr_bar.append(&rdp_close_btn);
        let rdp_picture = gtk4::Picture::new();
        rdp_picture.set_hexpand(true);
        rdp_picture.set_vexpand(true);
        rdp_picture.set_can_shrink(true);
        rdp_picture.set_focusable(true);
        let init_fb = tb_rdp::RdpFramebuffer::new(1280, 800);
        if let (Ok(iw), Ok(ih)) = (i32::try_from(init_fb.width), i32::try_from(init_fb.height)) {
            let bytes = gtk4::glib::Bytes::from_owned(init_fb.pixels);
            let tex = gtk4::gdk::MemoryTexture::new(
                iw,
                ih,
                gtk4::gdk::MemoryFormat::R8g8b8a8,
                &bytes,
                init_fb.stride as usize,
            );
            rdp_picture.set_paintable(Some(&tex));
        }
        let active_rdp: Rc<RefCell<Option<tb_rdp::RdpSession>>> = Rc::new(RefCell::new(None));
        let last_rdp_gen: Rc<RefCell<u64>> = Rc::new(RefCell::new(u64::MAX));
        let rdp_remote_dims: Rc<RefCell<(u32, u32)>> = Rc::new(RefCell::new((1280, 800)));
        let rdp_last_ptr: Rc<RefCell<(u16, u16)>> = Rc::new(RefCell::new((0, 0)));
        let rdp_last_resize: Rc<RefCell<(u16, u16)>> = Rc::new(RefCell::new((0, 0)));
        let rdp_was_connected: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));
        {
            let rdp_ref = Rc::clone(&active_rdp);
            let gen_ref = Rc::clone(&last_rdp_gen);
            let dims_ref = Rc::clone(&rdp_remote_dims);
            let resize_ref = Rc::clone(&rdp_last_resize);
            let was_conn_ref = Rc::clone(&rdp_was_connected);
            let pic_ref = rdp_picture.clone();
            let banner_ref = rdp_banner.clone();
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
                if let Some(sess) = rdp_ref.borrow().as_ref() {
                    let st = sess.status();
                    if st.width > 0 && st.height > 0 {
                        *dims_ref.borrow_mut() = (st.width, st.height);
                    }
                    let is_live = st.connected && !st.closed;
                    let prev_live = *was_conn_ref.borrow();
                    if is_live != prev_live {
                        *was_conn_ref.borrow_mut() = is_live;
                        if is_live {
                            pic_ref.grab_focus();
                        }
                    }
                    if is_live {
                        let pw = u16::try_from(pic_ref.width().max(0)).unwrap_or(0);
                        let ph = u16::try_from(pic_ref.height().max(0)).unwrap_or(0);
                        if pw >= 320 && ph >= 200 {
                            let (cw, ch) = tb_rdp::clamp_desktop_size(pw, ph);
                            let (lw, lh) = *resize_ref.borrow();
                            if cw.abs_diff(lw) >= 16 || ch.abs_diff(lh) >= 16 {
                                *resize_ref.borrow_mut() = (cw, ch);
                                let _ = sess.send(tb_rdp::RdpInputEvent::Resize {
                                    width: cw,
                                    height: ch,
                                });
                            }
                        }
                    }
                    if let Some(err) = st.error {
                        banner_ref.set_text(&format!("RDP Disconnected: {err}"));
                    } else if st.closed {
                        banner_ref.set_text("RDP Session Disconnected");
                    } else if let Some(fp) = st.cert_fingerprint {
                        banner_ref.set_text(&format!("RDP · {}×{} · {fp}", st.width, st.height));
                    }
                    if is_live {
                        let fb_arc = sess.framebuffer_arc();
                        if let Ok(fb) = fb_arc.try_lock()
                            && fb.dirty_gen != *gen_ref.borrow()
                            && let (Ok(iw), Ok(ih)) =
                                (i32::try_from(fb.width), i32::try_from(fb.height))
                        {
                            *gen_ref.borrow_mut() = fb.dirty_gen;
                            let bytes = gtk4::glib::Bytes::from_owned(fb.pixels.clone());
                            let tex = gtk4::gdk::MemoryTexture::new(
                                iw,
                                ih,
                                gtk4::gdk::MemoryFormat::R8g8b8a8,
                                &bytes,
                                fb.stride as usize,
                            );
                            pic_ref.set_paintable(Some(&tex));
                        }
                    }
                }
                gtk4::glib::ControlFlow::Continue
            });
        }
        let motion = gtk4::EventControllerMotion::new();
        {
            let rdp_ref = Rc::clone(&active_rdp);
            let dims_ref = Rc::clone(&rdp_remote_dims);
            let ptr_ref = Rc::clone(&rdp_last_ptr);
            let pic_ref = rdp_picture.clone();
            motion.connect_motion(move |_, x, y| {
                if let Some(sess) = rdp_ref.borrow().as_ref() {
                    let (rw, rh) = *dims_ref.borrow();
                    let (rx, ry) = rdp_fitted_coords(
                        f64::from(pic_ref.width()),
                        f64::from(pic_ref.height()),
                        rw,
                        rh,
                        x,
                        y,
                    );
                    *ptr_ref.borrow_mut() = (rx, ry);
                    let _ = sess.send(tb_rdp::RdpInputEvent::MouseMove { x: rx, y: ry });
                }
            });
        }
        rdp_picture.add_controller(motion);
        let click = gtk4::GestureClick::new();
        click.set_button(0);
        {
            let rdp_ref = Rc::clone(&active_rdp);
            let dims_ref = Rc::clone(&rdp_remote_dims);
            let ptr_ref = Rc::clone(&rdp_last_ptr);
            let pic_ref = rdp_picture.clone();
            click.connect_pressed(move |g, _, x, y| {
                pic_ref.grab_focus();
                if let Some(sess) = rdp_ref.borrow().as_ref() {
                    let (rw, rh) = *dims_ref.borrow();
                    let (rx, ry) = rdp_fitted_coords(
                        f64::from(pic_ref.width()),
                        f64::from(pic_ref.height()),
                        rw,
                        rh,
                        x,
                        y,
                    );
                    *ptr_ref.borrow_mut() = (rx, ry);
                    let btn = match g.current_button() {
                        2 => tb_rdp::RdpMouseButton::Middle,
                        3 => tb_rdp::RdpMouseButton::Right,
                        _ => tb_rdp::RdpMouseButton::Left,
                    };
                    let _ = sess.send(tb_rdp::RdpInputEvent::MouseButton {
                        button: btn,
                        x: rx,
                        y: ry,
                        pressed: true,
                    });
                }
            });
        }
        {
            let rdp_ref = Rc::clone(&active_rdp);
            let dims_ref = Rc::clone(&rdp_remote_dims);
            let ptr_ref = Rc::clone(&rdp_last_ptr);
            let pic_ref = rdp_picture.clone();
            click.connect_released(move |g, _, x, y| {
                if let Some(sess) = rdp_ref.borrow().as_ref() {
                    let (rw, rh) = *dims_ref.borrow();
                    let (rx, ry) = rdp_fitted_coords(
                        f64::from(pic_ref.width()),
                        f64::from(pic_ref.height()),
                        rw,
                        rh,
                        x,
                        y,
                    );
                    *ptr_ref.borrow_mut() = (rx, ry);
                    let btn = match g.current_button() {
                        2 => tb_rdp::RdpMouseButton::Middle,
                        3 => tb_rdp::RdpMouseButton::Right,
                        _ => tb_rdp::RdpMouseButton::Left,
                    };
                    let _ = sess.send(tb_rdp::RdpInputEvent::MouseButton {
                        button: btn,
                        x: rx,
                        y: ry,
                        pressed: false,
                    });
                }
            });
        }
        rdp_picture.add_controller(click);
        let scroll = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::BOTH_AXES);
        {
            let rdp_ref = Rc::clone(&active_rdp);
            let ptr_ref = Rc::clone(&rdp_last_ptr);
            scroll.connect_scroll(move |_, dx, dy| {
                if let Some(sess) = rdp_ref.borrow().as_ref() {
                    let (rx, ry) = *ptr_ref.borrow();
                    if dy.abs() > 0.01 {
                        #[allow(clippy::cast_possible_truncation)]
                        let delta = (dy * -120.0).clamp(-240.0, 240.0) as i16;
                        let _ = sess.send(tb_rdp::RdpInputEvent::Wheel {
                            vertical: true,
                            delta,
                            x: rx,
                            y: ry,
                        });
                    }
                    if dx.abs() > 0.01 {
                        #[allow(clippy::cast_possible_truncation)]
                        let delta = (dx * 120.0).clamp(-240.0, 240.0) as i16;
                        let _ = sess.send(tb_rdp::RdpInputEvent::Wheel {
                            vertical: false,
                            delta,
                            x: rx,
                            y: ry,
                        });
                    }
                }
                gtk4::glib::Propagation::Stop
            });
        }
        rdp_picture.add_controller(scroll);
        let key_ctrl = gtk4::EventControllerKey::new();
        {
            let rdp_ref = Rc::clone(&active_rdp);
            key_ctrl.connect_key_pressed(move |_, keyval, keycode, _| {
                if let Some(sess) = rdp_ref.borrow().as_ref() {
                    if let Some((sc, ext)) = evdev_to_xt_scancode(keycode.saturating_sub(8)) {
                        let _ = sess.send(tb_rdp::RdpInputEvent::KeyScancode {
                            scancode: sc,
                            extended: ext,
                            pressed: true,
                        });
                        return gtk4::glib::Propagation::Stop;
                    }
                    if let Some(ch) = keyval.to_unicode() {
                        let mut buf = [0u16; 2];
                        for unit in ch.encode_utf16(&mut buf) {
                            let _ = sess.send(tb_rdp::RdpInputEvent::KeyUnicode {
                                code_unit: *unit,
                                pressed: true,
                            });
                        }
                        return gtk4::glib::Propagation::Stop;
                    }
                }
                gtk4::glib::Propagation::Proceed
            });
        }
        {
            let rdp_ref = Rc::clone(&active_rdp);
            key_ctrl.connect_key_released(move |_, keyval, keycode, _| {
                if let Some(sess) = rdp_ref.borrow().as_ref() {
                    if let Some((sc, ext)) = evdev_to_xt_scancode(keycode.saturating_sub(8)) {
                        let _ = sess.send(tb_rdp::RdpInputEvent::KeyScancode {
                            scancode: sc,
                            extended: ext,
                            pressed: false,
                        });
                        return;
                    }
                    if let Some(ch) = keyval.to_unicode() {
                        let mut buf = [0u16; 2];
                        for unit in ch.encode_utf16(&mut buf) {
                            let _ = sess.send(tb_rdp::RdpInputEvent::KeyUnicode {
                                code_unit: *unit,
                                pressed: false,
                            });
                        }
                    }
                }
            });
        }
        rdp_picture.add_controller(key_ctrl);
        rdp_box.append(&rdp_hdr_bar);
        rdp_box.append(&rdp_picture);
        stack.add_named(&rdp_box, Some("RDP"));

        // Remaining interactive sections backed by real persisted state (`vault.json` + AES-256-GCM `secrets.tbvault`)
        let orgs_dynamic_box = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        let orgs_connect_srv_btn = gtk4::Button::with_label("+ Connect Server");
        orgs_connect_srv_btn.add_css_class("tb-btn-neutral");
        let orgs_new_btn = gtk4::Button::with_label("+ Org");
        orgs_new_btn.add_css_class("tb-btn-primary");
        let teams_new_btn = gtk4::Button::with_label("+ Team");
        teams_new_btn.add_css_class("tb-btn-neutral");
        let orgs_refresh_btn = gtk4::Button::with_label("Sync & Refresh");
        orgs_refresh_btn.add_css_class("tb-btn-neutral");

        let keychain_dynamic_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        let keychain_add_btn = gtk4::Button::from_icon_name("list-add-symbolic");
        keychain_add_btn.set_tooltip_text(Some("New Keychain Identity (Password or SSH Key)"));
        keychain_add_btn.add_css_class("tb-btn-primary");

        let tunnels_dynamic_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        let tunnels_add_btn = gtk4::Button::from_icon_name("list-add-symbolic");
        tunnels_add_btn.set_tooltip_text(Some("New Port Forwarding Rule"));
        tunnels_add_btn.add_css_class("tb-btn-primary");

        let snippets_dynamic_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        let snippets_add_btn = gtk4::Button::from_icon_name("list-add-symbolic");
        snippets_add_btn.set_tooltip_text(Some("New Command Snippet"));
        snippets_add_btn.add_css_class("tb-btn-primary");

        let workspaces_dynamic_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        let workspaces_add_btn = gtk4::Button::from_icon_name("list-add-symbolic");
        workspaces_add_btn.set_tooltip_text(Some("New Split Workspace"));
        workspaces_add_btn.add_css_class("tb-btn-primary");

        let known_hosts_dynamic_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        let known_hosts_refresh_btn = gtk4::Button::from_icon_name("view-refresh-symbolic");
        known_hosts_refresh_btn.set_tooltip_text(Some("Refresh Verified Host Fingerprints"));
        known_hosts_refresh_btn.add_css_class("tb-btn-neutral");

        let sftp_host_combo = gtk4::DropDown::from_strings(&["Choose SSH host…"]);
        let sftp_path_entry = gtk4::Entry::new();
        sftp_path_entry.set_text(".");
        sftp_path_entry.set_placeholder_text(Some("Remote path (e.g. . or /var/log)"));
        sftp_path_entry.set_hexpand(true);
        let sftp_connect_btn = gtk4::Button::from_icon_name("media-playback-start-symbolic");
        sftp_connect_btn.set_tooltip_text(Some("Connect & List Remote Directory"));
        sftp_connect_btn.add_css_class("tb-btn-primary");
        let sftp_mkdir_entry = gtk4::Entry::new();
        sftp_mkdir_entry.set_placeholder_text(Some("New folder…"));
        let sftp_mkdir_btn = gtk4::Button::with_label("+ Folder");
        sftp_mkdir_btn.add_css_class("tb-btn-neutral");
        let sftp_status_lbl = gtk4::Label::new(Some("Select an SSH host and click Connect"));
        sftp_status_lbl.set_xalign(0.0);
        sftp_status_lbl.add_css_class("tb-muted");
        let sftp_local_path: Rc<RefCell<PathBuf>> = Rc::new(RefCell::new(PathBuf::from(
            std::env::var("HOME").unwrap_or_else(|_| "/".to_owned()),
        )));
        let sftp_local_hdr = gtk4::Label::new(Some("Local"));
        sftp_local_hdr.set_xalign(0.0);
        sftp_local_hdr.set_hexpand(true);
        let sftp_local_up_btn = gtk4::Button::with_label("↑ Up");
        sftp_local_up_btn.add_css_class("tb-btn-neutral");
        let sftp_local_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        let sftp_remote_hdr = gtk4::Label::new(Some("Remote · ."));
        sftp_remote_hdr.set_xalign(0.0);
        sftp_remote_hdr.set_hexpand(true);
        let sftp_remote_up_btn = gtk4::Button::with_label("↑ Up");
        sftp_remote_up_btn.add_css_class("tb-btn-neutral");
        let sftp_entries_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);

        for section in [
            SidebarSection::Sftp,
            SidebarSection::PortForwarding,
            SidebarSection::Keychain,
            SidebarSection::Snippets,
            SidebarSection::Workspaces,
            SidebarSection::KnownHosts,
            SidebarSection::OrgsAndTeams,
        ] {
            let page = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
            page.set_margin_top(16);
            page.set_margin_start(16);
            page.set_margin_end(16);
            page.set_margin_bottom(16);

            let hdr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let title = gtk4::Label::new(Some(section.label()));
            title.set_xalign(0.0);
            title.set_hexpand(true);
            hdr_row.append(&title);
            match section {
                SidebarSection::Keychain => hdr_row.append(&keychain_add_btn),
                SidebarSection::PortForwarding => hdr_row.append(&tunnels_add_btn),
                SidebarSection::Snippets => hdr_row.append(&snippets_add_btn),
                SidebarSection::Workspaces => hdr_row.append(&workspaces_add_btn),
                SidebarSection::KnownHosts => hdr_row.append(&known_hosts_refresh_btn),
                SidebarSection::OrgsAndTeams => {
                    hdr_row.append(&orgs_connect_srv_btn);
                    hdr_row.append(&orgs_new_btn);
                    hdr_row.append(&teams_new_btn);
                    hdr_row.append(&orgs_refresh_btn);
                }
                _ => {}
            }
            page.append(&hdr_row);

            let desc = gtk4::Label::new(Some(match section {
                SidebarSection::Sftp => "Dual-pane SFTP v3/v4 browser powered directly by tb-sftp with password and SSH key auth.",
                SidebarSection::PortForwarding => "Async Local (-L), Remote (-R), and Dynamic SOCKS5 (-D) tunnels persisted in your vault.",
                SidebarSection::Keychain => "Reusable SSH keys and passwords encrypted inside TermBase's own AES-256-GCM vault.",
                SidebarSection::Snippets => "Reusable command templates ready to copy or broadcast across panes.",
                SidebarSection::Workspaces => "Saved multi-pane split layouts launched on demand via their explicit Connect button.",
                SidebarSection::KnownHosts => "Strict TOFU SHA-256 host fingerprints pinned for SSH and RDP servers.",
                SidebarSection::OrgsAndTeams => "Connect TermBase Cloud and multiple self-hosted servers, reconcile invitations, and manage Organization & Nested Team Vaults.",
                SidebarSection::Hosts => "",
            }));
            desc.set_xalign(0.0);
            desc.set_wrap(true);
            desc.add_css_class("tb-muted");
            page.append(&desc);

            match section {
                SidebarSection::Sftp => {
                    let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    bar.append(&sftp_host_combo);
                    bar.append(&sftp_path_entry);
                    bar.append(&sftp_connect_btn);
                    bar.append(&sftp_mkdir_entry);
                    bar.append(&sftp_mkdir_btn);
                    page.append(&bar);
                    page.append(&sftp_status_lbl);

                    let local_col = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
                    let lh_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                    lh_row.append(&sftp_local_hdr);
                    lh_row.append(&sftp_local_up_btn);
                    local_col.append(&lh_row);
                    local_col.append(
                        &gtk4::ScrolledWindow::builder()
                            .vexpand(true)
                            .hexpand(true)
                            .child(&sftp_local_box)
                            .build(),
                    );

                    let remote_col = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
                    let rh_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                    rh_row.append(&sftp_remote_hdr);
                    rh_row.append(&sftp_remote_up_btn);
                    remote_col.append(&rh_row);
                    remote_col.append(
                        &gtk4::ScrolledWindow::builder()
                            .vexpand(true)
                            .hexpand(true)
                            .child(&sftp_entries_box)
                            .build(),
                    );

                    let paned = gtk4::Paned::new(gtk4::Orientation::Horizontal);
                    paned.set_vexpand(true);
                    paned.set_hexpand(true);
                    paned.set_wide_handle(true);
                    paned.set_start_child(Some(&local_col));
                    paned.set_end_child(Some(&remote_col));
                    page.append(&paned);
                }
                SidebarSection::Keychain => {
                    let sc = gtk4::ScrolledWindow::builder()
                        .vexpand(true)
                        .child(&keychain_dynamic_box)
                        .build();
                    page.append(&sc);
                }
                SidebarSection::PortForwarding => {
                    let sc = gtk4::ScrolledWindow::builder()
                        .vexpand(true)
                        .child(&tunnels_dynamic_box)
                        .build();
                    page.append(&sc);
                }
                SidebarSection::Snippets => {
                    let sc = gtk4::ScrolledWindow::builder()
                        .vexpand(true)
                        .child(&snippets_dynamic_box)
                        .build();
                    page.append(&sc);
                }
                SidebarSection::Workspaces => {
                    let sc = gtk4::ScrolledWindow::builder()
                        .vexpand(true)
                        .child(&workspaces_dynamic_box)
                        .build();
                    page.append(&sc);
                }
                SidebarSection::KnownHosts => {
                    let sc = gtk4::ScrolledWindow::builder()
                        .vexpand(true)
                        .child(&known_hosts_dynamic_box)
                        .build();
                    page.append(&sc);
                }
                SidebarSection::OrgsAndTeams => {
                    let org_scroll = gtk4::ScrolledWindow::builder()
                        .vexpand(true)
                        .child(&orgs_dynamic_box)
                        .build();
                    page.append(&org_scroll);
                }
                SidebarSection::Hosts => {}
            }
            stack.add_named(&page, Some(section.label()));
        }

        // Wire shared tokio runtime for live Linux RDP sessions
        let rdp_rt = Rc::new(tokio::runtime::Runtime::new().ok());

        // Deferred parent window slot & host editor / vault-scoped section refresh callbacks
        let window_slot: Rc<RefCell<Option<adw::ApplicationWindow>>> = Rc::new(RefCell::new(None));
        let open_host_editor: Rc<RefCell<Option<HostEditorFn>>> = Rc::new(RefCell::new(None));
        let render_keychain: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
        let render_tunnels: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
        let render_snippets: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
        let render_workspaces: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
        let cloud_sync_slot: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));

        // Populate Termius-style Groups + Host Cards Grid helper
        let render_hosts: Rc<RefCell<Option<HostRenderFn>>> = Rc::new(RefCell::new(None));
        let render_hosts_fn: HostRenderFn = {
            let state = Rc::clone(&state);
            let groups_hdr = groups_hdr.clone();
            let groups_flow = groups_flow.clone();
            let hosts_hdr = hosts_hdr.clone();
            let host_flow = host_flow.clone();
            let breadcrumb_bar = breadcrumb_bar.clone();
            let stack = stack.clone();
            let active_rdp = Rc::clone(&active_rdp);
            let last_rdp_gen = Rc::clone(&last_rdp_gen);
            let rdp_last_resize = Rc::clone(&rdp_last_resize);
            let rdp_was_connected = Rc::clone(&rdp_was_connected);
            let rdp_banner = rdp_banner.clone();
            let rdp_rt = Rc::clone(&rdp_rt);
            let new_group_b = new_group_btn.clone();
            let new_host_b = new_host_btn.clone();
            let self_ref = Rc::clone(&render_hosts);
            let win_slot = Rc::clone(&window_slot);
            let edit_host_slot = Rc::clone(&open_host_editor);
            let open_term_tab_slot = Rc::clone(&open_term_tab_slot);
            let last_rdp_host = Rc::clone(&last_rdp_host);
            let rdp_nla_override = Rc::clone(&rdp_nla_override);
            let sync_slot_h = Rc::clone(&cloud_sync_slot);
            Rc::new(move |filter: &str| {
                while let Some(child) = breadcrumb_bar.first_child() {
                    breadcrumb_bar.remove(&child);
                }
                while let Some(child) = groups_flow.first_child() {
                    groups_flow.remove(&child);
                }
                while let Some(child) = host_flow.first_child() {
                    host_flow.remove(&child);
                }
                let q = filter.trim().to_lowercase();
                let st = state.borrow();
                let active_gid = st.active_group_id.clone();

                // Breadcrumb bar when drilled into a group (also a drop target to move/Ctrl-duplicate to All Hosts)
                if let Some(ref gid) = active_gid
                    && q.is_empty()
                {
                    breadcrumb_bar.set_visible(true);
                    let all_btn = gtk4::Button::with_label("← All Hosts");
                    all_btn.add_css_class("tb-nav-btn");
                    {
                        let st_b = Rc::clone(&state);
                        let r_ref = Rc::clone(&self_ref);
                        all_btn.connect_clicked(move |_| {
                            st_b.borrow_mut().active_group_id = None;
                            if let Some(f) = r_ref.borrow().as_ref() {
                                f("");
                            }
                        });
                    }
                    {
                        let drop = gtk4::DropTarget::new(
                            String::static_type(),
                            gtk4::gdk::DragAction::MOVE | gtk4::gdk::DragAction::COPY,
                        );
                        let st_d = Rc::clone(&state);
                        let r_ref = Rc::clone(&self_ref);
                        let sync_d = Rc::clone(&sync_slot_h);
                        drop.connect_drop(move |target, val, _, _| {
                            let Ok(payload) = val.get::<String>() else {
                                return false;
                            };
                            let Some(host_id) = payload.strip_prefix("termbase-host:") else {
                                return false;
                            };
                            let is_copy = target.current_drop().is_some_and(|d| {
                                d.actions() == gtk4::gdk::DragAction::COPY
                            });
                            if is_copy {
                                let _ = st_d
                                    .borrow_mut()
                                    .duplicate_host(host_id, DuplicateTargetGroup::TopLevel);
                            } else {
                                let _ = st_d.borrow_mut().move_host(host_id, None);
                            }
                            if let Some(f) = r_ref.borrow().as_ref() {
                                f("");
                            }
                            if let Some(s) = sync_d.borrow().as_ref() {
                                s();
                            }
                            true
                        });
                        all_btn.add_controller(drop);
                    }
                    breadcrumb_bar.append(&all_btn);
                    let group_title = st
                        .doc
                        .groups
                        .iter()
                        .find(|g| &g.id == gid)
                        .map_or("Group", |g| g.name.as_str());
                    let sep = gtk4::Label::new(Some(&format!("›  {group_title}")));
                    breadcrumb_bar.append(&sep);
                } else {
                    breadcrumb_bar.set_visible(false);
                }

                // Render Groups cards (with DropTarget: drop = Move, Ctrl+drop = Duplicate)
                let mut visible_group_count = 0usize;
                for grp in &st.doc.groups {
                    if !st.matches_active_vault(&grp.vault_id) {
                        continue;
                    }
                    let matches = if q.is_empty() {
                        grp.parent_group_id == active_gid
                    } else {
                        grp.name.to_lowercase().contains(&q)
                    };
                    if !matches {
                        continue;
                    }
                    visible_group_count += 1;
                    let count = st
                        .doc
                        .hosts
                        .iter()
                        .filter(|h| {
                            h.group_id.as_deref() == Some(grp.id.as_str())
                                || h.group_id.as_deref() == Some(grp.name.as_str())
                        })
                        .count();
                    let gcard = gtk4::Button::new();
                    gcard.add_css_class("tb-group-card");
                    gcard.set_width_request(280);
                    let inner = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
                    let title = gtk4::Label::new(Some(&format!("📁  {}", grp.name)));
                    title.set_xalign(0.0);
                    title.set_wrap(true);
                    title.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
                    let sub = gtk4::Label::new(Some(&format!(
                        "{count} {}",
                        if count == 1 { "host" } else { "hosts" }
                    )));
                    sub.set_xalign(0.0);
                    sub.add_css_class("tb-muted");
                    inner.append(&title);
                    inner.append(&sub);
                    gcard.set_child(Some(&inner));
                    {
                        let st_g = Rc::clone(&state);
                        let target_gid = grp.id.clone();
                        let r_ref = Rc::clone(&self_ref);
                        gcard.connect_clicked(move |_| {
                            st_g.borrow_mut().active_group_id = Some(target_gid.clone());
                            if let Some(f) = r_ref.borrow().as_ref() {
                                f("");
                            }
                        });
                    }
                    {
                        let drop = gtk4::DropTarget::new(
                            String::static_type(),
                            gtk4::gdk::DragAction::MOVE | gtk4::gdk::DragAction::COPY,
                        );
                        let st_d = Rc::clone(&state);
                        let target_gid = grp.id.clone();
                        let r_ref = Rc::clone(&self_ref);
                        let sync_d = Rc::clone(&sync_slot_h);
                        drop.connect_drop(move |target, val, _, _| {
                            let Ok(payload) = val.get::<String>() else {
                                return false;
                            };
                            let Some(host_id) = payload.strip_prefix("termbase-host:") else {
                                return false;
                            };
                            let is_copy = target.current_drop().is_some_and(|d| {
                                d.actions() == gtk4::gdk::DragAction::COPY
                            });
                            if is_copy {
                                let _ = st_d.borrow_mut().duplicate_host(
                                    host_id,
                                    DuplicateTargetGroup::Group(target_gid.clone()),
                                );
                            } else {
                                let _ = st_d
                                    .borrow_mut()
                                    .move_host(host_id, Some(target_gid.clone()));
                            }
                            if let Some(f) = r_ref.borrow().as_ref() {
                                f("");
                            }
                            if let Some(s) = sync_d.borrow().as_ref() {
                                s();
                            }
                            true
                        });
                        gcard.add_controller(drop);
                    }
                    {
                        let gctx = gtk4::GestureClick::new();
                        gctx.set_button(3);
                        let parent_w = gcard.clone();
                        let st_m = Rc::clone(&state);
                        let r_ref = Rc::clone(&self_ref);
                        let gid_c = grp.id.clone();
                        let host_btn_trigger = new_host_b.clone();
                        let folder_btn_trigger = new_group_b.clone();
                        let sync_gm = Rc::clone(&sync_slot_h);
                        gctx.connect_pressed(move |g, _, x, y| {
                            g.set_state(gtk4::EventSequenceState::Claimed);
                            let pop = gtk4::Popover::new();
                            pop.set_parent(&parent_w);
                            #[allow(clippy::cast_possible_truncation)]
                            pop.set_pointing_to(Some(&gtk4::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                            pop.set_has_arrow(false);
                            let box_m = gtk4::Box::new(gtk4::Orientation::Vertical, 2);

                            let open_b = gtk4::Button::with_label("Open Folder");
                            open_b.add_css_class("flat");
                            {
                                let p_ref = pop.clone();
                                let st_c = Rc::clone(&st_m);
                                let r_c = Rc::clone(&r_ref);
                                let gid_v = gid_c.clone();
                                open_b.connect_clicked(move |_| {
                                    p_ref.popdown();
                                    st_c.borrow_mut().active_group_id = Some(gid_v.clone());
                                    if let Some(f) = r_c.borrow().as_ref() {
                                        f("");
                                    }
                                });
                            }
                            box_m.append(&open_b);

                            let new_conn = gtk4::Button::with_label("New Connection in Folder…");
                            new_conn.add_css_class("flat");
                            {
                                let p_ref = pop.clone();
                                let st_c = Rc::clone(&st_m);
                                let gid_v = gid_c.clone();
                                let hb = host_btn_trigger.clone();
                                new_conn.connect_clicked(move |_| {
                                    p_ref.popdown();
                                    st_c.borrow_mut().active_group_id = Some(gid_v.clone());
                                    hb.emit_clicked();
                                });
                            }
                            box_m.append(&new_conn);

                            let new_sub = gtk4::Button::with_label("New Subfolder…");
                            new_sub.add_css_class("flat");
                            {
                                let p_ref = pop.clone();
                                let st_c = Rc::clone(&st_m);
                                let gid_v = gid_c.clone();
                                let gb = folder_btn_trigger.clone();
                                new_sub.connect_clicked(move |_| {
                                    p_ref.popdown();
                                    st_c.borrow_mut().active_group_id = Some(gid_v.clone());
                                    gb.emit_clicked();
                                });
                            }
                            box_m.append(&new_sub);

                            let del_b = gtk4::Button::with_label("Delete Folder");
                            del_b.add_css_class("flat");
                            {
                                let p_ref = pop.clone();
                                let st_c = Rc::clone(&st_m);
                                let r_c = Rc::clone(&r_ref);
                                let sync_c = Rc::clone(&sync_gm);
                                let gid_v = gid_c.clone();
                                del_b.connect_clicked(move |_| {
                                    p_ref.popdown();
                                    let _ = st_c.borrow_mut().delete_group(&gid_v);
                                    if let Some(f) = r_c.borrow().as_ref() {
                                        f("");
                                    }
                                    if let Some(s) = sync_c.borrow().as_ref() {
                                        s();
                                    }
                                });
                            }
                            box_m.append(&del_b);

                            pop.set_child(Some(&box_m));
                            pop.connect_closed(WidgetExt::unparent);
                            pop.popup();
                        });
                        gcard.add_controller(gctx);
                    }
                    groups_flow.insert(&gcard, -1);
                }
                groups_hdr.set_visible(visible_group_count > 0);
                groups_flow.set_visible(visible_group_count > 0);
                groups_hdr.set_text(&format!("GROUPS  {visible_group_count}"));

                // Render Host cards (Draggable into Groups; Ctrl+Drop Duplicates; Right-click Context Menu)
                let all_groups_snapshot: Vec<(String, String)> = st
                    .doc
                    .groups
                    .iter()
                    .map(|g| (g.id.clone(), g.name.clone()))
                    .collect();
                let mut visible_host_count = 0usize;
                for host in &st.doc.hosts {
                    if !st.matches_active_vault(&host.vault_id) {
                        continue;
                    }
                    if !q.is_empty() {
                        if !host.label.to_lowercase().contains(&q)
                            && !host.address.to_lowercase().contains(&q)
                        {
                            continue;
                        }
                    } else if let Some(ref gid) = active_gid {
                        let gname = st
                            .doc
                            .groups
                            .iter()
                            .find(|g| &g.id == gid)
                            .map(|g| g.name.as_str());
                        let in_grp = host.group_id.as_deref() == Some(gid.as_str())
                            || (gname.is_some() && host.group_id.as_deref() == gname);
                        if !in_grp {
                            continue;
                        }
                    } else {
                        let assigned_to_known = host.group_id.as_deref().is_some_and(|hid| {
                            st.doc
                                .groups
                                .iter()
                                .any(|g| g.id == hid || g.name.eq_ignore_ascii_case(hid))
                        });
                        if assigned_to_known {
                            continue;
                        }
                    }
                    visible_host_count += 1;

                    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                    card.add_css_class("tb-card");
                    card.set_width_request(320);

                    let drag_src = gtk4::DragSource::new();
                    drag_src.set_actions(gtk4::gdk::DragAction::MOVE | gtk4::gdk::DragAction::COPY);
                    {
                        let drag_payload = format!("termbase-host:{}", host.id);
                        drag_src.connect_prepare(move |_, _, _| {
                            Some(gtk4::gdk::ContentProvider::for_value(
                                &drag_payload.to_value(),
                            ))
                        });
                    }
                    card.add_controller(drag_src);

                    let top_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                    top_row.set_valign(gtk4::Align::Start);
                    let proto_code = match host.protocol {
                        Protocol::Ssh => "SH",
                        Protocol::Rdp => "RD",
                        Protocol::Mosh => "MS",
                        Protocol::Telnet => "TL",
                        Protocol::Serial => "SR",
                        Protocol::LocalPty => "PT",
                        Protocol::AwsSsm => "SM",
                        Protocol::KubectlExec => "K8",
                    };
                    let proto_badge = gtk4::Label::new(Some(proto_code));
                    proto_badge.set_width_request(34);
                    proto_badge.set_height_request(34);
                    proto_badge.set_valign(gtk4::Align::Start);
                    proto_badge.add_css_class("tb-proto-badge");

                    let title_col = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
                    title_col.set_hexpand(true);
                    let title = gtk4::Label::new(Some(&host.label));
                    title.set_hexpand(true);
                    title.set_xalign(0.0);
                    title.set_wrap(true);
                    title.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
                    title.add_css_class("tb-host-title");

                    let port_part = host.port.map_or_else(String::new, |p| format!(":{p}"));
                    let addr_lbl = gtk4::Label::new(Some(&format!(
                        "{}@{}{port_part}",
                        host.username.as_deref().unwrap_or("user"),
                        host.address
                    )));
                    addr_lbl.set_xalign(0.0);
                    addr_lbl.set_wrap(true);
                    addr_lbl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
                    addr_lbl.add_css_class("tb-muted");
                    addr_lbl.add_css_class("monospace");
                    title_col.append(&title);
                    title_col.append(&addr_lbl);

                    let badge = gtk4::Label::new(Some(&format!(
                        "● {}",
                        format!("{:?}", host.environment).to_uppercase()
                    )));
                    badge.set_valign(gtk4::Align::Start);
                    badge.add_css_class(match host.environment {
                        EnvironmentTier::Production => "tb-badge-prod",
                        EnvironmentTier::Staging => "tb-badge-stg",
                        _ => "tb-badge-local",
                    });
                    top_row.append(&proto_badge);
                    top_row.append(&title_col);
                    top_row.append(&badge);

                    let card_div = gtk4::Separator::new(gtk4::Orientation::Horizontal);

                    let bottom_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
                    let proto_upper = format!("{:?}", host.protocol).to_uppercase();
                    let route_str = host
                        .jump_chain
                        .first()
                        .map_or("Direct", |h| h.hostname.as_str());
                    let proto_lbl = gtk4::Label::new(Some(&format!("{proto_upper} · {route_str}")));
                    proto_lbl.set_hexpand(true);
                    proto_lbl.set_xalign(0.0);
                    proto_lbl.add_css_class("tb-muted");

                    let details_btn = gtk4::Button::from_icon_name("dialog-information-symbolic");
                    details_btn.set_tooltip_text(Some("View Host Details"));
                    details_btn.add_css_class("tb-btn-neutral");
                    {
                        let win_r = Rc::clone(&win_slot);
                        let h_det = host.clone();
                        let st_det = Rc::clone(&state);
                        let ed_det = Rc::clone(&edit_host_slot);
                        details_btn.connect_clicked(move |_| {
                            if let Some(w) = win_r.borrow().as_ref() {
                                let has_pw = st_det.borrow().host_password(&h_det.id).is_some();
                                let has_key = st_det.borrow().host_key_pem(&h_det.id).is_some();
                                let auth_str = if has_key {
                                    "SSH Private Key (AES-256-GCM Vault)"
                                } else if has_pw {
                                    "Password (AES-256-GCM Vault)"
                                } else {
                                    "None / SSH Agent"
                                };
                                let vault_disp = st_det.borrow().vault_display_name(&h_det.vault_id);
                                let dlg = adw::Dialog::builder().content_width(520).build();
                                let root = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
                                root.set_margin_top(18);
                                root.set_margin_bottom(18);
                                root.set_margin_start(20);
                                root.set_margin_end(20);

                                let hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                                let ht = gtk4::Label::new(Some(&h_det.label));
                                ht.set_hexpand(true);
                                ht.set_xalign(0.0);
                                ht.add_css_class("title-3");
                                let cx = gtk4::Button::from_icon_name("window-close-symbolic");
                                cx.add_css_class("flat");
                                cx.add_css_class("circular");
                                {
                                    let dc = dlg.clone();
                                    cx.connect_clicked(move |_| {
                                        let _ = dc.close();
                                    });
                                }
                                hdr.append(&ht);
                                hdr.append(&cx);
                                root.append(&hdr);

                                let card_d = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                                card_d.add_css_class("tb-card");
                                let rows: [(&str, String); 6] = [
                                    ("Protocol", format!("{:?}", h_det.protocol).to_uppercase()),
                                    ("Address", format!("{}:{}", h_det.address, h_det.port.unwrap_or(0))),
                                    ("Username", h_det.username.as_deref().unwrap_or("—").to_owned()),
                                    ("Environment", format!("{:?}", h_det.environment).to_uppercase()),
                                    ("Vault Scope", vault_disp),
                                    ("Credentials", auth_str.to_owned()),
                                ];
                                for (k, v) in rows {
                                    let r = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
                                    let kl = gtk4::Label::new(Some(k));
                                    kl.add_css_class("tb-muted");
                                    kl.set_xalign(0.0);
                                    kl.set_width_request(120);
                                    let vl = gtk4::Label::new(Some(&v));
                                    vl.set_xalign(0.0);
                                    vl.set_hexpand(true);
                                    vl.set_selectable(true);
                                    vl.set_wrap(true);
                                    vl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
                                    r.append(&kl);
                                    r.append(&vl);
                                    card_d.append(&r);
                                }
                                root.append(&card_d);

                                let ftr = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                                ftr.set_halign(gtk4::Align::End);
                                let done_b = gtk4::Button::with_label("Done");
                                done_b.add_css_class("tb-btn-neutral");
                                {
                                    let dc = dlg.clone();
                                    done_b.connect_clicked(move |_| {
                                        let _ = dc.close();
                                    });
                                }
                                let edit_b = gtk4::Button::with_label("Edit Connection");
                                edit_b.add_css_class("tb-btn-primary");
                                {
                                    let dc = dlg.clone();
                                    let ecb = Rc::clone(&ed_det);
                                    let hc = h_det.clone();
                                    edit_b.connect_clicked(move |_| {
                                        let _ = dc.close();
                                        if let Some(cb) = ecb.borrow().as_ref() {
                                            cb(Some(hc.clone()), hc.protocol);
                                        }
                                    });
                                }
                                ftr.append(&done_b);
                                ftr.append(&edit_b);
                                root.append(&ftr);

                                dlg.set_child(Some(&root));
                                dlg.present(Some(w));
                            }
                        });
                    }

                    let edit_btn = gtk4::Button::from_icon_name("document-edit-symbolic");
                    edit_btn.set_tooltip_text(Some("Edit Connection"));
                    edit_btn.add_css_class("tb-btn-neutral");
                    {
                        let edit_cb = Rc::clone(&edit_host_slot);
                        let h_ed = host.clone();
                        edit_btn.connect_clicked(move |_| {
                            if let Some(cb) = edit_cb.borrow().as_ref() {
                                cb(Some(h_ed.clone()), h_ed.protocol);
                            }
                        });
                    }

                    let dup_btn = gtk4::Button::from_icon_name("edit-copy-symbolic");
                    dup_btn.set_tooltip_text(Some("Duplicate Connection"));
                    dup_btn.add_css_class("tb-btn-neutral");
                    {
                        let st_dup = Rc::clone(&state);
                        let r_ref = Rc::clone(&self_ref);
                        let sync_d = Rc::clone(&sync_slot_h);
                        let hid = host.id.clone();
                        dup_btn.connect_clicked(move |_| {
                            let _ = st_dup
                                .borrow_mut()
                                .duplicate_host(&hid, DuplicateTargetGroup::SameGroup);
                            if let Some(f) = r_ref.borrow().as_ref() {
                                f("");
                            }
                            if let Some(s) = sync_d.borrow().as_ref() {
                                s();
                            }
                        });
                    }

                    let del_btn = gtk4::Button::from_icon_name("user-trash-symbolic");
                    del_btn.set_tooltip_text(Some("Delete Connection"));
                    del_btn.add_css_class("tb-btn-neutral");
                    {
                        let st_del = Rc::clone(&state);
                        let r_ref = Rc::clone(&self_ref);
                        let sync_d = Rc::clone(&sync_slot_h);
                        let hid = host.id.clone();
                        del_btn.connect_clicked(move |_| {
                            let _ = st_del.borrow_mut().delete_host(&hid);
                            if let Some(f) = r_ref.borrow().as_ref() {
                                f("");
                            }
                            if let Some(s) = sync_d.borrow().as_ref() {
                                s();
                            }
                        });
                    }

                    let connect_btn = gtk4::Button::from_icon_name("media-playback-start-symbolic");
                    connect_btn.set_tooltip_text(Some(&format!("Connect to {}", host.label)));
                    connect_btn.add_css_class("tb-btn-primary");
                    let st_stack = stack.clone();
                    let target_page = if host.protocol == Protocol::Rdp {
                        "RDP"
                    } else {
                        "Terminal"
                    };
                    let rdp_lbl = rdp_banner.clone();
                    let rdp_slot = Rc::clone(&active_rdp);
                    let rdp_gen_c = Rc::clone(&last_rdp_gen);
                    let rdp_res_c = Rc::clone(&rdp_last_resize);
                    let rdp_conn_c = Rc::clone(&rdp_was_connected);
                    let rdp_rt_c = Rc::clone(&rdp_rt);
                    let last_rdp_c = Rc::clone(&last_rdp_host);
                    let nla_ovr_c = Rc::clone(&rdp_nla_override);
                    let st_for_rdp = Rc::clone(&state);
                    let open_term_c = Rc::clone(&open_term_tab_slot);
                    let host_clone = host.clone();
                    let host_summary = format!(
                        "{:?} · RDP · {}@{}:{}",
                        host.environment,
                        host.username.as_deref().unwrap_or("Administrator"),
                        host.address,
                        host.port.unwrap_or(3389)
                    );
                    connect_btn.connect_clicked(move |_| {
                        if target_page == "RDP" {
                            *last_rdp_c.borrow_mut() = Some(host_clone.clone());
                            nla_ovr_c.set(None);
                            rdp_lbl.set_text(&host_summary);
                            *rdp_gen_c.borrow_mut() = u64::MAX;
                            *rdp_res_c.borrow_mut() = (0, 0);
                            *rdp_conn_c.borrow_mut() = false;
                            let saved_pw = st_for_rdp
                                .borrow()
                                .host_password(&host_clone.id)
                                .unwrap_or_default();
                            if let Some(rt) = rdp_rt_c.as_ref() {
                                let _guard = rt.enter();
                                let kh = LinuxWorkbenchState::default_vault_path()
                                    .with_file_name("rdp_known_hosts.json");
                                let cfg = host_clone.rdp.clone().unwrap_or_default();
                                let sess = tb_rdp::RdpSession::spawn(
                                    tb_rdp::RdpConnectParams {
                                        host: host_clone.address.clone(),
                                        port: host_clone.port.unwrap_or(3389),
                                        domain: cfg.domain.clone(),
                                        username: host_clone
                                            .username
                                            .clone()
                                            .unwrap_or_else(|| "Administrator".to_owned()),
                                        password: zeroize::Zeroizing::new(saved_pw),
                                        config: cfg,
                                        accept_new_cert: true,
                                        timeout: std::time::Duration::from_secs(20),
                                    },
                                    kh,
                                );
                                *rdp_slot.borrow_mut() = Some(sess);
                            }
                            st_stack.set_visible_child_name("RDP");
                        } else if let Some(open_fn) = open_term_c.borrow().as_ref() {
                            open_fn(Some(host_clone.clone()), None, None);
                        }
                    });

                    // Host card right-click context menu (Connect, Duplicate, Move/Duplicate to Folder, Delete)
                    {
                        let hctx = gtk4::GestureClick::new();
                        hctx.set_button(3);
                        let parent_c = card.clone();
                        let st_m = Rc::clone(&state);
                        let r_ref = Rc::clone(&self_ref);
                        let hid = host.id.clone();
                        let conn_b = connect_btn.clone();
                        let grps_snap = all_groups_snapshot.clone();
                        let sync_hm = Rc::clone(&sync_slot_h);
                        hctx.connect_pressed(move |g, _, x, y| {
                            g.set_state(gtk4::EventSequenceState::Claimed);
                            let pop = gtk4::Popover::new();
                            pop.set_parent(&parent_c);
                            #[allow(clippy::cast_possible_truncation)]
                            pop.set_pointing_to(Some(&gtk4::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                            pop.set_has_arrow(false);
                            let mbox = gtk4::Box::new(gtk4::Orientation::Vertical, 2);

                            let b_conn = gtk4::Button::with_label("Connect");
                            b_conn.add_css_class("flat");
                            {
                                let p_ref = pop.clone();
                                let cb = conn_b.clone();
                                b_conn.connect_clicked(move |_| {
                                    p_ref.popdown();
                                    cb.emit_clicked();
                                });
                            }
                            mbox.append(&b_conn);

                            let b_dup = gtk4::Button::with_label("Duplicate Connection");
                            b_dup.add_css_class("flat");
                            {
                                let p_ref = pop.clone();
                                let st_c = Rc::clone(&st_m);
                                let r_c = Rc::clone(&r_ref);
                                let sync_c = Rc::clone(&sync_hm);
                                let id_v = hid.clone();
                                b_dup.connect_clicked(move |_| {
                                    p_ref.popdown();
                                    let _ = st_c
                                        .borrow_mut()
                                        .duplicate_host(&id_v, DuplicateTargetGroup::SameGroup);
                                    if let Some(f) = r_c.borrow().as_ref() {
                                        f("");
                                    }
                                    if let Some(s) = sync_c.borrow().as_ref() {
                                        s();
                                    }
                                });
                            }
                            mbox.append(&b_dup);

                            let b_root = gtk4::Button::with_label("Move to All Hosts (Top Level)");
                            b_root.add_css_class("flat");
                            {
                                let p_ref = pop.clone();
                                let st_c = Rc::clone(&st_m);
                                let r_c = Rc::clone(&r_ref);
                                let sync_c = Rc::clone(&sync_hm);
                                let id_v = hid.clone();
                                b_root.connect_clicked(move |_| {
                                    p_ref.popdown();
                                    let _ = st_c.borrow_mut().move_host(&id_v, None);
                                    if let Some(f) = r_c.borrow().as_ref() {
                                        f("");
                                    }
                                    if let Some(s) = sync_c.borrow().as_ref() {
                                        s();
                                    }
                                });
                            }
                            mbox.append(&b_root);

                            for (gid, gname) in &grps_snap {
                                let b_mv = gtk4::Button::with_label(&format!("Move to {gname}"));
                                b_mv.add_css_class("flat");
                                {
                                    let p_ref = pop.clone();
                                    let st_c = Rc::clone(&st_m);
                                    let r_c = Rc::clone(&r_ref);
                                    let sync_c = Rc::clone(&sync_hm);
                                    let id_v = hid.clone();
                                    let gv = gid.clone();
                                    b_mv.connect_clicked(move |_| {
                                        p_ref.popdown();
                                        let _ = st_c.borrow_mut().move_host(&id_v, Some(gv.clone()));
                                        if let Some(f) = r_c.borrow().as_ref() {
                                            f("");
                                        }
                                        if let Some(s) = sync_c.borrow().as_ref() {
                                            s();
                                        }
                                    });
                                }
                                mbox.append(&b_mv);
                            }

                            let b_del = gtk4::Button::with_label("Delete Connection");
                            b_del.add_css_class("flat");
                            {
                                let p_ref = pop.clone();
                                let st_c = Rc::clone(&st_m);
                                let r_c = Rc::clone(&r_ref);
                                let sync_c = Rc::clone(&sync_hm);
                                let id_v = hid.clone();
                                b_del.connect_clicked(move |_| {
                                    p_ref.popdown();
                                    let _ = st_c.borrow_mut().delete_host(&id_v);
                                    if let Some(f) = r_c.borrow().as_ref() {
                                        f("");
                                    }
                                    if let Some(s) = sync_c.borrow().as_ref() {
                                        s();
                                    }
                                });
                            }
                            mbox.append(&b_del);

                            pop.set_child(Some(&mbox));
                            pop.connect_closed(WidgetExt::unparent);
                            pop.popup();
                        });
                        card.add_controller(hctx);
                    }

                    bottom_row.append(&proto_lbl);
                    bottom_row.append(&details_btn);
                    bottom_row.append(&edit_btn);
                    bottom_row.append(&dup_btn);
                    bottom_row.append(&del_btn);
                    bottom_row.append(&connect_btn);

                    card.append(&top_row);
                    card.append(&card_div);
                    card.append(&bottom_row);
                    host_flow.insert(&card, -1);
                }
                let show_hosts_section = visible_host_count > 0 || visible_group_count == 0;
                hosts_hdr.set_visible(show_hosts_section);
                host_flow.set_visible(show_hosts_section);
                hosts_hdr.set_text(&format!("HOSTS  {visible_host_count}"));
            })
        };
        *render_hosts.borrow_mut() = Some(Rc::clone(&render_hosts_fn));
        render_hosts_fn("");

        // Left Sidebar Rail (248px pure neutral, ON by default, Team/Org Switcher + User/Login/SignUp pinned at bottom)
        let sidebar = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        sidebar.add_css_class("tb-sidebar");
        sidebar.set_width_request(248);

        let brand_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        brand_row.set_valign(gtk4::Align::Center);
        brand_row.append(&build_termbase_app_mark(28));
        let brand_col = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let brand_title = gtk4::Label::new(Some("TermBase"));
        brand_title.set_xalign(0.0);
        brand_col.append(&brand_title);
        let ph_link = gtk4::LinkButton::with_label("https://pixelhaven.mv/", "by Pixel Haven");
        ph_link.add_css_class("tb-muted");
        brand_col.append(&ph_link);
        brand_row.append(&brand_col);
        sidebar.append(&brand_row);

        for section in SidebarSection::ALL {
            let btn = gtk4::Button::with_label(section.label());
            btn.add_css_class("tb-nav-btn");
            if section == SidebarSection::Hosts {
                btn.add_css_class("tb-nav-btn-active");
            }
            let st_stack = stack.clone();
            let target = section.label();
            btn.connect_clicked(move |_| {
                st_stack.set_visible_child_name(target);
            });
            sidebar.append(&btn);
        }

        let sb_spacer = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        sb_spacer.set_vexpand(true);
        sidebar.append(&sb_spacer);

        // Always-displayed bottom Team/Org Vault Switcher grouped by Primary + Linked Self-Hosted Servers
        type LinkedPkceFn = Rc<dyn Fn(String, String, String)>;
        let connect_server_slot: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
        let linked_pkce_slot: Rc<RefCell<Option<LinkedPkceFn>>> = Rc::new(RefCell::new(None));
        let vault_scope_tags: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let suppress_vault_cb: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));
        let vault_switcher =
            gtk4::DropDown::from_strings(&["All Vaults", "Personal Vault", "Organizations & Teams…"]);
        vault_switcher.set_margin_top(6);
        let rebuild_vault_switcher: Rc<dyn Fn()> = {
            let st_v = Rc::clone(&state);
            let dd = vault_switcher.clone();
            let tags_ref = Rc::clone(&vault_scope_tags);
            let sup_ref = Rc::clone(&suppress_vault_cb);
            Rc::new(move || {
                *sup_ref.borrow_mut() = true;
                let st = st_v.borrow();
                let mut labels: Vec<String> = vec!["All Vaults".to_owned()];
                let mut scopes: Vec<String> = vec!["all".to_owned()];

                if !st.linked_servers.is_empty() {
                    labels.push(format!("── {} (Primary) ──", st.primary_server_display_name()));
                    scopes.push("hdr:primary".to_owned());
                }
                labels.push(if st.linked_servers.is_empty() {
                    "Personal Vault".to_owned()
                } else {
                    "  Personal Vault".to_owned()
                });
                scopes.push("personal".to_owned());

                for org in st.orgs.iter().filter(|o| o.server_id.is_none()) {
                    let prefix = if st.linked_servers.is_empty() { "" } else { "  " };
                    labels.push(format!("{prefix}{} ({})", org.name, org.role));
                    scopes.push(org.vault_scope());
                    for team in st
                        .teams
                        .iter()
                        .filter(|t| t.server_id.is_none() && t.organization_id == org.id)
                    {
                        labels.push(format!("{prefix}  ↳ {}", team.name));
                        scopes.push(team.vault_scope());
                    }
                }
                for team in st.teams.iter().filter(|t| {
                    t.server_id.is_none()
                        && !st
                            .orgs
                            .iter()
                            .any(|o| o.server_id.is_none() && o.id == t.organization_id)
                }) {
                    labels.push(format!("  Team: {}", team.name));
                    scopes.push(team.vault_scope());
                }

                for srv in &st.linked_servers {
                    let badge = if srv.is_private_or_unreachable {
                        srv.reachability_label.as_str()
                    } else if !srv.signed_in {
                        "Sign in"
                    } else if srv.auth_expired {
                        "Session expired"
                    } else {
                        "Online"
                    };
                    labels.push(format!("── {} · {badge} ──", srv.display_title()));
                    scopes.push(format!("hdr:{}", srv.id));

                    if (!srv.signed_in || srv.auth_expired) && !srv.is_private_or_unreachable {
                        labels.push(format!("  Sign in to {}…", srv.display_title()));
                        scopes.push(format!("signin:{}", srv.id));
                    }
                    if srv.include_personal_vault {
                        labels.push(format!("  Personal Vault ({})", srv.display_title()));
                        scopes.push(srv.scoped_vault_id("personal"));
                    }
                    for org in st
                        .orgs
                        .iter()
                        .filter(|o| o.server_id.as_deref() == Some(srv.id.as_str()))
                    {
                        labels.push(format!("  {} ({})", org.name, org.role));
                        scopes.push(org.vault_scope());
                        for team in st.teams.iter().filter(|t| {
                            t.server_id.as_deref() == Some(srv.id.as_str())
                                && t.organization_id == org.id
                        }) {
                            labels.push(format!("    ↳ {}", team.name));
                            scopes.push(team.vault_scope());
                        }
                    }
                }

                if st.access_token.is_some() {
                    labels.push("+ Connect Self-Hosted Server…".to_owned());
                    scopes.push("connect-server".to_owned());
                }
                labels.push("Manage Orgs & Teams…".to_owned());
                scopes.push("manage".to_owned());

                let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
                let list_model = gtk4::StringList::new(&label_refs);
                dd.set_model(Some(&list_model));
                let sel_idx = scopes
                    .iter()
                    .position(|s| s == &st.active_vault_scope)
                    .or_else(|| scopes.iter().position(|s| s == "personal"))
                    .unwrap_or(0);
                dd.set_selected(u32::try_from(sel_idx).unwrap_or(0));
                *tags_ref.borrow_mut() = scopes;
                *sup_ref.borrow_mut() = false;
            })
        };
        rebuild_vault_switcher();
        {
            let st_v = Rc::clone(&state);
            let st_stack = stack.clone();
            let render_v = Rc::clone(&render_hosts_fn);
            let rk_v = Rc::clone(&render_keychain);
            let rt_v = Rc::clone(&render_tunnels);
            let rs_v = Rc::clone(&render_snippets);
            let rw_v = Rc::clone(&render_workspaces);
            let tags_ref = Rc::clone(&vault_scope_tags);
            let sup_ref = Rc::clone(&suppress_vault_cb);
            let connect_slot = Rc::clone(&connect_server_slot);
            let pkce_slot = Rc::clone(&linked_pkce_slot);
            vault_switcher.connect_selected_notify(move |dd| {
                if *sup_ref.borrow() {
                    return;
                }
                let idx = usize::try_from(dd.selected()).unwrap_or(0);
                let chosen = tags_ref.borrow().get(idx).cloned();
                let Some(scope_tag) = chosen else {
                    return;
                };
                if scope_tag.starts_with("hdr:")
                    || scope_tag == "connect-server"
                    || scope_tag.starts_with("signin:")
                    || scope_tag == "manage"
                {
                    // Restore visual selection to the active vault scope
                    let active_scope = st_v.borrow().active_vault_scope.clone();
                    let restore_idx = tags_ref
                        .borrow()
                        .iter()
                        .position(|s| s == &active_scope)
                        .or_else(|| tags_ref.borrow().iter().position(|s| s == "personal"))
                        .unwrap_or(0);
                    *sup_ref.borrow_mut() = true;
                    dd.set_selected(u32::try_from(restore_idx).unwrap_or(0));
                    *sup_ref.borrow_mut() = false;

                    if scope_tag == "manage" {
                        st_stack.set_visible_child_name(SidebarSection::OrgsAndTeams.label());
                    } else if scope_tag == "connect-server" {
                        if let Some(cb) = connect_slot.borrow().as_ref() {
                            cb();
                        }
                    } else if let Some(sid) = scope_tag.strip_prefix("signin:") {
                        let srv_opt = st_v
                            .borrow()
                            .linked_servers
                            .iter()
                            .find(|s| s.id == sid)
                            .map(|s| (s.id.clone(), s.origin.clone(), s.display_title().to_owned()));
                        if let Some((id, orig, lbl)) = srv_opt {
                            if let Some(cb) = pkce_slot.borrow().as_ref() {
                                cb(id, orig, lbl);
                            }
                        } else {
                            st_stack.set_visible_child_name(SidebarSection::OrgsAndTeams.label());
                        }
                    }
                } else {
                    {
                        let mut st = st_v.borrow_mut();
                        st.active_vault_scope = scope_tag;
                        st.active_group_id = None;
                    }
                    let cur_page = st_stack.visible_child_name();
                    let keep_page = matches!(
                        cur_page.as_deref(),
                        Some(
                            "Hosts"
                                | "Keychain"
                                | "Port Forwarding"
                                | "Snippets"
                                | "Workspaces"
                        )
                    );
                    if !keep_page {
                        st_stack.set_visible_child_name("Hosts");
                    }
                    render_v("");
                    if let Some(f) = rk_v.borrow().as_ref() {
                        f();
                    }
                    if let Some(f) = rt_v.borrow().as_ref() {
                        f();
                    }
                    if let Some(f) = rs_v.borrow().as_ref() {
                        f();
                    }
                    if let Some(f) = rw_v.borrow().as_ref() {
                        f();
                    }
                }
            });
        }
        sidebar.append(&vault_switcher);

        // Always-displayed bottom User / Sign In / Sign Up Panel
        let user_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        user_card.add_css_class("tb-card");
        user_card.set_margin_top(6);
        let user_status_text = {
            let st = state.borrow();
            st.account_email
                .clone()
                .unwrap_or_else(|| "Not signed in".to_owned())
        };
        let user_hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        let user_lbl = gtk4::Label::new(Some(&user_status_text));
        user_lbl.set_xalign(0.0);
        user_lbl.set_hexpand(true);
        user_lbl.set_wrap(true);
        user_lbl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
        let sync_now_btn = gtk4::Button::from_icon_name("view-refresh-symbolic");
        sync_now_btn.add_css_class("tb-nav-btn");
        sync_now_btn.set_tooltip_text(Some("Sync Vaults Now"));
        sync_now_btn.set_visible(state.borrow().access_token.is_some());
        user_hdr.append(&user_lbl);
        user_hdr.append(&sync_now_btn);
        let user_sub_lbl = gtk4::Label::new(Some(if state.borrow().account_email.is_some() {
            "Synced · End-to-end encrypted"
        } else {
            "Local Vault"
        }));
        user_sub_lbl.add_css_class("tb-muted");
        user_sub_lbl.set_xalign(0.0);
        user_sub_lbl.set_wrap(true);
        user_sub_lbl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
        user_card.append(&user_hdr);
        user_card.append(&user_sub_lbl);
        let auth_btn_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let sign_in_btn = gtk4::Button::with_label("Sign In");
        sign_in_btn.add_css_class("tb-btn-primary");
        sign_in_btn.set_hexpand(true);
        let sign_up_btn = gtk4::LinkButton::with_label(
            "https://account.termbase.app/?mode=register",
            "Sign Up",
        );
        sign_up_btn.add_css_class("tb-btn-neutral");
        sign_up_btn.set_hexpand(true);
        let sign_out_btn = gtk4::Button::with_label("Sign Out");
        sign_out_btn.add_css_class("tb-btn-neutral");
        sign_out_btn.add_css_class("tb-danger-btn");
        sign_out_btn.set_visible(state.borrow().access_token.is_some());
        auth_btn_row.append(&sign_in_btn);
        auth_btn_row.append(&sign_up_btn);
        auth_btn_row.append(&sign_out_btn);
        user_card.append(&auth_btn_row);
        sidebar.append(&user_card);

        let ota_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let ota_spinner = gtk4::Spinner::new();
        ota_spinner.set_visible(false);
        let ota_status = gtk4::Label::new(Some(&format!(
            "v{CORE_VERSION} · b{}",
            LinuxWorkbenchState::BUILD_NUMBER
        )));
        ota_status.add_css_class("tb-muted");
        ota_status.set_xalign(0.0);
        let ota_status_btn = gtk4::Button::builder().child(&ota_status).build();
        ota_status_btn.add_css_class("flat");
        ota_status_btn.set_hexpand(true);
        ota_status_btn.set_tooltip_text(Some("Open Software Updates"));
        let ota_btn = gtk4::Button::from_icon_name("software-update-available-symbolic");
        ota_btn.set_tooltip_text(Some("Check for Software Updates"));
        ota_btn.add_css_class("tb-nav-btn");
        ota_row.append(&ota_spinner);
        ota_row.append(&ota_status_btn);
        ota_row.append(&ota_btn);
        sidebar.append(&ota_row);

        // Wire sidebar toggle button (starts visible = true)
        {
            let sb = sidebar.clone();
            sidebar_toggle_btn.connect_clicked(move |_| {
                sb.set_visible(!sb.is_visible());
            });
        }

        // Wire RDP toolbar controls (Reconnect, Retry without NLA, Close)
        {
            let respawn_rdp = {
                let last_h = Rc::clone(&last_rdp_host);
                let rdp_lbl = rdp_banner.clone();
                let rdp_slot = Rc::clone(&active_rdp);
                let rdp_gen_c = Rc::clone(&last_rdp_gen);
                let rdp_res_c = Rc::clone(&rdp_last_resize);
                let rdp_conn_c = Rc::clone(&rdp_was_connected);
                let rdp_rt_c = Rc::clone(&rdp_rt);
                let st_r = Rc::clone(&state);
                Rc::new(move |nla_override: Option<bool>| {
                    let Some(h) = last_h.borrow().clone() else {
                        return;
                    };
                    *rdp_gen_c.borrow_mut() = u64::MAX;
                    *rdp_res_c.borrow_mut() = (0, 0);
                    *rdp_conn_c.borrow_mut() = false;
                    let saved_pw = st_r.borrow().host_password(&h.id).unwrap_or_default();
                    let mut cfg = h.rdp.clone().unwrap_or_default();
                    if let Some(nla) = nla_override {
                        cfg.enable_nla = nla;
                    }
                    rdp_lbl.set_text(&format!(
                        "{:?} · RDP · {}@{}:{} · Connecting…",
                        h.environment,
                        h.username.as_deref().unwrap_or("Administrator"),
                        h.address,
                        h.port.unwrap_or(3389)
                    ));
                    if let Some(rt) = rdp_rt_c.as_ref() {
                        let _guard = rt.enter();
                        let kh = LinuxWorkbenchState::default_vault_path()
                            .with_file_name("rdp_known_hosts.json");
                        let sess = tb_rdp::RdpSession::spawn(
                            tb_rdp::RdpConnectParams {
                                host: h.address,
                                port: h.port.unwrap_or(3389),
                                domain: cfg.domain.clone(),
                                username: h.username.unwrap_or_else(|| "Administrator".to_owned()),
                                password: zeroize::Zeroizing::new(saved_pw),
                                config: cfg,
                                accept_new_cert: true,
                                timeout: std::time::Duration::from_secs(20),
                            },
                            kh,
                        );
                        *rdp_slot.borrow_mut() = Some(sess);
                    }
                })
            };
            let r1 = Rc::clone(&respawn_rdp);
            let ovr1 = Rc::clone(&rdp_nla_override);
            rdp_reconnect_btn.connect_clicked(move |_| r1(ovr1.get()));
            let r2 = Rc::clone(&respawn_rdp);
            let ovr2 = Rc::clone(&rdp_nla_override);
            rdp_no_nla_btn.connect_clicked(move |_| {
                ovr2.set(Some(false));
                r2(Some(false));
            });
            let rdp_slot_c = Rc::clone(&active_rdp);
            let st_stk = stack.clone();
            rdp_close_btn.connect_clicked(move |_| {
                *rdp_slot_c.borrow_mut() = None;
                st_stk.set_visible_child_name("Hosts");
            });
        }

        // Dynamic Multi-Tab Strip + Split Panes + Safe Mode Confirmation Dialog + MultiExec Broadcast
        let close_tab_fn: Rc<dyn Fn(&str)> = {
            let tabs_r = Rc::clone(&open_tabs);
            let active_r = Rc::clone(&active_tab_id);
            let stk_r = stack.clone();
            let hooks_r = Rc::clone(&hook_ledger);
            let rebuild_r = Rc::clone(&rebuild_tabs_slot);
            Rc::new(move |tid: &str| {
                hooks_r.borrow_mut().teardown_session(tid);
                let mut removed_widget = None;
                let mut next_active = None;
                {
                    let mut tabs = tabs_r.borrow_mut();
                    if let Some(pos) = tabs.iter().position(|t| t.id == tid) {
                        let tab = tabs.remove(pos);
                        tab.primary_pane.shutdown();
                        if let Some(sp) = tab.split_pane.borrow().as_ref() {
                            sp.shutdown();
                        }
                        removed_widget = Some(tab.page_widget);
                        if active_r.borrow().as_deref() == Some(tid) {
                            next_active = if tabs.is_empty() {
                                None
                            } else {
                                Some(tabs[pos.saturating_sub(1).min(tabs.len() - 1)].id.clone())
                            };
                        }
                    }
                }
                if let Some(w) = removed_widget {
                    stk_r.remove(&w);
                }
                if active_r.borrow().as_deref() == Some(tid) {
                    (*active_r.borrow_mut()).clone_from(&next_active);
                    if let Some(nid) = next_active {
                        stk_r.set_visible_child_name(&nid);
                    } else {
                        stk_r.set_visible_child_name("Hosts");
                    }
                }
                if let Some(f) = rebuild_r.borrow().as_ref() {
                    f();
                }
            })
        };

        let rebuild_tabs_fn: RefreshFn = {
            let tabs_r = Rc::clone(&open_tabs);
            let active_r = Rc::clone(&active_tab_id);
            let box_r = session_tabs_box.clone();
            let v_btn = vaults_tab_btn.clone();
            let stk_r = stack.clone();
            let close_r = Rc::clone(&close_tab_fn);
            let rebuild_tabs_slot = Rc::clone(&rebuild_tabs_slot);
            Rc::new(move || {
                while let Some(c) = box_r.first_child() {
                    box_r.remove(&c);
                }
                let cur_active = active_r.borrow().clone();
                if cur_active.is_none() {
                    v_btn.add_css_class("tb-tab-active");
                } else {
                    v_btn.remove_css_class("tb-tab-active");
                }
                for tab in tabs_r.borrow().iter() {
                    let pill = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
                    pill.add_css_class("tb-tab-pill");
                    if cur_active.as_deref() == Some(tab.id.as_str()) {
                        pill.add_css_class("tb-tab-pill-active");
                        match tab.env {
                            EnvironmentTier::Production => pill.add_css_class("tb-tab-pill-prod"),
                            EnvironmentTier::Staging => pill.add_css_class("tb-tab-pill-stg"),
                            _ => {}
                        }
                    }
                    let sel_b = gtk4::Button::with_label(&tab.title);
                    sel_b.add_css_class("flat");
                    {
                        let act_c = Rc::clone(&active_r);
                        let stk_c = stk_r.clone();
                        let tid = tab.id.clone();
                        let pane_focus = tab.primary_pane.widget.clone();
                        let reb_c = Rc::clone(&rebuild_tabs_slot);
                        sel_b.connect_clicked(move |_| {
                            *act_c.borrow_mut() = Some(tid.clone());
                            stk_c.set_visible_child_name(&tid);
                            pane_focus.grab_focus();
                            if let Some(f) = reb_c.borrow().as_ref() {
                                f();
                            }
                        });
                    }
                    let x_b = gtk4::Button::with_label("×");
                    x_b.add_css_class("flat");
                    {
                        let cl = Rc::clone(&close_r);
                        let tid = tab.id.clone();
                        x_b.connect_clicked(move |_| cl(&tid));
                    }
                    pill.append(&sel_b);
                    pill.append(&x_b);
                    box_r.append(&pill);
                }
            })
        };
        *rebuild_tabs_slot.borrow_mut() = Some(Rc::clone(&rebuild_tabs_fn));

        // Safe-Mode guarded command dispatcher (with real AlertDialog + MultiExec broadcast)
        let dispatch_cmd_fn: DispatchCmdFn = {
            let tabs_r = Rc::clone(&open_tabs);
            let active_r = Rc::clone(&active_tab_id);
            let bcast_r = Rc::clone(&broadcast_enabled);
            let win_r = Rc::clone(&window_slot);
            let toast_r = Rc::clone(&show_toast);
            Rc::new(move |cmd: String| {
                let trimmed = cmd.trim().to_owned();
                if trimmed.is_empty() {
                    return;
                }
                let active_id = active_r.borrow().clone();
                let (env, level) = tabs_r
                    .borrow()
                    .iter()
                    .find(|t| Some(t.id.as_str()) == active_id.as_deref())
                    .map_or((EnvironmentTier::Local, SafeModeLevel::Off), |t| {
                        (t.env, t.safe_mode)
                    });

                let send_now = {
                    let tabs_s = Rc::clone(&tabs_r);
                    let act_s = active_id.clone();
                    let bcast_s = bcast_r.get();
                    let toast_s = Rc::clone(&toast_r);
                    Rc::new(move |payload_cmd: String| {
                        let line = format!("{payload_cmd}\r");
                        let tabs = tabs_s.borrow();
                        if bcast_s {
                            let mut pane_cnt = 0;
                            for t in tabs.iter() {
                                t.primary_pane.write_str(&line);
                                pane_cnt += 1;
                                if let Some(sp) = t.split_pane.borrow().as_ref() {
                                    sp.write_str(&line);
                                    pane_cnt += 1;
                                }
                            }
                            toast_s(&format!("Broadcast command to {pane_cnt} pane(s)"));
                        } else if let Some(t) =
                            tabs.iter().find(|x| Some(x.id.as_str()) == act_s.as_deref())
                        {
                            t.primary_pane.write_str(&line);
                        }
                    })
                };

                if let Some(challenge) = runtime::evaluate_safemode_detailed(&trimmed, env, level)
                    && let Some(win) = win_r.borrow().as_ref()
                {
                    let dlg = adw::AlertDialog::new(
                        Some(&format!("Production Safe Mode · {}", challenge.rule_name)),
                        Some(&format!(
                            "TermBase intercepted a destructive command on a {:?} host before transmission:\n\n{}",
                            env, challenge.command
                        )),
                    );
                    dlg.add_response("cancel", "Cancel");
                    dlg.add_response("run", "Confirm & Run");
                    dlg.set_response_appearance("run", adw::ResponseAppearance::Destructive);
                    dlg.set_default_response(Some("cancel"));
                    let sn = Rc::clone(&send_now);
                    let cmd_ok = trimmed.clone();
                    dlg.connect_response(None, move |_, resp| {
                        if resp == "run" {
                            sn(cmd_ok.clone());
                        }
                    });
                    dlg.present(Some(win));
                    return;
                }
                send_now(trimmed);
            })
        };
        *dispatch_cmd_slot.borrow_mut() = Some(Rc::clone(&dispatch_cmd_fn));

        // Open a live Terminal / SSH / Split Workspace tab
        let open_term_tab_fn: OpenTermTabFn = {
            let st_o = Rc::clone(&state);
            let rt_o = Rc::clone(&rdp_rt);
            let tabs_o = Rc::clone(&open_tabs);
            let active_o = Rc::clone(&active_tab_id);
            let cnt_o = Rc::clone(&local_shell_counter);
            let bcast_o = Rc::clone(&broadcast_enabled);
            let hooks_o = Rc::clone(&hook_ledger);
            let stk_o = stack.clone();
            let reb_o = Rc::clone(&rebuild_tabs_fn);
            let close_o = Rc::clone(&close_tab_fn);
            let disp_o = Rc::clone(&dispatch_cmd_fn);
            let ai_o = Rc::clone(&open_ai_slot);
            let toast_o = Rc::clone(&show_toast);
            Rc::new(move |primary_host: Option<Host>, split_host: Option<Host>, custom_title: Option<String>| {
                let Some(rt) = rt_o.as_ref() else {
                    toast_o("Async runtime unavailable");
                    return;
                };
                let (tab_id, title, proto, addr, port, user, env, safe_mode, pw, pem, is_remote) =
                    if let Some(ref h) = primary_host {
                        let pw = st_o.borrow().host_password(&h.id);
                        let pem = st_o.borrow().host_key_pem(&h.id);
                        let id = format!("tab-{}-{}", h.id, cnt_o.get() + 1);
                        cnt_o.set(cnt_o.get() + 1);
                        hooks_o.borrow_mut().arm_and_run_pre(
                            &id,
                            h.pre_connect_hook.as_ref().map(|hk| hk.command.as_str()),
                            h.post_disconnect_hook.as_ref().map(|hk| hk.command.as_str()),
                        );
                        (
                            id,
                            custom_title.unwrap_or_else(|| h.label.clone()),
                            h.protocol,
                            h.address.clone(),
                            h.port.unwrap_or(22),
                            h.username.clone().unwrap_or_else(|| {
                                std::env::var("USER").unwrap_or_else(|_| "root".to_owned())
                            }),
                            h.environment,
                            h.safe_mode.unwrap_or(if h.environment == EnvironmentTier::Production {
                                SafeModeLevel::Guarded
                            } else {
                                SafeModeLevel::Alert
                            }),
                            pw,
                            pem,
                            h.protocol != Protocol::LocalPty,
                        )
                    } else {
                        let n = cnt_o.get() + 1;
                        cnt_o.set(n);
                        (
                            format!("local-{n}"),
                            custom_title.unwrap_or_else(|| {
                                if n == 1 {
                                    "Local Shell".to_owned()
                                } else {
                                    format!("Local Shell {n}")
                                }
                            }),
                            Protocol::LocalPty,
                            "localhost".to_owned(),
                            0,
                            std::env::var("USER").unwrap_or_else(|_| "user".to_owned()),
                            EnvironmentTier::Local,
                            SafeModeLevel::Off,
                            None,
                            None,
                            false,
                        )
                    };

                let page = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
                let hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                match env {
                    EnvironmentTier::Production => hdr.add_css_class("tb-env-prod"),
                    EnvironmentTier::Staging => hdr.add_css_class("tb-env-stg"),
                    _ => hdr.add_css_class("tb-env-local"),
                }
                let ep_text = if proto == Protocol::LocalPty {
                    format!("LOCAL PTY · {user}@localhost")
                } else {
                    format!("{proto:?} · {user}@{addr}:{port}")
                };
                let ep_lbl = gtk4::Label::new(Some(&ep_text));
                ep_lbl.set_xalign(0.0);
                ep_lbl.set_hexpand(true);
                let fp_lbl = gtk4::Label::new(None);
                fp_lbl.add_css_class("tb-muted");

                let split_btn = gtk4::Button::with_label("Split");
                split_btn.set_tooltip_text(Some("Toggle Split Pane (Ctrl+D)"));
                split_btn.add_css_class("tb-btn-neutral");
                let bcast_btn = gtk4::ToggleButton::with_label("MultiExec");
                bcast_btn.set_active(bcast_o.get());
                bcast_btn.set_tooltip_text(Some("Broadcast commands to all open panes"));
                let ai_hdr_btn = gtk4::Button::with_label("AI");
                ai_hdr_btn.add_css_class("tb-btn-ai");

                hdr.append(&ep_lbl);
                hdr.append(&fp_lbl);
                if proto == Protocol::Ssh {
                    let sftp_b = gtk4::Button::with_label("SFTP");
                    sftp_b.add_css_class("tb-btn-neutral");
                    let stk_s = stk_o.clone();
                    let act_s = Rc::clone(&active_o);
                    let reb_s = Rc::clone(&reb_o);
                    sftp_b.connect_clicked(move |_| {
                        *act_s.borrow_mut() = None;
                        stk_s.set_visible_child_name(SidebarSection::Sftp.label());
                        reb_s();
                    });
                    hdr.append(&sftp_b);
                }
                hdr.append(&split_btn);
                hdr.append(&bcast_btn);
                hdr.append(&ai_hdr_btn);
                page.append(&hdr);

                let error_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                error_bar.add_css_class("tb-env-prod");
                error_bar.set_visible(false);
                let error_lbl = gtk4::Label::new(None);
                error_lbl.set_xalign(0.0);
                error_lbl.set_hexpand(true);
                let err_close = gtk4::Button::with_label("Close Tab");
                err_close.add_css_class("tb-btn-neutral");
                {
                    let cl = Rc::clone(&close_o);
                    let tid_c = tab_id.clone();
                    err_close.connect_clicked(move |_| cl(&tid_c));
                }
                error_bar.append(&error_lbl);
                error_bar.append(&err_close);
                page.append(&error_bar);

                let split_container = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
                split_container.set_hexpand(true);
                split_container.set_vexpand(true);
                page.append(&split_container);

                let cmd_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                cmd_bar.add_css_class("tb-command-bar");
                cmd_bar.set_visible(bcast_o.get());
                let cmd_entry = gtk4::Entry::new();
                cmd_entry.set_hexpand(true);
                cmd_entry.set_placeholder_text(Some(
                    "Safe-Mode / MultiExec command bar (Enter to send)…",
                ));
                let cmd_send = gtk4::Button::with_label("Send");
                cmd_send.add_css_class("tb-btn-primary");
                {
                    let disp = Rc::clone(&disp_o);
                    let ent = cmd_entry.clone();
                    cmd_send.connect_clicked(move |_| {
                        let txt = ent.text().to_string();
                        if !txt.trim().is_empty() {
                            disp(txt);
                            ent.set_text("");
                        }
                    });
                }
                {
                    let disp = Rc::clone(&disp_o);
                    cmd_entry.connect_activate(move |ent| {
                        let txt = ent.text().to_string();
                        if !txt.trim().is_empty() {
                            disp(txt);
                            ent.set_text("");
                        }
                    });
                }
                cmd_bar.append(&cmd_entry);
                cmd_bar.append(&cmd_send);
                page.append(&cmd_bar);

                // 24px Bottom Status Bar (Connected, cols×rows, Safe Mode, Snippets Quick-Run, Cmd Bar toggle)
                let status_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
                status_bar.add_css_class("tb-status-bar");
                let conn_lbl = gtk4::Label::new(Some("● Connected"));
                conn_lbl.add_css_class("tb-accent");
                let dims_lbl = gtk4::Label::new(Some("100×32"));
                let sm_lbl = gtk4::Label::new(Some(&format!("Safe Mode: {safe_mode:?}")));
                let s_spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
                s_spacer.set_hexpand(true);
                let snips_btn = gtk4::MenuButton::builder().label("Snippets").build();
                snips_btn.add_css_class("flat");
                {
                    let pop = gtk4::Popover::new();
                    let st_sn = Rc::clone(&st_o);
                    let disp_sn = Rc::clone(&disp_o);
                    let pop_c = pop.clone();
                    snips_btn.set_popover(Some(&pop));
                    pop.connect_show(move |p_ref| {
                        let vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
                        let snips = st_sn.borrow().doc.snippets.clone();
                        if snips.is_empty() {
                            vbox.append(&gtk4::Label::new(Some("No saved snippets yet")));
                        } else {
                            for s in snips {
                                let b = gtk4::Button::with_label(&s.name);
                                b.add_css_class("flat");
                                let d = Rc::clone(&disp_sn);
                                let body = s.body.clone();
                                let pc = pop_c.clone();
                                b.connect_clicked(move |_| {
                                    pc.popdown();
                                    d(body.clone());
                                });
                                vbox.append(&b);
                            }
                        }
                        p_ref.set_child(Some(&vbox));
                    });
                }
                let cmd_toggle = gtk4::Button::with_label("Cmd Bar");
                cmd_toggle.add_css_class("flat");
                {
                    let cb = cmd_bar.clone();
                    cmd_toggle.connect_clicked(move |_| cb.set_visible(!cb.is_visible()));
                }
                status_bar.append(&conn_lbl);
                status_bar.append(&dims_lbl);
                status_bar.append(&sm_lbl);
                status_bar.append(&s_spacer);
                status_bar.append(&snips_btn);
                status_bar.append(&cmd_toggle);
                page.append(&status_bar);

                let kh_path = st_o.borrow().vault_path.with_file_name("known_hosts.json");
                let cur_theme = st_o.borrow().theme;
                let fp_c = fp_lbl.clone();
                let dims_c = dims_lbl.clone();
                let err_bar_c = error_bar.clone();
                let err_lbl_c = error_lbl.clone();
                let close_cb = Rc::clone(&close_o);
                let tid_for_close = tab_id.clone();

                let primary_pane = NativeTerminalPane::new(
                    rt,
                    proto,
                    &addr,
                    port,
                    &user,
                    pw,
                    pem,
                    kh_path.clone(),
                    cur_theme,
                    Rc::new(move |fp| fp_c.set_text(&fp[..fp.len().min(20)])),
                    Rc::new(move |c, r| dims_c.set_text(&format!("{c}×{r}"))),
                    Rc::new(move |err_opt| {
                        if let Some(err) = err_opt {
                            err_lbl_c.set_text(&format!("Connection error: {err}"));
                            err_bar_c.set_visible(true);
                        } else {
                            close_cb(&tid_for_close);
                        }
                    }),
                );

                let split_pane_slot: Rc<RefCell<Option<NativeTerminalPane>>> =
                    Rc::new(RefCell::new(None));

                let attach_panes = {
                    let cont = split_container.clone();
                    let p1 = primary_pane.widget.clone();
                    let sp_slot = Rc::clone(&split_pane_slot);
                    Rc::new(move || {
                        while let Some(c) = cont.first_child() {
                            cont.remove(&c);
                        }
                        if let Some(parent) = p1.parent()
                            && let Ok(b) = parent.downcast::<gtk4::Box>()
                        {
                            b.remove(&p1);
                        }
                        if let Some(sp) = sp_slot.borrow().as_ref() {
                            let paned = gtk4::Paned::new(gtk4::Orientation::Horizontal);
                            paned.set_hexpand(true);
                            paned.set_vexpand(true);
                            paned.set_wide_handle(true);
                            paned.set_start_child(Some(&p1));
                            paned.set_end_child(Some(&sp.widget));
                            cont.append(&paned);
                        } else {
                            cont.append(&p1);
                        }
                    })
                };

                if let Some(sh) = split_host {
                    let spw = st_o.borrow().host_password(&sh.id);
                    let spem = st_o.borrow().host_key_pem(&sh.id);
                    let sp_slot_cl = Rc::clone(&split_pane_slot);
                    let att_cl = Rc::clone(&attach_panes);
                    let sp = NativeTerminalPane::new(
                        rt,
                        sh.protocol,
                        &sh.address,
                        sh.port.unwrap_or(22),
                        sh.username.as_deref().unwrap_or("root"),
                        spw,
                        spem,
                        kh_path.clone(),
                        cur_theme,
                        Rc::new(|_| {}),
                        Rc::new(|_, _| {}),
                        Rc::new(move |_| {
                            if let Some(old) = sp_slot_cl.borrow_mut().take() {
                                old.shutdown();
                            }
                            att_cl();
                        }),
                    );
                    *split_pane_slot.borrow_mut() = Some(sp);
                }
                attach_panes();

                // Split Pane Toggle button & Ctrl+D action
                let split_toggle_fn: RefreshFn = {
                    let sp_slot_b = Rc::clone(&split_pane_slot);
                    let att_b = Rc::clone(&attach_panes);
                    let rt_b = Rc::clone(&rt_o);
                    let st_b = Rc::clone(&st_o);
                    let toast_b = Rc::clone(&toast_o);
                    Rc::new(move || {
                        if let Some(old) = sp_slot_b.borrow_mut().take() {
                            old.shutdown();
                            att_b();
                            toast_b("Closed split pane");
                            return;
                        }
                        if let Some(rt_in) = rt_b.as_ref() {
                            let kh = st_b.borrow().vault_path.with_file_name("known_hosts.json");
                            let th = st_b.borrow().theme;
                            let sp_cl = Rc::clone(&sp_slot_b);
                            let at_cl = Rc::clone(&att_b);
                            let sp = NativeTerminalPane::new(
                                rt_in,
                                Protocol::LocalPty,
                                "localhost",
                                0,
                                "user",
                                None,
                                None,
                                kh,
                                th,
                                Rc::new(|_| {}),
                                Rc::new(|_, _| {}),
                                Rc::new(move |_| {
                                    if let Some(o) = sp_cl.borrow_mut().take() {
                                        o.shutdown();
                                    }
                                    at_cl();
                                }),
                            );
                            *sp_slot_b.borrow_mut() = Some(sp);
                            att_b();
                            toast_b("Split terminal pane (Ctrl+D to close)");
                        }
                    })
                };
                {
                    let stf = Rc::clone(&split_toggle_fn);
                    split_btn.connect_clicked(move |_| stf());
                }

                // MultiExec Broadcast Toggle button
                {
                    let bc_flag = Rc::clone(&bcast_o);
                    let cb_ref = cmd_bar.clone();
                    let toast_m = Rc::clone(&toast_o);
                    bcast_btn.connect_toggled(move |btn| {
                        let on = btn.is_active();
                        bc_flag.set(on);
                        if on {
                            cb_ref.set_visible(true);
                            cb_ref.add_css_class("tb-multiexec-bar");
                            toast_m("MultiExec Broadcast ON — commands fan out to all panes");
                        } else {
                            cb_ref.remove_css_class("tb-multiexec-bar");
                            toast_m("MultiExec Broadcast OFF");
                        }
                    });
                }

                // Inline AI button in Session Header
                {
                    let ai_c = Rc::clone(&ai_o);
                    ai_hdr_btn.connect_clicked(move |_| {
                        if let Some(f) = ai_c.borrow().as_ref() {
                            f();
                        }
                    });
                }

                stk_o.add_named(&page, Some(&tab_id));
                stk_o.set_visible_child_name(&tab_id);
                primary_pane.widget.grab_focus();

                let tab_rec = OpenLinuxTab {
                    id: tab_id.clone(),
                    title,
                    env,
                    safe_mode,
                    is_remote,
                    primary_pane,
                    split_pane: split_pane_slot,
                    split_toggle: split_toggle_fn,
                    page_widget: page,
                };
                tabs_o.borrow_mut().push(tab_rec);
                *active_o.borrow_mut() = Some(tab_id);
                reb_o();
            })
        };
        *open_term_tab_slot.borrow_mut() = Some(Rc::clone(&open_term_tab_fn));

        // Wire '+' New Local Shell tab button
        {
            let open_t = Rc::clone(&open_term_tab_fn);
            new_shell_btn.connect_clicked(move |_| open_t(None, None, None));
        }

        // Wire filter search
        {
            let render = Rc::clone(&render_hosts_fn);
            filter_entry.connect_search_changed(move |e| {
                render(&e.text());
            });
        }

        // Wire theme toggle (CSS + libadwaita StyleManager + sun/moon icon + live terminals)
        {
            let state_t = Rc::clone(&state);
            let prov = provider.clone();
            let tabs_t = Rc::clone(&open_tabs);
            let btn_t = theme_btn.clone();
            theme_btn.connect_clicked(move |_| {
                let next = {
                    let mut st = state_t.borrow_mut();
                    st.theme = if st.theme == ThemeVariant::Dark {
                        ThemeVariant::Light
                    } else {
                        ThemeVariant::Dark
                    };
                    st.persist_theme();
                    st.theme
                };
                adw::StyleManager::default().set_color_scheme(if next == ThemeVariant::Dark {
                    adw::ColorScheme::ForceDark
                } else {
                    adw::ColorScheme::ForceLight
                });
                btn_t.set_icon_name(if next == ThemeVariant::Dark {
                    "weather-clear-symbolic"
                } else {
                    "weather-clear-night-symbolic"
                });
                prov.load_from_string(&theme::build_gtk_css(next));
                for tab in tabs_t.borrow().iter() {
                    tab.primary_pane.update_theme(next);
                    if let Some(sp) = tab.split_pane.borrow().as_ref() {
                        sp.update_theme(next);
                    }
                }
            });
        }

        // Wire vaults tab return
        {
            let st_stack = stack.clone();
            let act_r = Rc::clone(&active_tab_id);
            let reb_r = Rc::clone(&rebuild_tabs_fn);
            vaults_tab_btn.connect_clicked(move |_| {
                *act_r.borrow_mut() = None;
                st_stack.set_visible_child_name("Hosts");
                reb_r();
            });
        }

        // Wire New Host & New RDP Host buttons via deferred Host Editor slot
        {
            let ed_slot = Rc::clone(&open_host_editor);
            new_host_btn.connect_clicked(move |_| {
                if let Some(cb) = ed_slot.borrow().as_ref() {
                    cb(None, Protocol::Ssh);
                }
            });
        }
        {
            let ed_slot = Rc::clone(&open_host_editor);
            new_rdp_btn.connect_clicked(move |_| {
                if let Some(cb) = ed_slot.borrow().as_ref() {
                    cb(None, Protocol::Rdp);
                }
            });
        }

        let body = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        body.set_vexpand(true);
        body.append(&sidebar);
        body.append(&stack);

        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        root.append(&header);
        root.append(&toast_bar);
        root.append(&body);

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("TermBase")
            .default_width(1240)
            .default_height(760)
            .content(&root)
            .build();
        *window_slot.borrow_mut() = Some(window.clone());

        // Real interactive Host Editor dialog (Create & Edit, all 8 protocols, Keychain picker, PEM key, Safe Mode, Hooks, Test Connection, Save & Connect)
        let host_editor_fn: HostEditorFn = {
            let st_ed = Rc::clone(&state);
            let win_ed = window.clone();
            let rend_ed = Rc::clone(&render_hosts_fn);
            let kc_ed = Rc::clone(&render_keychain);
            let open_t_ed = Rc::clone(&open_term_tab_slot);
            let sync_ed = Rc::clone(&cloud_sync_slot);
            Rc::new(move |existing: Option<Host>, default_proto: Protocol| {
                let is_edit = existing.is_some();
                let dlg = adw::Dialog::builder()
                    .content_width(720)
                    .content_height(520)
                    .build();
                let lbl_e = gtk4::Entry::new();
                lbl_e.set_placeholder_text(Some("e.g. prod-api-01"));
                let proto_dd = gtk4::DropDown::from_strings(&[
                    "SSHv2",
                    "RDP",
                    "Local PTY Shell",
                    "Mosh",
                    "Telnet",
                    "Serial Port",
                    "AWS SSM",
                    "kubectl exec",
                ]);
                let addr_e = gtk4::Entry::new();
                let serial_hint = tb_serial::list_ports()
                    .ok()
                    .and_then(|p| p.into_iter().next().map(|sp| sp.port_name))
                    .unwrap_or_else(|| "/dev/ttyUSB0".to_owned());
                addr_e.set_placeholder_text(Some(&format!(
                    "Host / IP / Serial port (e.g. {serial_hint})"
                )));
                let port_e = gtk4::Entry::new();
                port_e.set_placeholder_text(Some("Port"));
                let user_e = gtk4::Entry::new();
                user_e.set_placeholder_text(Some("Username"));

                // Target Vault picker across Primary + Linked Self-Hosted servers
                let (vault_choices, init_vault_scope) = {
                    let s = st_ed.borrow();
                    let mut opts: Vec<(String, String)> =
                        vec![("personal".to_owned(), "Vault: Personal Vault".to_owned())];
                    for srv in s.linked_servers.iter().filter(|l| l.include_personal_vault) {
                        opts.push((
                            srv.scoped_vault_id("personal"),
                            format!("Vault: Personal Vault ({})", srv.display_title()),
                        ));
                    }
                    for o in &s.orgs {
                        let lbl = match &o.server_label {
                            Some(sl) if o.server_id.is_some() => {
                                format!("Vault: {} ({sl})", o.name)
                            }
                            _ => format!("Vault: {}", o.name),
                        };
                        opts.push((o.vault_scope(), lbl));
                    }
                    for t in &s.teams {
                        let lbl = match &t.server_label {
                            Some(sl) if t.server_id.is_some() => {
                                format!("Vault: Team {} ({sl})", t.name)
                            }
                            _ => format!("Vault: Team {}", t.name),
                        };
                        opts.push((t.vault_scope(), lbl));
                    }
                    let cur = existing
                        .as_ref()
                        .map_or_else(|| s.effective_write_vault(), |h| h.vault_id.clone());
                    let cur_norm = if cur.trim().is_empty() {
                        "personal".to_owned()
                    } else {
                        cur
                    };
                    if !opts.iter().any(|(sc, _)| sc == &cur_norm) {
                        let disp = s.vault_display_name(&cur_norm);
                        opts.push((cur_norm.clone(), format!("Vault: {disp}")));
                    }
                    (opts, cur_norm)
                };
                let vault_lbls: Vec<&str> = vault_choices.iter().map(|(_, l)| l.as_str()).collect();
                let vault_dd = gtk4::DropDown::from_strings(&vault_lbls);
                if let Some(vpos) = vault_choices
                    .iter()
                    .position(|(sc, _)| sc == &init_vault_scope)
                {
                    vault_dd.set_selected(u32::try_from(vpos).unwrap_or(0));
                }

                // Vault-scoped Keychain Identity picker (updates dynamically when vault changes)
                let kc_items_cell: Rc<RefCell<Vec<(String, String)>>> =
                    Rc::new(RefCell::new(Vec::new()));
                let kc_dd =
                    gtk4::DropDown::from_strings(&["(No Keychain item — direct credentials)"]);
                type PopulateKcFn = Rc<dyn Fn(&str, Option<&str>)>;
                let populate_kc_dd: PopulateKcFn = {
                    let st_k = Rc::clone(&st_ed);
                    let kc_cell = Rc::clone(&kc_items_cell);
                    let dd = kc_dd.clone();
                    Rc::new(move |target_vault: &str, preserve_id: Option<&str>| {
                        let norm_target = if target_vault.trim().is_empty() {
                            "personal"
                        } else {
                            target_vault
                        };
                        let s = st_k.borrow();
                        let mut filtered_kc: Vec<(String, String)> = Vec::new();
                        let mut labels: Vec<String> =
                            vec!["(No Keychain item — direct credentials)".to_owned()];
                        let mut sel_idx: usize = 0;

                        if let Some(pid) = preserve_id.filter(|id| !id.is_empty())
                            && let Some(bound) = s.doc.keychain_items.iter().find(|k| k.id == pid)
                        {
                            let bv = if bound.vault_id.trim().is_empty() {
                                "personal"
                            } else {
                                bound.vault_id.as_str()
                            };
                            if bv != norm_target {
                                let vdisp = s.vault_display_name(bv);
                                let disp =
                                    format!("{} ({:?}) · {vdisp}", bound.label, bound.kind);
                                labels.push(disp.clone());
                                filtered_kc.push((bound.id.clone(), disp));
                                sel_idx = 1;
                            }
                        }
                        for k in &s.doc.keychain_items {
                            if filtered_kc.iter().any(|(id, _)| id == &k.id) {
                                continue;
                            }
                            let kv = if k.vault_id.trim().is_empty() {
                                "personal"
                            } else {
                                k.vault_id.as_str()
                            };
                            if norm_target != "all" && kv != norm_target {
                                continue;
                            }
                            let disp = format!("{} ({:?})", k.label, k.kind);
                            labels.push(disp.clone());
                            filtered_kc.push((k.id.clone(), disp));
                            if preserve_id == Some(k.id.as_str()) {
                                sel_idx = filtered_kc.len();
                            }
                        }
                        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
                        let model = gtk4::StringList::new(&refs);
                        dd.set_model(Some(&model));
                        dd.set_selected(u32::try_from(sel_idx).unwrap_or(0));
                        *kc_cell.borrow_mut() = filtered_kc;
                    })
                };
                populate_kc_dd(
                    &init_vault_scope,
                    existing.as_ref().and_then(|h| h.keychain_item_id.as_deref()),
                );
                {
                    let vc_ref = vault_choices.clone();
                    let kc_cell_ref = Rc::clone(&kc_items_cell);
                    let kc_dd_ref = kc_dd.clone();
                    let pop_ref = Rc::clone(&populate_kc_dd);
                    vault_dd.connect_selected_notify(move |dd| {
                        let v_idx = usize::try_from(dd.selected()).unwrap_or(0);
                        let next_v = vc_ref
                            .get(v_idx)
                            .map_or("personal", |(sc, _)| sc.as_str());
                        let cur_kc = usize::try_from(kc_dd_ref.selected())
                            .ok()
                            .and_then(|i| i.checked_sub(1))
                            .and_then(|i| kc_cell_ref.borrow().get(i).map(|(id, _)| id.clone()));
                        pop_ref(next_v, cur_kc.as_deref());
                    });
                }

                let pass_e = gtk4::PasswordEntry::new();
                pass_e.set_placeholder_text(Some("Password (optional, saved in AES-256-GCM Vault)"));
                let pem_e = gtk4::Entry::new();
                pem_e.set_placeholder_text(Some("SSH Private Key PEM or ~/.ssh/id_ed25519 path (optional)"));

                let env_dd = gtk4::DropDown::from_strings(&["Default", "Local", "Staging", "Production"]);
                let safe_dd = gtk4::DropDown::from_strings(&["Safe Mode: Off", "Safe Mode: Alert", "Safe Mode: Guarded"]);
                let pre_hook_e = gtk4::Entry::new();
                pre_hook_e.set_placeholder_text(Some("Pre-connect hook shell command (optional)"));
                let post_hook_e = gtk4::Entry::new();
                post_hook_e.set_placeholder_text(Some("Post-disconnect teardown command (optional)"));

                // Test Connection TCP latency probe
                let test_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let test_btn = gtk4::Button::with_label("Test Connection");
                test_btn.add_css_class("tb-btn-neutral");
                let test_lbl = gtk4::Label::new(None);
                test_lbl.add_css_class("tb-muted");
                test_lbl.set_xalign(0.0);
                {
                    let a_ref = addr_e.clone();
                    let p_ref = port_e.clone();
                    let pr_ref = proto_dd.clone();
                    let l_ref = test_lbl.clone();
                    test_btn.connect_clicked(move |_| {
                        if pr_ref.selected() == 2 {
                            l_ref.set_text("✓ Local PTY ready");
                            return;
                        }
                        let host_str = a_ref.text().trim().to_owned();
                        if host_str.is_empty() {
                            l_ref.set_text("Enter a hostname first.");
                            return;
                        }
                        let default_p = if pr_ref.selected() == 1 { 3389 } else { 22 };
                        let pt = p_ref.text().trim().parse::<u16>().unwrap_or(default_p);
                        l_ref.set_text(&format!("Probing {host_str}:{pt}…"));
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let res = tokio::runtime::Runtime::new().map_or_else(
                                |e| Err(e.to_string()),
                                |rt| {
                                    rt.block_on(runtime::test_tcp_connection(&host_str, pt))
                                        .map_err(|e| e.to_string())
                                },
                            );
                            let _ = tx.send(res);
                        });
                        let lbl_r = l_ref.clone();
                        gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
                            match rx.try_recv() {
                                Ok(Ok(ms)) => {
                                    lbl_r.set_text(&format!("✓ TCP reachable in {ms} ms"));
                                    gtk4::glib::ControlFlow::Break
                                }
                                Ok(Err(e)) => {
                                    lbl_r.set_text(&format!("✕ {e}"));
                                    gtk4::glib::ControlFlow::Break
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => gtk4::glib::ControlFlow::Continue,
                                Err(std::sync::mpsc::TryRecvError::Disconnected) => gtk4::glib::ControlFlow::Break,
                            }
                        });
                    });
                }
                test_row.append(&test_btn);
                test_row.append(&test_lbl);

                let init_proto = existing.as_ref().map_or(default_proto, |h| h.protocol);
                proto_dd.set_selected(match init_proto {
                    Protocol::Rdp => 1,
                    Protocol::LocalPty => 2,
                    Protocol::Mosh => 3,
                    Protocol::Telnet => 4,
                    Protocol::Serial => 5,
                    Protocol::AwsSsm => 6,
                    Protocol::KubectlExec => 7,
                    Protocol::Ssh => 0,
                });
                if let Some(ref h) = existing {
                    lbl_e.set_text(&h.label);
                    addr_e.set_text(&h.address);
                    if let Some(pt) = h.port {
                        port_e.set_text(&pt.to_string());
                    }
                    if let Some(ref u) = h.username {
                        user_e.set_text(u);
                    }
                    env_dd.set_selected(match h.environment {
                        EnvironmentTier::Local => 1,
                        EnvironmentTier::Staging => 2,
                        EnvironmentTier::Production => 3,
                        EnvironmentTier::Default => 0,
                    });
                    safe_dd.set_selected(match h.safe_mode.unwrap_or(SafeModeLevel::Guarded) {
                        SafeModeLevel::Off => 0,
                        SafeModeLevel::Alert => 1,
                        SafeModeLevel::Guarded => 2,
                    });
                    if let Some(ref pre) = h.pre_connect_hook {
                        pre_hook_e.set_text(&pre.command);
                    }
                    if let Some(ref post) = h.post_disconnect_hook {
                        post_hook_e.set_text(&post.command);
                    }
                } else {
                    port_e.set_text(if default_proto == Protocol::Rdp { "3389" } else { "22" });
                    env_dd.set_selected(1);
                    safe_dd.set_selected(2);
                }

                let make_row = |title: &str, ctrl: &gtk4::Widget| -> gtk4::Box {
                    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                    let l = gtk4::Label::new(Some(title));
                    l.set_xalign(0.0);
                    l.set_width_request(144);
                    ctrl.set_hexpand(true);
                    row.append(&l);
                    row.append(ctrl);
                    row
                };

                let rdp_domain_e = gtk4::Entry::new();
                rdp_domain_e.set_placeholder_text(Some("Optional Windows domain (e.g. CORP)"));
                let rdp_tls_chk = gtk4::CheckButton::with_label("Enable TLS Transport Security");
                rdp_tls_chk.set_active(
                    existing
                        .as_ref()
                        .and_then(|h| h.rdp.as_ref())
                        .is_none_or(|r| r.enable_tls),
                );
                let rdp_nla_chk = gtk4::CheckButton::with_label("Enable CredSSP / NLA Authentication");
                rdp_nla_chk.set_active(
                    existing
                        .as_ref()
                        .and_then(|h| h.rdp.as_ref())
                        .is_none_or(|r| r.enable_nla),
                );
                if let Some(dom) = existing.as_ref().and_then(|h| h.rdp.as_ref()).and_then(|r| r.domain.as_ref()) {
                    rdp_domain_e.set_text(dom);
                }

                let agent_fwd_chk = gtk4::CheckButton::with_label("SSH Agent Forwarding");
                agent_fwd_chk.set_active(existing.as_ref().is_some_and(|h| h.agent_forwarding));
                let keepalive_e = gtk4::Entry::new();
                keepalive_e.set_text(
                    &existing
                        .as_ref()
                        .and_then(|h| h.keepalive_seconds)
                        .unwrap_or(30)
                        .to_string(),
                );
                let tags_e = gtk4::Entry::new();
                tags_e.set_placeholder_text(Some("prod, api, ap-southeast-1"));
                let notes_e = gtk4::Entry::new();
                notes_e.set_placeholder_text(Some("Optional operational notes"));
                if let Some(ref h) = existing {
                    tags_e.set_text(&h.tags.join(", "));
                    if let Some(ref n) = h.notes {
                        notes_e.set_text(n);
                    }
                }

                // 6 grouped section pages matching macOS & Windows 1:1
                let sec_stack = gtk4::Stack::new();
                sec_stack.set_hexpand(true);
                sec_stack.set_vexpand(true);

                let gen_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                gen_box.add_css_class("tb-card");
                gen_box.append(&make_row("Name", lbl_e.upcast_ref()));
                gen_box.append(&make_row("Protocol", proto_dd.upcast_ref()));
                gen_box.append(&make_row("Environment", env_dd.upcast_ref()));
                gen_box.append(&make_row("Vault Scope", vault_dd.upcast_ref()));
                gen_box.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
                gen_box.append(&make_row("Host / IP", addr_e.upcast_ref()));
                gen_box.append(&make_row("Port", port_e.upcast_ref()));
                let gen_sc = gtk4::ScrolledWindow::builder().vexpand(true).child(&gen_box).build();
                sec_stack.add_named(&gen_sc, Some("general"));

                let auth_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                auth_box.add_css_class("tb-card");
                auth_box.append(&make_row("Username", user_e.upcast_ref()));
                auth_box.append(&make_row("Keychain Identity", kc_dd.upcast_ref()));
                auth_box.append(&make_row("Password", pass_e.upcast_ref()));
                auth_box.append(&make_row("SSH Private Key", pem_e.upcast_ref()));
                let auth_note = gtk4::Label::new(Some(
                    "Credentials are encrypted locally with AES-256-GCM. Leave Password/Key blank to keep a selected Keychain identity without duplicating it.",
                ));
                auth_note.add_css_class("tb-muted");
                auth_note.set_xalign(0.0);
                auth_note.set_wrap(true);
                auth_note.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
                auth_box.append(&auth_note);
                let auth_sc = gtk4::ScrolledWindow::builder().vexpand(true).child(&auth_box).build();
                sec_stack.add_named(&auth_sc, Some("auth"));

                let rdp_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                rdp_box.add_css_class("tb-card");
                rdp_box.append(&make_row("Windows Domain", rdp_domain_e.upcast_ref()));
                rdp_box.append(&rdp_tls_chk);
                rdp_box.append(&rdp_nla_chk);
                sec_stack.add_named(&rdp_box, Some("rdp"));

                let jump_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                jump_box.add_css_class("tb-card");
                jump_box.append(&agent_fwd_chk);
                jump_box.append(&make_row("Keepalive (sec)", keepalive_e.upcast_ref()));
                sec_stack.add_named(&jump_box, Some("jump"));

                let safe_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                safe_box.add_css_class("tb-card");
                safe_box.append(&make_row("Safe Mode Policy", safe_dd.upcast_ref()));
                let safe_note = gtk4::Label::new(Some(
                    "Guarded mode intercepts destructive commands (rm -rf, mkfs, DROP DATABASE, shutdown, kubectl delete) before they reach the remote host.",
                ));
                safe_note.add_css_class("tb-muted");
                safe_note.set_xalign(0.0);
                safe_note.set_wrap(true);
                safe_note.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
                safe_box.append(&safe_note);
                sec_stack.add_named(&safe_box, Some("safe"));

                let hooks_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                hooks_box.add_css_class("tb-card");
                hooks_box.append(&make_row("Pre-Connect Hook", pre_hook_e.upcast_ref()));
                hooks_box.append(&make_row("Post-Disconnect", post_hook_e.upcast_ref()));
                hooks_box.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
                hooks_box.append(&make_row("Tags", tags_e.upcast_ref()));
                hooks_box.append(&make_row("Notes", notes_e.upcast_ref()));
                sec_stack.add_named(&hooks_box, Some("hooks"));

                // Left recessed 6-section sidebar matching macOS & Windows 1:1
                let ed_sidebar = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
                ed_sidebar.add_css_class("tb-sidebar");
                ed_sidebar.set_width_request(184);
                let nav_btns: Rc<RefCell<Vec<(String, gtk4::Button)>>> = Rc::new(RefCell::new(Vec::new()));
                for (key, label_txt) in [
                    ("general", "General"),
                    ("auth", "Auth & Keys"),
                    ("rdp", "RDP & Display"),
                    ("jump", "Jump & Proxy"),
                    ("safe", "Safe Mode"),
                    ("hooks", "Startup & Hooks"),
                ] {
                    let b = gtk4::Button::with_label(label_txt);
                    b.add_css_class("tb-nav-btn");
                    if key == "general" {
                        b.add_css_class("tb-nav-btn-active");
                    }
                    let stk = sec_stack.clone();
                    let all_b = Rc::clone(&nav_btns);
                    let k_str = key.to_owned();
                    b.connect_clicked(move |_| {
                        stk.set_visible_child_name(&k_str);
                        for (bk, btn_ref) in all_b.borrow().iter() {
                            if bk == &k_str {
                                btn_ref.add_css_class("tb-nav-btn-active");
                            } else {
                                btn_ref.remove_css_class("tb-nav-btn-active");
                            }
                        }
                    });
                    nav_btns.borrow_mut().push((key.to_owned(), b.clone()));
                    ed_sidebar.append(&b);
                }

                let right_col = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                right_col.set_hexpand(true);
                right_col.set_vexpand(true);
                let hdr_title = gtk4::Label::new(Some(if is_edit {
                    "Edit Host Connection"
                } else {
                    "New Host Connection"
                }));
                hdr_title.set_xalign(0.0);
                right_col.append(&hdr_title);
                right_col.append(&sec_stack);

                let body_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
                body_row.set_margin_top(12);
                body_row.set_margin_bottom(10);
                body_row.set_margin_start(12);
                body_row.set_margin_end(12);
                body_row.set_vexpand(true);
                body_row.append(&ed_sidebar);
                body_row.append(&right_col);

                let footer = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                footer.set_margin_top(8);
                footer.set_margin_bottom(10);
                footer.set_margin_start(12);
                footer.set_margin_end(12);
                let footer_spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
                footer_spacer.set_hexpand(true);
                let cancel_btn = gtk4::Button::with_label("Cancel");
                cancel_btn.add_css_class("tb-btn-neutral");
                let save_btn = gtk4::Button::with_label(if is_edit { "Save" } else { "Save Host" });
                save_btn.add_css_class("tb-btn-neutral");
                let save_conn_btn = gtk4::Button::with_label("Save & Connect");
                save_conn_btn.add_css_class("tb-btn-primary");
                footer.append(&test_row);
                footer.append(&footer_spacer);
                footer.append(&cancel_btn);
                footer.append(&save_btn);
                footer.append(&save_conn_btn);

                let modal_root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
                modal_root.append(&body_row);
                modal_root.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
                modal_root.append(&footer);
                dlg.set_child(Some(&modal_root));

                {
                    let d_c = dlg.clone();
                    cancel_btn.connect_clicked(move |_| {
                        d_c.close();
                    });
                }

                let commit_host: Rc<dyn Fn(bool)> = {
                    let dlg_c = dlg.clone();
                    let st_c = Rc::clone(&st_ed);
                    let rend_c = Rc::clone(&rend_ed);
                    let kc_c = Rc::clone(&kc_ed);
                    let open_c = Rc::clone(&open_t_ed);
                    let sync_c = Rc::clone(&sync_ed);
                    let proto_dd = proto_dd.clone();
                    let addr_e = addr_e.clone();
                    let lbl_e = lbl_e.clone();
                    let port_e = port_e.clone();
                    let env_dd = env_dd.clone();
                    let safe_dd = safe_dd.clone();
                    let kc_dd = kc_dd.clone();
                    let kc_items_cell = Rc::clone(&kc_items_cell);
                    let user_e = user_e.clone();
                    let pass_e = pass_e.clone();
                    let pem_e = pem_e.clone();
                    let pre_hook_e = pre_hook_e.clone();
                    let post_hook_e = post_hook_e.clone();
                    let vault_dd = vault_dd.clone();
                    let vault_choices = vault_choices.clone();
                    let rdp_domain_e = rdp_domain_e.clone();
                    let rdp_tls_chk = rdp_tls_chk.clone();
                    let rdp_nla_chk = rdp_nla_chk.clone();
                    let agent_fwd_chk = agent_fwd_chk.clone();
                    let keepalive_e = keepalive_e.clone();
                    let tags_e = tags_e.clone();
                    let notes_e = notes_e.clone();
                    Rc::new(move |connect_after: bool| {
                        let proto = match proto_dd.selected() {
                            1 => Protocol::Rdp,
                            2 => Protocol::LocalPty,
                            3 => Protocol::Mosh,
                            4 => Protocol::Telnet,
                            5 => Protocol::Serial,
                            6 => Protocol::AwsSsm,
                            7 => Protocol::KubectlExec,
                            _ => Protocol::Ssh,
                        };
                        let addr = addr_e.text().trim().to_owned();
                        let final_addr = if proto == Protocol::LocalPty && addr.is_empty() {
                            "localhost".to_owned()
                        } else if addr.is_empty() {
                            return;
                        } else {
                            addr
                        };
                        let label = {
                            let t = lbl_e.text().trim().to_owned();
                            if t.is_empty() { final_addr.clone() } else { t }
                        };
                        let default_p = match proto {
                            Protocol::Rdp => 3389,
                            Protocol::Telnet => 23,
                            _ => 22,
                        };
                        let port = if matches!(proto, Protocol::LocalPty | Protocol::Serial) {
                            None
                        } else {
                            Some(port_e.text().trim().parse::<u16>().unwrap_or(default_p))
                        };
                        let env = match env_dd.selected() {
                            1 => EnvironmentTier::Local,
                            2 => EnvironmentTier::Staging,
                            3 => EnvironmentTier::Production,
                            _ => EnvironmentTier::Default,
                        };
                        let safe_lvl = match safe_dd.selected() {
                            0 => SafeModeLevel::Off,
                            1 => SafeModeLevel::Alert,
                            _ => SafeModeLevel::Guarded,
                        };
                        let selected_kc = usize::try_from(kc_dd.selected())
                            .ok()
                            .and_then(|i| i.checked_sub(1))
                            .and_then(|i| kc_items_cell.borrow().get(i).map(|(id, _)| id.clone()));
                        let user_txt = user_e.text().trim().to_owned();
                        let pass_txt = pass_e.text().to_string();
                        let pem_raw = pem_e.text().trim().to_owned();
                        let pem_txt = if !pem_raw.is_empty() && !pem_raw.contains("BEGIN") && std::path::Path::new(&pem_raw).is_file() {
                            std::fs::read_to_string(&pem_raw).unwrap_or(pem_raw)
                        } else {
                            pem_raw
                        };
                        let pre_txt = pre_hook_e.text().trim().to_owned();
                        let post_txt = post_hook_e.text().trim().to_owned();
                        let rdp_dom = rdp_domain_e.text().trim().to_owned();
                        let keepalive = keepalive_e.text().trim().parse::<u16>().unwrap_or(30);
                        let tags_vec: Vec<String> = tags_e
                            .text()
                            .split(',')
                            .map(|s| s.trim().to_owned())
                            .filter(|s| !s.is_empty())
                            .collect();
                        let notes_txt = notes_e.text().trim().to_owned();

                        let mut st = st_c.borrow_mut();
                        let target_group = existing
                            .as_ref()
                            .map_or_else(|| st.active_group_id.clone(), |h| h.group_id.clone());
                        let target_vault = usize::try_from(vault_dd.selected())
                            .ok()
                            .and_then(|i| vault_choices.get(i))
                            .map_or_else(
                                || {
                                    existing
                                        .as_ref()
                                        .map_or_else(|| st.effective_write_vault(), |h| h.vault_id.clone())
                                },
                                |(sc, _)| sc.clone(),
                            );
                        let hid = existing.as_ref().map_or_else(
                            || {
                                let nanos = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map_or(0, |d| d.as_nanos());
                                format!("host-{nanos:x}-{}", st.doc.hosts.len() + 1)
                            },
                            |h| h.id.clone(),
                        );
                        let host = Host {
                            id: hid,
                            vault_id: target_vault,
                            group_id: target_group,
                            label,
                            protocol: proto,
                            address: final_addr,
                            port,
                            username: (!user_txt.is_empty()).then_some(user_txt),
                            keychain_item_id: selected_kc,
                            environment: env,
                            safe_mode: Some(safe_lvl),
                            ai_policy: None,
                            jump_chain: Vec::new(),
                            agent_forwarding: agent_fwd_chk.is_active(),
                            startup_snippet_id: None,
                            pre_connect_hook: (!pre_txt.is_empty()).then_some(tb_core::HookSpec {
                                command: pre_txt,
                                timeout_seconds: 30,
                                abort_on_failure: false,
                            }),
                            post_disconnect_hook: (!post_txt.is_empty()).then_some(tb_core::HookSpec {
                                command: post_txt,
                                timeout_seconds: 30,
                                abort_on_failure: false,
                            }),
                            serial: None,
                            rdp: if proto == Protocol::Rdp {
                                Some(tb_core::RdpConfig {
                                    domain: (!rdp_dom.is_empty()).then_some(rdp_dom),
                                    enable_tls: rdp_tls_chk.is_active(),
                                    enable_nla: rdp_nla_chk.is_active(),
                                    allow_standard_security: !rdp_nla_chk.is_active(),
                                    ..existing
                                        .as_ref()
                                        .and_then(|h| h.rdp.clone())
                                        .unwrap_or_default()
                                })
                            } else {
                                None
                            },
                            keepalive_seconds: Some(keepalive),
                            tags: tags_vec,
                            favorite: existing.as_ref().is_some_and(|h| h.favorite),
                            notes: (!notes_txt.is_empty()).then_some(notes_txt),
                        };
                        let host_for_connect = host.clone();
                        let pw_opt = (!pass_txt.is_empty()).then_some(pass_txt.as_str());
                        let pem_opt = (!pem_txt.is_empty()).then_some(pem_txt.as_str());
                        let _ = st.upsert_host(host, pw_opt, pem_opt);
                        drop(st);
                        dlg_c.close();
                        rend_c("");
                        if let Some(f) = kc_c.borrow().as_ref() {
                            f();
                        }
                        if let Some(s) = sync_c.borrow().as_ref() {
                            s();
                        }
                        if connect_after
                            && host_for_connect.protocol != Protocol::Rdp
                            && let Some(f) = open_c.borrow().as_ref()
                        {
                            f(Some(host_for_connect), None, None);
                        }
                    })
                };
                {
                    let ch = Rc::clone(&commit_host);
                    save_btn.connect_clicked(move |_| ch(false));
                }
                {
                    let ch = Rc::clone(&commit_host);
                    save_conn_btn.connect_clicked(move |_| ch(true));
                }
                dlg.present(Some(&win_ed));
            })
        };
        *open_host_editor.borrow_mut() = Some(Rc::clone(&host_editor_fn));

        // Interactive renderers for Keychain, Port Forwarding, Snippets, Workspaces, Known Hosts & SFTP
        let open_keychain_editor: Rc<dyn Fn(Option<tb_core::KeychainItem>)> = {
            let st_k = Rc::clone(&state);
            let win_k = window.clone();
            let rk_slot = Rc::clone(&render_keychain);
            let sync_k = Rc::clone(&cloud_sync_slot);
            Rc::new(move |existing: Option<tb_core::KeychainItem>| {
                let is_edit = existing.is_some();
                let dlg = adw::AlertDialog::new(
                    Some(if is_edit {
                        "Edit Keychain Identity"
                    } else {
                        "New Keychain Identity"
                    }),
                    Some("Encrypted inside TermBase's own AES-256-GCM vault."),
                );
                let box_f = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                box_f.set_width_request(380);
                let label_e = gtk4::Entry::new();
                label_e.set_placeholder_text(Some("Identity label (e.g. Deploy Key)"));
                let kind_dd =
                    gtk4::DropDown::from_strings(&["Password", "Ed25519 SSH Key", "RSA SSH Key"]);
                let user_e = gtk4::Entry::new();
                user_e.set_placeholder_text(Some("Default username (optional)"));

                // Vault Scope dropdown across Primary + Linked Self-Hosted servers
                let (kv_choices, init_kv) = {
                    let s = st_k.borrow();
                    let mut opts: Vec<(String, String)> =
                        vec![("personal".to_owned(), "Vault: Personal Vault".to_owned())];
                    for srv in s.linked_servers.iter().filter(|l| l.include_personal_vault) {
                        opts.push((
                            srv.scoped_vault_id("personal"),
                            format!("Vault: Personal Vault ({})", srv.display_title()),
                        ));
                    }
                    for o in &s.orgs {
                        let lbl = match &o.server_label {
                            Some(sl) if o.server_id.is_some() => {
                                format!("Vault: {} ({sl})", o.name)
                            }
                            _ => format!("Vault: {}", o.name),
                        };
                        opts.push((o.vault_scope(), lbl));
                    }
                    for t in &s.teams {
                        let lbl = match &t.server_label {
                            Some(sl) if t.server_id.is_some() => {
                                format!("Vault: Team {} ({sl})", t.name)
                            }
                            _ => format!("Vault: Team {}", t.name),
                        };
                        opts.push((t.vault_scope(), lbl));
                    }
                    let cur = existing
                        .as_ref()
                        .map_or_else(|| s.effective_write_vault(), |k| k.vault_id.clone());
                    let cur_norm = if cur.trim().is_empty() {
                        "personal".to_owned()
                    } else {
                        cur
                    };
                    if !opts.iter().any(|(sc, _)| sc == &cur_norm) {
                        let disp = s.vault_display_name(&cur_norm);
                        opts.push((cur_norm.clone(), format!("Vault: {disp}")));
                    }
                    (opts, cur_norm)
                };
                let kv_lbls: Vec<&str> = kv_choices.iter().map(|(_, l)| l.as_str()).collect();
                let kv_dd = gtk4::DropDown::from_strings(&kv_lbls);
                if let Some(pos) = kv_choices.iter().position(|(sc, _)| sc == &init_kv) {
                    kv_dd.set_selected(u32::try_from(pos).unwrap_or(0));
                }

                let secret_e = gtk4::PasswordEntry::new();
                secret_e.set_placeholder_text(Some(if is_edit {
                    "Leave blank to keep existing secret, or enter new secret"
                } else {
                    "Password or PEM private key"
                }));

                if let Some(ref ex) = existing {
                    label_e.set_text(&ex.label);
                    kind_dd.set_selected(match ex.kind {
                        tb_core::KeyKind::Ed25519 => 1,
                        tb_core::KeyKind::Rsa => 2,
                        _ => 0,
                    });
                    if let Some(ref u) = ex.default_username {
                        user_e.set_text(u);
                    }
                }

                let gen_btn = gtk4::Button::with_label("Generate Ed25519 Keypair");
                gen_btn.add_css_class("tb-btn-neutral");
                {
                    let sec_ref = secret_e.clone();
                    let k_dd = kind_dd.clone();
                    gen_btn.connect_clicked(move |_| {
                        if let Ok(kp) = tb_ssh::generate_ed25519_keypair("termbase-linux") {
                            k_dd.set_selected(1);
                            sec_ref.set_text(kp.private_key_pem.as_str());
                        }
                    });
                }
                box_f.append(&label_e);
                box_f.append(&kind_dd);
                box_f.append(&user_e);
                box_f.append(&kv_dd);
                box_f.append(&secret_e);
                box_f.append(&gen_btn);
                dlg.set_extra_child(Some(&box_f));
                dlg.add_response("cancel", "Cancel");
                dlg.add_response("save", if is_edit { "Save" } else { "Save Identity" });
                dlg.set_response_appearance("save", adw::ResponseAppearance::Suggested);
                let st_c = Rc::clone(&st_k);
                let rk_c = Rc::clone(&rk_slot);
                let sync_c = Rc::clone(&sync_k);
                dlg.connect_response(None, move |_, resp| {
                    if resp != "save" {
                        return;
                    }
                    let lbl = label_e.text().trim().to_owned();
                    let sec = secret_e.text().to_string();
                    if lbl.is_empty() {
                        return;
                    }
                    let kind = match kind_dd.selected() {
                        1 => tb_core::KeyKind::Ed25519,
                        2 => tb_core::KeyKind::Rsa,
                        _ => tb_core::KeyKind::Password,
                    };
                    let u = user_e.text().trim().to_owned();
                    let mut st = st_c.borrow_mut();
                    let chosen_vault = usize::try_from(kv_dd.selected())
                        .ok()
                        .and_then(|i| kv_choices.get(i))
                        .map_or_else(|| st.effective_write_vault(), |(sc, _)| sc.clone());
                    let id = existing.as_ref().map_or_else(
                        || format!("kc-{}", st.doc.keychain_items.len() + 1),
                        |e| e.id.clone(),
                    );
                    let item = tb_core::KeychainItem {
                        id,
                        vault_id: chosen_vault,
                        label: lbl,
                        kind,
                        default_username: (!u.is_empty()).then_some(u),
                        public_key_fingerprint: existing
                            .as_ref()
                            .and_then(|e| e.public_key_fingerprint.clone()),
                        public_key_openssh: existing
                            .as_ref()
                            .and_then(|e| e.public_key_openssh.clone()),
                        hardware_backed: existing.as_ref().is_some_and(|e| e.hardware_backed),
                        local_secret_handle: None,
                    };
                    let _ = st.upsert_keychain_item(item, (!sec.is_empty()).then_some(sec.as_str()));
                    drop(st);
                    if let Some(f) = rk_c.borrow().as_ref() {
                        f();
                    }
                    if let Some(sync_fn) = sync_c.borrow().as_ref() {
                        sync_fn();
                    }
                });
                dlg.present(Some(&win_k));
            })
        };

        let render_keychain_fn: RefreshFn = {
            let st_k = Rc::clone(&state);
            let box_k = keychain_dynamic_box.clone();
            let win_k = window.clone();
            let self_k = Rc::clone(&render_keychain);
            let edit_k = Rc::clone(&open_keychain_editor);
            let sync_k = Rc::clone(&cloud_sync_slot);
            Rc::new(move || {
                while let Some(c) = box_k.first_child() {
                    box_k.remove(&c);
                }
                let (items, active_scope) = {
                    let s = st_k.borrow();
                    let list: Vec<(tb_core::KeychainItem, String)> = s
                        .doc
                        .keychain_items
                        .iter()
                        .filter(|k| s.matches_active_vault(&k.vault_id))
                        .map(|k| (k.clone(), s.vault_display_name(&k.vault_id)))
                        .collect();
                    (list, s.active_vault_scope.clone())
                };
                if items.is_empty() {
                    let lbl = gtk4::Label::new(Some("No Keychain identities in this vault yet. Click + above to create a Password or SSH Key identity."));
                    lbl.set_xalign(0.0);
                    lbl.add_css_class("tb-muted");
                    box_k.append(&lbl);
                    return;
                }
                for (item, vault_disp) in items {
                    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    row.add_css_class("tb-card");
                    let vtag = if active_scope == "all"
                        || (!item.vault_id.is_empty() && item.vault_id != "personal")
                    {
                        format!(" · {vault_disp}")
                    } else {
                        String::new()
                    };
                    let info = gtk4::Label::new(Some(&format!(
                        "{} · {:?} · {}{vtag} · AES-256-GCM",
                        item.label,
                        item.kind,
                        item.default_username.as_deref().unwrap_or("any user")
                    )));
                    info.set_xalign(0.0);
                    info.set_hexpand(true);

                    let details_btn = gtk4::Button::from_icon_name("dialog-information-symbolic");
                    details_btn.set_tooltip_text(Some("View Details & Reveal Secret"));
                    details_btn.add_css_class("tb-btn-neutral");
                    {
                        let st_c = Rc::clone(&st_k);
                        let w_c = win_k.clone();
                        let it = item.clone();
                        let vdisp_c = vault_disp.clone();
                        let ed_c = Rc::clone(&edit_k);
                        details_btn.connect_clicked(move |_| {
                            let sec = st_c.borrow().keychain_secret(&it.id).unwrap_or_default();
                            let dlg = adw::Dialog::builder().content_width(520).build();
                            let root = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
                            root.set_margin_top(18);
                            root.set_margin_bottom(18);
                            root.set_margin_start(20);
                            root.set_margin_end(20);

                            let hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                            let ht = gtk4::Label::new(Some(&it.label));
                            ht.set_hexpand(true);
                            ht.set_xalign(0.0);
                            ht.add_css_class("title-3");
                            let cx = gtk4::Button::from_icon_name("window-close-symbolic");
                            cx.add_css_class("flat");
                            cx.add_css_class("circular");
                            {
                                let dc = dlg.clone();
                                cx.connect_clicked(move |_| {
                                    let _ = dc.close();
                                });
                            }
                            hdr.append(&ht);
                            hdr.append(&cx);
                            root.append(&hdr);

                            let meta = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
                            meta.add_css_class("tb-card");
                            for (k, v) in [
                                ("Type", format!("{:?}", it.kind).to_uppercase()),
                                ("Default User", it.default_username.as_deref().unwrap_or("any user").to_owned()),
                                ("Vault Scope", vdisp_c.clone()),
                            ] {
                                let r = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
                                let kl = gtk4::Label::new(Some(k));
                                kl.add_css_class("tb-muted");
                                kl.set_xalign(0.0);
                                kl.set_width_request(110);
                                let vl = gtk4::Label::new(Some(&v));
                                vl.set_xalign(0.0);
                                vl.set_hexpand(true);
                                r.append(&kl);
                                r.append(&vl);
                                meta.append(&r);
                            }
                            root.append(&meta);

                            let sec_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                            sec_card.add_css_class("tb-card");
                            let sec_lbl = gtk4::Label::new(Some(if sec.is_empty() { "(empty)" } else { "••••••••••••••••" }));
                            sec_lbl.set_xalign(0.0);
                            sec_lbl.set_selectable(true);
                            sec_lbl.set_wrap(true);
                            sec_lbl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
                            sec_lbl.add_css_class("monospace");
                            let sec_btns = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                            let rev_b = gtk4::Button::with_label("Reveal Secret");
                            rev_b.add_css_class("tb-btn-neutral");
                            let revealed = Rc::new(Cell::new(false));
                            {
                                let r_flag = Rc::clone(&revealed);
                                let sl = sec_lbl.clone();
                                let rb = rev_b.clone();
                                let sv = sec.clone();
                                rev_b.connect_clicked(move |_| {
                                    let next = !r_flag.get();
                                    r_flag.set(next);
                                    sl.set_text(if next { &sv } else { "••••••••••••••••" });
                                    rb.set_label(if next { "Hide Secret" } else { "Reveal Secret" });
                                });
                            }
                            let cp_b = gtk4::Button::with_label("Copy Secret");
                            cp_b.add_css_class("tb-btn-neutral");
                            {
                                let w_cp = w_c.clone();
                                let sv = sec.clone();
                                cp_b.connect_clicked(move |_| {
                                    if !sv.is_empty() {
                                        w_cp.clipboard().set_text(&sv);
                                    }
                                });
                            }
                            sec_btns.append(&rev_b);
                            sec_btns.append(&cp_b);
                            sec_card.append(&sec_lbl);
                            sec_card.append(&sec_btns);
                            root.append(&sec_card);

                            let ftr = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                            ftr.set_halign(gtk4::Align::End);
                            let done_b = gtk4::Button::with_label("Done");
                            done_b.add_css_class("tb-btn-neutral");
                            {
                                let dc = dlg.clone();
                                done_b.connect_clicked(move |_| {
                                    let _ = dc.close();
                                });
                            }
                            let edit_b = gtk4::Button::with_label("Edit");
                            edit_b.add_css_class("tb-btn-primary");
                            {
                                let dc = dlg.clone();
                                let ecb = Rc::clone(&ed_c);
                                let it_e = it.clone();
                                edit_b.connect_clicked(move |_| {
                                    let _ = dc.close();
                                    ecb(Some(it_e.clone()));
                                });
                            }
                            ftr.append(&done_b);
                            ftr.append(&edit_b);
                            root.append(&ftr);

                            dlg.set_child(Some(&root));
                            dlg.present(Some(&w_c));
                        });
                    }

                    let edit_btn = gtk4::Button::from_icon_name("document-edit-symbolic");
                    edit_btn.set_tooltip_text(Some("Edit Identity"));
                    edit_btn.add_css_class("tb-btn-neutral");
                    {
                        let ed_cb = Rc::clone(&edit_k);
                        let it = item.clone();
                        edit_btn.connect_clicked(move |_| ed_cb(Some(it.clone())));
                    }

                    let copy_btn = gtk4::Button::from_icon_name("edit-copy-symbolic");
                    copy_btn.set_tooltip_text(Some("Duplicate Identity"));
                    copy_btn.add_css_class("tb-btn-neutral");
                    {
                        let st_c = Rc::clone(&st_k);
                        let rk = Rc::clone(&self_k);
                        let sync_c = Rc::clone(&sync_k);
                        let kid = item.id.clone();
                        copy_btn.connect_clicked(move |_| {
                            let _ = st_c.borrow_mut().duplicate_keychain_item(&kid);
                            if let Some(f) = rk.borrow().as_ref() {
                                f();
                            }
                            if let Some(sync_fn) = sync_c.borrow().as_ref() {
                                sync_fn();
                            }
                        });
                    }

                    let trash_btn = gtk4::Button::from_icon_name("user-trash-symbolic");
                    trash_btn.set_tooltip_text(Some("Delete Identity"));
                    trash_btn.add_css_class("tb-btn-neutral");
                    {
                        let st_c = Rc::clone(&st_k);
                        let rk = Rc::clone(&self_k);
                        let sync_c = Rc::clone(&sync_k);
                        let kid = item.id.clone();
                        trash_btn.connect_clicked(move |_| {
                            let _ = st_c.borrow_mut().delete_keychain_item(&kid);
                            if let Some(f) = rk.borrow().as_ref() {
                                f();
                            }
                            if let Some(sync_fn) = sync_c.borrow().as_ref() {
                                sync_fn();
                            }
                        });
                    }

                    row.append(&info);
                    row.append(&details_btn);
                    row.append(&edit_btn);
                    row.append(&copy_btn);
                    row.append(&trash_btn);
                    box_k.append(&row);
                }
            })
        };
        *render_keychain.borrow_mut() = Some(Rc::clone(&render_keychain_fn));
        render_keychain_fn();
        {
            let ed_add = Rc::clone(&open_keychain_editor);
            keychain_add_btn.connect_clicked(move |_| ed_add(None));
        }

        // Port Forwarding interactive page with LIVE Start/Stop + 1s RX/TX telemetry + (-L/-R/-D)
        let render_tunnels_fn: RefreshFn = {
            let st_t = Rc::clone(&state);
            let box_t = tunnels_dynamic_box.clone();
            let self_t = Rc::clone(&render_tunnels);
            let live_t = Rc::clone(&active_tunnels);
            let rt_t = Rc::clone(&rdp_rt);
            let toast_t = Rc::clone(&show_toast);
            Rc::new(move || {
                while let Some(c) = box_t.first_child() {
                    box_t.remove(&c);
                }
                let rules: Vec<TunnelRule> = {
                    let s = st_t.borrow();
                    s.doc
                        .tunnels
                        .iter()
                        .filter(|r| s.matches_active_vault(&r.vault_id))
                        .cloned()
                        .collect()
                };
                if rules.is_empty() {
                    let lbl = gtk4::Label::new(Some("No port forwarding rules yet. Click + above to create one."));
                    lbl.set_xalign(0.0);
                    lbl.add_css_class("tb-muted");
                    box_t.append(&lbl);
                    return;
                }
                for r in rules {
                    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    row.add_css_class("tb-card");
                    let live_info = live_t.borrow().get(&r.id).map(LiveTunnelHandle::stats);
                    let is_running = live_info.is_some();
                    let telemetry = live_info.map_or_else(String::new, |(rx, tx, conns, err)| {
                        err.map_or_else(
                            || format!(" · LIVE · RX {rx}B · TX {tx}B · {conns} conn"),
                            |e| format!(" · ERR: {e}"),
                        )
                    });
                    let dst_str = if r.direction == TunnelDirection::DynamicSocks5 {
                        "SOCKS5".to_owned()
                    } else {
                        format!(
                            "{}:{}",
                            r.target_host.as_deref().unwrap_or("127.0.0.1"),
                            r.target_port.unwrap_or(0)
                        )
                    };
                    let info = gtk4::Label::new(Some(&format!(
                        "{}{} · {:?} · {}:{} → {}{}",
                        if is_running { "● " } else { "" },
                        r.label,
                        r.direction,
                        r.bind_address,
                        r.bind_port,
                        dst_str,
                        telemetry
                    )));
                    info.set_xalign(0.0);
                    info.set_hexpand(true);

                    let toggle_b = gtk4::Button::with_label(if is_running { "Stop" } else { "Start" });
                    toggle_b.add_css_class(if is_running { "tb-btn-neutral" } else { "tb-btn-primary" });
                    {
                        let st_c = Rc::clone(&st_t);
                        let live_c = Rc::clone(&live_t);
                        let rt_c = Rc::clone(&rt_t);
                        let ref_c = Rc::clone(&self_t);
                        let toast_c = Rc::clone(&toast_t);
                        let rule_c = r.clone();
                        toggle_b.connect_clicked(move |_| {
                            if let Some(old) = live_c.borrow_mut().remove(&rule_c.id) {
                                old.stop();
                                toast_c(&format!("Stopped tunnel '{}'", rule_c.label));
                                if let Some(f) = ref_c.borrow().as_ref() {
                                    f();
                                }
                                return;
                            }
                            let host_opt = st_c
                                .borrow()
                                .doc
                                .hosts
                                .iter()
                                .find(|h| h.id == rule_c.host_id)
                                .cloned();
                            let Some(host) = host_opt else {
                                toast_c("Tunnel bastion SSH host not found");
                                return;
                            };
                            let pw = st_c.borrow().host_password(&host.id);
                            let pem = st_c.borrow().host_key_pem(&host.id);
                            let kh = st_c.borrow().vault_path.with_file_name("known_hosts.json");
                            if let Some(rt_in) = rt_c.as_ref() {
                                let bind = format!("{}:{}", rule_c.bind_address, rule_c.bind_port);
                                let tgt_h = if rule_c.direction == TunnelDirection::DynamicSocks5 {
                                    None
                                } else {
                                    rule_c.target_host.clone()
                                };
                                let handle = LiveTunnelHandle::start(
                                    rt_in,
                                    host.address,
                                    host.port.unwrap_or(22),
                                    host.username.unwrap_or_else(|| "root".to_owned()),
                                    pw,
                                    pem,
                                    bind.clone(),
                                    tgt_h,
                                    rule_c.target_port.unwrap_or(0),
                                    kh,
                                );
                                live_c.borrow_mut().insert(rule_c.id.clone(), handle);
                                toast_c(&format!("Started tunnel '{}' on {bind}", rule_c.label));
                                if let Some(f) = ref_c.borrow().as_ref() {
                                    f();
                                }
                            }
                        });
                    }

                    let del_b = gtk4::Button::from_icon_name("user-trash-symbolic");
                    del_b.set_tooltip_text(Some("Delete Tunnel Rule"));
                    del_b.add_css_class("tb-btn-neutral");
                    {
                        let st_c = Rc::clone(&st_t);
                        let live_c = Rc::clone(&live_t);
                        let rt = Rc::clone(&self_t);
                        let tid = r.id.clone();
                        del_b.connect_clicked(move |_| {
                            if let Some(old) = live_c.borrow_mut().remove(&tid) {
                                old.stop();
                            }
                            let _ = st_c.borrow_mut().delete_tunnel(&tid);
                            if let Some(f) = rt.borrow().as_ref() {
                                f();
                            }
                        });
                    }
                    row.append(&info);
                    row.append(&toggle_b);
                    row.append(&del_b);
                    box_t.append(&row);
                }
            })
        };
        *render_tunnels.borrow_mut() = Some(Rc::clone(&render_tunnels_fn));
        render_tunnels_fn();

        {
            let live_p = Rc::clone(&active_tunnels);
            let stk_p = stack.clone();
            let rt_p = Rc::clone(&render_tunnels_fn);
            gtk4::glib::timeout_add_local(std::time::Duration::from_secs(1), move || {
                if !live_p.borrow().is_empty()
                    && stk_p.visible_child_name().as_deref()
                        == Some(SidebarSection::PortForwarding.label())
                {
                    rt_p();
                }
                gtk4::glib::ControlFlow::Continue
            });
        }

        {
            let st_t = Rc::clone(&state);
            let win_t = window.clone();
            let rt = Rc::clone(&render_tunnels_fn);
            tunnels_add_btn.connect_clicked(move |_| {
                let ssh_hosts: Vec<(String, String)> = st_t
                    .borrow()
                    .doc
                    .hosts
                    .iter()
                    .filter(|h| h.protocol == Protocol::Ssh)
                    .map(|h| (h.id.clone(), h.label.clone()))
                    .collect();
                if ssh_hosts.is_empty() {
                    let dlg = adw::AlertDialog::new(
                        Some("SSH Host Required"),
                        Some("Add an SSH host first before creating a port forwarding rule."),
                    );
                    dlg.add_response("ok", "OK");
                    dlg.present(Some(&win_t));
                    return;
                }
                let dlg = adw::AlertDialog::new(Some("New Port Forwarding Rule"), None);
                let f = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                let l_e = gtk4::Entry::new();
                l_e.set_placeholder_text(Some("Rule label (e.g. Postgres Forward)"));
                let host_names: Vec<&str> = ssh_hosts.iter().map(|(_, n)| n.as_str()).collect();
                let h_dd = gtk4::DropDown::from_strings(&host_names);
                let dir_dd = gtk4::DropDown::from_strings(&[
                    "Local (-L) — Local port → Remote target",
                    "Remote (-R) — Remote port → Local target",
                    "Dynamic (-D) — Local SOCKS5 proxy",
                ]);
                let bind_port_entry = gtk4::Entry::new();
                bind_port_entry.set_text("5433");
                let remote_host_entry = gtk4::Entry::new();
                remote_host_entry.set_text("127.0.0.1");
                let remote_port_entry = gtk4::Entry::new();
                remote_port_entry.set_text("5432");
                f.append(&l_e);
                f.append(&h_dd);
                f.append(&dir_dd);
                f.append(&bind_port_entry);
                f.append(&remote_host_entry);
                f.append(&remote_port_entry);
                dlg.set_extra_child(Some(&f));
                dlg.add_response("cancel", "Cancel");
                dlg.add_response("save", "Save Rule");
                dlg.set_response_appearance("save", adw::ResponseAppearance::Suggested);
                let st_c = Rc::clone(&st_t);
                let rt_c = Rc::clone(&rt);
                dlg.connect_response(None, move |_, resp| {
                    if resp != "save" {
                        return;
                    }
                    let lbl = l_e.text().trim().to_owned();
                    let Ok(bind_port) = bind_port_entry.text().trim().parse::<u16>() else {
                        return;
                    };
                    let dir = match dir_dd.selected() {
                        1 => TunnelDirection::Remote,
                        2 => TunnelDirection::DynamicSocks5,
                        _ => TunnelDirection::Local,
                    };
                    let (t_host, t_port) = if dir == TunnelDirection::DynamicSocks5 {
                        (None, None)
                    } else {
                        let Ok(rp) = remote_port_entry.text().trim().parse::<u16>() else {
                            return;
                        };
                        (Some(remote_host_entry.text().trim().to_owned()), Some(rp))
                    };
                    let idx = usize::try_from(h_dd.selected()).unwrap_or(0);
                    let Some((hid, _)) = ssh_hosts.get(idx) else { return };
                    if lbl.is_empty() {
                        return;
                    }
                    let rule = TunnelRule {
                        id: format!("tun-{}", st_c.borrow().doc.tunnels.len() + 1),
                        vault_id: st_c.borrow().effective_write_vault(),
                        host_id: hid.clone(),
                        label: lbl,
                        direction: dir,
                        bind_address: "127.0.0.1".to_owned(),
                        bind_port,
                        target_host: t_host,
                        target_port: t_port,
                        auto_start: false,
                    };
                    let _ = st_c.borrow_mut().upsert_tunnel(rule);
                    rt_c();
                });
                dlg.present(Some(&win_t));
            });
        }

        // Snippets interactive page (Run through Safe Mode / MultiExec, Copy, Delete)
        let render_snippets_fn: RefreshFn = {
            let st_s = Rc::clone(&state);
            let box_s = snippets_dynamic_box.clone();
            let self_s = Rc::clone(&render_snippets);
            let disp_s = Rc::clone(&dispatch_cmd_slot);
            let open_t_s = Rc::clone(&open_term_tab_slot);
            let tabs_s = Rc::clone(&open_tabs);
            let toast_s = Rc::clone(&show_toast);
            Rc::new(move || {
                while let Some(c) = box_s.first_child() {
                    box_s.remove(&c);
                }
                let snips: Vec<tb_core::Snippet> = {
                    let s = st_s.borrow();
                    s.doc
                        .snippets
                        .iter()
                        .filter(|sn| s.matches_active_vault(&sn.vault_id))
                        .cloned()
                        .collect()
                };
                if snips.is_empty() {
                    let lbl = gtk4::Label::new(Some("No command snippets yet. Click + above to save one."));
                    lbl.set_xalign(0.0);
                    lbl.add_css_class("tb-muted");
                    box_s.append(&lbl);
                    return;
                }
                for s in snips {
                    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    row.add_css_class("tb-card");
                    let info = gtk4::Label::new(Some(&format!(
                        "{} [{}] — {}",
                        s.name,
                        s.folder.as_deref().unwrap_or("Ops"),
                        s.body
                    )));
                    info.set_xalign(0.0);
                    info.set_hexpand(true);

                    let run_b = gtk4::Button::with_label("Run");
                    run_b.add_css_class("tb-btn-primary");
                    {
                        let d = Rc::clone(&disp_s);
                        let ot = Rc::clone(&open_t_s);
                        let tbs = Rc::clone(&tabs_s);
                        let body = s.body.clone();
                        run_b.connect_clicked(move |_| {
                            if tbs.borrow().is_empty()
                                && let Some(f) = ot.borrow().as_ref()
                            {
                                f(None, None, None);
                            }
                            if let Some(df) = d.borrow().as_ref() {
                                df(body.clone());
                            }
                        });
                    }
                    let cp_b = gtk4::Button::with_label("Copy");
                    cp_b.add_css_class("tb-btn-neutral");
                    {
                        let body = s.body.clone();
                        let t = Rc::clone(&toast_s);
                        cp_b.connect_clicked(move |btn| {
                            btn.clipboard().set_text(&body);
                            t("Copied snippet to clipboard");
                        });
                    }
                    let del_b = gtk4::Button::from_icon_name("user-trash-symbolic");
                    del_b.set_tooltip_text(Some("Delete Snippet"));
                    del_b.add_css_class("tb-btn-neutral");
                    {
                        let st_c = Rc::clone(&st_s);
                        let rs = Rc::clone(&self_s);
                        let sid = s.id.clone();
                        del_b.connect_clicked(move |_| {
                            let _ = st_c.borrow_mut().delete_snippet(&sid);
                            if let Some(f) = rs.borrow().as_ref() {
                                f();
                            }
                        });
                    }
                    row.append(&info);
                    row.append(&run_b);
                    row.append(&cp_b);
                    row.append(&del_b);
                    box_s.append(&row);
                }
            })
        };
        *render_snippets.borrow_mut() = Some(Rc::clone(&render_snippets_fn));
        render_snippets_fn();
        {
            let st_s = Rc::clone(&state);
            let win_s = window.clone();
            let rs = Rc::clone(&render_snippets_fn);
            snippets_add_btn.connect_clicked(move |_| {
                let dlg = adw::AlertDialog::new(Some("New Command Snippet"), None);
                let f = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                let n_e = gtk4::Entry::new();
                n_e.set_placeholder_text(Some("Snippet name"));
                let b_e = gtk4::Entry::new();
                b_e.set_placeholder_text(Some("Command template (e.g. df -h)"));
                f.append(&n_e);
                f.append(&b_e);
                dlg.set_extra_child(Some(&f));
                dlg.add_response("cancel", "Cancel");
                dlg.add_response("save", "Save Snippet");
                dlg.set_response_appearance("save", adw::ResponseAppearance::Suggested);
                let st_c = Rc::clone(&st_s);
                let rs_c = Rc::clone(&rs);
                dlg.connect_response(None, move |_, resp| {
                    if resp != "save" {
                        return;
                    }
                    let nm = n_e.text().trim().to_owned();
                    let bd = b_e.text().trim().to_owned();
                    if nm.is_empty() || bd.is_empty() {
                        return;
                    }
                    let _ = st_c.borrow_mut().add_snippet(nm, bd);
                    rs_c();
                });
                dlg.present(Some(&win_s));
            });
        }

        // Workspaces interactive page (REAL 2-Pane Split Launcher!)
        let render_workspaces_fn: RefreshFn = {
            let st_w = Rc::clone(&state);
            let box_w = workspaces_dynamic_box.clone();
            let open_t_w = Rc::clone(&open_term_tab_slot);
            let self_w = Rc::clone(&render_workspaces);
            Rc::new(move || {
                while let Some(c) = box_w.first_child() {
                    box_w.remove(&c);
                }
                let list: Vec<tb_core::WorkspaceLayout> = {
                    let s = st_w.borrow();
                    s.doc
                        .workspaces
                        .iter()
                        .filter(|w| s.matches_active_vault(&w.vault_id))
                        .cloned()
                        .collect()
                };
                if list.is_empty() {
                    let lbl = gtk4::Label::new(Some("No saved workspaces yet. Click + above to create a split layout."));
                    lbl.set_xalign(0.0);
                    lbl.add_css_class("tb-muted");
                    box_w.append(&lbl);
                    return;
                }
                for ws in list {
                    let (p1_id, p2_id) = match &ws.root {
                        PaneNode::Leaf { host_id, .. } => (host_id.clone(), None),
                        PaneNode::Split { first, second, .. } => {
                            let h1 = if let PaneNode::Leaf { host_id, .. } = first.as_ref() {
                                host_id.clone()
                            } else {
                                None
                            };
                            let h2 = if let PaneNode::Leaf { host_id, .. } = second.as_ref() {
                                host_id.clone()
                            } else {
                                None
                            };
                            (h1, h2)
                        }
                    };
                    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    row.add_css_class("tb-card");
                    let info = gtk4::Label::new(Some(&format!(
                        "{} ({})",
                        ws.name,
                        if p2_id.is_some() { "2-Pane Split" } else { "Single Pane" }
                    )));
                    info.set_xalign(0.0);
                    info.set_hexpand(true);
                    let del_b = gtk4::Button::from_icon_name("user-trash-symbolic");
                    del_b.set_tooltip_text(Some("Delete Workspace"));
                    del_b.add_css_class("tb-btn-neutral");
                    {
                        let st_c = Rc::clone(&st_w);
                        let rw = Rc::clone(&self_w);
                        let wid = ws.id.clone();
                        del_b.connect_clicked(move |_| {
                            let _ = st_c.borrow_mut().delete_workspace(&wid);
                            if let Some(f) = rw.borrow().as_ref() {
                                f();
                            }
                        });
                    }
                    let launch_b = gtk4::Button::from_icon_name("media-playback-start-symbolic");
                    launch_b.set_tooltip_text(Some("Connect Workspace"));
                    launch_b.add_css_class("tb-btn-primary");
                    {
                        let st_c = Rc::clone(&st_w);
                        let ot = Rc::clone(&open_t_w);
                        let ws_nm = ws.name.clone();
                        launch_b.connect_clicked(move |_| {
                            let st = st_c.borrow();
                            let h1 = p1_id
                                .as_ref()
                                .and_then(|id| st.doc.hosts.iter().find(|h| &h.id == id).cloned());
                            let h2 = p2_id
                                .as_ref()
                                .and_then(|id| st.doc.hosts.iter().find(|h| &h.id == id).cloned());
                            drop(st);
                            if let Some(f) = ot.borrow().as_ref() {
                                f(h1, h2, Some(ws_nm.clone()));
                            }
                        });
                    }
                    row.append(&info);
                    row.append(&del_b);
                    row.append(&launch_b);
                    box_w.append(&row);
                }
            })
        };
        *render_workspaces.borrow_mut() = Some(Rc::clone(&render_workspaces_fn));
        render_workspaces_fn();
        {
            let st_w = Rc::clone(&state);
            let win_w = window.clone();
            let rw = Rc::clone(&render_workspaces_fn);
            workspaces_add_btn.connect_clicked(move |_| {
                let all_hosts: Vec<(String, String)> = st_w
                    .borrow()
                    .doc
                    .hosts
                    .iter()
                    .map(|h| (h.id.clone(), h.label.clone()))
                    .collect();
                if all_hosts.is_empty() {
                    return;
                }
                let dlg = adw::AlertDialog::new(Some("New Split Workspace"), None);
                let f = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                let n_e = gtk4::Entry::new();
                n_e.set_placeholder_text(Some("Workspace name"));
                let names: Vec<&str> = all_hosts.iter().map(|(_, n)| n.as_str()).collect();
                let p_dd = gtk4::DropDown::from_strings(&names);
                let mut sec_labels: Vec<&str> = vec!["Single Pane (None)"];
                sec_labels.extend(names.iter().copied());
                let s_dd = gtk4::DropDown::from_strings(&sec_labels);
                f.append(&n_e);
                f.append(&p_dd);
                f.append(&s_dd);
                dlg.set_extra_child(Some(&f));
                dlg.add_response("cancel", "Cancel");
                dlg.add_response("save", "Save Workspace");
                dlg.set_response_appearance("save", adw::ResponseAppearance::Suggested);
                let st_c = Rc::clone(&st_w);
                let rw_c = Rc::clone(&rw);
                dlg.connect_response(None, move |_, resp| {
                    if resp != "save" {
                        return;
                    }
                    let nm = n_e.text().trim().to_owned();
                    let idx = usize::try_from(p_dd.selected()).unwrap_or(0);
                    let Some((hid, _)) = all_hosts.get(idx) else { return };
                    let sec_id = usize::try_from(s_dd.selected())
                        .ok()
                        .and_then(|i| i.checked_sub(1))
                        .and_then(|i| all_hosts.get(i))
                        .map(|(id, _)| id.clone());
                    if nm.is_empty() {
                        return;
                    }
                    let _ = st_c.borrow_mut().upsert_workspace(None, nm, hid.clone(), sec_id);
                    rw_c();
                });
                dlg.present(Some(&win_w));
            });
        }

        // Known Hosts interactive page (SSH + RDP with Copy Fingerprint + Forget)
        let render_known_hosts: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
        let render_known_hosts_fn: RefreshFn = {
            let st_kh = Rc::clone(&state);
            let box_kh = known_hosts_dynamic_box.clone();
            let self_kh = Rc::clone(&render_known_hosts);
            let toast_kh = Rc::clone(&show_toast);
            Rc::new(move || {
                while let Some(c) = box_kh.first_child() {
                    box_kh.remove(&c);
                }
                let entries = st_kh.borrow().load_known_hosts();
                if entries.is_empty() {
                    let lbl = gtk4::Label::new(Some("No pinned SSH or RDP host keys yet."));
                    lbl.set_xalign(0.0);
                    lbl.add_css_class("tb-muted");
                    box_kh.append(&lbl);
                    return;
                }
                for (proto, host, port, fp) in entries {
                    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    row.add_css_class("tb-card");
                    let info = gtk4::Label::new(Some(&format!("[{proto}] {host}:{port} · {fp}")));
                    info.set_xalign(0.0);
                    info.set_hexpand(true);
                    let cp_b = gtk4::Button::with_label("Copy");
                    cp_b.add_css_class("tb-btn-neutral");
                    {
                        let fp_c = fp.clone();
                        let t = Rc::clone(&toast_kh);
                        cp_b.connect_clicked(move |btn| {
                            btn.clipboard().set_text(&fp_c);
                            t("Copied fingerprint");
                        });
                    }
                    let del_b = gtk4::Button::from_icon_name("user-trash-symbolic");
                    del_b.set_tooltip_text(Some("Forget Pinned Fingerprint"));
                    del_b.add_css_class("tb-btn-neutral");
                    {
                        let st_c = Rc::clone(&st_kh);
                        let rk = Rc::clone(&self_kh);
                        let pr = proto.clone();
                        let hst = host.clone();
                        del_b.connect_clicked(move |_| {
                            st_c.borrow().remove_known_host(&pr, &hst, port);
                            if let Some(f) = rk.borrow().as_ref() {
                                f();
                            }
                        });
                    }
                    row.append(&info);
                    row.append(&cp_b);
                    row.append(&del_b);
                    box_kh.append(&row);
                }
            })
        };
        *render_known_hosts.borrow_mut() = Some(Rc::clone(&render_known_hosts_fn));
        render_known_hosts_fn();
        {
            let rk = Rc::clone(&render_known_hosts_fn);
            known_hosts_refresh_btn.connect_clicked(move |_| rk());
        }

        // Dual-Pane SFTP interactive page (Local ↔ Remote with Upload / Download / Mkdir / Delete + dynamic SSH host sync)
        {
            let refresh_sftp_hosts = {
                let st_sf = Rc::clone(&state);
                let combo_sf = sftp_host_combo.clone();
                Rc::new(move || {
                    let ssh_labels: Vec<String> = st_sf
                        .borrow()
                        .doc
                        .hosts
                        .iter()
                        .filter(|h| h.protocol == Protocol::Ssh)
                        .map(|h| format!("{} ({})", h.label, h.address))
                        .collect();
                    if !ssh_labels.is_empty() {
                        let refs: Vec<&str> = ssh_labels.iter().map(String::as_str).collect();
                        combo_sf.set_model(Some(&gtk4::StringList::new(&refs)));
                    }
                })
            };
            refresh_sftp_hosts();

            let load_remote_slot: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
            let load_local_slot: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));

            let load_local_fn: RefreshFn = {
                let lp_ref = Rc::clone(&sftp_local_path);
                let hdr_l = sftp_local_hdr.clone();
                let box_l = sftp_local_box.clone();
                let st_sf = Rc::clone(&state);
                let combo_sf = sftp_host_combo.clone();
                let path_sf = sftp_path_entry.clone();
                let lbl_sf = sftp_status_lbl.clone();
                let self_l = Rc::clone(&load_local_slot);
                let rem_l = Rc::clone(&load_remote_slot);
                Rc::new(move || {
                    while let Some(c) = box_l.first_child() {
                        box_l.remove(&c);
                    }
                    let cur = lp_ref.borrow().clone();
                    hdr_l.set_text(&format!("Local · {}", cur.display()));
                    let mut entries: Vec<(String, PathBuf, bool)> = std::fs::read_dir(&cur)
                        .ok()
                        .into_iter()
                        .flatten()
                        .flatten()
                        .filter_map(|e| {
                            let name = e.file_name().to_string_lossy().into_owned();
                            if name.starts_with('.') {
                                return None;
                            }
                            let p = e.path();
                            let is_dir = p.is_dir();
                            Some((name, p, is_dir))
                        })
                        .collect();
                    entries.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));

                    for (name, full_p, is_dir) in entries {
                        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                        row.add_css_class("tb-card");
                        let lbl = gtk4::Label::new(Some(&format!(
                            "{} {name}",
                            if is_dir { "📁" } else { "📄" }
                        )));
                        lbl.set_xalign(0.0);
                        lbl.set_hexpand(true);
                        row.append(&lbl);
                        if is_dir {
                            let ob = gtk4::Button::with_label("Open");
                            ob.add_css_class("tb-btn-neutral");
                            let lp_c = Rc::clone(&lp_ref);
                            let ll_c = Rc::clone(&self_l);
                            ob.connect_clicked(move |_| {
                                (*lp_c.borrow_mut()).clone_from(&full_p);
                                if let Some(f) = ll_c.borrow().as_ref() {
                                    f();
                                }
                            });
                            row.append(&ob);
                        } else {
                            let up_b = gtk4::Button::with_label("Upload →");
                            up_b.add_css_class("tb-btn-primary");
                            let st_c = Rc::clone(&st_sf);
                            let cb_c = combo_sf.clone();
                            let rp_c = path_sf.clone();
                            let sl_c = lbl_sf.clone();
                            let rl_c = Rc::clone(&rem_l);
                            let fname = name.clone();
                            up_b.connect_clicked(move |_| {
                                let ssh_hosts: Vec<Host> = st_c
                                    .borrow()
                                    .doc
                                    .hosts
                                    .iter()
                                    .filter(|h| h.protocol == Protocol::Ssh)
                                    .cloned()
                                    .collect();
                                let idx = usize::try_from(cb_c.selected()).unwrap_or(0);
                                let Some(host) = ssh_hosts.get(idx).cloned() else {
                                    sl_c.set_text("Select an SSH host first.");
                                    return;
                                };
                                let pw = st_c.borrow().host_password(&host.id);
                                let pem = st_c.borrow().host_key_pem(&host.id);
                                let kh = st_c.borrow().vault_path.with_file_name("known_hosts.json");
                                let rbase = rp_c.text().trim().to_owned();
                                let rbase = if rbase.is_empty() { ".".to_owned() } else { rbase };
                                let rdst = if rbase.ends_with('/') {
                                    format!("{rbase}{fname}")
                                } else {
                                    format!("{rbase}/{fname}")
                                };
                                let lsrc = full_p.clone();
                                sl_c.set_text(&format!("Uploading {fname}…"));
                                let (tx, rx) = std::sync::mpsc::channel();
                                std::thread::spawn(move || {
                                    let res = tokio::runtime::Runtime::new().map_or_else(
                                        |e| Err(e.to_string()),
                                        |rt| {
                                            rt.block_on(runtime::sftp_upload_file_persisted(
                                                tb_ssh::SshConnectParams {
                                                    host: host.address,
                                                    port: host.port.unwrap_or(22),
                                                    username: host.username.unwrap_or_else(|| "root".to_owned()),
                                                    auth: runtime::build_ssh_auth(pw, pem),
                                                    accept_new_host_key: true,
                                                    timeout: std::time::Duration::from_secs(20),
                                                },
                                                &lsrc,
                                                &rdst,
                                                &kh,
                                            ))
                                            .map_err(|e| e.to_string())
                                        },
                                    );
                                    let _ = tx.send(res);
                                });
                                let sl2 = sl_c.clone();
                                let rl2 = Rc::clone(&rl_c);
                                let fn2 = fname.clone();
                                gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                                    match rx.try_recv() {
                                        Ok(Ok(bytes)) => {
                                            sl2.set_text(&format!("Uploaded {fn2} ({bytes} B)"));
                                            if let Some(f) = rl2.borrow().as_ref() {
                                                f();
                                            }
                                            gtk4::glib::ControlFlow::Break
                                        }
                                        Ok(Err(e)) => {
                                            sl2.set_text(&format!("Upload error: {e}"));
                                            gtk4::glib::ControlFlow::Break
                                        }
                                        Err(std::sync::mpsc::TryRecvError::Empty) => gtk4::glib::ControlFlow::Continue,
                                        Err(std::sync::mpsc::TryRecvError::Disconnected) => gtk4::glib::ControlFlow::Break,
                                    }
                                });
                            });
                            row.append(&up_b);
                        }
                        box_l.append(&row);
                    }
                })
            };
            *load_local_slot.borrow_mut() = Some(Rc::clone(&load_local_fn));
            load_local_fn();

            {
                let lp_c = Rc::clone(&sftp_local_path);
                let ll_c = Rc::clone(&load_local_fn);
                sftp_local_up_btn.connect_clicked(move |_| {
                    let next = lp_c.borrow().parent().map(PathBuf::from);
                    if let Some(p) = next {
                        *lp_c.borrow_mut() = p;
                        ll_c();
                    }
                });
            }

            let load_remote_fn: RefreshFn = {
                let st_sf = Rc::clone(&state);
                let combo_sf = sftp_host_combo.clone();
                let path_sf = sftp_path_entry.clone();
                let hdr_r = sftp_remote_hdr.clone();
                let lbl_sf = sftp_status_lbl.clone();
                let box_sf = sftp_entries_box.clone();
                let lp_ref = Rc::clone(&sftp_local_path);
                let self_r = Rc::clone(&load_remote_slot);
                let ll_r = Rc::clone(&load_local_fn);
                let ref_hosts = Rc::clone(&refresh_sftp_hosts);
                Rc::new(move || {
                    ref_hosts();
                    let ssh_hosts: Vec<Host> = st_sf
                        .borrow()
                        .doc
                        .hosts
                        .iter()
                        .filter(|h| h.protocol == Protocol::Ssh)
                        .cloned()
                        .collect();
                    let idx = usize::try_from(combo_sf.selected()).unwrap_or(0);
                    let Some(host) = ssh_hosts.get(idx).cloned() else {
                        lbl_sf.set_text("Add an SSH host first before connecting SFTP.");
                        return;
                    };
                    let pw = st_sf.borrow().host_password(&host.id);
                    let pem = st_sf.borrow().host_key_pem(&host.id);
                    let kh = st_sf.borrow().vault_path.with_file_name("known_hosts.json");
                    let remote_path = {
                        let t = path_sf.text().trim().to_owned();
                        if t.is_empty() { ".".to_owned() } else { t }
                    };
                    hdr_r.set_text(&format!("Remote · {remote_path}"));
                    lbl_sf.set_text(&format!("Listing {}…", host.label));
                    let host_cl = host.clone();
                    let pw_cl = pw.clone();
                    let pem_cl = pem.clone();
                    let kh_cl = kh.clone();
                    let rp_cl = remote_path.clone();
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let res = tokio::runtime::Runtime::new().map_or_else(
                            |e| Err(e.to_string()),
                            |rt| {
                                rt.block_on(runtime::sftp_list_persisted(
                                    tb_ssh::SshConnectParams {
                                        host: host_cl.address,
                                        port: host_cl.port.unwrap_or(22),
                                        username: host_cl.username.unwrap_or_else(|| "root".to_owned()),
                                        auth: runtime::build_ssh_auth(pw_cl, pem_cl),
                                        accept_new_host_key: true,
                                        timeout: std::time::Duration::from_secs(15),
                                    },
                                    &rp_cl,
                                    &kh_cl,
                                ))
                                .map_err(|e| e.to_string())
                            },
                        );
                        let _ = tx.send(res);
                    });
                    let lbl_r = lbl_sf.clone();
                    let box_r = box_sf.clone();
                    let path_r = path_sf.clone();
                    let self_r2 = Rc::clone(&self_r);
                    let ll_r2 = Rc::clone(&ll_r);
                    let lp_r2 = Rc::clone(&lp_ref);
                    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                        match rx.try_recv() {
                            Ok(Ok(entries)) => {
                                while let Some(c) = box_r.first_child() {
                                    box_r.remove(&c);
                                }
                                lbl_r.set_text(&format!("{} remote item(s)", entries.len()));
                                for e in entries {
                                    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                                    row.add_css_class("tb-card");
                                    let lbl = gtk4::Label::new(Some(&format!(
                                        "{} {}  ({} · {} B)",
                                        if e.is_dir { "📁" } else { "📄" },
                                        e.name,
                                        e.mode_symbolic,
                                        e.size_bytes
                                    )));
                                    lbl.set_xalign(0.0);
                                    lbl.set_hexpand(true);
                                    row.append(&lbl);
                                    if e.is_dir {
                                        let ob = gtk4::Button::with_label("Open");
                                        ob.add_css_class("tb-btn-neutral");
                                        let pr = path_r.clone();
                                        let sr = Rc::clone(&self_r2);
                                        let ep = e.path.clone();
                                        ob.connect_clicked(move |_| {
                                            pr.set_text(&ep);
                                            if let Some(f) = sr.borrow().as_ref() {
                                                f();
                                            }
                                        });
                                        row.append(&ob);
                                    } else {
                                        let dl_b = gtk4::Button::with_label("← Download");
                                        dl_b.add_css_class("tb-btn-primary");
                                        {
                                            let hc = host.clone();
                                            let pwc = pw.clone();
                                            let pmc = pem.clone();
                                            let khc = kh.clone();
                                            let rpath = e.path.clone();
                                            let ename = e.name.clone();
                                            let lp_c = Rc::clone(&lp_r2);
                                            let lr = lbl_r.clone();
                                            let llc = Rc::clone(&ll_r2);
                                            dl_b.connect_clicked(move |_| {
                                                let ldst = lp_c.borrow().join(&ename);
                                                lr.set_text(&format!("Downloading {ename}…"));
                                                let hc2 = hc.clone();
                                                let pwc2 = pwc.clone();
                                                let pmc2 = pmc.clone();
                                                let khc2 = khc.clone();
                                                let rp2 = rpath.clone();
                                                let (tx2, rx2) = std::sync::mpsc::channel();
                                                std::thread::spawn(move || {
                                                    let r = tokio::runtime::Runtime::new().map_or_else(
                                                        |er| Err(er.to_string()),
                                                        |rt| {
                                                            rt.block_on(runtime::sftp_download_file_persisted(
                                                                tb_ssh::SshConnectParams {
                                                                    host: hc2.address,
                                                                    port: hc2.port.unwrap_or(22),
                                                                    username: hc2.username.unwrap_or_else(|| "root".to_owned()),
                                                                    auth: runtime::build_ssh_auth(pwc2, pmc2),
                                                                    accept_new_host_key: true,
                                                                    timeout: std::time::Duration::from_secs(20),
                                                                },
                                                                &rp2,
                                                                &ldst,
                                                                &khc2,
                                                            ))
                                                            .map_err(|er| er.to_string())
                                                        },
                                                    );
                                                    let _ = tx2.send(r);
                                                });
                                                let lr2 = lr.clone();
                                                let llc2 = Rc::clone(&llc);
                                                let en2 = ename.clone();
                                                gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                                                    match rx2.try_recv() {
                                                        Ok(Ok(bytes)) => {
                                                            lr2.set_text(&format!("Downloaded {en2} ({bytes} B)"));
                                                            llc2();
                                                            gtk4::glib::ControlFlow::Break
                                                        }
                                                        Ok(Err(er)) => {
                                                            lr2.set_text(&format!("Download error: {er}"));
                                                            gtk4::glib::ControlFlow::Break
                                                        }
                                                        Err(std::sync::mpsc::TryRecvError::Empty) => gtk4::glib::ControlFlow::Continue,
                                                        Err(std::sync::mpsc::TryRecvError::Disconnected) => gtk4::glib::ControlFlow::Break,
                                                    }
                                                });
                                            });
                                        }
                                        let del_b = gtk4::Button::from_icon_name("user-trash-symbolic");
                                        del_b.add_css_class("tb-btn-neutral");
                                        {
                                            let hc = host.clone();
                                            let pwc = pw.clone();
                                            let pmc = pem.clone();
                                            let khc = kh.clone();
                                            let rpath = e.path.clone();
                                            let sr = Rc::clone(&self_r2);
                                            del_b.connect_clicked(move |_| {
                                                let hc2 = hc.clone();
                                                let pwc2 = pwc.clone();
                                                let pmc2 = pmc.clone();
                                                let khc2 = khc.clone();
                                                let rp2 = rpath.clone();
                                                let (tx2, rx2) = std::sync::mpsc::channel();
                                                std::thread::spawn(move || {
                                                    let _ = tokio::runtime::Runtime::new().map(|rt| {
                                                        rt.block_on(runtime::sftp_remove_persisted(
                                                            tb_ssh::SshConnectParams {
                                                                host: hc2.address,
                                                                port: hc2.port.unwrap_or(22),
                                                                username: hc2.username.unwrap_or_else(|| "root".to_owned()),
                                                                auth: runtime::build_ssh_auth(pwc2, pmc2),
                                                                accept_new_host_key: true,
                                                                timeout: std::time::Duration::from_secs(15),
                                                            },
                                                            &rp2,
                                                            &khc2,
                                                        ))
                                                    });
                                                    let _ = tx2.send(());
                                                });
                                                let sr2 = Rc::clone(&sr);
                                                gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                                                    if rx2.try_recv().is_ok() {
                                                        if let Some(f) = sr2.borrow().as_ref() {
                                                            f();
                                                        }
                                                        gtk4::glib::ControlFlow::Break
                                                    } else {
                                                        gtk4::glib::ControlFlow::Continue
                                                    }
                                                });
                                            });
                                        }
                                        row.append(&dl_b);
                                        row.append(&del_b);
                                    }
                                    box_r.append(&row);
                                }
                                gtk4::glib::ControlFlow::Break
                            }
                            Ok(Err(err)) => {
                                lbl_r.set_text(&format!("SFTP error: {err}"));
                                gtk4::glib::ControlFlow::Break
                            }
                            Err(std::sync::mpsc::TryRecvError::Empty) => {
                                gtk4::glib::ControlFlow::Continue
                            }
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                gtk4::glib::ControlFlow::Break
                            }
                        }
                    });
                })
            };
            *load_remote_slot.borrow_mut() = Some(Rc::clone(&load_remote_fn));

            {
                let lr = Rc::clone(&load_remote_fn);
                sftp_connect_btn.connect_clicked(move |_| lr());
            }
            {
                let lr = Rc::clone(&load_remote_fn);
                sftp_path_entry.connect_activate(move |_| lr());
            }
            {
                let pe = sftp_path_entry.clone();
                let lr = Rc::clone(&load_remote_fn);
                sftp_remote_up_btn.connect_clicked(move |_| {
                    let cur = pe.text().trim().trim_end_matches('/').to_owned();
                    let next = cur
                        .rfind('/')
                        .map_or_else(|| "/".to_owned(), |i| if i == 0 { "/".to_owned() } else { cur[..i].to_owned() });
                    pe.set_text(&next);
                    lr();
                });
            }
            {
                let st_sf = Rc::clone(&state);
                let combo_sf = sftp_host_combo.clone();
                let path_sf = sftp_path_entry.clone();
                let mk_sf = sftp_mkdir_entry.clone();
                let lr = Rc::clone(&load_remote_fn);
                sftp_mkdir_btn.connect_clicked(move |_| {
                    let name = mk_sf.text().trim().to_owned();
                    if name.is_empty() {
                        return;
                    }
                    let ssh_hosts: Vec<Host> = st_sf
                        .borrow()
                        .doc
                        .hosts
                        .iter()
                        .filter(|h| h.protocol == Protocol::Ssh)
                        .cloned()
                        .collect();
                    let idx = usize::try_from(combo_sf.selected()).unwrap_or(0);
                    let Some(host) = ssh_hosts.get(idx).cloned() else {
                        return;
                    };
                    let pw = st_sf.borrow().host_password(&host.id);
                    let pem = st_sf.borrow().host_key_pem(&host.id);
                    let kh = st_sf.borrow().vault_path.with_file_name("known_hosts.json");
                    let rbase = path_sf.text().trim().to_owned();
                    let rbase = if rbase.is_empty() { ".".to_owned() } else { rbase };
                    let rdir = if rbase.ends_with('/') {
                        format!("{rbase}{name}")
                    } else {
                        format!("{rbase}/{name}")
                    };
                    mk_sf.set_text("");
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let _ = tokio::runtime::Runtime::new().map(|rt| {
                            rt.block_on(runtime::sftp_mkdir_persisted(
                                tb_ssh::SshConnectParams {
                                    host: host.address,
                                    port: host.port.unwrap_or(22),
                                    username: host.username.unwrap_or_else(|| "root".to_owned()),
                                    auth: runtime::build_ssh_auth(pw, pem),
                                    accept_new_host_key: true,
                                    timeout: std::time::Duration::from_secs(15),
                                },
                                &rdir,
                                &kh,
                            ))
                        });
                        let _ = tx.send(());
                    });
                    let lr2 = Rc::clone(&lr);
                    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                        if rx.try_recv().is_ok() {
                            lr2();
                            gtk4::glib::ControlFlow::Break
                        } else {
                            gtk4::glib::ControlFlow::Continue
                        }
                    });
                });
            }
        }

        // Shared flag allowing OTA Install & Relaunch (and confirmed quit) to bypass the close prompt cleanly.
        let allow_close = Rc::new(Cell::new(false));

        // Wire real Ed25519-verified OTA self-updater (1:1 parity with macOS TermBaseUpdateSheet & Windows)
        #[derive(Clone)]
        enum LinuxOtaState {
            Idle,
            Checking,
            UpToDate,
            Disabled(String),
            Available {
                resp: tb_cloud_api::OtaUpdateCheckResponse,
                verified: bool,
            },
            Downloading {
                received: u64,
                total: u64,
            },
            Verifying {
                stage: String,
            },
            ReadyToInstall {
                staged: updater::StagedLinuxUpdate,
            },
            Failed(String),
        }

        enum OtaDownloadEvent {
            Progress(u64, u64),
            Stage(String),
            Ready(updater::StagedLinuxUpdate),
            Failed(String),
        }

        #[derive(Clone)]
        struct OtaModalWidgets {
            dialog: adw::Dialog,
            status_host: gtk4::Box,
            footer_host: gtk4::Box,
            progress_bar: Rc<RefCell<Option<gtk4::ProgressBar>>>,
            pct_label: Rc<RefCell<Option<gtk4::Label>>>,
            bytes_label: Rc<RefCell<Option<gtk4::Label>>>,
        }

        let ota_state: Rc<RefCell<LinuxOtaState>> = Rc::new(RefCell::new(LinuxOtaState::Idle));
        let ota_check_in_flight = Rc::new(Cell::new(false));
        let ota_modal_slot: Rc<RefCell<Option<OtaModalWidgets>>> = Rc::new(RefCell::new(None));

        let refresh_ota_indicator: RefreshFn = {
            let st_o = Rc::clone(&ota_state);
            let lbl = ota_status.clone();
            let spin = ota_spinner.clone();
            let btn = ota_btn.clone();
            Rc::new(move || {
                lbl.remove_css_class("tb-accent");
                lbl.remove_css_class("tb-danger-btn");
                lbl.add_css_class("tb-muted");
                match &*st_o.borrow() {
                    LinuxOtaState::Idle => {
                        spin.stop();
                        spin.set_visible(false);
                        btn.set_sensitive(true);
                        lbl.set_text(&format!(
                            "v{CORE_VERSION} · b{}",
                            LinuxWorkbenchState::BUILD_NUMBER
                        ));
                    }
                    LinuxOtaState::Checking => {
                        spin.set_visible(true);
                        spin.start();
                        btn.set_sensitive(false);
                        lbl.set_text("Checking for updates…");
                    }
                    LinuxOtaState::UpToDate => {
                        spin.stop();
                        spin.set_visible(false);
                        btn.set_sensitive(true);
                        lbl.remove_css_class("tb-muted");
                        lbl.add_css_class("tb-accent");
                        lbl.set_text(&format!(
                            "✓ v{CORE_VERSION} · b{}",
                            LinuxWorkbenchState::BUILD_NUMBER
                        ));
                    }
                    LinuxOtaState::Disabled(_) => {
                        spin.stop();
                        spin.set_visible(false);
                        btn.set_sensitive(true);
                        lbl.set_text(&format!("v{CORE_VERSION} · Managed"));
                    }
                    LinuxOtaState::Available { resp, .. } => {
                        spin.stop();
                        spin.set_visible(false);
                        btn.set_sensitive(true);
                        lbl.remove_css_class("tb-muted");
                        lbl.add_css_class("tb-accent");
                        lbl.set_text(&format!(
                            "Update v{} (b{})",
                            resp.latest_version, resp.build_number
                        ));
                    }
                    LinuxOtaState::Downloading { received, total } => {
                        spin.set_visible(true);
                        spin.start();
                        btn.set_sensitive(true);
                        lbl.remove_css_class("tb-muted");
                        lbl.add_css_class("tb-accent");
                        let pct = received.saturating_mul(100).checked_div(*total).unwrap_or(0);
                        lbl.set_text(&format!("Downloading {}%", pct.min(100)));
                    }
                    LinuxOtaState::Verifying { .. } => {
                        spin.set_visible(true);
                        spin.start();
                        btn.set_sensitive(true);
                        lbl.remove_css_class("tb-muted");
                        lbl.add_css_class("tb-accent");
                        lbl.set_text("Verifying update…");
                    }
                    LinuxOtaState::ReadyToInstall { staged } => {
                        spin.stop();
                        spin.set_visible(false);
                        btn.set_sensitive(true);
                        lbl.remove_css_class("tb-muted");
                        lbl.add_css_class("tb-accent");
                        lbl.set_text(&format!(
                            "Install v{} (b{}) ↻",
                            staged.version, staged.build_number
                        ));
                    }
                    LinuxOtaState::Failed(_) => {
                        spin.stop();
                        spin.set_visible(false);
                        btn.set_sensitive(true);
                        lbl.remove_css_class("tb-muted");
                        lbl.add_css_class("tb-danger-btn");
                        lbl.set_text("Update check failed");
                    }
                }
            })
        };

        type OtaCheckFn = Rc<dyn Fn(bool)>;
        let ota_refresh_modal_slot: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
        let trigger_ota_check_slot: Rc<RefCell<Option<OtaCheckFn>>> =
            Rc::new(RefCell::new(None));
        let trigger_ota_download_slot: Rc<RefCell<Option<RefreshFn>>> =
            Rc::new(RefCell::new(None));

        let trigger_ota_install: RefreshFn = {
            let ota_st = Rc::clone(&ota_state);
            let ind = Rc::clone(&refresh_ota_indicator);
            let m_slot = Rc::clone(&ota_modal_slot);
            let m_ref_slot = Rc::clone(&ota_refresh_modal_slot);
            let ac = Rc::clone(&allow_close);
            let tabs_i = Rc::clone(&open_tabs);
            let tun_i = Rc::clone(&active_tunnels);
            let hooks_i = Rc::clone(&hook_ledger);
            let rdp_i = Rc::clone(&active_rdp);
            let app_i = app.clone();
            Rc::new(move || {
                let staged_opt = match &*ota_st.borrow() {
                    LinuxOtaState::ReadyToInstall { staged } => Some(staged.clone()),
                    _ => None,
                };
                let Some(staged) = staged_opt else { return };

                for (_, h) in tun_i.borrow_mut().drain() {
                    h.stop();
                }
                for tab in tabs_i.borrow_mut().drain(..) {
                    tab.primary_pane.shutdown();
                    if let Some(sp) = tab.split_pane.borrow().as_ref() {
                        sp.shutdown();
                    }
                }
                *rdp_i.borrow_mut() = None;
                hooks_i.borrow_mut().teardown_all();

                match updater::launch_self_install_and_relaunch(&staged) {
                    Ok(()) => {
                        let dlg_opt = m_slot.borrow().as_ref().map(|w| w.dialog.clone());
                        if let Some(d) = dlg_opt {
                            d.close();
                        }
                        ac.set(true);
                        app_i.quit();
                    }
                    Err(e) => {
                        *ota_st.borrow_mut() = LinuxOtaState::Failed(e.to_string());
                        ind();
                        if let Some(rf) = m_ref_slot.borrow().as_ref() {
                            rf();
                        }
                    }
                }
            })
        };

        let trigger_ota_download: RefreshFn = {
            let ota_st = Rc::clone(&ota_state);
            let ind = Rc::clone(&refresh_ota_indicator);
            let m_slot = Rc::clone(&ota_modal_slot);
            let m_ref_slot = Rc::clone(&ota_refresh_modal_slot);
            Rc::new(move || {
                let resp_opt = match &*ota_st.borrow() {
                    LinuxOtaState::Available { resp, .. } => Some(resp.clone()),
                    _ => None,
                };
                let Some(resp) = resp_opt else { return };
                let total_init = resp.artifact.as_ref().map_or(0, |a| a.size_bytes);
                *ota_st.borrow_mut() = LinuxOtaState::Downloading {
                    received: 0,
                    total: total_init,
                };
                ind();
                if let Some(rf) = m_ref_slot.borrow().as_ref() {
                    rf();
                }

                let (tx, rx) = std::sync::mpsc::channel::<OtaDownloadEvent>();
                std::thread::spawn(move || {
                    let install_kind = updater::LinuxInstallKind::detect();
                    let rt_res = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(|e| format!("Runtime init failed: {e}"));
                    match rt_res {
                        Ok(rt) => {
                            let tx_p = tx.clone();
                            let tx_s = tx.clone();
                            let outcome = rt.block_on(updater::download_and_stage_update(
                                &resp,
                                install_kind,
                                move |recv, total| {
                                    let _ = tx_p.send(OtaDownloadEvent::Progress(recv, total));
                                },
                                move |stage| {
                                    let _ = tx_s.send(OtaDownloadEvent::Stage(stage.to_owned()));
                                },
                            ));
                            match outcome {
                                Ok(staged) => {
                                    let _ = tx.send(OtaDownloadEvent::Ready(staged));
                                }
                                Err(e) => {
                                    let _ = tx.send(OtaDownloadEvent::Failed(e.to_string()));
                                }
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(OtaDownloadEvent::Failed(e));
                        }
                    }
                });

                let ota_st_p = Rc::clone(&ota_st);
                let ind_p = Rc::clone(&ind);
                let m_slot_p = Rc::clone(&m_slot);
                let m_ref_p = Rc::clone(&m_ref_slot);
                gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
                    let mut finished = false;
                    let mut latest_progress: Option<(u64, u64)> = None;
                    let mut needs_full_refresh = false;
                    loop {
                        match rx.try_recv() {
                            Ok(OtaDownloadEvent::Progress(r, t)) => {
                                latest_progress = Some((r, t));
                            }
                            Ok(OtaDownloadEvent::Stage(stage)) => {
                                *ota_st_p.borrow_mut() = LinuxOtaState::Verifying { stage };
                                needs_full_refresh = true;
                            }
                            Ok(OtaDownloadEvent::Ready(staged)) => {
                                *ota_st_p.borrow_mut() = LinuxOtaState::ReadyToInstall { staged };
                                needs_full_refresh = true;
                                finished = true;
                                break;
                            }
                            Ok(OtaDownloadEvent::Failed(msg)) => {
                                *ota_st_p.borrow_mut() = LinuxOtaState::Failed(msg);
                                needs_full_refresh = true;
                                finished = true;
                                break;
                            }
                            Err(std::sync::mpsc::TryRecvError::Empty) => break,
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                finished = true;
                                break;
                            }
                        }
                    }

                    if let Some((r, t)) = latest_progress
                        && !needs_full_refresh
                    {
                        if let LinuxOtaState::Downloading { received, total } =
                            &mut *ota_st_p.borrow_mut()
                        {
                            *received = r;
                            *total = t;
                        }
                        ind_p();
                        if let Some(w) = m_slot_p.borrow().as_ref() {
                            #[allow(clippy::cast_precision_loss)]
                            let frac = if t > 0 {
                                (r as f64 / t as f64).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            if let Some(bar) = w.progress_bar.borrow().as_ref() {
                                bar.set_fraction(frac);
                            }
                            if let Some(pct_l) = w.pct_label.borrow().as_ref() {
                                let pct = r.saturating_mul(100).checked_div(t).unwrap_or(0);
                                pct_l.set_text(&format!("{}%", pct.min(100)));
                            }
                            if let Some(b_l) = w.bytes_label.borrow().as_ref() {
                                let txt = if t > 0 {
                                    format!(
                                        "{} of {}",
                                        updater::format_bytes(r),
                                        updater::format_bytes(t)
                                    )
                                } else {
                                    updater::format_bytes(r)
                                };
                                b_l.set_text(&txt);
                            }
                        }
                    }

                    if needs_full_refresh {
                        ind_p();
                        if let Some(rf) = m_ref_p.borrow().as_ref() {
                            rf();
                        }
                    }

                    if finished {
                        gtk4::glib::ControlFlow::Break
                    } else {
                        gtk4::glib::ControlFlow::Continue
                    }
                });
            })
        };
        *trigger_ota_download_slot.borrow_mut() = Some(Rc::clone(&trigger_ota_download));

        let refresh_ota_modal: RefreshFn = {
            let ota_st = Rc::clone(&ota_state);
            let m_slot = Rc::clone(&ota_modal_slot);
            let st_app = Rc::clone(&state);
            let win_m = window.clone();
            let check_slot = Rc::clone(&trigger_ota_check_slot);
            let dl_slot = Rc::clone(&trigger_ota_download_slot);
            let inst_fn = Rc::clone(&trigger_ota_install);
            Rc::new(move || {
                let Some(widgets) = m_slot.borrow().clone() else {
                    return;
                };
                while let Some(c) = widgets.status_host.first_child() {
                    widgets.status_host.remove(&c);
                }
                while let Some(c) = widgets.footer_host.first_child() {
                    widgets.footer_host.remove(&c);
                }
                *widgets.progress_bar.borrow_mut() = None;
                *widgets.pct_label.borrow_mut() = None;
                *widgets.bytes_label.borrow_mut() = None;

                let origin = st_app.borrow().server_origin.clone();
                let current = ota_st.borrow().clone();

                let card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
                match current {
                    LinuxOtaState::Idle | LinuxOtaState::Checking => {
                        card.add_css_class("tb-card");
                        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
                        let sp = gtk4::Spinner::new();
                        sp.start();
                        let col = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
                        let t = gtk4::Label::new(Some("Checking for updates…"));
                        t.set_xalign(0.0);
                        t.add_css_class("heading");
                        let s = gtk4::Label::new(Some(&format!(
                            "Verifying signed release manifest against {origin}."
                        )));
                        s.set_xalign(0.0);
                        s.set_wrap(true);
                        s.add_css_class("tb-muted");
                        col.append(&t);
                        col.append(&s);
                        row.append(&sp);
                        row.append(&col);
                        card.append(&row);

                        let hide_b = gtk4::Button::with_label("Hide");
                        hide_b.add_css_class("tb-btn-neutral");
                        let d = widgets.dialog.clone();
                        hide_b.connect_clicked(move |_| {
                            d.close();
                        });
                        widgets.footer_host.append(&hide_b);
                    }
                    LinuxOtaState::UpToDate => {
                        card.add_css_class("tb-card");
                        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
                        let ic = gtk4::Image::from_icon_name("emblem-ok-symbolic");
                        ic.add_css_class("tb-accent");
                        ic.set_pixel_size(24);
                        let col = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
                        let t = gtk4::Label::new(Some("TermBase is up to date"));
                        t.set_xalign(0.0);
                        t.add_css_class("heading");
                        let s = gtk4::Label::new(Some(&format!(
                            "You are running the latest verified release (v{CORE_VERSION}, build {}).",
                            LinuxWorkbenchState::BUILD_NUMBER
                        )));
                        s.set_xalign(0.0);
                        s.set_wrap(true);
                        s.add_css_class("tb-muted");
                        col.append(&t);
                        col.append(&s);
                        row.append(&ic);
                        row.append(&col);
                        card.append(&row);

                        let chk_b = gtk4::Button::with_label("Check Now");
                        chk_b.add_css_class("tb-btn-primary");
                        let cs = Rc::clone(&check_slot);
                        chk_b.connect_clicked(move |_| {
                            if let Some(f) = cs.borrow().as_ref() {
                                f(true);
                            }
                        });
                        widgets.footer_host.append(&chk_b);
                    }
                    LinuxOtaState::Disabled(msg) => {
                        card.add_css_class("tb-card");
                        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
                        let ic = gtk4::Image::from_icon_name("security-high-symbolic");
                        ic.set_pixel_size(22);
                        let col = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
                        let t = gtk4::Label::new(Some("Managed by Administrator"));
                        t.set_xalign(0.0);
                        t.add_css_class("heading");
                        let s = gtk4::Label::new(Some(&msg));
                        s.set_xalign(0.0);
                        s.set_wrap(true);
                        s.add_css_class("tb-muted");
                        col.append(&t);
                        col.append(&s);
                        row.append(&ic);
                        row.append(&col);
                        card.append(&row);

                        let chk_b = gtk4::Button::with_label("Check Now");
                        chk_b.add_css_class("tb-btn-primary");
                        let cs = Rc::clone(&check_slot);
                        chk_b.connect_clicked(move |_| {
                            if let Some(f) = cs.borrow().as_ref() {
                                f(true);
                            }
                        });
                        widgets.footer_host.append(&chk_b);
                    }
                    LinuxOtaState::Available { resp, verified } => {
                        card.add_css_class("tb-ota-card-ready");
                        let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                        let v_lbl = gtk4::Label::new(Some(&format!(
                            "TermBase v{}",
                            resp.latest_version
                        )));
                        v_lbl.add_css_class("heading");
                        let b_pill = gtk4::Label::new(Some(&format!("build {}", resp.build_number)));
                        b_pill.add_css_class("tb-ota-pill");
                        let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
                        spacer.set_hexpand(true);
                        top.append(&v_lbl);
                        top.append(&b_pill);
                        top.append(&spacer);
                        if verified {
                            let sig = gtk4::Label::new(Some("✓ Signature Verified"));
                            sig.add_css_class("tb-ota-sig");
                            top.append(&sig);
                        }
                        card.append(&top);

                        if !resp.release_notes.trim().is_empty() {
                            let notes_lbl = gtk4::Label::new(Some(resp.release_notes.trim()));
                            notes_lbl.set_xalign(0.0);
                            notes_lbl.set_yalign(0.0);
                            notes_lbl.set_wrap(true);
                            notes_lbl.set_margin_top(6);
                            notes_lbl.set_margin_bottom(6);
                            notes_lbl.set_margin_start(8);
                            notes_lbl.set_margin_end(8);
                            let sc = gtk4::ScrolledWindow::builder()
                                .max_content_height(120)
                                .propagate_natural_height(true)
                                .child(&notes_lbl)
                                .build();
                            sc.add_css_class("tb-card");
                            card.append(&sc);
                        }

                        if let Some(art) = resp.artifact.as_ref() {
                            let art_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                            let fn_lbl = gtk4::Label::new(Some(&art.filename));
                            fn_lbl.set_xalign(0.0);
                            fn_lbl.set_hexpand(true);
                            fn_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
                            fn_lbl.add_css_class("tb-muted");
                            let sz_lbl =
                                gtk4::Label::new(Some(&updater::format_bytes(art.size_bytes)));
                            sz_lbl.add_css_class("tb-muted");
                            art_row.append(&fn_lbl);
                            art_row.append(&sz_lbl);
                            card.append(&art_row);

                            let browser_b = gtk4::Button::with_label("Download in Browser");
                            browser_b.add_css_class("tb-btn-neutral");
                            let url_c = art.download_url.clone();
                            let w_b = win_m.clone();
                            browser_b.connect_clicked(move |_| {
                                let launcher = gtk4::UriLauncher::new(&url_c);
                                launcher.launch(
                                    Some(&w_b),
                                    gtk4::gio::Cancellable::NONE,
                                    |_| {},
                                );
                            });
                            widgets.footer_host.append(&browser_b);
                        }

                        let dl_b = gtk4::Button::with_label("Download & Verify");
                        dl_b.add_css_class("tb-btn-primary");
                        let ds = Rc::clone(&dl_slot);
                        dl_b.connect_clicked(move |_| {
                            if let Some(f) = ds.borrow().as_ref() {
                                f();
                            }
                        });
                        widgets.footer_host.append(&dl_b);
                    }
                    LinuxOtaState::Downloading { received, total } => {
                        card.add_css_class("tb-card");
                        let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                        let t = gtk4::Label::new(Some("Downloading update…"));
                        t.set_xalign(0.0);
                        t.set_hexpand(true);
                        t.add_css_class("heading");
                        let pct = received.saturating_mul(100).checked_div(total).unwrap_or(0);
                        let pct_lbl = gtk4::Label::new(Some(&format!("{}%", pct.min(100))));
                        pct_lbl.add_css_class("tb-accent");
                        top.append(&t);
                        top.append(&pct_lbl);
                        card.append(&top);

                        let bar = gtk4::ProgressBar::new();
                        bar.add_css_class("tb-ota-progress");
                        #[allow(clippy::cast_precision_loss)]
                        let frac = if total > 0 {
                            (received as f64 / total as f64).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        bar.set_fraction(frac);
                        card.append(&bar);

                        let bytes_txt = if total > 0 {
                            format!(
                                "{} of {}",
                                updater::format_bytes(received),
                                updater::format_bytes(total)
                            )
                        } else {
                            updater::format_bytes(received)
                        };
                        let bytes_lbl = gtk4::Label::new(Some(&bytes_txt));
                        bytes_lbl.set_xalign(0.0);
                        bytes_lbl.add_css_class("tb-muted");
                        card.append(&bytes_lbl);

                        *widgets.progress_bar.borrow_mut() = Some(bar);
                        *widgets.pct_label.borrow_mut() = Some(pct_lbl);
                        *widgets.bytes_label.borrow_mut() = Some(bytes_lbl);

                        let hide_b = gtk4::Button::with_label("Hide");
                        hide_b.add_css_class("tb-btn-neutral");
                        let d = widgets.dialog.clone();
                        hide_b.connect_clicked(move |_| {
                            d.close();
                        });
                        widgets.footer_host.append(&hide_b);
                    }
                    LinuxOtaState::Verifying { stage } => {
                        card.add_css_class("tb-card");
                        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
                        let sp = gtk4::Spinner::new();
                        sp.start();
                        let col = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
                        let t = gtk4::Label::new(Some("Verifying integrity & signature"));
                        t.set_xalign(0.0);
                        t.add_css_class("heading");
                        let s = gtk4::Label::new(Some(&stage));
                        s.set_xalign(0.0);
                        s.add_css_class("tb-muted");
                        col.append(&t);
                        col.append(&s);
                        row.append(&sp);
                        row.append(&col);
                        card.append(&row);

                        let hide_b = gtk4::Button::with_label("Hide");
                        hide_b.add_css_class("tb-btn-neutral");
                        let d = widgets.dialog.clone();
                        hide_b.connect_clicked(move |_| {
                            d.close();
                        });
                        widgets.footer_host.append(&hide_b);
                    }
                    LinuxOtaState::ReadyToInstall { staged } => {
                        card.add_css_class("tb-ota-card-ready");
                        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
                        let ic = gtk4::Image::from_icon_name("software-update-available-symbolic");
                        ic.add_css_class("tb-accent");
                        ic.set_pixel_size(24);
                        let col = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
                        let t = gtk4::Label::new(Some(&format!(
                            "Ready to install v{} (build {})",
                            staged.version, staged.build_number
                        )));
                        t.set_xalign(0.0);
                        t.add_css_class("heading");
                        let s = gtk4::Label::new(Some(staged.install_kind.ready_description()));
                        s.set_xalign(0.0);
                        s.set_wrap(true);
                        s.add_css_class("tb-muted");
                        col.append(&t);
                        col.append(&s);
                        row.append(&ic);
                        row.append(&col);
                        card.append(&row);

                        let later_b = gtk4::Button::with_label("Later");
                        later_b.add_css_class("tb-btn-neutral");
                        let d = widgets.dialog.clone();
                        later_b.connect_clicked(move |_| {
                            d.close();
                        });
                        let install_b = gtk4::Button::with_label("Install & Relaunch");
                        install_b.add_css_class("tb-btn-primary");
                        let i_fn = Rc::clone(&inst_fn);
                        install_b.connect_clicked(move |_| i_fn());
                        widgets.footer_host.append(&later_b);
                        widgets.footer_host.append(&install_b);
                    }
                    LinuxOtaState::Failed(msg) => {
                        card.add_css_class("tb-ota-card-err");
                        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                        let ic = gtk4::Image::from_icon_name("dialog-warning-symbolic");
                        ic.add_css_class("tb-danger-btn");
                        ic.set_pixel_size(22);
                        let col = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
                        let t = gtk4::Label::new(Some("Update Failed"));
                        t.set_xalign(0.0);
                        t.add_css_class("heading");
                        let s = gtk4::Label::new(Some(&msg));
                        s.set_xalign(0.0);
                        s.set_wrap(true);
                        s.add_css_class("tb-muted");
                        col.append(&t);
                        col.append(&s);
                        row.append(&ic);
                        row.append(&col);
                        card.append(&row);

                        let chk_b = gtk4::Button::with_label("Check Now");
                        chk_b.add_css_class("tb-btn-primary");
                        let cs = Rc::clone(&check_slot);
                        chk_b.connect_clicked(move |_| {
                            if let Some(f) = cs.borrow().as_ref() {
                                f(true);
                            }
                        });
                        widgets.footer_host.append(&chk_b);
                    }
                }
                widgets.status_host.append(&card);
            })
        };
        *ota_refresh_modal_slot.borrow_mut() = Some(Rc::clone(&refresh_ota_modal));

        let open_ota_modal: RefreshFn = {
            let st_app = Rc::clone(&state);
            let m_slot = Rc::clone(&ota_modal_slot);
            let m_ref = Rc::clone(&refresh_ota_modal);
            let win_m = window.clone();
            Rc::new(move || {
                if m_slot.borrow().is_some() {
                    m_ref();
                    return;
                }
                let dialog = adw::Dialog::builder().content_width(500).build();
                let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);

                // Header (38px TermBase App Mark + Software Updates + Installed v/b + top-right ×)
                let hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
                hdr.set_margin_top(18);
                hdr.set_margin_bottom(14);
                hdr.set_margin_start(20);
                hdr.set_margin_end(20);
                hdr.append(&build_termbase_app_mark(38));

                let titles = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
                titles.set_hexpand(true);
                let title_l = gtk4::Label::new(Some("Software Updates"));
                title_l.set_xalign(0.0);
                title_l.add_css_class("title-3");
                let sub_l = gtk4::Label::new(Some(&format!(
                    "Installed v{CORE_VERSION} (build {}) · {}",
                    LinuxWorkbenchState::BUILD_NUMBER,
                    updater::current_arch()
                )));
                sub_l.set_xalign(0.0);
                sub_l.add_css_class("tb-muted");
                titles.append(&title_l);
                titles.append(&sub_l);
                hdr.append(&titles);

                let close_btn = gtk4::Button::from_icon_name("window-close-symbolic");
                close_btn.add_css_class("circular");
                close_btn.add_css_class("flat");
                close_btn.set_tooltip_text(Some("Close (Esc)"));
                {
                    let d = dialog.clone();
                    close_btn.connect_clicked(move |_| {
                        d.close();
                    });
                }
                hdr.append(&close_btn);
                root.append(&hdr);
                root.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));

                // Body
                let body = gtk4::Box::new(gtk4::Orientation::Vertical, 14);
                body.set_margin_top(18);
                body.set_margin_bottom(18);
                body.set_margin_start(20);
                body.set_margin_end(20);
                let status_host = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
                body.append(&status_host);

                let auto_chk =
                    gtk4::CheckButton::with_label("Check for updates automatically on launch");
                auto_chk.set_active(st_app.borrow().auto_check_updates);
                {
                    let st_c = Rc::clone(&st_app);
                    auto_chk.connect_toggled(move |cb| {
                        st_c.borrow_mut().set_auto_check_updates(cb.is_active());
                    });
                }
                body.append(&auto_chk);
                root.append(&body);
                root.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));

                // Footer bar
                let footer = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                footer.set_margin_top(12);
                footer.set_margin_bottom(12);
                footer.set_margin_start(20);
                footer.set_margin_end(20);
                let origin_display = st_app
                    .borrow()
                    .server_origin
                    .trim_start_matches("https://")
                    .trim_end_matches('/')
                    .to_owned();
                let origin_l = gtk4::Label::new(Some(&origin_display));
                origin_l.set_xalign(0.0);
                origin_l.set_hexpand(true);
                origin_l.add_css_class("tb-muted");
                let footer_host = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                footer.append(&origin_l);
                footer.append(&footer_host);
                root.append(&footer);

                dialog.set_child(Some(&root));
                {
                    let ms = Rc::clone(&m_slot);
                    dialog.connect_closed(move |_| {
                        *ms.borrow_mut() = None;
                    });
                }

                *m_slot.borrow_mut() = Some(OtaModalWidgets {
                    dialog: dialog.clone(),
                    status_host,
                    footer_host,
                    progress_bar: Rc::new(RefCell::new(None)),
                    pct_label: Rc::new(RefCell::new(None)),
                    bytes_label: Rc::new(RefCell::new(None)),
                });
                m_ref();
                dialog.present(Some(&win_m));
            })
        };

        let trigger_ota_check: Rc<dyn Fn(bool)> = {
            let state_u = Rc::clone(&state);
            let ota_st = Rc::clone(&ota_state);
            let in_flight = Rc::clone(&ota_check_in_flight);
            let ind = Rc::clone(&refresh_ota_indicator);
            let m_open = Rc::clone(&open_ota_modal);
            let m_ref = Rc::clone(&refresh_ota_modal);
            let m_slot = Rc::clone(&ota_modal_slot);
            Rc::new(move |interactive: bool| {
                let busy_state = matches!(
                    &*ota_st.borrow(),
                    LinuxOtaState::Downloading { .. }
                        | LinuxOtaState::Verifying { .. }
                        | LinuxOtaState::ReadyToInstall { .. }
                );
                if busy_state {
                    if interactive {
                        m_open();
                    }
                    return;
                }
                if in_flight.get() {
                    if interactive {
                        m_open();
                    }
                    return;
                }
                in_flight.set(true);
                if interactive {
                    m_open();
                }
                if interactive || m_slot.borrow().is_some() {
                    *ota_st.borrow_mut() = LinuxOtaState::Checking;
                    ind();
                    m_ref();
                }

                let origin = state_u.borrow().server_origin.clone();
                let (tx, rx) = std::sync::mpsc::channel::<
                    Result<(tb_cloud_api::OtaUpdateCheckResponse, bool), String>,
                >();
                std::thread::spawn(move || {
                    let kind = updater::LinuxInstallKind::detect();
                    let outcome = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(|e| format!("Runtime init failed: {e}"))
                        .and_then(|rt| {
                            rt.block_on(async move {
                                let client = tb_cloud_api::CloudApiClient::new(&origin)
                                    .map_err(|e| e.to_string())?;
                                client
                                    .check_and_verify_updates_with_format(
                                        "linux",
                                        updater::current_arch(),
                                        CORE_VERSION,
                                        Some(LinuxWorkbenchState::BUILD_NUMBER),
                                        Some(kind.preferred_format()),
                                    )
                                    .await
                                    .map_err(|e| e.to_string())
                            })
                        });
                    let _ = tx.send(outcome);
                });

                let ota_st_r = Rc::clone(&ota_st);
                let in_flight_r = Rc::clone(&in_flight);
                let ind_r = Rc::clone(&ind);
                let m_ref_r = Rc::clone(&m_ref);
                let m_slot_r = Rc::clone(&m_slot);
                gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                    match rx.try_recv() {
                        Ok(Ok((resp, verified))) => {
                            in_flight_r.set(false);
                            if resp.updates_disabled == Some(true) {
                                let msg = resp.message.unwrap_or_else(|| {
                                    "Updates are managed by your administrator on this server."
                                        .to_owned()
                                });
                                *ota_st_r.borrow_mut() = LinuxOtaState::Disabled(msg);
                            } else if resp.update_available && resp.artifact.is_some() {
                                *ota_st_r.borrow_mut() = LinuxOtaState::Available { resp, verified };
                            } else {
                                *ota_st_r.borrow_mut() = LinuxOtaState::UpToDate;
                            }
                            ind_r();
                            m_ref_r();
                            gtk4::glib::ControlFlow::Break
                        }
                        Ok(Err(err_msg)) => {
                            in_flight_r.set(false);
                            if interactive || m_slot_r.borrow().is_some() {
                                *ota_st_r.borrow_mut() = LinuxOtaState::Failed(err_msg);
                                ind_r();
                                m_ref_r();
                            }
                            gtk4::glib::ControlFlow::Break
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            gtk4::glib::ControlFlow::Continue
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            in_flight_r.set(false);
                            gtk4::glib::ControlFlow::Break
                        }
                    }
                });
            })
        };
        *trigger_ota_check_slot.borrow_mut() = Some(Rc::clone(&trigger_ota_check));

        let handle_ota_click: RefreshFn = {
            let ota_st = Rc::clone(&ota_state);
            let m_open = Rc::clone(&open_ota_modal);
            let run_check = Rc::clone(&trigger_ota_check);
            Rc::new(move || {
                let open_without_recheck = matches!(
                    &*ota_st.borrow(),
                    LinuxOtaState::Available { .. }
                        | LinuxOtaState::Downloading { .. }
                        | LinuxOtaState::Verifying { .. }
                        | LinuxOtaState::ReadyToInstall { .. }
                );
                if open_without_recheck {
                    m_open();
                } else {
                    run_check(true);
                }
            })
        };
        {
            let on_click = Rc::clone(&handle_ota_click);
            ota_btn.connect_clicked(move |_| on_click());
        }
        {
            let on_click = Rc::clone(&handle_ota_click);
            ota_status_btn.connect_clicked(move |_| on_click());
        }
        {
            let st_auto = Rc::clone(&state);
            let run_check = Rc::clone(&trigger_ota_check);
            gtk4::glib::timeout_add_local_once(std::time::Duration::from_millis(1200), move || {
                if st_auto.borrow().auto_check_updates {
                    run_check(false);
                }
            });
        }

        // Wire + New Group dialog
        {
            let state_g = Rc::clone(&state);
            let win_g = window.clone();
            let render = Rc::clone(&render_hosts_fn);
            new_group_btn.connect_clicked(move |_| {
                let dlg = adw::AlertDialog::new(
                    Some("New Host Group"),
                    Some("Organize hosts and subgroups cleanly inside your vault."),
                );
                let name_entry = gtk4::Entry::new();
                name_entry.set_placeholder_text(Some("e.g. Production, Homelab, Windows"));
                dlg.set_extra_child(Some(&name_entry));
                dlg.add_response("cancel", "Cancel");
                dlg.add_response("create", "Create Group");
                dlg.set_response_appearance("create", adw::ResponseAppearance::Suggested);
                let st_c = Rc::clone(&state_g);
                let rend_c = Rc::clone(&render);
                dlg.connect_response(None, move |_, resp| {
                    if resp == "create" {
                        let name = name_entry.text();
                        let parent = st_c.borrow().active_group_id.clone();
                        if st_c.borrow_mut().add_group(&name, parent, None).is_ok() {
                            rend_c("");
                        }
                    }
                });
                dlg.present(Some(&win_g));
            });
        }

        // Render dynamic Connected Servers, Pending Invitations, Orgs & Nested Teams + multi-server sync
        let orgs_rerender_slot: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));

        let start_linked_server_pkce: LinkedPkceFn = {
            let st_p = Rc::clone(&state);
            let sync_p = Rc::clone(&cloud_sync_slot);
            let toast_p = Rc::clone(&show_toast);
            Rc::new(move |server_id: String, origin: String, label: String| {
                toast_p(&format!(
                    "Opening browser to sign in to {label}…"
                ));
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let res = tokio::runtime::Runtime::new().map_or_else(
                        |e| Err(e.to_string()),
                        |rt| {
                            rt.block_on(runtime::pkce_sign_in_loopback(&origin, None))
                                .map_err(|e| e.to_string())
                        },
                    );
                    let _ = tx.send(res);
                });
                let st2 = Rc::clone(&st_p);
                let sync2 = Rc::clone(&sync_p);
                let toast2 = Rc::clone(&toast_p);
                let sid2 = server_id;
                let lbl2 = label;
                gtk4::glib::timeout_add_local(
                    std::time::Duration::from_millis(100),
                    move || match rx.try_recv() {
                        Ok(Ok(pair)) => {
                            if st2
                                .borrow_mut()
                                .sign_in_linked_server_tokens(
                                    &sid2,
                                    &pair.access_token,
                                    pair.refresh_token.as_deref(),
                                )
                                .is_ok()
                            {
                                toast2(&format!("Signed in to {lbl2}"));
                                if let Some(f) = sync2.borrow().as_ref() {
                                    f();
                                }
                            }
                            gtk4::glib::ControlFlow::Break
                        }
                        Ok(Err(e)) => {
                            toast2(&format!("Sign-in to {lbl2} failed: {e}"));
                            gtk4::glib::ControlFlow::Break
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            gtk4::glib::ControlFlow::Continue
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            gtk4::glib::ControlFlow::Break
                        }
                    },
                );
            })
        };
        *linked_pkce_slot.borrow_mut() = Some(Rc::clone(&start_linked_server_pkce));

        let open_linked_server_token_dialog: Rc<dyn Fn(String, String)> = {
            let st_t = Rc::clone(&state);
            let win_t = window.clone();
            let sync_t = Rc::clone(&cloud_sync_slot);
            let toast_t = Rc::clone(&show_toast);
            Rc::new(move |server_id: String, label: String| {
                let dlg = adw::AlertDialog::new(
                    Some(&format!("Sign in to {label} with Token")),
                    Some("Paste a desktop access token generated from this self-hosted server's Account Portal. Tokens stay strictly local in your encrypted vault."),
                );
                let tok_e = gtk4::PasswordEntry::new();
                tok_e.set_show_peek_icon(true);
                dlg.set_extra_child(Some(&tok_e));
                dlg.add_response("cancel", "Cancel");
                dlg.add_response("save", "Connect");
                dlg.set_response_appearance("save", adw::ResponseAppearance::Suggested);
                let st2 = Rc::clone(&st_t);
                let sync2 = Rc::clone(&sync_t);
                let toast2 = Rc::clone(&toast_t);
                dlg.connect_response(None, move |_, resp| {
                    if resp != "save" {
                        return;
                    }
                    let tok = tok_e.text().trim().to_owned();
                    if tok.is_empty() {
                        return;
                    }
                    match st2
                        .borrow_mut()
                        .sign_in_linked_server_tokens(&server_id, &tok, None)
                    {
                        Ok(()) => {
                            toast2(&format!("Signed in to {label}"));
                            if let Some(f) = sync2.borrow().as_ref() {
                                f();
                            }
                        }
                        Err(e) => toast2(&format!("Token save failed: {e}")),
                    }
                });
                dlg.present(Some(&win_t));
            })
        };

        let open_connect_server_dialog: RefreshFn = {
            let st_cs = Rc::clone(&state);
            let win_cs = window.clone();
            let sw_cs = Rc::clone(&rebuild_vault_switcher);
            let org_slot = Rc::clone(&orgs_rerender_slot);
            let pkce_cs = Rc::clone(&start_linked_server_pkce);
            let sync_cs = Rc::clone(&cloud_sync_slot);
            let toast_cs = Rc::clone(&show_toast);
            Rc::new(move || {
                let (origin, token_opt, refresh_opt) = {
                    let s = st_cs.borrow();
                    (
                        s.server_origin.clone(),
                        s.access_token.clone(),
                        s.refresh_token.clone(),
                    )
                };
                let Some(tok) = token_opt else {
                    toast_cs("Sign in to your Primary account first to link self-hosted servers");
                    return;
                };
                let dlg = adw::AlertDialog::new(
                    Some("Connect Self-Hosted Server"),
                    Some("Link an additional self-hosted TermBase server to your Primary account so all your devices can discover its organizations, teams, and invitations. Self-hosted servers stay air-gapped; tokens stay local on each device."),
                );
                let form = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                let url_e = gtk4::Entry::new();
                url_e.set_placeholder_text(Some(
                    "Server URL (e.g. https://termbase.corp.internal or http://10.0.1.5:8080)",
                ));
                let lbl_e = gtk4::Entry::new();
                lbl_e.set_placeholder_text(Some("Display name (optional, e.g. Corp Vault)"));
                let inc_chk =
                    gtk4::CheckButton::with_label("Also sync this server's Personal Vault");
                inc_chk.set_active(false);
                form.append(&url_e);
                form.append(&lbl_e);
                form.append(&inc_chk);
                dlg.set_extra_child(Some(&form));
                dlg.add_response("cancel", "Cancel");
                dlg.add_response("connect", "Connect Server");
                dlg.set_response_appearance("connect", adw::ResponseAppearance::Suggested);

                let st_c = Rc::clone(&st_cs);
                let sw_c = Rc::clone(&sw_cs);
                let org_c = Rc::clone(&org_slot);
                let pkce_c = Rc::clone(&pkce_cs);
                let sync_c = Rc::clone(&sync_cs);
                let toast_c = Rc::clone(&toast_cs);
                dlg.connect_response(None, move |_, resp| {
                    if resp != "connect" {
                        return;
                    }
                    let raw_url = url_e.text().trim().to_owned();
                    if raw_url.is_empty() {
                        toast_c("Enter a self-hosted server URL");
                        return;
                    }
                    let raw_lbl = lbl_e.text().trim().to_owned();
                    let inc_personal = inc_chk.is_active();
                    let orig_c = origin.clone();
                    let tok_c = tok.clone();
                    let ref_c = refresh_opt.clone();
                    toast_c("Saving server & probing reachability…");
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let res = tokio::runtime::Runtime::new().map_or_else(
                            |e| Err(e.to_string()),
                            |rt| {
                                rt.block_on(LinuxWorkbenchState::add_linked_server(
                                    &orig_c,
                                    &tok_c,
                                    ref_c.as_deref(),
                                    &raw_url,
                                    &raw_lbl,
                                    inc_personal,
                                ))
                                .map_err(|e| e.to_string())
                            },
                        );
                        let _ = tx.send(res);
                    });

                    let st_r = Rc::clone(&st_c);
                    let sw_r = Rc::clone(&sw_c);
                    let org_r = Rc::clone(&org_c);
                    let pkce_r = Rc::clone(&pkce_c);
                    let sync_r = Rc::clone(&sync_c);
                    let toast_r = Rc::clone(&toast_c);
                    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                        match rx.try_recv() {
                            Ok(Ok((srv, rot_at, rot_rt))) => {
                                let is_reachable = srv.reachable;
                                let sid = srv.id.clone();
                                let sorig = srv.origin.clone();
                                let slbl = srv.display_title().to_owned();
                                let status_lbl = srv.reachability_label.clone();
                                {
                                    let mut s = st_r.borrow_mut();
                                    if let Some(next_tok) = rot_at {
                                        let next_ref = rot_rt.or_else(|| s.refresh_token.clone());
                                        s.set_cloud_tokens(&next_tok, next_ref.as_deref());
                                    }
                                    s.linked_servers.retain(|x| x.id != srv.id);
                                    s.linked_servers.push(srv);
                                    s.persist_cloud_cache();
                                }
                                sw_r();
                                if let Some(f) = org_r.borrow().as_ref() {
                                    f();
                                }
                                if is_reachable {
                                    toast_r(&format!("Linked {slbl} (Online) — starting sign-in…"));
                                    pkce_r(sid, sorig, slbl);
                                } else {
                                    toast_r(&format!(
                                        "Saved {slbl} ({status_lbl}) — connect to its VPN/LAN and click Sign In"
                                    ));
                                    if let Some(f) = sync_r.borrow().as_ref() {
                                        f();
                                    }
                                }
                                gtk4::glib::ControlFlow::Break
                            }
                            Ok(Err(e)) => {
                                toast_r(&format!("Connect server failed: {e}"));
                                gtk4::glib::ControlFlow::Break
                            }
                            Err(std::sync::mpsc::TryRecvError::Empty) => {
                                gtk4::glib::ControlFlow::Continue
                            }
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                gtk4::glib::ControlFlow::Break
                            }
                        }
                    });
                });
                dlg.present(Some(&win_cs));
            })
        };
        *connect_server_slot.borrow_mut() = Some(Rc::clone(&open_connect_server_dialog));
        {
            let open_cs = Rc::clone(&open_connect_server_dialog);
            orgs_connect_srv_btn.connect_clicked(move |_| open_cs());
        }

        let render_orgs_page: Rc<dyn Fn()> = {
            let st_o = Rc::clone(&state);
            let box_o = orgs_dynamic_box.clone();
            let stack_o = stack.clone();
            let render_h = Rc::clone(&render_hosts_fn);
            let rk_o = Rc::clone(&render_keychain);
            let rt_o = Rc::clone(&render_tunnels);
            let rs_o = Rc::clone(&render_snippets);
            let rw_o = Rc::clone(&render_workspaces);
            let rebuild_sw = Rc::clone(&rebuild_vault_switcher);
            let sync_o = Rc::clone(&cloud_sync_slot);
            let pkce_o = Rc::clone(&start_linked_server_pkce);
            let tok_o = Rc::clone(&open_linked_server_token_dialog);
            let connect_o = Rc::clone(&open_connect_server_dialog);
            let toast_o = Rc::clone(&show_toast);
            Rc::new(move || {
                while let Some(child) = box_o.first_child() {
                    box_o.remove(&child);
                }
                let st = st_o.borrow();
                if st.access_token.is_none() {
                    let msg = gtk4::Label::new(Some(
                        "Sign in via Google, Email/Passkey, or Desktop Token in the sidebar to load your Organizations, Nested Team Vaults, and linked Self-Hosted Servers.",
                    ));
                    msg.set_xalign(0.0);
                    msg.set_wrap(true);
                    msg.add_css_class("tb-muted");
                    box_o.append(&msg);
                    return;
                }

                // Connected Servers (Primary + Account-Synced Self-Hosted Servers)
                let srv_hdr = gtk4::Label::new(Some(&format!(
                    "CONNECTED SERVERS ({})",
                    1 + st.linked_servers.len()
                )));
                srv_hdr.set_xalign(0.0);
                srv_hdr.add_css_class("tb-section-hdr");
                box_o.append(&srv_hdr);

                // Primary Server card
                {
                    let prow = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    prow.add_css_class("tb-card");
                    let pcol = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
                    pcol.set_hexpand(true);
                    let ptitle = gtk4::Label::new(Some(&format!(
                        "{} · Primary",
                        st.primary_server_display_name()
                    )));
                    ptitle.set_xalign(0.0);
                    let psub = gtk4::Label::new(Some(&format!(
                        "{} · {}",
                        st.account_email.as_deref().unwrap_or("Signed in"),
                        st.server_origin
                    )));
                    psub.set_xalign(0.0);
                    psub.add_css_class("tb-muted");
                    pcol.append(&ptitle);
                    pcol.append(&psub);
                    let pbadge = gtk4::Label::new(Some(if st.sync_session_expired {
                        "Session Expired"
                    } else {
                        "Online · Personal + AI + OTA"
                    }));
                    pbadge.add_css_class(if st.sync_session_expired {
                        "tb-badge-stg"
                    } else {
                        "tb-badge-local"
                    });
                    prow.append(&pcol);
                    prow.append(&pbadge);
                    box_o.append(&prow);
                }

                if st.linked_servers.is_empty() {
                    let hint_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    hint_row.add_css_class("tb-card");
                    let hint_lbl = gtk4::Label::new(Some(
                        "Belong to an organization on a self-hosted TermBase server? Connect it once and sync it across all your devices.",
                    ));
                    hint_lbl.set_xalign(0.0);
                    hint_lbl.set_hexpand(true);
                    hint_lbl.set_wrap(true);
                    hint_lbl.add_css_class("tb-muted");
                    let add_b = gtk4::Button::with_label("+ Connect Server");
                    add_b.add_css_class("tb-btn-neutral");
                    {
                        let cb = Rc::clone(&connect_o);
                        add_b.connect_clicked(move |_| cb());
                    }
                    hint_row.append(&hint_lbl);
                    hint_row.append(&add_b);
                    box_o.append(&hint_row);
                } else {
                    for srv in &st.linked_servers {
                        let srow = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                        srow.add_css_class("tb-card");
                        let scol = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
                        scol.set_hexpand(true);
                        let stitle = gtk4::Label::new(Some(srv.display_title()));
                        stitle.set_xalign(0.0);
                        let sub_text = if srv.is_private_or_unreachable {
                            format!(
                                "{} · Private / VPN network required (cached vaults stay available offline)",
                                srv.origin
                            )
                        } else if let Some(ref em) = srv.account_email {
                            format!("{em} · {}", srv.origin)
                        } else if srv.signed_in && srv.auth_expired {
                            format!("Session expired · {}", srv.origin)
                        } else {
                            format!("Not signed in on this device · {}", srv.origin)
                        };
                        let ssub = gtk4::Label::new(Some(&sub_text));
                        ssub.set_xalign(0.0);
                        ssub.set_wrap(true);
                        ssub.add_css_class("tb-muted");
                        scol.append(&stitle);
                        scol.append(&ssub);

                        let (badge_txt, badge_cls) = if srv.is_private_or_unreachable {
                            (srv.reachability_label.as_str(), "tb-badge-stg")
                        } else if !srv.signed_in {
                            ("Sign In Required", "tb-badge-stg")
                        } else if srv.auth_expired {
                            ("Session Expired", "tb-badge-prod")
                        } else {
                            ("Online", "tb-badge-local")
                        };
                        let badge = gtk4::Label::new(Some(badge_txt));
                        badge.add_css_class(badge_cls);

                        srow.append(&scol);
                        srow.append(&badge);

                        if !srv.signed_in || srv.auth_expired {
                            let si_b = gtk4::Button::with_label("Sign In");
                            si_b.add_css_class("tb-btn-primary");
                            si_b.set_sensitive(!srv.is_private_or_unreachable);
                            {
                                let pk = Rc::clone(&pkce_o);
                                let sid = srv.id.clone();
                                let sorig = srv.origin.clone();
                                let slbl = srv.display_title().to_owned();
                                si_b.connect_clicked(move |_| {
                                    pk(sid.clone(), sorig.clone(), slbl.clone());
                                });
                            }
                            let tok_b = gtk4::Button::with_label("Token");
                            tok_b.add_css_class("tb-btn-neutral");
                            {
                                let tk = Rc::clone(&tok_o);
                                let sid = srv.id.clone();
                                let slbl = srv.display_title().to_owned();
                                tok_b.connect_clicked(move |_| tk(sid.clone(), slbl.clone()));
                            }
                            srow.append(&si_b);
                            srow.append(&tok_b);
                        }

                        if srv.is_private_or_unreachable {
                            let retry_b = gtk4::Button::with_label("Retry");
                            retry_b.add_css_class("tb-btn-neutral");
                            {
                                let sc = Rc::clone(&sync_o);
                                retry_b.connect_clicked(move |_| {
                                    if let Some(f) = sc.borrow().as_ref() {
                                        f();
                                    }
                                });
                            }
                            srow.append(&retry_b);
                        }

                        let pers_b = gtk4::Button::with_label(if srv.include_personal_vault {
                            "Personal: On"
                        } else {
                            "Orgs Only"
                        });
                        pers_b.add_css_class("tb-btn-neutral");
                        pers_b.set_tooltip_text(Some(
                            "Toggle whether this server's Personal Vault is also synced alongside Org & Team vaults",
                        ));
                        {
                            let st_c = Rc::clone(&st_o);
                            let sync_c = Rc::clone(&sync_o);
                            let toast_c = Rc::clone(&toast_o);
                            let sid = srv.id.clone();
                            let next_val = !srv.include_personal_vault;
                            let slbl = srv.display_title().to_owned();
                            pers_b.connect_clicked(move |btn| {
                                btn.set_sensitive(false);
                                let (origin, token_opt, refresh_opt) = {
                                    let s = st_c.borrow();
                                    (
                                        s.server_origin.clone(),
                                        s.access_token.clone(),
                                        s.refresh_token.clone(),
                                    )
                                };
                                let Some(tok) = token_opt else { return };
                                let sid_c = sid.clone();
                                let (tx, rx) = std::sync::mpsc::channel();
                                std::thread::spawn(move || {
                                    let res = tokio::runtime::Runtime::new().map_or_else(
                                        |e| Err(e.to_string()),
                                        |rt| {
                                            rt.block_on(LinuxWorkbenchState::update_linked_server(
                                                &origin,
                                                &tok,
                                                refresh_opt.as_deref(),
                                                &sid_c,
                                                None,
                                                Some(next_val),
                                            ))
                                            .map_err(|e| e.to_string())
                                        },
                                    );
                                    let _ = tx.send(res);
                                });
                                let st_r = Rc::clone(&st_c);
                                let sync_r = Rc::clone(&sync_c);
                                let toast_r = Rc::clone(&toast_c);
                                let btn_r = btn.clone();
                                let sl = slbl.clone();
                                gtk4::glib::timeout_add_local(
                                    std::time::Duration::from_millis(80),
                                    move || match rx.try_recv() {
                                        Ok(Ok((rot_at, rot_rt))) => {
                                            if let Some(next_tok) = rot_at {
                                                let mut s = st_r.borrow_mut();
                                                let next_ref =
                                                    rot_rt.or_else(|| s.refresh_token.clone());
                                                s.set_cloud_tokens(&next_tok, next_ref.as_deref());
                                            }
                                            toast_r(&format!(
                                                "{}: {}",
                                                sl,
                                                if next_val {
                                                    "Personal Vault sync enabled"
                                                } else {
                                                    "Orgs & Teams only"
                                                }
                                            ));
                                            if let Some(f) = sync_r.borrow().as_ref() {
                                                f();
                                            }
                                            gtk4::glib::ControlFlow::Break
                                        }
                                        Ok(Err(e)) => {
                                            btn_r.set_sensitive(true);
                                            toast_r(&format!("Update failed: {e}"));
                                            gtk4::glib::ControlFlow::Break
                                        }
                                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                                            gtk4::glib::ControlFlow::Continue
                                        }
                                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                            gtk4::glib::ControlFlow::Break
                                        }
                                    },
                                );
                            });
                        }
                        srow.append(&pers_b);

                        if srv.signed_in {
                            let so_b = gtk4::Button::with_label("Sign Out");
                            so_b.add_css_class("tb-btn-neutral");
                            {
                                let st_c = Rc::clone(&st_o);
                                let sw_c = Rc::clone(&rebuild_sw);
                                let sync_c = Rc::clone(&sync_o);
                                let toast_c = Rc::clone(&toast_o);
                                let sid = srv.id.clone();
                                let slbl = srv.display_title().to_owned();
                                so_b.connect_clicked(move |_| {
                                    st_c.borrow_mut().sign_out_linked_server(&sid);
                                    sw_c();
                                    toast_c(&format!("Signed out of {slbl}"));
                                    if let Some(f) = sync_c.borrow().as_ref() {
                                        f();
                                    }
                                });
                            }
                            srow.append(&so_b);
                        }

                        let rm_b = gtk4::Button::with_label("Remove");
                        rm_b.add_css_class("tb-btn-neutral");
                        rm_b.add_css_class("tb-danger-btn");
                        {
                            let st_c = Rc::clone(&st_o);
                            let sw_c = Rc::clone(&rebuild_sw);
                            let sync_c = Rc::clone(&sync_o);
                            let toast_c = Rc::clone(&toast_o);
                            let sid = srv.id.clone();
                            let slbl = srv.display_title().to_owned();
                            rm_b.connect_clicked(move |btn| {
                                btn.set_sensitive(false);
                                let (origin, token_opt, refresh_opt) = {
                                    let s = st_c.borrow();
                                    (
                                        s.server_origin.clone(),
                                        s.access_token.clone(),
                                        s.refresh_token.clone(),
                                    )
                                };
                                let Some(tok) = token_opt else { return };
                                let sid_c = sid.clone();
                                let (tx, rx) = std::sync::mpsc::channel();
                                std::thread::spawn(move || {
                                    let res = tokio::runtime::Runtime::new().map_or_else(
                                        |e| Err(e.to_string()),
                                        |rt| {
                                            rt.block_on(LinuxWorkbenchState::delete_linked_server(
                                                &origin,
                                                &tok,
                                                refresh_opt.as_deref(),
                                                &sid_c,
                                            ))
                                            .map_err(|e| e.to_string())
                                        },
                                    );
                                    let _ = tx.send(res);
                                });
                                let st_r = Rc::clone(&st_c);
                                let sw_r = Rc::clone(&sw_c);
                                let sync_r = Rc::clone(&sync_c);
                                let toast_r = Rc::clone(&toast_c);
                                let btn_r = btn.clone();
                                let sid_r = sid.clone();
                                let sl = slbl.clone();
                                gtk4::glib::timeout_add_local(
                                    std::time::Duration::from_millis(80),
                                    move || match rx.try_recv() {
                                        Ok(Ok((rot_at, rot_rt))) => {
                                            {
                                                let mut s = st_r.borrow_mut();
                                                if let Some(next_tok) = rot_at {
                                                    let next_ref = rot_rt
                                                        .or_else(|| s.refresh_token.clone());
                                                    s.set_cloud_tokens(
                                                        &next_tok,
                                                        next_ref.as_deref(),
                                                    );
                                                }
                                                s.sign_out_linked_server(&sid_r);
                                                s.linked_servers.retain(|x| x.id != sid_r);
                                                s.persist_cloud_cache();
                                            }
                                            sw_r();
                                            toast_r(&format!("Removed {sl}"));
                                            if let Some(f) = sync_r.borrow().as_ref() {
                                                f();
                                            }
                                            gtk4::glib::ControlFlow::Break
                                        }
                                        Ok(Err(e)) => {
                                            btn_r.set_sensitive(true);
                                            toast_r(&format!("Remove failed: {e}"));
                                            gtk4::glib::ControlFlow::Break
                                        }
                                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                                            gtk4::glib::ControlFlow::Continue
                                        }
                                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                            gtk4::glib::ControlFlow::Break
                                        }
                                    },
                                );
                            });
                        }
                        srow.append(&rm_b);
                        box_o.append(&srow);
                    }
                }

                // Pending Invitations across Primary + all Linked Self-Hosted Servers
                if !st.invitations.is_empty() {
                    let inv_hdr = gtk4::Label::new(Some(&format!(
                        "PENDING INVITATIONS ({})",
                        st.invitations.len()
                    )));
                    inv_hdr.set_xalign(0.0);
                    inv_hdr.add_css_class("tb-section-hdr");
                    box_o.append(&inv_hdr);
                    for inv in &st.invitations {
                        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                        row.add_css_class("tb-card");
                        let srv_tag = match &inv.server_label {
                            Some(lbl) if inv.server_id.is_some() => format!("[{lbl}] "),
                            _ => String::new(),
                        };
                        let inv_lbl = gtk4::Label::new(Some(&format!(
                            "{srv_tag}{} ({}) · {} · from {}",
                            inv.target_name,
                            inv.kind.to_uppercase(),
                            inv.role,
                            if inv.inviter_email.is_empty() {
                                "admin"
                            } else {
                                inv.inviter_email.as_str()
                            }
                        )));
                        inv_lbl.set_xalign(0.0);
                        inv_lbl.set_hexpand(true);

                        let acc_b = gtk4::Button::with_label("Accept");
                        acc_b.add_css_class("tb-btn-primary");
                        {
                            let st_c = Rc::clone(&st_o);
                            let sync_c = Rc::clone(&sync_o);
                            let toast_c = Rc::clone(&toast_o);
                            let inv_id = inv.id.clone();
                            let inv_kind = inv.kind.clone();
                            let inv_name = inv.target_name.clone();
                            let inv_sid = inv.server_id.clone();
                            let inv_orig = inv.server_origin.clone();
                            acc_b.connect_clicked(move |btn| {
                                btn.set_sensitive(false);
                                let (origin, token_opt, refresh_opt) = {
                                    let s = st_c.borrow();
                                    if let Some(ref sid) = inv_sid {
                                        let (at, rt) = s.linked_server_tokens(sid);
                                        let orig = inv_orig
                                            .clone()
                                            .or_else(|| {
                                                s.linked_servers
                                                    .iter()
                                                    .find(|x| &x.id == sid)
                                                    .map(|x| x.origin.clone())
                                            })
                                            .unwrap_or_else(|| s.server_origin.clone());
                                        (orig, at, rt)
                                    } else {
                                        (
                                            s.server_origin.clone(),
                                            s.access_token.clone(),
                                            s.refresh_token.clone(),
                                        )
                                    }
                                };
                                let Some(tok) = token_opt else {
                                    btn.set_sensitive(true);
                                    toast_c("Sign in to this server first");
                                    return;
                                };
                                let id_c = inv_id.clone();
                                let kind_c = inv_kind.clone();
                                let (tx, rx) = std::sync::mpsc::channel();
                                std::thread::spawn(move || {
                                    let res = tokio::runtime::Runtime::new().map_or_else(
                                        |e| Err(e.to_string()),
                                        |rt| {
                                            rt.block_on(
                                                LinuxWorkbenchState::accept_cloud_invitation(
                                                    &origin,
                                                    &tok,
                                                    refresh_opt.as_deref(),
                                                    &kind_c,
                                                    &id_c,
                                                ),
                                            )
                                            .map_err(|e| e.to_string())
                                        },
                                    );
                                    let _ = tx.send(res);
                                });
                                let st_r = Rc::clone(&st_c);
                                let sync_r = Rc::clone(&sync_c);
                                let toast_r = Rc::clone(&toast_c);
                                let nm = inv_name.clone();
                                let sid_r = inv_sid.clone();
                                let btn_r = btn.clone();
                                gtk4::glib::timeout_add_local(
                                    std::time::Duration::from_millis(80),
                                    move || match rx.try_recv() {
                                        Ok(Ok((rot_at, rot_rt))) => {
                                            if let Some(next_tok) = rot_at {
                                                let mut s = st_r.borrow_mut();
                                                if let Some(ref sid) = sid_r {
                                                    let _ = s.sign_in_linked_server_tokens(
                                                        sid,
                                                        &next_tok,
                                                        rot_rt.as_deref(),
                                                    );
                                                } else {
                                                    let next_ref = rot_rt
                                                        .or_else(|| s.refresh_token.clone());
                                                    s.set_cloud_tokens(
                                                        &next_tok,
                                                        next_ref.as_deref(),
                                                    );
                                                }
                                            }
                                            toast_r(&format!("Accepted invitation to {nm}"));
                                            if let Some(f) = sync_r.borrow().as_ref() {
                                                f();
                                            }
                                            gtk4::glib::ControlFlow::Break
                                        }
                                        Ok(Err(e)) => {
                                            btn_r.set_sensitive(true);
                                            toast_r(&format!("Accept failed: {e}"));
                                            gtk4::glib::ControlFlow::Break
                                        }
                                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                                            gtk4::glib::ControlFlow::Continue
                                        }
                                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                            gtk4::glib::ControlFlow::Break
                                        }
                                    },
                                );
                            });
                        }

                        let dec_b = gtk4::Button::with_label("Decline");
                        dec_b.add_css_class("tb-btn-neutral");
                        {
                            let st_c = Rc::clone(&st_o);
                            let sync_c = Rc::clone(&sync_o);
                            let toast_c = Rc::clone(&toast_o);
                            let inv_id = inv.id.clone();
                            let inv_kind = inv.kind.clone();
                            let inv_sid = inv.server_id.clone();
                            let inv_orig = inv.server_origin.clone();
                            dec_b.connect_clicked(move |btn| {
                                btn.set_sensitive(false);
                                let (origin, token_opt, refresh_opt) = {
                                    let s = st_c.borrow();
                                    if let Some(ref sid) = inv_sid {
                                        let (at, rt) = s.linked_server_tokens(sid);
                                        let orig = inv_orig
                                            .clone()
                                            .or_else(|| {
                                                s.linked_servers
                                                    .iter()
                                                    .find(|x| &x.id == sid)
                                                    .map(|x| x.origin.clone())
                                            })
                                            .unwrap_or_else(|| s.server_origin.clone());
                                        (orig, at, rt)
                                    } else {
                                        (
                                            s.server_origin.clone(),
                                            s.access_token.clone(),
                                            s.refresh_token.clone(),
                                        )
                                    }
                                };
                                let Some(tok) = token_opt else {
                                    btn.set_sensitive(true);
                                    toast_c("Sign in to this server first");
                                    return;
                                };
                                let id_c = inv_id.clone();
                                let kind_c = inv_kind.clone();
                                let (tx, rx) = std::sync::mpsc::channel();
                                std::thread::spawn(move || {
                                    let res = tokio::runtime::Runtime::new().map_or_else(
                                        |e| Err(e.to_string()),
                                        |rt| {
                                            rt.block_on(
                                                LinuxWorkbenchState::decline_cloud_invitation(
                                                    &origin,
                                                    &tok,
                                                    refresh_opt.as_deref(),
                                                    &kind_c,
                                                    &id_c,
                                                ),
                                            )
                                            .map_err(|e| e.to_string())
                                        },
                                    );
                                    let _ = tx.send(res);
                                });
                                let st_r = Rc::clone(&st_c);
                                let sync_r = Rc::clone(&sync_c);
                                let toast_r = Rc::clone(&toast_c);
                                let sid_r = inv_sid.clone();
                                let btn_r = btn.clone();
                                gtk4::glib::timeout_add_local(
                                    std::time::Duration::from_millis(80),
                                    move || match rx.try_recv() {
                                        Ok(Ok((rot_at, rot_rt))) => {
                                            if let Some(next_tok) = rot_at {
                                                let mut s = st_r.borrow_mut();
                                                if let Some(ref sid) = sid_r {
                                                    let _ = s.sign_in_linked_server_tokens(
                                                        sid,
                                                        &next_tok,
                                                        rot_rt.as_deref(),
                                                    );
                                                } else {
                                                    let next_ref = rot_rt
                                                        .or_else(|| s.refresh_token.clone());
                                                    s.set_cloud_tokens(
                                                        &next_tok,
                                                        next_ref.as_deref(),
                                                    );
                                                }
                                            }
                                            toast_r("Declined invitation");
                                            if let Some(f) = sync_r.borrow().as_ref() {
                                                f();
                                            }
                                            gtk4::glib::ControlFlow::Break
                                        }
                                        Ok(Err(e)) => {
                                            btn_r.set_sensitive(true);
                                            toast_r(&format!("Decline failed: {e}"));
                                            gtk4::glib::ControlFlow::Break
                                        }
                                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                                            gtk4::glib::ControlFlow::Continue
                                        }
                                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                            gtk4::glib::ControlFlow::Break
                                        }
                                    },
                                );
                            });
                        }

                        row.append(&inv_lbl);
                        row.append(&acc_b);
                        row.append(&dec_b);
                        box_o.append(&row);
                    }
                }

                let orgs_hdr = gtk4::Label::new(Some(&format!("ORGANIZATIONS ({})", st.orgs.len())));
                orgs_hdr.set_xalign(0.0);
                orgs_hdr.add_css_class("tb-section-hdr");
                box_o.append(&orgs_hdr);
                if st.orgs.is_empty() {
                    let none_lbl = gtk4::Label::new(Some("No organizations yet. Click + Org above to create one."));
                    none_lbl.set_xalign(0.0);
                    none_lbl.add_css_class("tb-muted");
                    box_o.append(&none_lbl);
                } else {
                    for org in &st.orgs {
                        let scope_val = org.vault_scope();
                        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                        row.add_css_class("tb-card");
                        let srv_tag = match &org.server_label {
                            Some(lbl) if org.server_id.is_some() => format!(" · [{lbl}]"),
                            _ => String::new(),
                        };
                        let info_lbl = gtk4::Label::new(Some(&format!(
                            "{} ({}) · {}{srv_tag}",
                            org.name,
                            org.role.to_uppercase(),
                            org.slug
                        )));
                        info_lbl.set_xalign(0.0);
                        info_lbl.set_hexpand(true);
                        let switch_btn = gtk4::Button::with_label(
                            if st.active_vault_scope == scope_val {
                                "Active Vault"
                            } else {
                                "Switch Vault"
                            },
                        );
                        switch_btn.add_css_class("tb-btn-primary");
                        {
                            let state_ref = Rc::clone(&st_o);
                            let target_scope = scope_val.clone();
                            let page_stack = stack_o.clone();
                            let hosts_renderer = Rc::clone(&render_h);
                            let rk_sw = Rc::clone(&rk_o);
                            let rt_sw = Rc::clone(&rt_o);
                            let rs_sw = Rc::clone(&rs_o);
                            let rw_sw = Rc::clone(&rw_o);
                            let switcher_builder = Rc::clone(&rebuild_sw);
                            switch_btn.connect_clicked(move |_| {
                                {
                                    let mut w = state_ref.borrow_mut();
                                    w.active_vault_scope.clone_from(&target_scope);
                                    w.active_group_id = None;
                                }
                                switcher_builder();
                                page_stack.set_visible_child_name("Hosts");
                                hosts_renderer("");
                                if let Some(f) = rk_sw.borrow().as_ref() {
                                    f();
                                }
                                if let Some(f) = rt_sw.borrow().as_ref() {
                                    f();
                                }
                                if let Some(f) = rs_sw.borrow().as_ref() {
                                    f();
                                }
                                if let Some(f) = rw_sw.borrow().as_ref() {
                                    f();
                                }
                            });
                        }
                        row.append(&info_lbl);
                        row.append(&switch_btn);
                        box_o.append(&row);
                    }
                }
                let teams_hdr = gtk4::Label::new(Some(&format!("NESTED TEAMS ({})", st.teams.len())));
                teams_hdr.set_xalign(0.0);
                teams_hdr.add_css_class("tb-section-hdr");
                box_o.append(&teams_hdr);
                if st.teams.is_empty() {
                    let none_t = gtk4::Label::new(Some("No teams yet. Click + Team above to create one."));
                    none_t.set_xalign(0.0);
                    none_t.add_css_class("tb-muted");
                    box_o.append(&none_t);
                } else {
                    for team in &st.teams {
                        let scope_val = team.vault_scope();
                        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                        row.add_css_class("tb-card");
                        let srv_tag = match &team.server_label {
                            Some(lbl) if team.server_id.is_some() => format!(" · [{lbl}]"),
                            _ => String::new(),
                        };
                        let t_lbl = gtk4::Label::new(Some(&format!(
                            "{} ({}){srv_tag}",
                            team.name, team.role
                        )));
                        t_lbl.set_xalign(0.0);
                        t_lbl.set_hexpand(true);
                        let switch_btn = gtk4::Button::with_label(
                            if st.active_vault_scope == scope_val {
                                "Active Vault"
                            } else {
                                "Switch Vault"
                            },
                        );
                        switch_btn.add_css_class("tb-btn-primary");
                        {
                            let state_ref = Rc::clone(&st_o);
                            let target_scope = scope_val.clone();
                            let page_stack = stack_o.clone();
                            let hosts_renderer = Rc::clone(&render_h);
                            let rk_sw = Rc::clone(&rk_o);
                            let rt_sw = Rc::clone(&rt_o);
                            let rs_sw = Rc::clone(&rs_o);
                            let rw_sw = Rc::clone(&rw_o);
                            let switcher_builder = Rc::clone(&rebuild_sw);
                            switch_btn.connect_clicked(move |_| {
                                {
                                    let mut w = state_ref.borrow_mut();
                                    w.active_vault_scope.clone_from(&target_scope);
                                    w.active_group_id = None;
                                }
                                switcher_builder();
                                page_stack.set_visible_child_name("Hosts");
                                hosts_renderer("");
                                if let Some(f) = rk_sw.borrow().as_ref() {
                                    f();
                                }
                                if let Some(f) = rt_sw.borrow().as_ref() {
                                    f();
                                }
                                if let Some(f) = rs_sw.borrow().as_ref() {
                                    f();
                                }
                                if let Some(f) = rw_sw.borrow().as_ref() {
                                    f();
                                }
                            });
                        }
                        row.append(&t_lbl);
                        row.append(&switch_btn);
                        box_o.append(&row);
                    }
                }
            })
        };
        *orgs_rerender_slot.borrow_mut() = Some(Rc::clone(&render_orgs_page));
        render_orgs_page();

        let trigger_cloud_sync: Rc<dyn Fn()> = {
            let st_s = Rc::clone(&state);
            let u_lbl = user_lbl.clone();
            let u_sub = user_sub_lbl.clone();
            let so_btn = sign_out_btn.clone();
            let sn_btn = sync_now_btn.clone();
            let sw_fn = Rc::clone(&rebuild_vault_switcher);
            let org_fn = Rc::clone(&render_orgs_page);
            let host_fn = Rc::clone(&render_hosts_fn);
            let rk_fn = Rc::clone(&render_keychain);
            let rt_fn = Rc::clone(&render_tunnels);
            let rs_fn = Rc::clone(&render_snippets);
            let rw_fn = Rc::clone(&render_workspaces);
            let toast_s = Rc::clone(&show_toast);
            let sync_self = Rc::clone(&cloud_sync_slot);
            Rc::new(move || {
                let (origin, token_opt, refresh_opt, vpath, local_doc, dirty_snap) = {
                    let mut st = st_s.borrow_mut();
                    if st.sync_in_flight {
                        return;
                    }
                    if st.access_token.is_some() {
                        st.sync_in_flight = true;
                    }
                    (
                        st.server_origin.clone(),
                        st.access_token.clone(),
                        st.refresh_token.clone(),
                        st.vault_path.clone(),
                        st.doc.clone(),
                        st.snapshot_sync_dirty(),
                    )
                };
                let Some(tok) = token_opt else {
                    so_btn.set_visible(false);
                    sn_btn.set_visible(false);
                    return;
                };
                let snap_edit_gen = dirty_snap.edit_gen;
                so_btn.set_visible(true);
                sn_btn.set_visible(true);
                u_sub.set_text("Syncing servers, orgs & vaults…");
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let out = tokio::runtime::Runtime::new().map_or_else(
                        |e| Err((false, format!("runtime error: {e}"))),
                        |rt| {
                            rt.block_on(LinuxWorkbenchState::fetch_cloud_workspace(
                                &origin,
                                &tok,
                                refresh_opt.as_deref(),
                                &vpath,
                                local_doc,
                                dirty_snap,
                            ))
                            .map_err(|e| {
                                let expired = e.code == tb_core::ErrorCode::AuthFailed;
                                (expired, e.to_string())
                            })
                        },
                    );
                    let _ = tx.send(out);
                });
                let state_apply = Rc::clone(&st_s);
                let email_label = u_lbl.clone();
                let sync_subtitle = u_sub.clone();
                let so_btn_c = so_btn.clone();
                let sn_btn_c = sn_btn.clone();
                let switcher_refresh = Rc::clone(&sw_fn);
                let orgs_refresh = Rc::clone(&org_fn);
                let hosts_refresh = Rc::clone(&host_fn);
                let rk_refresh = Rc::clone(&rk_fn);
                let rt_refresh = Rc::clone(&rt_fn);
                let rs_refresh = Rc::clone(&rs_fn);
                let rw_refresh = Rc::clone(&rw_fn);
                let toast_c = Rc::clone(&toast_s);
                let sync_followup = Rc::clone(&sync_self);
                gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                    match rx.try_recv() {
                        Ok(Ok(snap)) => {
                            let org_cnt = snap.orgs.len();
                            let team_cnt = snap.teams.len();
                            let unreach_cnt = snap.unreachable_server_ids.len();
                            let linked_cnt = snap.linked_servers.len();
                            let email_disp = snap.email.clone();
                            let up = snap.pushed_count;
                            let down = snap.pulled_count;
                            let needs_followup = {
                                let mut st = state_apply.borrow_mut();
                                st.apply_cloud_snapshot(snap);
                                st.sync_in_flight = false;
                                st.dirty_sync.edit_gen > snap_edit_gen
                            };
                            email_label.set_text(&email_disp);
                            let srv_note = if unreach_cnt > 0 {
                                format!(" · {unreach_cnt} private/offline")
                            } else if linked_cnt > 0 {
                                format!(" · {} servers", 1 + linked_cnt)
                            } else {
                                String::new()
                            };
                            sync_subtitle.set_text(&format!(
                                "Synced · {org_cnt} org(s), {team_cnt} team(s){srv_note} · ↑{up} ↓{down}"
                            ));
                            so_btn_c.set_visible(true);
                            sn_btn_c.set_visible(true);
                            switcher_refresh();
                            orgs_refresh();
                            hosts_refresh("");
                            if let Some(f) = rk_refresh.borrow().as_ref() {
                                f();
                            }
                            if let Some(f) = rt_refresh.borrow().as_ref() {
                                f();
                            }
                            if let Some(f) = rs_refresh.borrow().as_ref() {
                                f();
                            }
                            if let Some(f) = rw_refresh.borrow().as_ref() {
                                f();
                            }
                            if needs_followup && let Some(s) = sync_followup.borrow().as_ref() {
                                s();
                            }
                            gtk4::glib::ControlFlow::Break
                        }
                        Ok(Err((expired, err))) => {
                            {
                                let mut st = state_apply.borrow_mut();
                                st.sync_in_flight = false;
                                if expired {
                                    st.sync_session_expired = true;
                                }
                            }
                            if expired {
                                sync_subtitle.set_text("Session expired · Sign in again");
                                toast_c("Session expired — click Sign In to resume sync");
                            } else {
                                sync_subtitle.set_text(&format!("Offline · {err}"));
                            }
                            gtk4::glib::ControlFlow::Break
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            gtk4::glib::ControlFlow::Continue
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            state_apply.borrow_mut().sync_in_flight = false;
                            gtk4::glib::ControlFlow::Break
                        }
                    }
                });
            })
        };
        *cloud_sync_slot.borrow_mut() = Some(Rc::clone(&trigger_cloud_sync));
        {
            let run_sync = Rc::clone(&trigger_cloud_sync);
            orgs_refresh_btn.connect_clicked(move |_| {
                run_sync();
            });
        }
        // Wire + Org button (supports Primary + any signed-in reachable Linked Server)
        {
            let st_o = Rc::clone(&state);
            let win_o = window.clone();
            let run_sync = Rc::clone(&trigger_cloud_sync);
            let sw_o = Rc::clone(&rebuild_vault_switcher);
            let org_o = Rc::clone(&render_orgs_page);
            let toast_o = Rc::clone(&show_toast);
            orgs_new_btn.connect_clicked(move |_| {
                type OrgTarget = (Option<String>, String, String, String, Option<String>);
                // Collect available target servers: (Option<server_id>, display_label, origin, token, refresh)
                let targets: Vec<OrgTarget> = {
                    let s = st_o.borrow();
                    let Some(ptok) = s.access_token.clone() else {
                        toast_o("Sign in first to create an organization");
                        return;
                    };
                    let mut list = vec![(
                        None,
                        format!("{} (Primary)", s.primary_server_display_name()),
                        s.server_origin.clone(),
                        ptok,
                        s.refresh_token.clone(),
                    )];
                    for srv in &s.linked_servers {
                        if srv.reachable && srv.signed_in && !srv.auth_expired {
                            let (at_opt, rt_opt) = s.linked_server_tokens(&srv.id);
                            if let Some(at) = at_opt {
                                list.push((
                                    Some(srv.id.clone()),
                                    srv.display_title().to_owned(),
                                    srv.origin.clone(),
                                    at,
                                    rt_opt,
                                ));
                            }
                        }
                    }
                    list
                };

                let dlg = adw::AlertDialog::new(
                    Some("Create Organization"),
                    Some("Create an E2EE organization vault with role-based access control."),
                );
                let f = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                let srv_dd_opt = if targets.len() > 1 {
                    let lbls: Vec<&str> = targets.iter().map(|t| t.1.as_str()).collect();
                    let dd = gtk4::DropDown::from_strings(&lbls);
                    f.append(&dd);
                    Some(dd)
                } else {
                    None
                };
                let name_e = gtk4::Entry::new();
                name_e.set_placeholder_text(Some("Organization name (e.g. Acme Ops)"));
                let slug_e = gtk4::Entry::new();
                slug_e.set_placeholder_text(Some("Slug (optional, e.g. acme-ops)"));
                f.append(&name_e);
                f.append(&slug_e);
                dlg.set_extra_child(Some(&f));
                dlg.add_response("cancel", "Cancel");
                dlg.add_response("create", "Create Org");
                dlg.set_response_appearance("create", adw::ResponseAppearance::Suggested);
                let st_c = Rc::clone(&st_o);
                let sw_c = Rc::clone(&sw_o);
                let org_c = Rc::clone(&org_o);
                let sync_c = Rc::clone(&run_sync);
                let toast_c = Rc::clone(&toast_o);
                dlg.connect_response(None, move |_, resp| {
                    if resp != "create" {
                        return;
                    }
                    let nm = name_e.text().trim().to_owned();
                    if nm.is_empty() {
                        return;
                    }
                    let slug_raw = slug_e.text().trim().to_owned();
                    let slug_src = if slug_raw.is_empty() {
                        nm.to_lowercase()
                    } else {
                        slug_raw.to_lowercase()
                    };
                    let slug = slug_src
                        .split(|c: char| !c.is_ascii_alphanumeric())
                        .filter(|p| !p.is_empty())
                        .collect::<Vec<_>>()
                        .join("-");
                    if slug.len() < 2 {
                        toast_c("Organization slug must be at least 2 characters");
                        return;
                    }
                    let t_idx = srv_dd_opt
                        .as_ref()
                        .and_then(|dd| usize::try_from(dd.selected()).ok())
                        .unwrap_or(0);
                    let Some((sid_opt, slbl, orig, tk, rf)) = targets.get(t_idx).cloned() else {
                        return;
                    };
                    let nm_c = nm.clone();
                    let sid_thread = sid_opt.clone();
                    let slbl_thread = sid_opt.as_ref().map(|_| slbl.clone());
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let res = tokio::runtime::Runtime::new().map_or_else(
                            |e| Err(e.to_string()),
                            |rt| {
                                rt.block_on(LinuxWorkbenchState::create_cloud_org(
                                    &orig,
                                    &tk,
                                    rf.as_deref(),
                                    &nm_c,
                                    &slug,
                                    sid_thread.as_deref(),
                                    slbl_thread.as_deref(),
                                ))
                                .map_err(|e| e.to_string())
                            },
                        );
                        let _ = tx.send(res);
                    });
                    let st_r = Rc::clone(&st_c);
                    let sw_r = Rc::clone(&sw_c);
                    let org_r = Rc::clone(&org_c);
                    let sc = Rc::clone(&sync_c);
                    let tc = Rc::clone(&toast_c);
                    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                        match rx.try_recv() {
                            Ok(Ok((created_org, rot_access, rot_refresh))) => {
                                {
                                    let mut s = st_r.borrow_mut();
                                    if let Some(next_tok) = rot_access {
                                        if let Some(ref sid) = sid_opt {
                                            let _ = s.sign_in_linked_server_tokens(
                                                sid,
                                                &next_tok,
                                                rot_refresh.as_deref(),
                                            );
                                        } else {
                                            let next_ref =
                                                rot_refresh.or_else(|| s.refresh_token.clone());
                                            s.set_cloud_tokens(&next_tok, next_ref.as_deref());
                                        }
                                    }
                                    if !created_org.id.is_empty() {
                                        s.orgs.retain(|o| {
                                            !(o.id == created_org.id
                                                && o.server_id == created_org.server_id)
                                        });
                                        s.orgs.push(created_org);
                                    }
                                }
                                sw_r();
                                org_r();
                                tc(&format!("Created organization '{nm}'"));
                                sc();
                                gtk4::glib::ControlFlow::Break
                            }
                            Ok(Err(e)) => {
                                tc(&format!("Create org failed: {e}"));
                                gtk4::glib::ControlFlow::Break
                            }
                            Err(std::sync::mpsc::TryRecvError::Empty) => {
                                gtk4::glib::ControlFlow::Continue
                            }
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                gtk4::glib::ControlFlow::Break
                            }
                        }
                    });
                });
                dlg.present(Some(&win_o));
            });
        }
        // Wire + Team button (routes automatically to the selected org's owning server)
        {
            let st_t = Rc::clone(&state);
            let win_t = window.clone();
            let run_sync = Rc::clone(&trigger_cloud_sync);
            let sw_t = Rc::clone(&rebuild_vault_switcher);
            let org_t = Rc::clone(&render_orgs_page);
            let toast_t = Rc::clone(&show_toast);
            teams_new_btn.connect_clicked(move |_| {
                let (has_token, orgs_list, teams_list) = {
                    let s = st_t.borrow();
                    (
                        s.access_token.is_some(),
                        s.orgs.clone(),
                        s.teams.clone(),
                    )
                };
                if !has_token {
                    toast_t("Sign in first to create a nested team");
                    return;
                }
                if orgs_list.is_empty() {
                    toast_t("Create or join an organization first");
                    return;
                }
                let dlg = adw::AlertDialog::new(
                    Some("Create Nested Team"),
                    Some("Organize hosts and credentials into nested team vaults."),
                );
                let f = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                let org_labels: Vec<String> = orgs_list
                    .iter()
                    .map(|o| match &o.server_label {
                        Some(sl) if o.server_id.is_some() => format!("{} ({sl})", o.name),
                        _ => o.name.clone(),
                    })
                    .collect();
                let org_refs: Vec<&str> = org_labels.iter().map(String::as_str).collect();
                let org_dd = gtk4::DropDown::from_strings(&org_refs);
                let mut parent_labels: Vec<String> = vec!["(Top-level team)".to_owned()];
                for tm in &teams_list {
                    parent_labels.push(format!("Parent: {}", tm.name));
                }
                let parent_refs: Vec<&str> = parent_labels.iter().map(String::as_str).collect();
                let parent_dd = gtk4::DropDown::from_strings(&parent_refs);
                let name_e = gtk4::Entry::new();
                name_e.set_placeholder_text(Some("Team name (e.g. Platform SRE)"));
                f.append(&org_dd);
                f.append(&parent_dd);
                f.append(&name_e);
                dlg.set_extra_child(Some(&f));
                dlg.add_response("cancel", "Cancel");
                dlg.add_response("create", "Create Team");
                dlg.set_response_appearance("create", adw::ResponseAppearance::Suggested);
                let st_c = Rc::clone(&st_t);
                let sw_c = Rc::clone(&sw_t);
                let org_c = Rc::clone(&org_t);
                let sync_c = Rc::clone(&run_sync);
                let toast_c = Rc::clone(&toast_t);
                dlg.connect_response(None, move |_, resp| {
                    if resp != "create" {
                        return;
                    }
                    let nm = name_e.text().trim().to_owned();
                    if nm.is_empty() {
                        return;
                    }
                    let org_idx = usize::try_from(org_dd.selected()).unwrap_or(0);
                    let Some(org) = orgs_list.get(org_idx) else {
                        return;
                    };
                    let parent_id = usize::try_from(parent_dd.selected())
                        .ok()
                        .and_then(|i| i.checked_sub(1))
                        .and_then(|i| teams_list.get(i))
                        .filter(|t| {
                            t.organization_id == org.id && t.server_id == org.server_id
                        })
                        .map(|t| t.id.clone());
                    let slug = nm
                        .to_lowercase()
                        .split(|c: char| !c.is_ascii_alphanumeric())
                        .filter(|p| !p.is_empty())
                        .collect::<Vec<_>>()
                        .join("-");
                    if slug.len() < 2 {
                        toast_c("Team slug must be at least 2 characters");
                        return;
                    }
                    let (orig, tk_opt, rf) = {
                        let s = st_c.borrow();
                        if let Some(ref sid) = org.server_id {
                            let (at, rt) = s.linked_server_tokens(sid);
                            let server_orig = org
                                .server_origin
                                .clone()
                                .or_else(|| {
                                    s.linked_servers
                                        .iter()
                                        .find(|x| &x.id == sid)
                                        .map(|x| x.origin.clone())
                                })
                                .unwrap_or_else(|| s.server_origin.clone());
                            (server_orig, at, rt)
                        } else {
                            (
                                s.server_origin.clone(),
                                s.access_token.clone(),
                                s.refresh_token.clone(),
                            )
                        }
                    };
                    let Some(tk) = tk_opt else {
                        toast_c("Sign in to this organization's server first");
                        return;
                    };
                    let oid = org.id.clone();
                    let sid_opt = org.server_id.clone();
                    let slbl_opt = org.server_label.clone();
                    let sid_thread = sid_opt.clone();
                    let nm_c = nm.clone();
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let res = tokio::runtime::Runtime::new().map_or_else(
                            |e| Err(e.to_string()),
                            |rt| {
                                rt.block_on(LinuxWorkbenchState::create_cloud_team(
                                    &orig,
                                    &tk,
                                    rf.as_deref(),
                                    &oid,
                                    &nm_c,
                                    &slug,
                                    parent_id.as_deref(),
                                    sid_thread.as_deref(),
                                    slbl_opt.as_deref(),
                                ))
                                .map_err(|e| e.to_string())
                            },
                        );
                        let _ = tx.send(res);
                    });
                    let st_r = Rc::clone(&st_c);
                    let sw_r = Rc::clone(&sw_c);
                    let org_r = Rc::clone(&org_c);
                    let sc = Rc::clone(&sync_c);
                    let tc = Rc::clone(&toast_c);
                    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                        match rx.try_recv() {
                            Ok(Ok((created_team, rot_access, rot_refresh))) => {
                                {
                                    let mut s = st_r.borrow_mut();
                                    if let Some(next_tok) = rot_access {
                                        if let Some(ref sid) = sid_opt {
                                            let _ = s.sign_in_linked_server_tokens(
                                                sid,
                                                &next_tok,
                                                rot_refresh.as_deref(),
                                            );
                                        } else {
                                            let next_ref =
                                                rot_refresh.or_else(|| s.refresh_token.clone());
                                            s.set_cloud_tokens(&next_tok, next_ref.as_deref());
                                        }
                                    }
                                    if !created_team.id.is_empty() {
                                        s.teams.retain(|t| {
                                            !(t.id == created_team.id
                                                && t.server_id == created_team.server_id)
                                        });
                                        s.teams.push(created_team);
                                    }
                                }
                                sw_r();
                                org_r();
                                tc(&format!("Created team '{nm}'"));
                                sc();
                                gtk4::glib::ControlFlow::Break
                            }
                            Ok(Err(e)) => {
                                tc(&format!("Create team failed: {e}"));
                                gtk4::glib::ControlFlow::Break
                            }
                            Err(std::sync::mpsc::TryRecvError::Empty) => {
                                gtk4::glib::ControlFlow::Continue
                            }
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                gtk4::glib::ControlFlow::Break
                            }
                        }
                    });
                });
                dlg.present(Some(&win_t));
            });
        }
        // Wire sidebar Sync Now & Sign Out buttons
        {
            let st_sn = Rc::clone(&state);
            let run_sync = Rc::clone(&trigger_cloud_sync);
            let si_btn = sign_in_btn.clone();
            sync_now_btn.connect_clicked(move |_| {
                let needs_signin = {
                    let s = st_sn.borrow();
                    s.sync_session_expired && s.refresh_token.is_none()
                };
                if needs_signin {
                    si_btn.emit_clicked();
                } else {
                    run_sync();
                }
            });
        }
        {
            let st_so = Rc::clone(&state);
            let u_lbl = user_lbl.clone();
            let u_sub = user_sub_lbl.clone();
            let so_btn = sign_out_btn.clone();
            let sn_btn = sync_now_btn.clone();
            let sw_fn = Rc::clone(&rebuild_vault_switcher);
            let org_fn = Rc::clone(&render_orgs_page);
            let host_fn = Rc::clone(&render_hosts_fn);
            let toast_so = Rc::clone(&show_toast);
            sign_out_btn.connect_clicked(move |_| {
                st_so.borrow_mut().sign_out();
                u_lbl.set_text("Not signed in");
                u_sub.set_text("Local Vault");
                so_btn.set_visible(false);
                sn_btn.set_visible(false);
                sw_fn();
                org_fn();
                host_fn("");
                toast_so("Signed out of TermBase Cloud");
            });
        }
        {
            let run_sync = Rc::clone(&trigger_cloud_sync);
            gtk4::glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
                run_sync();
            });
        }
        {
            let st_bg = Rc::clone(&state);
            let run_sync = Rc::clone(&trigger_cloud_sync);
            gtk4::glib::timeout_add_seconds_local(45, move || {
                let should_sync = {
                    let s = st_bg.borrow();
                    s.access_token.is_some() && !s.sync_session_expired
                };
                if should_sync {
                    run_sync();
                }
                gtk4::glib::ControlFlow::Continue
            });
        }

        // Wire 2026 Account & Cloud Sync modal (frameless adw::Dialog matching macOS & Windows 1:1 — brand mark, Google G icon, top-right ×)
        {
            let state_acct = Rc::clone(&state);
            let win_acct = window.clone();
            let status_lbl = ota_status.clone();
            let sync_trigger = Rc::clone(&trigger_cloud_sync);
            let toast_acct = Rc::clone(&show_toast);
            sign_in_btn.connect_clicked(move |_| {
                let dialog = adw::Dialog::builder().content_width(420).build();

                let outer = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
                outer.set_margin_top(16);
                outer.set_margin_bottom(18);
                outer.set_margin_start(22);
                outer.set_margin_end(22);

                let top_close_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
                let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
                spacer.set_hexpand(true);
                let x_btn = gtk4::Button::from_icon_name("window-close-symbolic");
                x_btn.add_css_class("circular");
                x_btn.add_css_class("flat");
                x_btn.set_tooltip_text(Some("Close (Esc)"));
                {
                    let d = dialog.clone();
                    x_btn.connect_clicked(move |_| {
                        d.close();
                    });
                }
                top_close_row.append(&spacer);
                top_close_row.append(&x_btn);
                outer.append(&top_close_row);

                let hero = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                hero.set_halign(gtk4::Align::Center);
                let mark = build_termbase_app_mark(48);
                mark.set_halign(gtk4::Align::Center);
                hero.append(&mark);
                let title_lbl = gtk4::Label::new(Some("Sign in to TermBase"));
                title_lbl.add_css_class("title-2");
                hero.append(&title_lbl);
                let subtitle = gtk4::Label::new(Some(
                    "Sync encrypted hosts, SSH keys, and team vaults across all your devices.",
                ));
                subtitle.add_css_class("tb-auth-sub");
                subtitle.set_wrap(true);
                subtitle.set_justify(gtk4::Justification::Center);
                hero.append(&subtitle);
                outer.append(&hero);

                let oauth_status = gtk4::Label::new(None);
                oauth_status.add_css_class("tb-muted");
                oauth_status.set_wrap(true);
                oauth_status.set_visible(false);

                let launch_pkce = {
                    let st = Rc::clone(&state_acct);
                    let run_sync = Rc::clone(&sync_trigger);
                    let toast_c = Rc::clone(&toast_acct);
                    let o_lbl = oauth_status.clone();
                    let dlg_ref = dialog.clone();
                    Rc::new(move |provider: Option<&'static str>| {
                        let origin = st.borrow().server_origin.clone();
                        o_lbl.set_visible(true);
                        o_lbl.set_text("Waiting for browser sign-in callback on 127.0.0.1…");
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let res = tokio::runtime::Runtime::new().map_or_else(
                                |e| Err(e.to_string()),
                                |rt| {
                                    rt.block_on(runtime::pkce_sign_in_loopback(&origin, provider))
                                        .map_err(|e| e.to_string())
                                },
                            );
                            let _ = tx.send(res);
                        });
                        let st2 = Rc::clone(&st);
                        let rs2 = Rc::clone(&run_sync);
                        let tc2 = Rc::clone(&toast_c);
                        let ol2 = o_lbl.clone();
                        let dl2 = dlg_ref.clone();
                        gtk4::glib::timeout_add_local(
                            std::time::Duration::from_millis(100),
                            move || match rx.try_recv() {
                                Ok(Ok(pair)) => {
                                    if st2
                                        .borrow_mut()
                                        .sign_in_with_tokens(
                                            &pair.access_token,
                                            pair.refresh_token.as_deref(),
                                        )
                                        .is_ok()
                                    {
                                        dl2.close();
                                        tc2("Signed in to TermBase Cloud");
                                        rs2();
                                    }
                                    gtk4::glib::ControlFlow::Break
                                }
                                Ok(Err(e)) => {
                                    ol2.set_text(&format!("Sign-in failed: {e}"));
                                    gtk4::glib::ControlFlow::Break
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {
                                    gtk4::glib::ControlFlow::Continue
                                }
                                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                    gtk4::glib::ControlFlow::Break
                                }
                            },
                        );
                    })
                };

                let google_inner = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                google_inner.set_halign(gtk4::Align::Center);
                google_inner.append(&build_google_logo_mark(16));
                google_inner.append(&gtk4::Label::new(Some("Continue with Google")));
                let google_btn = gtk4::Button::builder().child(&google_inner).build();
                google_btn.add_css_class("tb-btn-google");
                {
                    let lp = Rc::clone(&launch_pkce);
                    google_btn.connect_clicked(move |_| lp(Some("google")));
                }
                outer.append(&google_btn);

                let or_lbl = gtk4::Label::new(Some("or"));
                or_lbl.add_css_class("tb-muted");
                outer.append(&or_lbl);

                let email_inner = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let mail_ic = gtk4::Image::from_icon_name("mail-unread-symbolic");
                let mail_lbl = gtk4::Label::new(Some("Continue with Email or Passkey"));
                mail_lbl.set_hexpand(true);
                mail_lbl.set_xalign(0.0);
                let arr_ic = gtk4::Image::from_icon_name("go-next-symbolic");
                email_inner.append(&mail_ic);
                email_inner.append(&mail_lbl);
                email_inner.append(&arr_ic);
                let email_btn = gtk4::Button::builder().child(&email_inner).build();
                email_btn.add_css_class("tb-btn-neutral");
                {
                    let lp = Rc::clone(&launch_pkce);
                    email_btn.connect_clicked(move |_| lp(None));
                }
                outer.append(&email_btn);
                outer.append(&oauth_status);

                let register_link = gtk4::LinkButton::with_label(
                    "https://account.termbase.app/?mode=register",
                    "New to TermBase? Create a free account",
                );
                outer.append(&register_link);

                let tok_expander = gtk4::Expander::new(Some("Paste desktop token from web portal"));
                let tok_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                let tok_entry = gtk4::PasswordEntry::new();
                tok_entry.set_hexpand(true);
                tok_entry.set_placeholder_text(Some("Paste bearer token…"));
                let tok_apply = gtk4::Button::with_label("Connect");
                tok_apply.add_css_class("tb-btn-primary");
                {
                    let st = Rc::clone(&state_acct);
                    let entry = tok_entry.clone();
                    let run_sync = Rc::clone(&sync_trigger);
                    let dlg_ref = dialog.clone();
                    tok_apply.connect_clicked(move |_| {
                        let pasted = entry.text().to_string();
                        if st.borrow_mut().sign_in_with_token(&pasted).is_ok() {
                            dlg_ref.close();
                            run_sync();
                        }
                    });
                }
                tok_row.append(&tok_entry);
                tok_row.append(&tok_apply);
                tok_expander.set_child(Some(&tok_row));
                outer.append(&tok_expander);

                let expander = gtk4::Expander::new(Some("Self-hosted server"));
                let sh_col = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
                let sh_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                let origin_entry = gtk4::Entry::new();
                origin_entry.set_hexpand(true);
                origin_entry.set_placeholder_text(Some("https://termbase.company.internal"));
                origin_entry.set_text(&state_acct.borrow().server_origin);
                let connect_btn = gtk4::Button::with_label("Save");
                connect_btn.add_css_class("tb-btn-primary");
                {
                    let st = Rc::clone(&state_acct);
                    let entry = origin_entry.clone();
                    let lbl = status_lbl.clone();
                    let toast_c = Rc::clone(&toast_acct);
                    connect_btn.connect_clicked(move |_| {
                        let url = entry.text().trim().trim_end_matches('/').to_owned();
                        if st.borrow_mut().switch_origin(&url) {
                            lbl.set_text(&format!("Server: {url}"));
                            toast_c(&format!("Switched origin to {url}"));
                        } else {
                            toast_c("Origin must start with https:// (or http://127.0.0.1)");
                        }
                    });
                }
                sh_row.append(&origin_entry);
                sh_row.append(&connect_btn);
                let reset_btn = gtk4::Button::with_label("Reset to TermBase Cloud");
                reset_btn.add_css_class("tb-btn-neutral");
                {
                    let st = Rc::clone(&state_acct);
                    let entry = origin_entry.clone();
                    let toast_c = Rc::clone(&toast_acct);
                    reset_btn.connect_clicked(move |_| {
                        let default_orig = tb_core::DEFAULT_CLOUD_API_ORIGIN;
                        if st.borrow_mut().switch_origin(default_orig) {
                            entry.set_text(default_orig);
                            toast_c("Reset to TermBase Cloud (api.termbase.app)");
                        }
                    });
                }
                sh_col.append(&sh_row);
                sh_col.append(&reset_btn);
                expander.set_child(Some(&sh_col));
                outer.append(&expander);

                let enc_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                enc_row.set_halign(gtk4::Align::Center);
                enc_row.append(&gtk4::Image::from_icon_name("security-high-symbolic"));
                let enc_lbl = gtk4::Label::new(Some("End-to-end encrypted · Built by Pixel Haven"));
                enc_lbl.add_css_class("tb-muted");
                enc_row.append(&enc_lbl);
                outer.append(&enc_row);

                dialog.set_child(Some(&outer));
                dialog.present(Some(&win_acct));
            });
        }

        // Wire Floating Spotlight Command Palette (Ctrl+K — frameless adw::Dialog matching macOS & Windows 1:1, NO bottom Close button!)
        let open_mcp_slot: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
        let open_palette_fn: RefreshFn = {
            let st_p = Rc::clone(&state);
            let win_p = window.clone();
            let open_t_p = Rc::clone(&open_term_tab_fn);
            let host_ed_p = Rc::clone(&open_host_editor);
            let ai_p = Rc::clone(&open_ai_slot);
            let mcp_p = Rc::clone(&open_mcp_slot);
            let sb_p = sidebar.clone();
            let imp_p = import_btn.clone();
            let acct_p = sign_in_btn.clone();
            let th_p = theme_btn.clone();
            let ota_p = ota_btn.clone();
            let sync_p = sync_now_btn.clone();
            Rc::new(move || {
                let dlg = adw::Dialog::builder().content_width(540).build();

                let root_v = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
                let hdr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                hdr_row.set_margin_top(12);
                hdr_row.set_margin_bottom(10);
                hdr_row.set_margin_start(14);
                hdr_row.set_margin_end(14);
                let q_entry = gtk4::SearchEntry::new();
                q_entry.set_hexpand(true);
                q_entry.set_placeholder_text(Some("Search hosts, actions, or commands…"));
                let esc_pill = gtk4::Label::new(Some("ESC"));
                esc_pill.add_css_class("tb-muted");
                hdr_row.append(&q_entry);
                hdr_row.append(&esc_pill);
                root_v.append(&hdr_row);
                root_v.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));

                let results_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
                results_box.set_margin_top(8);
                results_box.set_margin_bottom(8);
                results_box.set_margin_start(10);
                results_box.set_margin_end(10);
                let sc = gtk4::ScrolledWindow::builder()
                    .min_content_height(280)
                    .max_content_height(380)
                    .child(&results_box)
                    .build();
                root_v.append(&sc);
                root_v.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));

                let hint_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                hint_bar.set_margin_top(6);
                hint_bar.set_margin_bottom(8);
                hint_bar.set_margin_start(14);
                hint_bar.set_margin_end(14);
                let l_hint = gtk4::Label::new(Some("Click to open"));
                l_hint.add_css_class("tb-muted");
                l_hint.set_hexpand(true);
                l_hint.set_xalign(0.0);
                let r_hint = gtk4::Label::new(Some("Esc to dismiss"));
                r_hint.add_css_class("tb-muted");
                hint_bar.append(&l_hint);
                hint_bar.append(&r_hint);
                root_v.append(&hint_bar);

                let hosts_snap: Vec<Host> = {
                    let s = st_p.borrow();
                    s.doc
                        .hosts
                        .iter()
                        .filter(|h| s.matches_active_vault(&h.vault_id))
                        .cloned()
                        .collect()
                };

                let populate = {
                    let rb = results_box.clone();
                    let dlg_c = dlg.clone();
                    let ot = Rc::clone(&open_t_p);
                    let hed = Rc::clone(&host_ed_p);
                    let aic = Rc::clone(&ai_p);
                    let mcpc = Rc::clone(&mcp_p);
                    let sbc = sb_p.clone();
                    let impc = imp_p.clone();
                    let acctc = acct_p.clone();
                    let thc = th_p.clone();
                    let ota_p_c = ota_p.clone();
                    let sync_p_c = sync_p.clone();
                    let hs = hosts_snap.clone();
                    Rc::new(move |query: &str| {
                        while let Some(c) = rb.first_child() {
                            rb.remove(&c);
                        }
                        let q = query.trim().to_lowercase();
                        for h in &hs {
                            if !q.is_empty()
                                && !h.label.to_lowercase().contains(&q)
                                && !h.address.to_lowercase().contains(&q)
                            {
                                continue;
                            }
                            let inner = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                            let ic = gtk4::Image::from_icon_name(if h.protocol == Protocol::Rdp {
                                "video-display-symbolic"
                            } else {
                                "utilities-terminal-symbolic"
                            });
                            let lbl = gtk4::Label::new(Some(&format!(
                                "{}  ({:?} · {})",
                                h.label, h.protocol, h.address
                            )));
                            lbl.set_hexpand(true);
                            lbl.set_xalign(0.0);
                            inner.append(&ic);
                            inner.append(&lbl);
                            let b = gtk4::Button::builder().child(&inner).build();
                            b.add_css_class("tb-nav-btn");
                            let hc = h.clone();
                            let ot_i = Rc::clone(&ot);
                            let dc = dlg_c.clone();
                            b.connect_clicked(move |_| {
                                dc.close();
                                ot_i(Some(hc.clone()), None, None);
                            });
                            rb.append(&b);
                        }
                        let actions: [(&str, &str, &str, &str); 10] = [
                            ("shell", "utilities-terminal-symbolic", "New Local Shell", "Ctrl+T"),
                            ("host", "list-add-symbolic", "New Host Connection", "Ctrl+N"),
                            ("import", "document-open-symbolic", "Import Connections…", "Ctrl+Shift+I"),
                            ("ai", "starred-symbolic", "AI Shell Composer", "Ctrl+Shift+K"),
                            ("mcp", "network-workgroup-symbolic", "AI Agents & MCP Server…", ""),
                            ("sidebar", "sidebar-show-symbolic", "Toggle Side Panel", "Ctrl+B"),
                            ("account", "avatar-default-symbolic", "Account & Cloud Sync", "Ctrl+,"),
                            ("sync", "view-refresh-symbolic", "Sync Vaults Now", ""),
                            ("theme", "weather-clear-symbolic", "Switch Appearance", ""),
                            ("updates", "software-update-available-symbolic", "Check for Software Updates", ""),
                        ];
                        for (key, icon_name, label, shortcut) in actions {
                            if !q.is_empty() && !label.to_lowercase().contains(&q) {
                                continue;
                            }
                            let inner = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                            inner.append(&gtk4::Image::from_icon_name(icon_name));
                            let lbl = gtk4::Label::new(Some(label));
                            lbl.set_hexpand(true);
                            lbl.set_xalign(0.0);
                            inner.append(&lbl);
                            if !shortcut.is_empty() {
                                let sc_lbl = gtk4::Label::new(Some(shortcut));
                                sc_lbl.add_css_class("tb-muted");
                                inner.append(&sc_lbl);
                            }
                            let b = gtk4::Button::builder().child(&inner).build();
                            b.add_css_class("tb-nav-btn");
                            let dc = dlg_c.clone();
                            let ot_i = Rc::clone(&ot);
                            let hed_i = Rc::clone(&hed);
                            let ai_i = Rc::clone(&aic);
                            let mcp_i = Rc::clone(&mcpc);
                            let sb_i = sbc.clone();
                            let imp_i = impc.clone();
                            let acct_i = acctc.clone();
                            let th_i = thc.clone();
                            let ota_i = ota_p_c.clone();
                            let sync_i = sync_p_c.clone();
                            b.connect_clicked(move |_| {
                                dc.close();
                                match key {
                                    "shell" => ot_i(None, None, None),
                                    "host" => {
                                        if let Some(f) = hed_i.borrow().as_ref() {
                                            f(None, Protocol::Ssh);
                                        }
                                    }
                                    "import" => imp_i.emit_clicked(),
                                    "ai" => {
                                        if let Some(f) = ai_i.borrow().as_ref() {
                                            f();
                                        }
                                    }
                                    "mcp" => {
                                        if let Some(f) = mcp_i.borrow().as_ref() {
                                            f();
                                        }
                                    }
                                    "sidebar" => sb_i.set_visible(!sb_i.is_visible()),
                                    "account" => acct_i.emit_clicked(),
                                    "sync" => sync_i.emit_clicked(),
                                    "theme" => th_i.emit_clicked(),
                                    "updates" => ota_i.emit_clicked(),
                                    _ => {}
                                }
                            });
                            rb.append(&b);
                        }
                    })
                };
                populate("");
                {
                    let pop_c = Rc::clone(&populate);
                    q_entry.connect_search_changed(move |e| pop_c(&e.text()));
                }
                dlg.set_child(Some(&root_v));
                dlg.present(Some(&win_p));
                q_entry.grab_focus();
            })
        };
        {
            let op = Rc::clone(&open_palette_fn);
            palette_btn.connect_clicked(move |_| op());
        }

        // Wire Inline AI Shell Composer (Ctrl+Shift+K, 5 providers, encrypted BYOK storage, Safe Mode execution)
        let open_ai_fn: RefreshFn = {
            let st_a = Rc::clone(&state);
            let win_a = window.clone();
            let tabs_a = Rc::clone(&open_tabs);
            let active_a = Rc::clone(&active_tab_id);
            let open_t_a = Rc::clone(&open_term_tab_fn);
            let disp_a = Rc::clone(&dispatch_cmd_fn);
            let toast_a = Rc::clone(&show_toast);
            Rc::new(move || {
                let dlg = adw::AlertDialog::new(
                    Some("Inline AI Shell Composer"),
                    Some("Every generated command is checked by tb-safemode before execution."),
                );
                dlg.add_response("close", "Close");
                dlg.set_close_response("close");

                let box_v = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                box_v.set_width_request(460);

                let prov_dd = gtk4::DropDown::from_strings(&[
                    "TermBase Cloud (Cloudflare AI Relay)",
                    "OpenAI (API Key)",
                    "Google Gemini (API Key)",
                    "Anthropic Claude (API Key)",
                    "Local Ollama / OpenAI-Compatible URL",
                ]);
                let key_e = gtk4::PasswordEntry::new();
                key_e.set_placeholder_text(Some("API key or Ollama Base URL (saved encrypted)"));
                let prov_keys = ["cloudflare", "openai", "gemini", "claude", "ollama"];
                {
                    let st_k = Rc::clone(&st_a);
                    let ke = key_e.clone();
                    prov_dd.connect_selected_notify(move |dd| {
                        let idx = usize::try_from(dd.selected()).unwrap_or(0);
                        let pk = prov_keys.get(idx).copied().unwrap_or("cloudflare");
                        let saved = st_k.borrow().load_ai_secret(pk).unwrap_or_default();
                        ke.set_text(&saved);
                    });
                }

                let prompt_e = gtk4::Entry::new();
                prompt_e.set_placeholder_text(Some(
                    "Describe what you want to run (e.g. find top 10 largest log files)",
                ));
                let compose_btn = gtk4::Button::with_label("Generate Command");
                compose_btn.add_css_class("tb-btn-ai");

                let status_l = gtk4::Label::new(None);
                status_l.set_xalign(0.0);
                status_l.set_wrap(true);
                status_l.add_css_class("tb-muted");

                let result_cmd_e = gtk4::Entry::new();
                result_cmd_e.set_placeholder_text(Some("Generated command appears here…"));
                let explain_l = gtk4::Label::new(None);
                explain_l.set_xalign(0.0);
                explain_l.set_wrap(true);

                let act_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let copy_b = gtk4::Button::with_label("Copy");
                copy_b.add_css_class("tb-btn-neutral");
                let run_b = gtk4::Button::with_label("Run Through Safe Mode");
                run_b.add_css_class("tb-btn-primary");
                act_row.append(&copy_b);
                act_row.append(&run_b);

                {
                    let st_c = Rc::clone(&st_a);
                    let tabs_c = Rc::clone(&tabs_a);
                    let act_c = Rc::clone(&active_a);
                    let p_dd = prov_dd.clone();
                    let k_e = key_e.clone();
                    let pr_e = prompt_e.clone();
                    let st_l = status_l.clone();
                    let rc_e = result_cmd_e.clone();
                    let ex_l = explain_l.clone();
                    compose_btn.connect_clicked(move |btn| {
                        let prompt = pr_e.text().trim().to_owned();
                        if prompt.is_empty() {
                            st_l.set_text("Enter a prompt first.");
                            return;
                        }
                        let idx = usize::try_from(p_dd.selected()).unwrap_or(0);
                        let (provider, pk) = match idx {
                            1 => (tb_ai::AiProvider::OpenAi, "openai"),
                            2 => (tb_ai::AiProvider::Gemini, "gemini"),
                            3 => (tb_ai::AiProvider::Claude, "claude"),
                            4 => (tb_ai::AiProvider::Ollama, "ollama"),
                            _ => (tb_ai::AiProvider::CloudflareFreeRelay, "cloudflare"),
                        };
                        let secret_val = k_e.text().trim().to_owned();
                        if !secret_val.is_empty() {
                            let _ = st_c.borrow().save_ai_secret(pk, &secret_val);
                        }
                        let (origin, token) = {
                            let s = st_c.borrow();
                            (s.server_origin.clone(), s.access_token.clone())
                        };
                        let (api_key, base_url) = match provider {
                            tb_ai::AiProvider::CloudflareFreeRelay => (
                                token.map(zeroize::Zeroizing::new),
                                Some(origin),
                            ),
                            tb_ai::AiProvider::Ollama => (
                                None,
                                Some(if secret_val.is_empty() {
                                    "http://127.0.0.1:11434".to_owned()
                                } else {
                                    secret_val
                                }),
                            ),
                            _ => (
                                (!secret_val.is_empty()).then(|| zeroize::Zeroizing::new(secret_val)),
                                None,
                            ),
                        };
                        let active_id = act_c.borrow().clone();
                        let (env, sm_lvl) = tabs_c
                            .borrow()
                            .iter()
                            .find(|t| Some(t.id.as_str()) == active_id.as_deref())
                            .map_or((EnvironmentTier::Local, SafeModeLevel::Alert), |t| {
                                (t.env, t.safe_mode)
                            });

                        let cfg = tb_ai::AiRequestConfig {
                            provider,
                            api_key,
                            base_url,
                            model: None,
                        };
                        let req = tb_ai::ShellComposeRequest {
                            prompt,
                            target_os: "linux".to_owned(),
                            target_shell: "bash".to_owned(),
                            environment: env,
                            safe_mode_level: sm_lvl,
                            ai_policy: tb_core::AiPolicy::Always,
                            user_approved_context: true,
                        };
                        btn.set_sensitive(false);
                        st_l.set_text("Composing command…");
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let res = tokio::runtime::Runtime::new().map_or_else(
                                |e| Err(e.to_string()),
                                |rt| {
                                    rt.block_on(LinuxWorkbenchState::compose_ai(&cfg, &req))
                                        .map_err(|e| e.to_string())
                                },
                            );
                            let _ = tx.send(res);
                        });
                        let b_r = btn.clone();
                        let sl_r = st_l.clone();
                        let rc_r = rc_e.clone();
                        let ex_r = ex_l.clone();
                        gtk4::glib::timeout_add_local(
                            std::time::Duration::from_millis(80),
                            move || match rx.try_recv() {
                                Ok(Ok(resp)) => {
                                    b_r.set_sensitive(true);
                                    rc_r.set_text(&resp.command);
                                    ex_r.set_text(&resp.explanation);
                                    let risk_note = if resp.blocked_by_safemode {
                                        format!("⚠ Safe Mode Guarded ({:?})", resp.risk)
                                    } else {
                                        format!("✓ Safe ({:?})", resp.risk)
                                    };
                                    sl_r.set_text(&risk_note);
                                    gtk4::glib::ControlFlow::Break
                                }
                                Ok(Err(e)) => {
                                    b_r.set_sensitive(true);
                                    sl_r.set_text(&format!("AI error: {e}"));
                                    gtk4::glib::ControlFlow::Break
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {
                                    gtk4::glib::ControlFlow::Continue
                                }
                                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                    b_r.set_sensitive(true);
                                    gtk4::glib::ControlFlow::Break
                                }
                            },
                        );
                    });
                }

                {
                    let rc_e = result_cmd_e.clone();
                    let tc = Rc::clone(&toast_a);
                    copy_b.connect_clicked(move |btn| {
                        let cmd = rc_e.text().trim().to_owned();
                        if !cmd.is_empty() {
                            btn.clipboard().set_text(&cmd);
                            tc("Copied AI command");
                        }
                    });
                }
                {
                    let rc_e = result_cmd_e.clone();
                    let tabs_c = Rc::clone(&tabs_a);
                    let ot_c = Rc::clone(&open_t_a);
                    let dp_c = Rc::clone(&disp_a);
                    let dc = dlg.clone();
                    run_b.connect_clicked(move |_| {
                        let cmd = rc_e.text().trim().to_owned();
                        if cmd.is_empty() {
                            return;
                        }
                        dc.close();
                        if tabs_c.borrow().is_empty() {
                            ot_c(None, None, None);
                        }
                        dp_c(cmd);
                    });
                }

                box_v.append(&prov_dd);
                box_v.append(&key_e);
                box_v.append(&prompt_e);
                box_v.append(&compose_btn);
                box_v.append(&status_l);
                box_v.append(&result_cmd_e);
                box_v.append(&explain_l);
                box_v.append(&act_row);
                dlg.set_extra_child(Some(&box_v));
                dlg.present(Some(&win_a));
                prompt_e.grab_focus();
            })
        };
        *open_ai_slot.borrow_mut() = Some(Rc::clone(&open_ai_fn));
        {
            let oa = Rc::clone(&open_ai_fn);
            ai_btn.connect_clicked(move |_| oa());
        }

        // Wire AI Agents & Local MCP Server Setup dialog (1:1 parity with macOS & Windows — Zero Keychain Access)
        let open_mcp_fn: RefreshFn = {
            let win_m = window.clone();
            let toast_m = Rc::clone(&show_toast);
            Rc::new(move || {
                let bin_path = std::env::var("APPIMAGE")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| {
                        std::path::Path::new("/usr/bin/termbase")
                            .exists()
                            .then(|| "/usr/bin/termbase".to_owned())
                    })
                    .or_else(|| {
                        std::env::var("HOME").ok().and_then(|h| {
                            let p = format!("{h}/.local/bin/termbase");
                            std::path::Path::new(&p).exists().then_some(p)
                        })
                    })
                    .unwrap_or_else(|| "termbase".to_owned());

                let dlg = adw::Dialog::builder().content_width(640).build();
                let box_m = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
                box_m.set_margin_top(18);
                box_m.set_margin_bottom(18);
                box_m.set_margin_start(20);
                box_m.set_margin_end(20);

                let hdr_m = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let hdr_tcol = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
                hdr_tcol.set_hexpand(true);
                let hdr_t = gtk4::Label::new(Some("AI Agents & MCP Server"));
                hdr_t.set_xalign(0.0);
                hdr_t.add_css_class("title-3");
                let hdr_sub = gtk4::Label::new(Some("Let any MCP-compatible AI agent use your TermBase vaults, hosts, SSH, and SFTP."));
                hdr_sub.set_xalign(0.0);
                hdr_sub.add_css_class("tb-muted");
                hdr_tcol.append(&hdr_t);
                hdr_tcol.append(&hdr_sub);
                let close_x_m = gtk4::Button::from_icon_name("window-close-symbolic");
                close_x_m.add_css_class("flat");
                close_x_m.add_css_class("circular");
                {
                    let dc = dlg.clone();
                    close_x_m.connect_clicked(move |_| {
                        let _ = dc.close();
                    });
                }
                hdr_m.append(&hdr_tcol);
                hdr_m.append(&close_x_m);
                box_m.append(&hdr_m);

                let sec_banner = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
                sec_banner.add_css_class("tb-card");
                let sec_t = gtk4::Label::new(Some("Zero Keychain Access — Enforced in Rust Core"));
                sec_t.set_xalign(0.0);
                sec_t.add_css_class("heading");
                let sec_d = gtk4::Label::new(Some("Keychain entries, SSH private keys, passwords, passphrases, and OAuth tokens are NEVER exposed to MCP clients. SSH/SFTP commands authenticate locally inside TermBase and enforce Production Safe Mode."));
                sec_d.set_xalign(0.0);
                sec_d.set_wrap(true);
                sec_d.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
                sec_d.add_css_class("tb-muted");
                sec_banner.append(&sec_t);
                sec_banner.append(&sec_d);
                box_m.append(&sec_banner);

                let client_dd = gtk4::DropDown::from_strings(&[
                    "Claude Code",
                    "Claude Desktop",
                    "Cursor",
                    "Antigravity",
                    "Codex",
                    "VS Code",
                ]);
                let mutating_chk = gtk4::CheckButton::with_label(
                    "Allow non-destructive mutating commands (--allow-mutating)",
                );
                let hint_lbl = gtk4::Label::new(None);
                hint_lbl.add_css_class("tb-muted");
                hint_lbl.set_xalign(0.0);
                hint_lbl.set_wrap(true);
                hint_lbl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);

                let cfg_tv = gtk4::TextView::new();
                cfg_tv.set_editable(false);
                cfg_tv.set_monospace(true);
                cfg_tv.set_wrap_mode(gtk4::WrapMode::WordChar);
                let cfg_sc = gtk4::ScrolledWindow::builder()
                    .min_content_height(130)
                    .child(&cfg_tv)
                    .build();

                let refresh_cfg: Rc<dyn Fn()> = {
                    let dd = client_dd.clone();
                    let chk = mutating_chk.clone();
                    let hl = hint_lbl.clone();
                    let tv = cfg_tv.clone();
                    let bp = bin_path.clone();
                    Rc::new(move || {
                        let allow_mut = chk.is_active();
                        let args_json = if allow_mut {
                            "\"mcp\", \"serve\", \"--allow-mutating\""
                        } else {
                            "\"mcp\", \"serve\""
                        };
                        let args_cli = if allow_mut {
                            "mcp serve --allow-mutating"
                        } else {
                            "mcp serve"
                        };
                        let (hint, body) = match dd.selected() {
                            0 => (
                                "Run in your terminal to register globally for Claude Code:",
                                format!("claude mcp add termbase -- \"{bp}\" {args_cli}"),
                            ),
                            1 => (
                                "~/.config/Claude/claude_desktop_config.json",
                                format!(
                                    "{{\n  \"mcpServers\": {{\n    \"termbase\": {{\n      \"command\": \"{bp}\",\n      \"args\": [{args_json}]\n    }}\n  }}\n}}"
                                ),
                            ),
                            2 => (
                                "~/.cursor/mcp.json",
                                format!(
                                    "{{\n  \"mcpServers\": {{\n    \"termbase\": {{\n      \"command\": \"{bp}\",\n      \"args\": [{args_json}]\n    }}\n  }}\n}}"
                                ),
                            ),
                            3 => (
                                "~/.gemini/antigravity/mcp_config.json",
                                format!(
                                    "{{\n  \"mcpServers\": {{\n    \"termbase\": {{\n      \"command\": \"{bp}\",\n      \"args\": [{args_json}]\n    }}\n  }}\n}}"
                                ),
                            ),
                            4 => (
                                "~/.codex/config.toml",
                                format!(
                                    "[mcp_servers.termbase]\ncommand = \"{bp}\"\nargs = [{args_json}]"
                                ),
                            ),
                            _ => (
                                ".vscode/mcp.json",
                                format!(
                                    "{{\n  \"servers\": {{\n    \"termbase\": {{\n      \"type\": \"stdio\",\n      \"command\": \"{bp}\",\n      \"args\": [{args_json}]\n    }}\n  }}\n}}"
                                ),
                            ),
                        };
                        hl.set_text(hint);
                        tv.buffer().set_text(&body);
                    })
                };
                refresh_cfg();
                {
                    let rf = Rc::clone(&refresh_cfg);
                    client_dd.connect_selected_notify(move |_| rf());
                }
                {
                    let rf = Rc::clone(&refresh_cfg);
                    mutating_chk.connect_toggled(move |_| rf());
                }

                let tools_lbl = gtk4::Label::new(Some(
                    "Tools (14): list_vaults, list_groups, list_hosts, get_host, list_snippets, list_tunnels, list_workspaces, list_known_hosts, check_safemode, test_connection, ssh_exec, sftp_list, sftp_read, sftp_stat.\nBlocked always: Keychain, private keys, passwords, OAuth tokens, ai_policy=never, destructive commands.",
                ));
                tools_lbl.add_css_class("tb-muted");
                tools_lbl.set_xalign(0.0);
                tools_lbl.set_wrap(true);
                tools_lbl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);

                box_m.append(&client_dd);
                box_m.append(&mutating_chk);
                box_m.append(&hint_lbl);
                box_m.append(&cfg_sc);
                box_m.append(&tools_lbl);

                let ftr_m = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                ftr_m.set_halign(gtk4::Align::End);
                let done_m = gtk4::Button::with_label("Done");
                done_m.add_css_class("tb-btn-neutral");
                {
                    let dc = dlg.clone();
                    done_m.connect_clicked(move |_| {
                        let _ = dc.close();
                    });
                }
                let copy_m = gtk4::Button::with_label("Copy Setup Config");
                copy_m.add_css_class("tb-btn-primary");
                {
                    let tv_c = cfg_tv.clone();
                    let toast_c = Rc::clone(&toast_m);
                    let win_c = win_m.clone();
                    copy_m.connect_clicked(move |_| {
                        let buf = tv_c.buffer();
                        let txt = buf.text(&buf.start_iter(), &buf.end_iter(), false);
                        win_c.clipboard().set_text(txt.as_str());
                        toast_c("Copied MCP config to clipboard");
                    });
                }
                ftr_m.append(&done_m);
                ftr_m.append(&copy_m);
                box_m.append(&ftr_m);

                dlg.set_child(Some(&box_m));
                dlg.present(Some(&win_m));
            })
        };
        *open_mcp_slot.borrow_mut() = Some(Rc::clone(&open_mcp_fn));
        {
            let om = Rc::clone(&open_mcp_fn);
            mcp_btn.connect_clicked(move |_| om());
        }

        // Wire Global Keyboard Shortcuts matching macOS & Windows 1:1
        {
            let win_keys = gtk4::EventControllerKey::new();
            let sb_k = sidebar.clone();
            let ot_k = Rc::clone(&open_term_tab_fn);
            let hed_k = Rc::clone(&open_host_editor);
            let imp_k = import_btn.clone();
            let pal_k = Rc::clone(&open_palette_fn);
            let ai_k = Rc::clone(&open_ai_fn);
            let tabs_k = Rc::clone(&open_tabs);
            let act_k = Rc::clone(&active_tab_id);
            let cl_k = Rc::clone(&close_tab_fn);
            let v_btn_k = vaults_tab_btn.clone();
            let acct_k = sign_in_btn.clone();
            let win_k = window.clone();
            win_keys.connect_key_pressed(move |_, key, _, mods| {
                let ctrl = mods.contains(gtk4::gdk::ModifierType::CONTROL_MASK);
                let shift = mods.contains(gtk4::gdk::ModifierType::SHIFT_MASK);
                if !ctrl {
                    return gtk4::glib::Propagation::Proceed;
                }
                match key {
                    gtk4::gdk::Key::b | gtk4::gdk::Key::B if !shift => {
                        sb_k.set_visible(!sb_k.is_visible());
                        gtk4::glib::Propagation::Stop
                    }
                    gtk4::gdk::Key::t | gtk4::gdk::Key::T if !shift => {
                        ot_k(None, None, None);
                        gtk4::glib::Propagation::Stop
                    }
                    gtk4::gdk::Key::n | gtk4::gdk::Key::N if !shift => {
                        if let Some(f) = hed_k.borrow().as_ref() {
                            f(None, Protocol::Ssh);
                        }
                        gtk4::glib::Propagation::Stop
                    }
                    gtk4::gdk::Key::i | gtk4::gdk::Key::I if shift => {
                        imp_k.emit_clicked();
                        gtk4::glib::Propagation::Stop
                    }
                    gtk4::gdk::Key::k | gtk4::gdk::Key::K if shift => {
                        ai_k();
                        gtk4::glib::Propagation::Stop
                    }
                    gtk4::gdk::Key::k | gtk4::gdk::Key::K => {
                        pal_k();
                        gtk4::glib::Propagation::Stop
                    }
                    gtk4::gdk::Key::d | gtk4::gdk::Key::D if !shift => {
                        let cur = act_k.borrow().clone();
                        let toggle = tabs_k
                            .borrow()
                            .iter()
                            .find(|t| Some(t.id.as_str()) == cur.as_deref())
                            .map(|t| Rc::clone(&t.split_toggle));
                        if let Some(f) = toggle {
                            f();
                            return gtk4::glib::Propagation::Stop;
                        }
                        gtk4::glib::Propagation::Proceed
                    }
                    gtk4::gdk::Key::_1 if !shift => {
                        v_btn_k.emit_clicked();
                        gtk4::glib::Propagation::Stop
                    }
                    gtk4::gdk::Key::comma if !shift => {
                        acct_k.emit_clicked();
                        gtk4::glib::Propagation::Stop
                    }
                    gtk4::gdk::Key::w | gtk4::gdk::Key::W if !shift => {
                        let cur = act_k.borrow().clone();
                        if let Some(tid) = cur {
                            cl_k(&tid);
                        } else {
                            win_k.close();
                        }
                        gtk4::glib::Propagation::Stop
                    }
                    _ => gtk4::glib::Propagation::Proceed,
                }
            });
            window.add_controller(win_keys);
        }

        // Window Close Confirmation & Guaranteed Hook/Tunnel/Session Teardown Guard
        {
            let allow_close_cl = Rc::clone(&allow_close);
            let tabs_cl = Rc::clone(&open_tabs);
            let tun_cl = Rc::clone(&active_tunnels);
            let hooks_cl = Rc::clone(&hook_ledger);
            let rdp_cl = Rc::clone(&active_rdp);
            let win_cl = window.clone();
            window.connect_close_request(move |_| {
                if allow_close_cl.get() {
                    return gtk4::glib::Propagation::Proceed;
                }
                let remote_count = tabs_cl.borrow().iter().filter(|t| t.is_remote).count();
                let tunnel_count = tun_cl.borrow().len();
                let has_rdp = rdp_cl.borrow().is_some();
                if remote_count == 0 && tunnel_count == 0 && !has_rdp {
                    for tab in tabs_cl.borrow_mut().drain(..) {
                        tab.primary_pane.shutdown();
                        if let Some(sp) = tab.split_pane.borrow().as_ref() {
                            sp.shutdown();
                        }
                    }
                    hooks_cl.borrow_mut().teardown_all();
                    return gtk4::glib::Propagation::Proceed;
                }
                let msg = format!(
                    "You have {remote_count} active remote terminal(s), {tunnel_count} live tunnel(s){}. Closing will cleanly disconnect sessions and run post-disconnect hooks.",
                    if has_rdp { ", and an active RDP session" } else { "" }
                );
                let dlg = adw::AlertDialog::new(Some("Close TermBase?"), Some(&msg));
                dlg.add_response("cancel", "Keep Open");
                dlg.add_response("quit", "Disconnect & Close");
                dlg.set_response_appearance("quit", adw::ResponseAppearance::Destructive);
                let ac = Rc::clone(&allow_close_cl);
                let tabs_d = Rc::clone(&tabs_cl);
                let tun_d = Rc::clone(&tun_cl);
                let hooks_d = Rc::clone(&hooks_cl);
                let rdp_d = Rc::clone(&rdp_cl);
                let w_d = win_cl.clone();
                dlg.connect_response(None, move |_, resp| {
                    if resp == "quit" {
                        for (_, h) in tun_d.borrow_mut().drain() {
                            h.stop();
                        }
                        for tab in tabs_d.borrow_mut().drain(..) {
                            tab.primary_pane.shutdown();
                            if let Some(sp) = tab.split_pane.borrow().as_ref() {
                                sp.shutdown();
                            }
                        }
                        *rdp_d.borrow_mut() = None;
                        hooks_d.borrow_mut().teardown_all();
                        ac.set(true);
                        w_d.close();
                    }
                });
                dlg.present(Some(&win_cl));
                gtk4::glib::Propagation::Stop
            });
        }

        // Wire Import… button (auto-detects Termius, OpenSSH, PuTTY, MobaXterm, Tabby, SecureCRT, Royal TSX, mRemoteNG, Electerm, iTerm2, .rdp)
        {
            let state_imp = Rc::clone(&state);
            let render = Rc::clone(&render_hosts_fn);
            let win_ref = window.clone();
            let status_lbl = ota_status.clone();
            import_btn.connect_clicked(move |_| {
                let dialog = gtk4::FileDialog::builder()
                    .title("Import Connections (OpenSSH, PuTTY, MobaXterm, Tabby, SecureCRT, Royal TSX, mRemoteNG, Electerm, iTerm2, RDP, CSV/JSON)")
                    .build();
                let st_c = Rc::clone(&state_imp);
                let render_c = Rc::clone(&render);
                let lbl_c = status_lbl.clone();
                dialog.open(Some(&win_ref), gtk4::gio::Cancellable::NONE, move |res| {
                    if let Ok(file) = res
                        && let Some(path) = file.path()
                    {
                        let outcome = st_c.borrow_mut().import_from_path("auto", &path);
                        match outcome {
                            Ok((fmt_name, h_cnt, t_cnt)) => {
                                lbl_c.set_text(&format!("Imported {h_cnt} host(s), {t_cnt} tunnel(s) [{fmt_name}]"));
                                render_c("");
                            }
                            Err(e) => {
                                lbl_c.set_text(&format!("Import failed: {e}"));
                            }
                        }
                    }
                });
            });
        }

        window.present();
    });

    if app.run() == gtk4::glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Renders the TermBase vector App Mark (rounded dark squircle, emerald border, `>` chevron + cursor bar).
#[cfg(feature = "gtk4-ui")]
fn build_termbase_app_mark(size: i32) -> gtk4::DrawingArea {
    use gtk4::prelude::*;
    let area = gtk4::DrawingArea::builder()
        .content_width(size)
        .content_height(size)
        .build();
    area.set_draw_func(move |_, cr, w, h| {
        let s = f64::from(w.min(h)).max(1.0);
        let r = s * 0.26;
        let pi = std::f64::consts::PI;

        // Rounded squircle path
        cr.new_sub_path();
        cr.arc(s - r, r, r, -pi / 2.0, 0.0);
        cr.arc(s - r, s - r, r, 0.0, pi / 2.0);
        cr.arc(r, s - r, r, pi / 2.0, pi);
        cr.arc(r, r, r, pi, 3.0 * pi / 2.0);
        cr.close_path();

        cr.set_source_rgb(36.0 / 255.0, 36.0 / 255.0, 36.0 / 255.0);
        let _ = cr.fill_preserve();
        cr.set_source_rgba(34.0 / 255.0, 197.0 / 255.0, 94.0 / 255.0, 0.55);
        cr.set_line_width(1.2);
        let _ = cr.stroke();

        // Bold emerald '>' chevron
        cr.set_source_rgb(34.0 / 255.0, 197.0 / 255.0, 94.0 / 255.0);
        cr.set_line_width((s * 0.095).max(1.8));
        cr.set_line_cap(gtk4::cairo::LineCap::Round);
        cr.set_line_join(gtk4::cairo::LineJoin::Round);
        cr.move_to(s * 0.27, s * 0.34);
        cr.line_to(s * 0.47, s * 0.50);
        cr.line_to(s * 0.27, s * 0.66);
        let _ = cr.stroke();

        // Crisp white cursor bar '_'
        cr.set_source_rgba(0.92, 0.92, 0.92, 0.95);
        cr.rectangle(s * 0.53, s * 0.60, s * 0.22, (s * 0.085).max(1.8));
        let _ = cr.fill();
    });
    area
}

/// Renders the authentic 4-color Google "G" mark matching macOS `TBGoogleLogoMark` & Windows `BuildGoogleLogoMark`.
#[cfg(feature = "gtk4-ui")]
#[allow(clippy::similar_names)]
fn build_google_logo_mark(size: i32) -> gtk4::DrawingArea {
    use gtk4::prelude::*;
    let area = gtk4::DrawingArea::builder()
        .content_width(size)
        .content_height(size)
        .build();
    area.set_draw_func(move |_, cr, w, h| {
        let s = f64::from(w.min(h)).max(1.0) / 24.0;
        let cx = f64::from(w) / 2.0;
        let cy = f64::from(h) / 2.0;
        let rad = 8.4 * s;
        let sw = 3.7 * s;
        let deg = std::f64::consts::PI / 180.0;

        let draw_arc = |a0: f64, a1: f64, rr: f64, gg: f64, bb: f64| {
            cr.set_source_rgb(rr, gg, bb);
            cr.set_line_width(sw);
            cr.set_line_cap(gtk4::cairo::LineCap::Butt);
            cr.new_sub_path();
            cr.arc(cx, cy, rad, a0 * deg, a1 * deg);
            let _ = cr.stroke();
        };
        draw_arc(-42.0, 42.0, 0.259, 0.522, 0.957); // Blue
        draw_arc(42.0, 152.0, 0.204, 0.659, 0.325); // Green
        draw_arc(152.0, 215.0, 0.984, 0.737, 0.020); // Yellow
        draw_arc(215.0, 318.0, 0.918, 0.263, 0.208); // Red

        cr.set_source_rgb(0.259, 0.522, 0.957);
        cr.rectangle(cx, cy - sw * 0.48, rad + sw * 0.48, sw * 0.96);
        let _ = cr.fill();
    });
    area
}

/// Maps widget pointer coordinates `(x, y)` inside an aspect-fitted RDP canvas
/// to remote desktop pixel coordinates `(0..remote_w, 0..remote_h)`.
#[cfg(any(feature = "gtk4-ui", test))]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn rdp_fitted_coords(
    widget_w: f64,
    widget_h: f64,
    remote_w: u32,
    remote_h: u32,
    x: f64,
    y: f64,
) -> (u16, u16) {
    let ctl_w = widget_w.max(1.0);
    let ctl_h = widget_h.max(1.0);
    let rem_w = f64::from(remote_w.max(1));
    let rem_h = f64::from(remote_h.max(1));
    let aspect = rem_w / rem_h;
    let mut draw_w = ctl_w;
    let mut draw_h = draw_w / aspect.max(0.1);
    if draw_h > ctl_h {
        draw_h = ctl_h;
        draw_w = draw_h * aspect;
    }
    let off_x = (ctl_w - draw_w) / 2.0;
    let off_y = (ctl_h - draw_h) / 2.0;
    let nx = ((x - off_x) / draw_w.max(1.0)).clamp(0.0, 1.0);
    let ny = ((y - off_y) / draw_h.max(1.0)).clamp(0.0, 1.0);
    let max_x = f64::from(remote_w.saturating_sub(1).min(u32::from(u16::MAX)));
    let max_y = f64::from(remote_h.saturating_sub(1).min(u32::from(u16::MAX)));
    (
        (nx * rem_w).round().clamp(0.0, max_x) as u16,
        (ny * rem_h).round().clamp(0.0, max_y) as u16,
    )
}

/// Maps a Linux evdev keycode (`xkb_keycode - 8`) to an IBM XT Set 1 `(scancode, extended)` pair.
#[cfg(any(feature = "gtk4-ui", test))]
fn evdev_to_xt_scancode(evdev_code: u32) -> Option<(u8, bool)> {
    match evdev_code {
        // Evdev 1..=83 and 87..=88 match IBM XT Set 1 scancodes 1:1.
        1..=83 | 87..=88 => u8::try_from(evdev_code).ok().map(|sc| (sc, false)),
        // ISO 102nd key (< > |)
        86 => Some((0x56, false)),
        // Extended keys (E0 prefix)
        96 => Some((0x1C, true)),  // KP Enter
        97 => Some((0x1D, true)),  // Right Ctrl
        98 => Some((0x35, true)),  // KP /
        100 => Some((0x38, true)), // Right Alt
        102 => Some((0x47, true)), // Home
        103 => Some((0x48, true)), // Up
        104 => Some((0x49, true)), // Page Up
        105 => Some((0x4B, true)), // Left
        106 => Some((0x4D, true)), // Right
        107 => Some((0x4F, true)), // End
        108 => Some((0x50, true)), // Down
        109 => Some((0x51, true)), // Page Down
        110 => Some((0x52, true)), // Insert
        111 => Some((0x53, true)), // Delete
        125 => Some((0x5B, true)), // Left Super / Win
        126 => Some((0x5C, true)), // Right Super / Win
        127 => Some((0x5D, true)), // Menu / Apps
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rdp_coord_mapping_and_evdev_scancodes_preserve_aspect_and_modifiers() {
        // 1280x800 fitted inside 1280x1000 leaves 100px black bar top & bottom.
        let (x, y) = rdp_fitted_coords(1280.0, 1000.0, 1280, 800, 640.0, 500.0);
        assert_eq!((x, y), (640, 400));
        assert_eq!(evdev_to_xt_scancode(1), Some((0x01, false))); // Esc
        assert_eq!(evdev_to_xt_scancode(30), Some((0x1E, false))); // A
        assert_eq!(evdev_to_xt_scancode(105), Some((0x4B, true))); // Left arrow
        assert_eq!(evdev_to_xt_scancode(125), Some((0x5B, true))); // Left Win
    }

    #[test]
    fn linux_direct_link_enforces_safemode_pty_and_storage() {
        assert!(LinuxWorkbenchState::evaluate_safemode(
            "sudo rm -rf /var/lib/postgresql",
            EnvironmentTier::Production,
            SafeModeLevel::Guarded
        ));
        assert!(!LinuxWorkbenchState::evaluate_safemode(
            "ls -la /srv",
            EnvironmentTier::Production,
            SafeModeLevel::Guarded
        ));
        assert_eq!(tb_pty::PROTOCOL, tb_core::Protocol::LocalPty);
        assert_eq!(tb_rdp::PROTOCOL, tb_core::Protocol::Rdp);
        let tmp = std::env::temp_dir().join("termbase-linux-state-test.json");
        let _ = std::fs::remove_file(&tmp);
        let mut wb = LinuxWorkbenchState::load(tmp.clone());
        assert!(wb.switch_origin("https://ssh.corp.internal"));
        assert!(!wb.switch_origin("http://insecure.local"));
        assert!(
            wb.add_snippet("Uptime".to_owned(), "uptime".to_owned())
                .is_ok()
        );
        let reloaded = LinuxWorkbenchState::load(tmp.clone());
        assert_eq!(reloaded.doc.snippets.len(), 1);

        let termius_json = r#"{"groups":[{"id":"g1","label":"Prod"}],"hosts":[{"id":"h1","label":"prod-sg","address":"10.1.0.5","port":22,"username":"ops","group":"g1"}]}"#;
        let (fmt, added_h, _) = wb
            .import_from_str("auto", termius_json, Some("termius.json"))
            .unwrap();
        assert_eq!(fmt, "JSON Host List (Generic / termius-export)");
        assert_eq!(added_h, 1);
        let (_, dup_h, _) = wb
            .import_from_str("auto", termius_json, Some("termius.json"))
            .unwrap();
        assert_eq!(dup_h, 0);

        // Self-contained AES-256-GCM secrets + move + Ctrl-duplicate into target group
        let grp = wb.add_group("Workstations", None, None).unwrap();
        let imported_id = wb.doc.hosts.last().unwrap().id.clone();
        wb.save_host_password(&imported_id, "linux-vault-secret")
            .unwrap();
        assert_eq!(
            wb.host_password(&imported_id).as_deref(),
            Some("linux-vault-secret")
        );
        let copied = wb
            .duplicate_host(
                &imported_id,
                state::DuplicateTargetGroup::Group(grp.id.clone()),
            )
            .unwrap()
            .unwrap();
        assert_eq!(copied.group_id.as_deref(), Some(grp.id.as_str()));
        assert_eq!(
            wb.host_password(&copied.id).as_deref(),
            Some("linux-vault-secret")
        );
        assert!(wb.move_host(&copied.id, None).unwrap());

        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_file(tmp.with_file_name("sync_dirty.json"));
        let _ = std::fs::remove_file(tmp.with_file_name("cloud_cache.json"));
        let _ = std::fs::remove_file(tb_storage::secret_vault_path(&tmp));
        let _ = std::fs::remove_file(tb_storage::secret_master_key_path(&tmp));
    }

    #[test]
    fn duplicate_then_edit_and_delete_protects_local_changes_from_stale_pulls() {
        let dir = std::env::temp_dir().join("termbase-linux-dirty-sync-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tmp = dir.join("vault.json");
        let mut wb = LinuxWorkbenchState::load(tmp.clone());

        let orig = tb_core::Host {
            id: "host-orig-1".to_owned(),
            vault_id: "personal".to_owned(),
            group_id: None,
            label: "AWS - ORYZON".to_owned(),
            protocol: tb_core::Protocol::Ssh,
            address: "54.151.198.23".to_owned(),
            port: Some(22),
            username: Some("ubuntu".to_owned()),
            keychain_item_id: None,
            environment: EnvironmentTier::Production,
            safe_mode: Some(SafeModeLevel::Guarded),
            ai_policy: None,
            jump_chain: Vec::new(),
            agent_forwarding: false,
            startup_snippet_id: None,
            pre_connect_hook: None,
            post_disconnect_hook: None,
            serial: None,
            rdp: None,
            keepalive_seconds: Some(30),
            tags: Vec::new(),
            favorite: false,
            notes: None,
        };
        wb.upsert_host(orig, None, None).unwrap();

        let copied = wb
            .duplicate_host("host-orig-1", state::DuplicateTargetGroup::SameGroup)
            .unwrap()
            .unwrap();
        let mut edited = copied.clone();
        edited.label = "AWS - ORYZON STAGING".to_owned();
        edited.address = "10.99.0.12".to_owned();
        wb.upsert_host(edited.clone(), None, None).unwrap();

        let host_key = format!("host|{}", edited.id);
        assert!(wb.dirty_sync.dirty_keys.contains_key(&host_key));
        let reloaded = LinuxWorkbenchState::load(tmp);
        assert!(reloaded.dirty_sync.dirty_keys.contains_key(&host_key));

        // Stale server pull MUST NOT revert locally dirty edited duplicate
        let mut stale_host = copied;
        stale_host.label = "AWS - ORYZON Copy".to_owned();
        stale_host.address = "54.151.198.23".to_owned();
        let dirty_snap_before = wb.snapshot_sync_dirty();
        wb.apply_cloud_snapshot(state::CloudWorkspaceSnapshot {
            email: "dev@example.com".to_owned(),
            display_name: "Dev".to_owned(),
            linked_servers: Vec::new(),
            orgs: Vec::new(),
            teams: Vec::new(),
            scopes: Vec::new(),
            invitations: Vec::new(),
            pulled_groups: Vec::new(),
            pulled_hosts: vec![stale_host],
            pulled_keychain: Vec::new(),
            pulled_tunnels: Vec::new(),
            pulled_snippets: Vec::new(),
            pulled_workspaces: Vec::new(),
            deleted_remote_keys: Vec::new(),
            pushed_dirty_keys: Vec::new(),
            pushed_delete_keys: Vec::new(),
            dirty_snapshot: dirty_snap_before,
            pushed_count: 0,
            pulled_count: 1,
            rotated_access_token: None,
            rotated_refresh_token: None,
            rotated_linked_tokens: Vec::new(),
            unreachable_server_ids: Vec::new(),
        });
        let after_pull = wb.doc.hosts.iter().find(|h| h.id == edited.id).unwrap();
        assert_eq!(after_pull.label, "AWS - ORYZON STAGING");
        assert_eq!(after_pull.address, "10.99.0.12");

        // Deleting a host records a pending delete so cloud sync propagates op="delete"
        wb.delete_host(&edited.id).unwrap();
        assert!(wb.dirty_sync.pending_deletes.contains_key(&host_key));
        assert!(!wb.dirty_sync.dirty_keys.contains_key(&host_key));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn duplicating_and_editing_host_reuses_keychain_identity_without_duplicating() {
        let dir = std::env::temp_dir().join("termbase-linux-dup-kc-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tmp = dir.join("vault.json");
        let mut wb = LinuxWorkbenchState::load(tmp);

        let pem = "-----BEGIN OPENSSH PRIVATE KEY-----\nLINUX-SHARED-KEY\n-----END OPENSSH PRIVATE KEY-----";
        let orig = tb_core::Host {
            id: "host-kc-orig".to_owned(),
            vault_id: "personal".to_owned(),
            group_id: None,
            label: "AWS - ORYZON".to_owned(),
            protocol: tb_core::Protocol::Ssh,
            address: "54.151.198.23".to_owned(),
            port: Some(22),
            username: Some("ubuntu".to_owned()),
            keychain_item_id: None,
            environment: EnvironmentTier::Production,
            safe_mode: Some(SafeModeLevel::Guarded),
            ai_policy: None,
            jump_chain: Vec::new(),
            agent_forwarding: false,
            startup_snippet_id: None,
            pre_connect_hook: None,
            post_disconnect_hook: None,
            serial: None,
            rdp: None,
            keepalive_seconds: Some(30),
            tags: Vec::new(),
            favorite: false,
            notes: None,
        };
        wb.upsert_host(orig, None, Some(pem)).unwrap();
        assert_eq!(wb.doc.keychain_items.len(), 1);
        let kc_id = wb.doc.keychain_items[0].id.clone();

        let dup = wb
            .duplicate_host("host-kc-orig", state::DuplicateTargetGroup::SameGroup)
            .unwrap()
            .unwrap();
        assert_eq!(wb.doc.keychain_items.len(), 1);
        assert_eq!(dup.keychain_item_id.as_deref(), Some(kc_id.as_str()));

        let mut edited = dup.clone();
        edited.label = "AWS - TORQUE".to_owned();
        edited.username = Some("deploy".to_owned());
        wb.upsert_host(edited, None, Some(&format!("{pem}\n")))
            .unwrap();
        assert_eq!(wb.doc.keychain_items.len(), 1);
        let saved_dup = wb.doc.hosts.iter().find(|h| h.id == dup.id).unwrap();
        assert_eq!(saved_dup.keychain_item_id.as_deref(), Some(kc_id.as_str()));
        assert_eq!(wb.host_key_pem(&dup.id).as_deref(), Some(pem));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
