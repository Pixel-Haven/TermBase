//! Native Linux GTK 4 + libadwaita TermBase workbench directly linked against `termbase-core`.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod state;
mod theme;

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
#[allow(clippy::too_many_lines)]
fn launch_gtk_app() -> ExitCode {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk4::prelude::*;
    use libadwaita as adw;
    use libadwaita::prelude::{AdwDialogExt, AlertDialogExt};
    use state::{DuplicateTargetGroup, SidebarSection};
    use tb_core::{Host, Protocol, TunnelDirection};
    use tb_pty::LocalPtySession;

    type HostRenderFn = Rc<dyn Fn(&str)>;
    type HostEditorFn = Rc<dyn Fn(Option<Host>, Protocol)>;
    type RefreshFn = Rc<dyn Fn()>;

    let app = adw::Application::builder()
        .application_id("app.termbase.TermBase")
        .build();

    app.connect_activate(|app| {
        let state = Rc::new(RefCell::new(LinuxWorkbenchState::load(
            LinuxWorkbenchState::default_vault_path(),
        )));

        let initial_theme = state.borrow().theme;
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(&theme::build_gtk_css(initial_theme));
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        // Top Horizontal Tab Strip (sidebar toggle + Vaults + tabs, clean icon-first right actions)
        let tab_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        tab_bar.add_css_class("tb-tab-strip");
        let sidebar_toggle_btn = gtk4::Button::from_icon_name("sidebar-show-symbolic");
        sidebar_toggle_btn.set_tooltip_text(Some("Toggle Side Panel (Ctrl+B)"));
        sidebar_toggle_btn.add_css_class("tb-tab");
        tab_bar.append(&sidebar_toggle_btn);

        let vaults_tab_btn = gtk4::Button::with_label("Vaults");
        vaults_tab_btn.add_css_class("tb-tab");
        vaults_tab_btn.add_css_class("tb-tab-active");
        tab_bar.append(&vaults_tab_btn);

        let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        tab_bar.append(&spacer);

        let palette_btn = gtk4::Button::from_icon_name("system-search-symbolic");
        palette_btn.set_tooltip_text(Some("Command Palette (Ctrl+K)"));
        palette_btn.add_css_class("tb-tab");
        let theme_btn = gtk4::Button::from_icon_name("weather-clear-night-symbolic");
        theme_btn.set_tooltip_text(Some("Toggle Pure-Neutral Dark / Light Theme"));
        theme_btn.add_css_class("tb-tab");
        tab_bar.append(&palette_btn);
        tab_bar.append(&theme_btn);

        let header = adw::HeaderBar::new();
        header.set_title_widget(Some(&tab_bar));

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
            let stack_c = stack.clone();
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
                    let st_c = stack_c.clone();
                    term_btn.connect_clicked(move |_| {
                        p_ref.popdown();
                        st_c.set_visible_child_name("Terminal");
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

        // Interactive Local PTY Terminal page
        let term_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let banner = gtk4::Label::new(Some("LOCAL · PTY · Safe Mode Guarded"));
        banner.set_xalign(0.0);
        banner.add_css_class("tb-env-local");
        term_box.append(&banner);

        let term_view = gtk4::TextView::new();
        term_view.set_editable(false);
        term_view.set_monospace(true);
        term_view.add_css_class("tb-terminal-view");
        term_view.set_vexpand(true);
        let term_scroll = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .child(&term_view)
            .build();
        term_box.append(&term_scroll);

        let cmd_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        cmd_bar.add_css_class("tb-command-bar");
        let cmd_entry = gtk4::Entry::new();
        cmd_entry.set_hexpand(true);
        cmd_entry.set_placeholder_text(Some("Safe-Mode guarded command bar (Enter to run)…"));
        let run_btn = gtk4::Button::with_label("Run");
        cmd_bar.append(&cmd_entry);
        cmd_bar.append(&run_btn);
        term_box.append(&cmd_bar);
        stack.add_named(&term_box, Some("Terminal"));

        // Native RDP RGBA32 Framebuffer page (pure-Rust tb-rdp via gdk::MemoryTexture)
        let rdp_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let rdp_banner = gtk4::Label::new(Some("RDP · TLS + NLA · TOFU SHA-256"));
        rdp_banner.set_xalign(0.0);
        rdp_banner.add_css_class("tb-env-stg");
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
        rdp_box.append(&rdp_banner);
        rdp_box.append(&rdp_picture);
        stack.add_named(&rdp_box, Some("RDP"));

        // Remaining interactive sections backed by real persisted state (`vault.json` + AES-256-GCM `secrets.tbvault`)
        let orgs_dynamic_box = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        let orgs_refresh_btn = gtk4::Button::with_label("Sync & Refresh Orgs");
        orgs_refresh_btn.add_css_class("tb-btn-primary");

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
        let sftp_status_lbl = gtk4::Label::new(Some("Select an SSH host and click Connect"));
        sftp_status_lbl.set_xalign(0.0);
        sftp_status_lbl.add_css_class("tb-muted");
        let sftp_entries_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);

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
                SidebarSection::OrgsAndTeams => hdr_row.append(&orgs_refresh_btn),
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
                SidebarSection::OrgsAndTeams => "Manage Organizations, Nested Team Vaults, and E2EE sync scopes.",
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
                    page.append(&bar);
                    page.append(&sftp_status_lbl);
                    let sc = gtk4::ScrolledWindow::builder()
                        .vexpand(true)
                        .child(&sftp_entries_box)
                        .build();
                    page.append(&sc);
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

        // Deferred parent window slot & host editor / keychain refresh callbacks
        let window_slot: Rc<RefCell<Option<adw::ApplicationWindow>>> = Rc::new(RefCell::new(None));
        let open_host_editor: Rc<RefCell<Option<HostEditorFn>>> = Rc::new(RefCell::new(None));
        let render_keychain: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));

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
                    gcard.set_width_request(220);
                    let inner = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
                    let title = gtk4::Label::new(Some(&format!("📁  {}", grp.name)));
                    title.set_xalign(0.0);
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
                                let gid_v = gid_c.clone();
                                del_b.connect_clicked(move |_| {
                                    p_ref.popdown();
                                    let _ = st_c.borrow_mut().delete_group(&gid_v);
                                    if let Some(f) = r_c.borrow().as_ref() {
                                        f("");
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
                groups_hdr.set_text(&format!("GROUPS ({visible_group_count})"));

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
                    card.set_width_request(250);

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

                    let top_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    let title = gtk4::Label::new(Some(&host.label));
                    title.set_hexpand(true);
                    title.set_xalign(0.0);
                    let badge = gtk4::Label::new(Some(
                        &format!("{:?}", host.environment).to_uppercase(),
                    ));
                    badge.add_css_class(match host.environment {
                        EnvironmentTier::Production => "tb-badge-prod",
                        EnvironmentTier::Staging => "tb-badge-stg",
                        _ => "tb-badge-local",
                    });
                    top_row.append(&title);
                    top_row.append(&badge);

                    let port_part = host.port.map_or_else(String::new, |p| format!(":{p}"));
                    let addr_lbl = gtk4::Label::new(Some(&format!(
                        "{}@{}{port_part}",
                        host.username.as_deref().unwrap_or("user"),
                        host.address
                    )));
                    addr_lbl.set_xalign(0.0);
                    addr_lbl.add_css_class("tb-muted");

                    let bottom_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                    let proto_lbl = gtk4::Label::new(Some(&format!("{:?}", host.protocol)));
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
                        details_btn.connect_clicked(move |_| {
                            if let Some(w) = win_r.borrow().as_ref() {
                                let has_pw = st_det.borrow().host_password(&h_det.id).is_some();
                                let has_key = st_det.borrow().host_key_pem(&h_det.id).is_some();
                                let auth_str = if has_key {
                                    "SSH Private Key (TermBase AES-256-GCM Vault)"
                                } else if has_pw {
                                    "Password (TermBase AES-256-GCM Vault)"
                                } else {
                                    "None / SSH Agent"
                                };
                                let body = format!(
                                    "Protocol: {:?}\nAddress: {}:{}\nUsername: {}\nEnvironment: {:?}\nVault: {}\nCredentials: {}",
                                    h_det.protocol,
                                    h_det.address,
                                    h_det.port.unwrap_or(0),
                                    h_det.username.as_deref().unwrap_or("—"),
                                    h_det.environment,
                                    h_det.vault_id,
                                    auth_str
                                );
                                let dlg = adw::AlertDialog::new(Some(&h_det.label), Some(&body));
                                dlg.add_response("close", "Close");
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
                        let hid = host.id.clone();
                        dup_btn.connect_clicked(move |_| {
                            let _ = st_dup
                                .borrow_mut()
                                .duplicate_host(&hid, DuplicateTargetGroup::SameGroup);
                            if let Some(f) = r_ref.borrow().as_ref() {
                                f("");
                            }
                        });
                    }

                    let del_btn = gtk4::Button::from_icon_name("user-trash-symbolic");
                    del_btn.set_tooltip_text(Some("Delete Connection"));
                    del_btn.add_css_class("tb-btn-neutral");
                    {
                        let st_del = Rc::clone(&state);
                        let r_ref = Rc::clone(&self_ref);
                        let hid = host.id.clone();
                        del_btn.connect_clicked(move |_| {
                            let _ = st_del.borrow_mut().delete_host(&hid);
                            if let Some(f) = r_ref.borrow().as_ref() {
                                f("");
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
                    let st_for_rdp = Rc::clone(&state);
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
                        }
                        st_stack.set_visible_child_name(target_page);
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
                                let id_v = hid.clone();
                                b_dup.connect_clicked(move |_| {
                                    p_ref.popdown();
                                    let _ = st_c
                                        .borrow_mut()
                                        .duplicate_host(&id_v, DuplicateTargetGroup::SameGroup);
                                    if let Some(f) = r_c.borrow().as_ref() {
                                        f("");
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
                                let id_v = hid.clone();
                                b_root.connect_clicked(move |_| {
                                    p_ref.popdown();
                                    let _ = st_c.borrow_mut().move_host(&id_v, None);
                                    if let Some(f) = r_c.borrow().as_ref() {
                                        f("");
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
                                    let id_v = hid.clone();
                                    let gv = gid.clone();
                                    b_mv.connect_clicked(move |_| {
                                        p_ref.popdown();
                                        let _ = st_c.borrow_mut().move_host(&id_v, Some(gv.clone()));
                                        if let Some(f) = r_c.borrow().as_ref() {
                                            f("");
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
                                let id_v = hid.clone();
                                b_del.connect_clicked(move |_| {
                                    p_ref.popdown();
                                    let _ = st_c.borrow_mut().delete_host(&id_v);
                                    if let Some(f) = r_c.borrow().as_ref() {
                                        f("");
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
                    card.append(&addr_lbl);
                    card.append(&bottom_row);
                    host_flow.insert(&card, -1);
                }
                hosts_hdr.set_text(&format!("HOSTS ({visible_host_count})"));
            })
        };
        *render_hosts.borrow_mut() = Some(Rc::clone(&render_hosts_fn));
        render_hosts_fn("");

        // Left Sidebar Rail (228px pure neutral, ON by default, Team/Org Switcher + User/Login/SignUp pinned at bottom)
        let sidebar = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        sidebar.add_css_class("tb-sidebar");
        sidebar.set_width_request(228);

        let brand_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let brand_title = gtk4::Label::new(Some("TermBase"));
        brand_title.set_xalign(0.0);
        brand_row.append(&brand_title);
        let ph_link = gtk4::LinkButton::with_label("https://pixelhaven.mv/", "by Pixel Haven");
        ph_link.add_css_class("tb-muted");
        brand_row.append(&ph_link);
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

        // Always-displayed bottom Team/Org Vault Switcher (dynamically populated from /v2/orgs & nested teams)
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
                let mut labels: Vec<String> = vec!["All Vaults".to_owned(), "Personal Vault".to_owned()];
                let mut scopes: Vec<String> = vec!["all".to_owned(), "personal".to_owned()];
                for org in &st.orgs {
                    labels.push(format!("{} ({})", org.name, org.role));
                    scopes.push(format!("org:{}", org.id));
                }
                for team in &st.teams {
                    labels.push(format!("Team: {}", team.name));
                    scopes.push(format!("team:{}", team.id));
                }
                labels.push("Manage Orgs & Teams…".to_owned());
                scopes.push("manage".to_owned());

                let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
                let list_model = gtk4::StringList::new(&label_refs);
                dd.set_model(Some(&list_model));
                let sel_idx = scopes
                    .iter()
                    .position(|s| s == &st.active_vault_scope)
                    .unwrap_or(1);
                dd.set_selected(u32::try_from(sel_idx).unwrap_or(1));
                *tags_ref.borrow_mut() = scopes;
                *sup_ref.borrow_mut() = false;
            })
        };
        rebuild_vault_switcher();
        {
            let st_v = Rc::clone(&state);
            let st_stack = stack.clone();
            let render_v = Rc::clone(&render_hosts_fn);
            let tags_ref = Rc::clone(&vault_scope_tags);
            let sup_ref = Rc::clone(&suppress_vault_cb);
            vault_switcher.connect_selected_notify(move |dd| {
                if *sup_ref.borrow() {
                    return;
                }
                let idx = usize::try_from(dd.selected()).unwrap_or(0);
                let chosen = tags_ref.borrow().get(idx).cloned();
                if let Some(scope_tag) = chosen {
                    if scope_tag == "manage" {
                        st_stack.set_visible_child_name(SidebarSection::OrgsAndTeams.label());
                    } else {
                        {
                            let mut st = st_v.borrow_mut();
                            st.active_vault_scope = scope_tag;
                            st.active_group_id = None;
                        }
                        st_stack.set_visible_child_name("Hosts");
                        render_v("");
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
        let user_lbl = gtk4::Label::new(Some(&user_status_text));
        user_lbl.set_xalign(0.0);
        let user_sub_lbl = gtk4::Label::new(Some(if state.borrow().account_email.is_some() {
            "Synced · End-to-end encrypted"
        } else {
            "Local Vault"
        }));
        user_sub_lbl.add_css_class("tb-muted");
        user_sub_lbl.set_xalign(0.0);
        user_card.append(&user_lbl);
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
        auth_btn_row.append(&sign_in_btn);
        auth_btn_row.append(&sign_up_btn);
        user_card.append(&auth_btn_row);
        sidebar.append(&user_card);

        let ota_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let ota_spinner = gtk4::Spinner::new();
        ota_spinner.set_visible(false);
        let ota_status = gtk4::Label::new(Some(&format!(
            "v{CORE_VERSION} (b{})",
            LinuxWorkbenchState::BUILD_NUMBER
        )));
        ota_status.add_css_class("tb-muted");
        ota_status.set_xalign(0.0);
        ota_status.set_hexpand(true);
        let ota_btn = gtk4::Button::from_icon_name("software-update-available-symbolic");
        ota_btn.set_tooltip_text(Some("Check for Software Updates"));
        ota_btn.add_css_class("tb-nav-btn");
        ota_row.append(&ota_spinner);
        ota_row.append(&ota_status);
        ota_row.append(&ota_btn);
        sidebar.append(&ota_row);

        // Wire sidebar toggle button (starts visible = true)
        {
            let sb = sidebar.clone();
            sidebar_toggle_btn.connect_clicked(move |_| {
                sb.set_visible(!sb.is_visible());
            });
        }

        // Wire live local PTY session on Terminal tab with clean auto-close on shell exit
        let pty: Rc<RefCell<Option<LocalPtySession>>> =
            Rc::new(RefCell::new(LocalPtySession::spawn(None, 120, 36).ok()));
        {
            let term_buf = term_view.buffer();
            let pty_r = Rc::clone(&pty);
            let st_stack = stack.clone();
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(24), move || {
                let mut should_close = false;
                if let Some(session) = pty_r.borrow().as_ref() {
                    let mut buf = [0u8; 4096];
                    if let Ok(n) = session.read_nonblocking(&mut buf)
                        && n > 0
                    {
                        let text = String::from_utf8_lossy(&buf[..n]);
                        let mut end = term_buf.end_iter();
                        term_buf.insert(&mut end, &text);
                    }
                    if session.is_closed() {
                        should_close = true;
                    }
                }
                if should_close {
                    *pty_r.borrow_mut() = None;
                    term_buf.set_text("");
                    if st_stack.visible_child_name().as_deref() == Some("Terminal") {
                        st_stack.set_visible_child_name("Hosts");
                    }
                    // Respawn ready for the next Local Shell open
                    *pty_r.borrow_mut() = LocalPtySession::spawn(None, 120, 36).ok();
                }
                gtk4::glib::ControlFlow::Continue
            });
        }
        {
            let pty_w = Rc::clone(&pty);
            let entry = cmd_entry.clone();
            run_btn.connect_clicked(move |_| {
                let text = entry.text().to_string();
                if text.is_empty() {
                    return;
                }
                if !LinuxWorkbenchState::evaluate_safemode(
                    &text,
                    EnvironmentTier::Production,
                    SafeModeLevel::Guarded,
                ) && let Some(session) = pty_w.borrow().as_ref()
                {
                    let line = format!("{text}\n");
                    let _ = session.write_all(line.as_bytes());
                    entry.set_text("");
                }
            });
        }

        // Wire filter search
        {
            let render = Rc::clone(&render_hosts_fn);
            filter_entry.connect_search_changed(move |e| {
                render(&e.text());
            });
        }

        // Wire theme toggle
        {
            let state_t = Rc::clone(&state);
            let prov = provider.clone();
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
                prov.load_from_string(&theme::build_gtk_css(next));
            });
        }

        // Wire vaults tab return
        {
            let st_stack = stack.clone();
            vaults_tab_btn.connect_clicked(move |_| {
                st_stack.set_visible_child_name("Hosts");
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
        root.append(&body);

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("TermBase")
            .default_width(1240)
            .default_height(760)
            .content(&root)
            .build();
        *window_slot.borrow_mut() = Some(window.clone());

        // Real interactive Host Editor dialog (Create & Edit, saves credentials inside TermBase AES-256-GCM Keychain)
        let host_editor_fn: HostEditorFn = {
            let st_ed = Rc::clone(&state);
            let win_ed = window.clone();
            let rend_ed = Rc::clone(&render_hosts_fn);
            let kc_ed = Rc::clone(&render_keychain);
            Rc::new(move |existing: Option<Host>, default_proto: Protocol| {
                let is_edit = existing.is_some();
                let dlg = adw::AlertDialog::new(
                    Some(if is_edit { "Edit Host Connection" } else { "New Host Connection" }),
                    Some("Credentials are encrypted inside TermBase's own AES-256-GCM Keychain vault."),
                );
                let form = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                form.set_width_request(380);
                let lbl_e = gtk4::Entry::new();
                lbl_e.set_placeholder_text(Some("Label (e.g. prod-api-01)"));
                let proto_dd = gtk4::DropDown::from_strings(&["SSH", "RDP", "Mosh", "Telnet", "Local Shell"]);
                let addr_e = gtk4::Entry::new();
                addr_e.set_placeholder_text(Some("Host / IP address"));
                let port_e = gtk4::Entry::new();
                port_e.set_placeholder_text(Some("Port"));
                let user_e = gtk4::Entry::new();
                user_e.set_placeholder_text(Some("Username"));
                let pass_e = gtk4::PasswordEntry::new();
                pass_e.set_placeholder_text(Some("Password (optional, saved in TermBase Vault)"));
                let env_dd = gtk4::DropDown::from_strings(&["Local", "Staging", "Production"]);

                let init_proto = existing.as_ref().map_or(default_proto, |h| h.protocol);
                proto_dd.set_selected(match init_proto {
                    Protocol::Rdp => 1,
                    Protocol::Mosh => 2,
                    Protocol::Telnet => 3,
                    Protocol::LocalPty => 4,
                    _ => 0,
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
                        EnvironmentTier::Staging => 1,
                        EnvironmentTier::Production => 2,
                        _ => 0,
                    });
                } else {
                    port_e.set_text(if default_proto == Protocol::Rdp { "3389" } else { "22" });
                }

                form.append(&lbl_e);
                form.append(&proto_dd);
                form.append(&addr_e);
                form.append(&port_e);
                form.append(&user_e);
                form.append(&pass_e);
                form.append(&env_dd);
                dlg.set_extra_child(Some(&form));
                dlg.add_response("cancel", "Cancel");
                dlg.add_response("save", if is_edit { "Save Changes" } else { "Save Host" });
                dlg.set_response_appearance("save", adw::ResponseAppearance::Suggested);

                let st_c = Rc::clone(&st_ed);
                let rend_c = Rc::clone(&rend_ed);
                let kc_c = Rc::clone(&kc_ed);
                dlg.connect_response(None, move |_, resp| {
                    if resp != "save" {
                        return;
                    }
                    let proto = match proto_dd.selected() {
                        1 => Protocol::Rdp,
                        2 => Protocol::Mosh,
                        3 => Protocol::Telnet,
                        4 => Protocol::LocalPty,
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
                    let port = if proto == Protocol::LocalPty {
                        None
                    } else {
                        Some(port_e.text().trim().parse::<u16>().unwrap_or(default_p))
                    };
                    let env = match env_dd.selected() {
                        1 => EnvironmentTier::Staging,
                        2 => EnvironmentTier::Production,
                        _ => EnvironmentTier::Local,
                    };
                    let user_txt = user_e.text().trim().to_owned();
                    let pass_txt = pass_e.text().to_string();
                    let mut st = st_c.borrow_mut();
                    let target_group = existing
                        .as_ref()
                        .map_or_else(|| st.active_group_id.clone(), |h| h.group_id.clone());
                    let target_vault = existing
                        .as_ref()
                        .map_or_else(|| st.effective_write_vault(), |h| h.vault_id.clone());
                    let hid = existing.as_ref().map_or_else(
                        || format!("host-{}", st.doc.hosts.len() + 1),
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
                        keychain_item_id: existing.as_ref().and_then(|h| h.keychain_item_id.clone()),
                        environment: env,
                        safe_mode: Some(if env == EnvironmentTier::Production {
                            SafeModeLevel::Guarded
                        } else {
                            SafeModeLevel::Off
                        }),
                        ai_policy: None,
                        jump_chain: Vec::new(),
                        agent_forwarding: existing.as_ref().is_some_and(|h| h.agent_forwarding),
                        startup_snippet_id: None,
                        pre_connect_hook: existing.as_ref().and_then(|h| h.pre_connect_hook.clone()),
                        post_disconnect_hook: existing.as_ref().and_then(|h| h.post_disconnect_hook.clone()),
                        serial: None,
                        rdp: if proto == Protocol::Rdp {
                            existing.as_ref().and_then(|h| h.rdp.clone()).or_else(|| Some(tb_core::RdpConfig::default()))
                        } else {
                            None
                        },
                        keepalive_seconds: Some(30),
                        tags: existing.as_ref().map_or_else(Vec::new, |h| h.tags.clone()),
                        favorite: existing.as_ref().is_some_and(|h| h.favorite),
                        notes: existing.as_ref().and_then(|h| h.notes.clone()),
                    };
                    let pw_opt = (!pass_txt.is_empty()).then_some(pass_txt.as_str());
                    let _ = st.upsert_host(host, pw_opt, None);
                    drop(st);
                    rend_c("");
                    if let Some(f) = kc_c.borrow().as_ref() {
                        f();
                    }
                });
                dlg.present(Some(&win_ed));
            })
        };
        *open_host_editor.borrow_mut() = Some(Rc::clone(&host_editor_fn));

        // Interactive renderers for Keychain, Port Forwarding, Snippets, Workspaces, Known Hosts & SFTP
        let render_keychain_fn: RefreshFn = {
            let st_k = Rc::clone(&state);
            let box_k = keychain_dynamic_box.clone();
            let win_k = window.clone();
            let self_k = Rc::clone(&render_keychain);
            Rc::new(move || {
                while let Some(c) = box_k.first_child() {
                    box_k.remove(&c);
                }
                let items = st_k.borrow().doc.keychain_items.clone();
                if items.is_empty() {
                    let lbl = gtk4::Label::new(Some("No Keychain identities yet. Click + above to create a Password or SSH Key identity."));
                    lbl.set_xalign(0.0);
                    lbl.add_css_class("tb-muted");
                    box_k.append(&lbl);
                    return;
                }
                for item in items {
                    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    row.add_css_class("tb-card");
                    let info = gtk4::Label::new(Some(&format!(
                        "{} · {:?} · {} · AES-256-GCM",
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
                        details_btn.connect_clicked(move |_| {
                            let sec = st_c.borrow().keychain_secret(&it.id).unwrap_or_else(|| "(empty)".to_owned());
                            let body = format!(
                                "Type: {:?}\nDefault User: {}\nVault: {}\n\nStored Secret:\n{sec}",
                                it.kind,
                                it.default_username.as_deref().unwrap_or("any user"),
                                it.vault_id
                            );
                            let dlg = adw::AlertDialog::new(Some(&it.label), Some(&body));
                            dlg.add_response("close", "Close");
                            dlg.present(Some(&w_c));
                        });
                    }

                    let copy_btn = gtk4::Button::from_icon_name("edit-copy-symbolic");
                    copy_btn.set_tooltip_text(Some("Duplicate Identity"));
                    copy_btn.add_css_class("tb-btn-neutral");
                    {
                        let st_c = Rc::clone(&st_k);
                        let rk = Rc::clone(&self_k);
                        let kid = item.id.clone();
                        copy_btn.connect_clicked(move |_| {
                            let _ = st_c.borrow_mut().duplicate_keychain_item(&kid);
                            if let Some(f) = rk.borrow().as_ref() {
                                f();
                            }
                        });
                    }

                    let trash_btn = gtk4::Button::from_icon_name("user-trash-symbolic");
                    trash_btn.set_tooltip_text(Some("Delete Identity"));
                    trash_btn.add_css_class("tb-btn-neutral");
                    {
                        let st_c = Rc::clone(&st_k);
                        let rk = Rc::clone(&self_k);
                        let kid = item.id.clone();
                        trash_btn.connect_clicked(move |_| {
                            let _ = st_c.borrow_mut().delete_keychain_item(&kid);
                            if let Some(f) = rk.borrow().as_ref() {
                                f();
                            }
                        });
                    }

                    row.append(&info);
                    row.append(&details_btn);
                    row.append(&copy_btn);
                    row.append(&trash_btn);
                    box_k.append(&row);
                }
            })
        };
        *render_keychain.borrow_mut() = Some(Rc::clone(&render_keychain_fn));
        render_keychain_fn();
        {
            let st_k = Rc::clone(&state);
            let win_k = window.clone();
            let rk = Rc::clone(&render_keychain_fn);
            keychain_add_btn.connect_clicked(move |_| {
                let dlg = adw::AlertDialog::new(
                    Some("New Keychain Identity"),
                    Some("Encrypted inside TermBase's own AES-256-GCM vault."),
                );
                let box_f = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                box_f.set_width_request(380);
                let label_e = gtk4::Entry::new();
                label_e.set_placeholder_text(Some("Identity label (e.g. Deploy Key)"));
                let kind_dd = gtk4::DropDown::from_strings(&["Password", "Ed25519 SSH Key", "RSA SSH Key"]);
                let user_e = gtk4::Entry::new();
                user_e.set_placeholder_text(Some("Default username (optional)"));
                let secret_e = gtk4::PasswordEntry::new();
                secret_e.set_placeholder_text(Some("Password or PEM private key"));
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
                box_f.append(&secret_e);
                box_f.append(&gen_btn);
                dlg.set_extra_child(Some(&box_f));
                dlg.add_response("cancel", "Cancel");
                dlg.add_response("save", "Save Identity");
                dlg.set_response_appearance("save", adw::ResponseAppearance::Suggested);
                let st_c = Rc::clone(&st_k);
                let rk_c = Rc::clone(&rk);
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
                    let item = tb_core::KeychainItem {
                        id: format!("kc-{}", st.doc.keychain_items.len() + 1),
                        vault_id: st.effective_write_vault(),
                        label: lbl,
                        kind,
                        default_username: (!u.is_empty()).then_some(u),
                        public_key_fingerprint: None,
                        public_key_openssh: None,
                        hardware_backed: false,
                        local_secret_handle: None,
                    };
                    let _ = st.upsert_keychain_item(item, (!sec.is_empty()).then_some(sec.as_str()));
                    drop(st);
                    rk_c();
                });
                dlg.present(Some(&win_k));
            });
        }

        // Port Forwarding interactive page
        let render_tunnels: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
        let render_tunnels_fn: RefreshFn = {
            let st_t = Rc::clone(&state);
            let box_t = tunnels_dynamic_box.clone();
            let self_t = Rc::clone(&render_tunnels);
            Rc::new(move || {
                while let Some(c) = box_t.first_child() {
                    box_t.remove(&c);
                }
                let rules = st_t.borrow().doc.tunnels.clone();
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
                    let info = gtk4::Label::new(Some(&format!(
                        "{} · {:?} · {}:{} → {}:{}",
                        r.label,
                        r.direction,
                        r.bind_address,
                        r.bind_port,
                        r.target_host.as_deref().unwrap_or("SOCKS5"),
                        r.target_port.unwrap_or(0)
                    )));
                    info.set_xalign(0.0);
                    info.set_hexpand(true);
                    let del_b = gtk4::Button::from_icon_name("user-trash-symbolic");
                    del_b.set_tooltip_text(Some("Delete Tunnel Rule"));
                    del_b.add_css_class("tb-btn-neutral");
                    {
                        let st_c = Rc::clone(&st_t);
                        let rt = Rc::clone(&self_t);
                        let tid = r.id.clone();
                        del_b.connect_clicked(move |_| {
                            let _ = st_c.borrow_mut().delete_tunnel(&tid);
                            if let Some(f) = rt.borrow().as_ref() {
                                f();
                            }
                        });
                    }
                    row.append(&info);
                    row.append(&del_b);
                    box_t.append(&row);
                }
            })
        };
        *render_tunnels.borrow_mut() = Some(Rc::clone(&render_tunnels_fn));
        render_tunnels_fn();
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
                l_e.set_placeholder_text(Some("Rule label (e.g. Postgres)"));
                let host_names: Vec<&str> = ssh_hosts.iter().map(|(_, n)| n.as_str()).collect();
                let h_dd = gtk4::DropDown::from_strings(&host_names);
                let bind_port_entry = gtk4::Entry::new();
                bind_port_entry.set_text("5432");
                let remote_host_entry = gtk4::Entry::new();
                remote_host_entry.set_text("127.0.0.1");
                let remote_port_entry = gtk4::Entry::new();
                remote_port_entry.set_text("5432");
                f.append(&l_e);
                f.append(&h_dd);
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
                    let Ok(remote_port) = remote_port_entry.text().trim().parse::<u16>() else {
                        return;
                    };
                    let idx = usize::try_from(h_dd.selected()).unwrap_or(0);
                    let Some((hid, _)) = ssh_hosts.get(idx) else { return };
                    if lbl.is_empty() {
                        return;
                    }
                    let _ = st_c.borrow_mut().add_tunnel(
                        lbl,
                        hid.clone(),
                        TunnelDirection::Local,
                        bind_port,
                        Some(remote_host_entry.text().trim().to_owned()),
                        Some(remote_port),
                    );
                    rt_c();
                });
                dlg.present(Some(&win_t));
            });
        }

        // Snippets interactive page
        let render_snippets: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
        let render_snippets_fn: RefreshFn = {
            let st_s = Rc::clone(&state);
            let box_s = snippets_dynamic_box.clone();
            let self_s = Rc::clone(&render_snippets);
            Rc::new(move || {
                while let Some(c) = box_s.first_child() {
                    box_s.remove(&c);
                }
                let snips = st_s.borrow().doc.snippets.clone();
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
                    let info = gtk4::Label::new(Some(&format!("{} — {}", s.name, s.body)));
                    info.set_xalign(0.0);
                    info.set_hexpand(true);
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

        // Workspaces interactive page
        let render_workspaces: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
        let render_workspaces_fn: RefreshFn = {
            let st_w = Rc::clone(&state);
            let box_w = workspaces_dynamic_box.clone();
            let stack_w = stack.clone();
            let self_w = Rc::clone(&render_workspaces);
            Rc::new(move || {
                while let Some(c) = box_w.first_child() {
                    box_w.remove(&c);
                }
                let list = st_w.borrow().doc.workspaces.clone();
                if list.is_empty() {
                    let lbl = gtk4::Label::new(Some("No saved workspaces yet. Click + above to create a split layout."));
                    lbl.set_xalign(0.0);
                    lbl.add_css_class("tb-muted");
                    box_w.append(&lbl);
                    return;
                }
                for ws in list {
                    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    row.add_css_class("tb-card");
                    let info = gtk4::Label::new(Some(&ws.name));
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
                        let st_stk = stack_w.clone();
                        launch_b.connect_clicked(move |_| {
                            st_stk.set_visible_child_name("Terminal");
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
                f.append(&n_e);
                f.append(&p_dd);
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
                    if nm.is_empty() {
                        return;
                    }
                    let _ = st_c.borrow_mut().upsert_workspace(None, nm, hid.clone(), None);
                    rw_c();
                });
                dlg.present(Some(&win_w));
            });
        }

        // Known Hosts interactive page (SSH + RDP)
        let render_known_hosts: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
        let render_known_hosts_fn: RefreshFn = {
            let st_kh = Rc::clone(&state);
            let box_kh = known_hosts_dynamic_box.clone();
            let self_kh = Rc::clone(&render_known_hosts);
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

        // SFTP interactive page wired to tb-sftp
        {
            let ssh_labels: Vec<String> = state
                .borrow()
                .doc
                .hosts
                .iter()
                .filter(|h| h.protocol == Protocol::Ssh)
                .map(|h| format!("{} ({})", h.label, h.address))
                .collect();
            if !ssh_labels.is_empty() {
                let refs: Vec<&str> = ssh_labels.iter().map(String::as_str).collect();
                sftp_host_combo.set_model(Some(&gtk4::StringList::new(&refs)));
            }
            let st_sf = Rc::clone(&state);
            let combo_sf = sftp_host_combo.clone();
            let path_sf = sftp_path_entry.clone();
            let lbl_sf = sftp_status_lbl.clone();
            let box_sf = sftp_entries_box.clone();
            sftp_connect_btn.connect_clicked(move |_| {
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
                let remote_path = path_sf.text().trim().to_owned();
                let auth = if let Some(k) = pem {
                    tb_ssh::SshAuth::PrivateKey {
                        pem: zeroize::Zeroizing::new(k),
                        passphrase: None,
                    }
                } else if let Some(p) = pw {
                    tb_ssh::SshAuth::Password(zeroize::Zeroizing::new(p))
                } else {
                    tb_ssh::SshAuth::None
                };
                lbl_sf.set_text(&format!("Listing {}…", host.label));
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let res = tokio::runtime::Runtime::new().map_or_else(
                        |e| Err(e.to_string()),
                        |rt| {
                            rt.block_on(LinuxWorkbenchState::sftp_list(
                                tb_ssh::SshConnectParams {
                                    host: host.address,
                                    port: host.port.unwrap_or(22),
                                    username: host.username.unwrap_or_else(|| "root".to_owned()),
                                    auth,
                                    accept_new_host_key: true,
                                    timeout: std::time::Duration::from_secs(15),
                                },
                                if remote_path.is_empty() { "." } else { &remote_path },
                            ))
                            .map_err(|e| e.to_string())
                        },
                    );
                    let _ = tx.send(res);
                });
                let lbl_r = lbl_sf.clone();
                let box_r = box_sf.clone();
                gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                    match rx.try_recv() {
                        Ok(Ok(entries)) => {
                            while let Some(c) = box_r.first_child() {
                                box_r.remove(&c);
                            }
                            lbl_r.set_text(&format!("{} remote item(s)", entries.len()));
                            for e in entries {
                                let row = gtk4::Label::new(Some(&format!(
                                    "{} {} ({} B)",
                                    if e.is_dir { "📁" } else { "📄" },
                                    e.name,
                                    e.size_bytes
                                )));
                                row.set_xalign(0.0);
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
            });
        }

        // Wire real Ed25519-verified OTA update checks (button + silent launch check)
        let trigger_ota_check: Rc<dyn Fn(bool)> = {
            let state_u = Rc::clone(&state);
            let ota_lbl = ota_status.clone();
            let ota_spin = ota_spinner.clone();
            let ota_button = ota_btn.clone();
            let win_u = window.clone();
            Rc::new(move |interactive: bool| {
                let origin = state_u.borrow().server_origin.clone();
                if interactive {
                    ota_lbl.set_text("Checking for updates…");
                    ota_spin.set_visible(true);
                    ota_spin.start();
                    ota_button.set_sensitive(false);
                }

                let (tx, rx) = std::sync::mpsc::channel::<
                    Result<(tb_cloud_api::OtaUpdateCheckResponse, bool), String>,
                >();
                std::thread::spawn(move || {
                    let outcome = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(|e| format!("Runtime init failed: {e}"))
                        .and_then(|rt| {
                            rt.block_on(async move {
                                let client = tb_cloud_api::CloudApiClient::new(&origin)
                                    .map_err(|e| e.to_string())?;
                                let arch = if cfg!(target_arch = "aarch64") {
                                    "arm64"
                                } else {
                                    "x64"
                                };
                                client
                                    .check_and_verify_updates(
                                        "linux",
                                        arch,
                                        CORE_VERSION,
                                        Some(LinuxWorkbenchState::BUILD_NUMBER),
                                    )
                                    .await
                                    .map_err(|e| e.to_string())
                            })
                        });
                    let _ = tx.send(outcome);
                });

                let lbl = ota_lbl.clone();
                let spin = ota_spin.clone();
                let btn = ota_button.clone();
                let parent = win_u.clone();
                gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                    match rx.try_recv() {
                        Ok(Ok((resp, verified))) => {
                            spin.stop();
                            spin.set_visible(false);
                            btn.set_sensitive(true);
                            if resp.update_available {
                                lbl.set_text(&format!(
                                    "Update v{} (b{}) ready",
                                    resp.latest_version, resp.build_number
                                ));
                                btn.set_label(&format!("Update to v{}", resp.latest_version));
                                if interactive {
                                    let badge = if verified {
                                        "Signature verified"
                                    } else {
                                        "Release manifest"
                                    };
                                    let notes = if resp.release_notes.trim().is_empty() {
                                        "A newer verified TermBase release is ready to download."
                                            .to_owned()
                                    } else {
                                        resp.release_notes.clone()
                                    };
                                    let body = format!(
                                        "TermBase v{} (build {}) · {badge}\n\n{notes}",
                                        resp.latest_version, resp.build_number
                                    );
                                    let dlg = adw::AlertDialog::new(
                                        Some("Software Update Available"),
                                        Some(&body),
                                    );
                                    dlg.add_response("close", "Later");
                                    if let Some(art) = resp.artifact.clone() {
                                        dlg.add_response("download", "Download Update");
                                        dlg.set_response_appearance(
                                            "download",
                                            adw::ResponseAppearance::Suggested,
                                        );
                                        let win_dl = parent.clone();
                                        dlg.connect_response(None, move |_, resp_id| {
                                            if resp_id == "download" {
                                                let launcher =
                                                    gtk4::UriLauncher::new(&art.download_url);
                                                launcher.launch(
                                                    Some(&win_dl),
                                                    gtk4::gio::Cancellable::NONE,
                                                    |_| {},
                                                );
                                            }
                                        });
                                    }
                                    dlg.present(Some(&parent));
                                }
                            } else {
                                lbl.set_text(&format!(
                                    "Up to date · v{CORE_VERSION} (b{})",
                                    LinuxWorkbenchState::BUILD_NUMBER
                                ));
                                if interactive {
                                    let dlg = adw::AlertDialog::new(
                                        Some("TermBase is Up to Date"),
                                        Some(&format!(
                                            "You are running the latest verified release (v{CORE_VERSION}, build {}).",
                                            LinuxWorkbenchState::BUILD_NUMBER
                                        )),
                                    );
                                    dlg.add_response("ok", "Done");
                                    dlg.present(Some(&parent));
                                }
                            }
                            gtk4::glib::ControlFlow::Break
                        }
                        Ok(Err(err_msg)) => {
                            spin.stop();
                            spin.set_visible(false);
                            btn.set_sensitive(true);
                            if interactive {
                                lbl.set_text("Update check failed");
                                let dlg = adw::AlertDialog::new(
                                    Some("Update Check Failed"),
                                    Some(&err_msg),
                                );
                                dlg.add_response("ok", "Done");
                                dlg.present(Some(&parent));
                            }
                            gtk4::glib::ControlFlow::Break
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            gtk4::glib::ControlFlow::Continue
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            spin.stop();
                            spin.set_visible(false);
                            btn.set_sensitive(true);
                            gtk4::glib::ControlFlow::Break
                        }
                    }
                });
            })
        };
        {
            let run_check = Rc::clone(&trigger_ota_check);
            ota_btn.connect_clicked(move |_| {
                run_check(true);
            });
        }
        {
            let run_check = Rc::clone(&trigger_ota_check);
            gtk4::glib::timeout_add_local_once(std::time::Duration::from_millis(1200), move || {
                run_check(false);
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

        // Render dynamic Orgs & Nested Teams page + background cloud workspace sync
        let render_orgs_page: Rc<dyn Fn()> = {
            let st_o = Rc::clone(&state);
            let box_o = orgs_dynamic_box.clone();
            let stack_o = stack.clone();
            let render_h = Rc::clone(&render_hosts_fn);
            let rebuild_sw = Rc::clone(&rebuild_vault_switcher);
            Rc::new(move || {
                while let Some(child) = box_o.first_child() {
                    box_o.remove(&child);
                }
                let st = st_o.borrow();
                if st.access_token.is_none() {
                    let msg = gtk4::Label::new(Some(
                        "Sign in via Google, Email/Passkey, or Desktop Token in the sidebar to load your Organizations and Nested Team Vaults.",
                    ));
                    msg.set_xalign(0.0);
                    msg.set_wrap(true);
                    msg.add_css_class("tb-muted");
                    box_o.append(&msg);
                    return;
                }
                let orgs_hdr = gtk4::Label::new(Some(&format!("ORGANIZATIONS ({})", st.orgs.len())));
                orgs_hdr.set_xalign(0.0);
                orgs_hdr.add_css_class("tb-muted");
                box_o.append(&orgs_hdr);
                if st.orgs.is_empty() {
                    let none_lbl = gtk4::Label::new(Some("No organizations yet."));
                    none_lbl.set_xalign(0.0);
                    none_lbl.add_css_class("tb-muted");
                    box_o.append(&none_lbl);
                } else {
                    for org in &st.orgs {
                        let scope_val = format!("org:{}", org.id);
                        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                        row.add_css_class("tb-card");
                        let info_lbl = gtk4::Label::new(Some(&format!(
                            "{} ({}) · {}",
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
                            });
                        }
                        row.append(&info_lbl);
                        row.append(&switch_btn);
                        box_o.append(&row);
                    }
                }
                let teams_hdr = gtk4::Label::new(Some(&format!("NESTED TEAMS ({})", st.teams.len())));
                teams_hdr.set_xalign(0.0);
                teams_hdr.add_css_class("tb-muted");
                box_o.append(&teams_hdr);
                if st.teams.is_empty() {
                    let none_t = gtk4::Label::new(Some("No teams yet."));
                    none_t.set_xalign(0.0);
                    none_t.add_css_class("tb-muted");
                    box_o.append(&none_t);
                } else {
                    for team in &st.teams {
                        let scope_val = format!("team:{}", team.id);
                        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                        row.add_css_class("tb-card");
                        let t_lbl =
                            gtk4::Label::new(Some(&format!("{} ({})", team.name, team.role)));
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
                            });
                        }
                        row.append(&t_lbl);
                        row.append(&switch_btn);
                        box_o.append(&row);
                    }
                }
            })
        };
        render_orgs_page();

        let trigger_cloud_sync: Rc<dyn Fn()> = {
            let st_s = Rc::clone(&state);
            let u_lbl = user_lbl.clone();
            let u_sub = user_sub_lbl.clone();
            let sw_fn = Rc::clone(&rebuild_vault_switcher);
            let org_fn = Rc::clone(&render_orgs_page);
            let host_fn = Rc::clone(&render_hosts_fn);
            Rc::new(move || {
                let (origin, token_opt, vpath, local_groups, local_hosts) = {
                    let st = st_s.borrow();
                    (
                        st.server_origin.clone(),
                        st.access_token.clone(),
                        st.vault_path.clone(),
                        st.doc.groups.clone(),
                        st.doc.hosts.clone(),
                    )
                };
                let Some(tok) = token_opt else {
                    return;
                };
                u_sub.set_text("Syncing organizations & vaults…");
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let out = tokio::runtime::Runtime::new().map_or_else(
                        |e| Err(format!("runtime error: {e}")),
                        |rt| {
                            rt.block_on(LinuxWorkbenchState::fetch_cloud_workspace(
                                &origin,
                                &tok,
                                &vpath,
                                local_groups,
                                local_hosts,
                            ))
                            .map_err(|e| e.to_string())
                        },
                    );
                    let _ = tx.send(out);
                });
                let state_apply = Rc::clone(&st_s);
                let email_label = u_lbl.clone();
                let sync_subtitle = u_sub.clone();
                let switcher_refresh = Rc::clone(&sw_fn);
                let orgs_refresh = Rc::clone(&org_fn);
                let hosts_refresh = Rc::clone(&host_fn);
                gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                    match rx.try_recv() {
                        Ok(Ok(snap)) => {
                            let org_cnt = snap.orgs.len();
                            let team_cnt = snap.teams.len();
                            let email_disp = snap.email.clone();
                            let up = snap.pushed_count;
                            let down = snap.pulled_count;
                            state_apply.borrow_mut().apply_cloud_snapshot(snap);
                            email_label.set_text(&email_disp);
                            sync_subtitle.set_text(&format!(
                                "Synced · {org_cnt} org(s), {team_cnt} team(s) · ↑{up} ↓{down}"
                            ));
                            switcher_refresh();
                            orgs_refresh();
                            hosts_refresh("");
                            gtk4::glib::ControlFlow::Break
                        }
                        Ok(Err(err)) => {
                            sync_subtitle.set_text(&format!("Offline · {err}"));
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
        {
            let run_sync = Rc::clone(&trigger_cloud_sync);
            orgs_refresh_btn.connect_clicked(move |_| {
                run_sync();
            });
        }
        {
            let run_sync = Rc::clone(&trigger_cloud_sync);
            gtk4::glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
                run_sync();
            });
        }

        // Wire 2026 Account & Cloud Sync modal (Google + Email/Passkey OAuth + Desktop Token + collapsed Self-Hosted server)
        {
            let state_acct = Rc::clone(&state);
            let win_acct = window.clone();
            let status_lbl = ota_status.clone();
            let sync_trigger = Rc::clone(&trigger_cloud_sync);
            sign_in_btn.connect_clicked(move |_| {
                let dialog = adw::AlertDialog::new(Some("Sign in to TermBase"), None);
                dialog.add_response("close", "Close");
                dialog.set_close_response("close");

                let box_v = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
                box_v.set_width_request(360);

                let subtitle = gtk4::Label::new(Some(
                    "Sync encrypted hosts, SSH keys, and team vaults across all your devices.",
                ));
                subtitle.add_css_class("tb-auth-sub");
                subtitle.set_wrap(true);
                box_v.append(&subtitle);

                let google_btn = gtk4::Button::with_label("Continue with Google");
                google_btn.add_css_class("tb-btn-google");
                {
                    let st = Rc::clone(&state_acct);
                    let lbl = status_lbl.clone();
                    google_btn.connect_clicked(move |_| {
                        if let Ok(req) = st.borrow().start_pkce(Some("google")) {
                            let _ = std::process::Command::new("xdg-open")
                                .arg(&req.authorize_url)
                                .spawn();
                            lbl.set_text("Opened Google sign-in in browser");
                        }
                    });
                }
                box_v.append(&google_btn);

                let or_lbl = gtk4::Label::new(Some("or"));
                or_lbl.add_css_class("tb-muted");
                box_v.append(&or_lbl);

                let email_btn = gtk4::Button::with_label("Continue with Email or Passkey →");
                email_btn.add_css_class("tb-btn-neutral");
                {
                    let st = Rc::clone(&state_acct);
                    let lbl = status_lbl.clone();
                    email_btn.connect_clicked(move |_| {
                        if let Ok(req) = st.borrow().start_pkce(None) {
                            let _ = std::process::Command::new("xdg-open")
                                .arg(&req.authorize_url)
                                .spawn();
                            lbl.set_text("Opened email / passkey sign-in in browser");
                        }
                    });
                }
                box_v.append(&email_btn);

                let register_link = gtk4::LinkButton::with_label(
                    "https://account.termbase.app/?mode=register",
                    "New to TermBase? Create a free account",
                );
                box_v.append(&register_link);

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
                box_v.append(&tok_expander);

                let expander = gtk4::Expander::new(Some("Self-hosted server"));
                let sh_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                let origin_entry = gtk4::Entry::new();
                origin_entry.set_hexpand(true);
                origin_entry.set_placeholder_text(Some("https://termbase.company.internal"));
                origin_entry.set_text(&state_acct.borrow().server_origin);
                let connect_btn = gtk4::Button::with_label("Connect");
                connect_btn.add_css_class("tb-btn-primary");
                {
                    let st = Rc::clone(&state_acct);
                    let entry = origin_entry.clone();
                    let lbl = status_lbl.clone();
                    connect_btn.connect_clicked(move |_| {
                        let url = entry.text().trim().trim_end_matches('/').to_owned();
                        if url.starts_with("https://") || url.starts_with("http://127.0.0.1") {
                            st.borrow_mut().server_origin.clone_from(&url);
                            lbl.set_text(&format!("Server: {url}"));
                        }
                    });
                }
                sh_row.append(&origin_entry);
                sh_row.append(&connect_btn);
                expander.set_child(Some(&sh_row));
                box_v.append(&expander);

                let enc_lbl = gtk4::Label::new(Some("End-to-end encrypted · Built by Pixel Haven"));
                enc_lbl.add_css_class("tb-muted");
                box_v.append(&enc_lbl);

                dialog.set_extra_child(Some(&box_v));
                dialog.present(Some(&win_acct));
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
        let _ = std::fs::remove_file(tb_storage::secret_vault_path(&tmp));
        let _ = std::fs::remove_file(tb_storage::secret_master_key_path(&tmp));
    }
}
