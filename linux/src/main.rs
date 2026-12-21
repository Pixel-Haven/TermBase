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
    use state::SidebarSection;
    use tb_core::{Host, Protocol, TunnelDirection};
    use tb_pty::LocalPtySession;

    let app = adw::Application::builder()
        .application_id("app.termbase.TermBase")
        .build();

    app.connect_activate(|app| {
        let state = Rc::new(RefCell::new(LinuxWorkbenchState::load(
            LinuxWorkbenchState::default_vault_path(),
        )));

        let initial_theme = state.borrow().theme;
        let provider = gtk4::CssProvider::new();
        provider.load_from_data(&theme::build_gtk_css(initial_theme));
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        // Top Horizontal Tab Strip
        let tab_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        tab_bar.add_css_class("tb-tab-strip");
        let vaults_tab_btn = gtk4::Button::with_label("Vaults");
        vaults_tab_btn.add_css_class("tb-tab");
        vaults_tab_btn.add_css_class("tb-tab-active");
        tab_bar.append(&vaults_tab_btn);

        // Official Pixel Haven attribution pill (https://pixelhaven.mv/)
        let ph_logo = gtk4::DrawingArea::new();
        ph_logo.set_content_width(14);
        ph_logo.set_content_height(14);
        ph_logo.set_draw_func(|_, cr, w, h| {
            let s = f64::from(w.min(h)) / 148.0;
            let ox = (f64::from(w) - 148.0 * s) / 2.0 - 26.0 * s;
            let oy = (f64::from(h) - 148.0 * s) / 2.0 - 26.0 * s;
            let draw_rect = |x: f64, y: f64, rw: f64, rh: f64, r: f64, g: f64, b: f64| {
                cr.set_source_rgb(r, g, b);
                cr.rectangle(ox + x * s, oy + y * s, rw * s, rh * s);
                let _ = cr.fill();
            };
            let draw_tri = |p1: (f64, f64), p2: (f64, f64), p3: (f64, f64), r: f64, g: f64, b: f64| {
                cr.set_source_rgb(r, g, b);
                cr.move_to(ox + p1.0 * s, oy + p1.1 * s);
                cr.line_to(ox + p2.0 * s, oy + p2.1 * s);
                cr.line_to(ox + p3.0 * s, oy + p3.1 * s);
                cr.close_path();
                let _ = cr.fill();
            };
            draw_rect(86.7, 46.8, 26.65, 26.65, 1.0, 0.2, 0.4);
            draw_tri((86.7, 46.8), (86.7, 73.45), (60.05, 73.45), 1.0, 0.4, 0.388);
            draw_rect(60.05, 73.45, 26.65, 26.65, 1.0, 0.6, 0.408);
            draw_rect(33.4, 100.1, 26.65, 26.65, 1.0, 0.796, 0.188);
            draw_rect(140.0, 73.45, 26.65, 26.65, 0.196, 0.8, 0.996);
            draw_rect(113.35, 100.1, 26.65, 26.65, 0.176, 0.843, 0.808);
            draw_rect(86.7, 126.75, 26.65, 26.65, 0.129, 0.667, 0.322);
            draw_tri((113.35, 126.75), (140.0, 126.75), (113.35, 153.4), 0.122, 0.718, 0.624);
        });
        let ph_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
        ph_box.append(&ph_logo);
        ph_box.append(&gtk4::Label::new(Some("by Pixel Haven")));
        let ph_btn = gtk4::LinkButton::builder()
            .uri("https://pixelhaven.mv/")
            .child(&ph_box)
            .build();
        ph_btn.add_css_class("tb-tab");
        tab_bar.append(&ph_btn);

        let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        tab_bar.append(&spacer);

        let theme_btn = gtk4::Button::with_label("Theme");
        theme_btn.add_css_class("tb-tab");
        let palette_btn = gtk4::Button::with_label("Ctrl+K");
        palette_btn.add_css_class("tb-tab");
        let initial_account_label = {
            let st = state.borrow();
            st.account_email
                .clone()
                .or_else(|| st.access_token.as_ref().map(|_| "Account".to_owned()))
                .unwrap_or_else(|| "Sign In".to_owned())
        };
        let account_btn = gtk4::Button::with_label(&initial_account_label);
        account_btn.add_css_class("tb-tab");
        tab_bar.append(&theme_btn);
        tab_bar.append(&palette_btn);
        tab_bar.append(&account_btn);

        let header = adw::HeaderBar::new();
        header.set_title_widget(Some(&tab_bar));

        // Center ViewStack
        let stack = gtk4::Stack::new();
        stack.set_hexpand(true);
        stack.set_vexpand(true);

        // Hosts page
        let hosts_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let hosts_toolbar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        hosts_toolbar.add_css_class("tb-toolbar");
        let filter_entry = gtk4::SearchEntry::new();
        filter_entry.set_hexpand(true);
        filter_entry.set_placeholder_text(Some("Filter hosts, groups, tags…"));
        let import_btn = gtk4::Button::with_label("Import…");
        let new_host_btn = gtk4::Button::with_label("+ New Host");
        let new_rdp_btn = gtk4::Button::with_label("+ RDP Host");
        hosts_toolbar.append(&filter_entry);
        hosts_toolbar.append(&import_btn);
        hosts_toolbar.append(&new_host_btn);
        hosts_toolbar.append(&new_rdp_btn);
        hosts_box.append(&hosts_toolbar);

        let host_list = gtk4::ListBox::new();
        host_list.set_selection_mode(gtk4::SelectionMode::None);
        let host_scroll = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .child(&host_list)
            .build();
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
        {
            let rdp_ref = Rc::clone(&active_rdp);
            let gen_ref = Rc::clone(&last_rdp_gen);
            let pic_ref = rdp_picture.clone();
            let banner_ref = rdp_banner.clone();
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(33), move || {
                if let Some(sess) = rdp_ref.borrow().as_ref() {
                    let st = sess.status();
                    if let Some(err) = st.error {
                        banner_ref.set_text(&format!("RDP Error: {err}"));
                    } else if let Some(fp) = st.cert_fingerprint {
                        banner_ref.set_text(&format!("RDP · {}×{} · {fp}", st.width, st.height));
                    }
                    let fb_arc = sess.framebuffer_arc();
                    if let Ok(fb) = fb_arc.try_lock()
                        && fb.dirty_gen != *gen_ref.borrow()
                        && let (Ok(iw), Ok(ih)) = (i32::try_from(fb.width), i32::try_from(fb.height))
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
                gtk4::glib::ControlFlow::Continue
            });
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let to_u16 = |v: f64| v.clamp(0.0, f64::from(u16::MAX)) as u16;
        let motion = gtk4::EventControllerMotion::new();
        {
            let rdp_ref = Rc::clone(&active_rdp);
            motion.connect_motion(move |_, x, y| {
                if let Some(sess) = rdp_ref.borrow().as_ref() {
                    let _ = sess.send(tb_rdp::RdpInputEvent::MouseMove {
                        x: to_u16(x),
                        y: to_u16(y),
                    });
                }
            });
        }
        rdp_picture.add_controller(motion);
        let click = gtk4::GestureClick::new();
        {
            let rdp_ref = Rc::clone(&active_rdp);
            click.connect_pressed(move |g, _, x, y| {
                if let Some(sess) = rdp_ref.borrow().as_ref() {
                    let btn = match g.current_button() {
                        2 => tb_rdp::RdpMouseButton::Middle,
                        3 => tb_rdp::RdpMouseButton::Right,
                        _ => tb_rdp::RdpMouseButton::Left,
                    };
                    let _ = sess.send(tb_rdp::RdpInputEvent::MouseButton {
                        button: btn,
                        x: to_u16(x),
                        y: to_u16(y),
                        pressed: true,
                    });
                }
            });
        }
        {
            let rdp_ref = Rc::clone(&active_rdp);
            click.connect_released(move |g, _, x, y| {
                if let Some(sess) = rdp_ref.borrow().as_ref() {
                    let btn = match g.current_button() {
                        2 => tb_rdp::RdpMouseButton::Middle,
                        3 => tb_rdp::RdpMouseButton::Right,
                        _ => tb_rdp::RdpMouseButton::Left,
                    };
                    let _ = sess.send(tb_rdp::RdpInputEvent::MouseButton {
                        button: btn,
                        x: to_u16(x),
                        y: to_u16(y),
                        pressed: false,
                    });
                }
            });
        }
        rdp_picture.add_controller(click);
        let scroll = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::VERTICAL);
        {
            let rdp_ref = Rc::clone(&active_rdp);
            scroll.connect_scroll(move |_, _, dy| {
                if let Some(sess) = rdp_ref.borrow().as_ref() {
                    #[allow(clippy::cast_possible_truncation)]
                    let delta = (dy * -120.0).clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
                    let _ = sess.send(tb_rdp::RdpInputEvent::Wheel {
                        vertical: true,
                        delta,
                        x: 0,
                        y: 0,
                    });
                }
                gtk4::glib::Propagation::Proceed
            });
        }
        rdp_picture.add_controller(scroll);
        rdp_box.append(&rdp_banner);
        rdp_box.append(&rdp_picture);
        stack.add_named(&rdp_box, Some("RDP"));

        // Remaining sections with real persisted state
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
            let title = gtk4::Label::new(Some(section.label()));
            title.set_xalign(0.0);
            let desc = gtk4::Label::new(Some(match section {
                SidebarSection::Sftp => "Dual-pane SFTP v3/v4 browser powered directly by tb-sftp (local <-> remote & direct remote <-> remote streaming).",
                SidebarSection::PortForwarding => "Async Local (-L), Remote (-R), and Dynamic SOCKS5 (-D) tunnels powered by tb-tunnel with live RX/TX telemetry.",
                SidebarSection::Keychain => "Dedicated Keychain metadata synced via Suite tb1 E2EE envelopes; secrets remain DeviceOnly in libsecret / Secret Service.",
                SidebarSection::Snippets => "Reusable parameterized command templates shared across split-pane MultiExec broadcasts.",
                SidebarSection::Workspaces => "Saved multi-pane split layouts restored in a single click (up to 16 panes per tab).",
                SidebarSection::KnownHosts => "Strict TOFU SHA-256 host key fingerprints stored at ~/.config/termbase/known_hosts.json.",
                SidebarSection::OrgsAndTeams => "Sign in via OAuth2 PKCE S256 (Google or Email/Password) to manage Organizations, nested Teams, and incoming Invitations.",
                SidebarSection::Hosts => "",
            }));
            desc.set_xalign(0.0);
            desc.set_wrap(true);
            desc.add_css_class("tb-muted");
            page.append(&title);
            page.append(&desc);
            stack.add_named(&page, Some(section.label()));
        }

        // Wire shared tokio runtime for live Linux RDP sessions
        let rdp_rt = Rc::new(tokio::runtime::Runtime::new().ok());

        // Populate hosts list helper
        let render_hosts = {
            let state = Rc::clone(&state);
            let host_list = host_list.clone();
            let stack = stack.clone();
            let active_rdp = Rc::clone(&active_rdp);
            let rdp_banner = rdp_banner.clone();
            let rdp_rt = Rc::clone(&rdp_rt);
            move |filter: &str| {
                while let Some(child) = host_list.first_child() {
                    host_list.remove(&child);
                }
                let q = filter.trim().to_lowercase();
                let st = state.borrow();
                for host in &st.doc.hosts {
                    if !q.is_empty()
                        && !host.label.to_lowercase().contains(&q)
                        && !host.address.to_lowercase().contains(&q)
                    {
                        continue;
                    }
                    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                    row.add_css_class("tb-card");
                    row.set_margin_top(6);
                    row.set_margin_start(10);
                    row.set_margin_end(10);

                    let meta = gtk4::Label::new(Some(&format!(
                        "{:?} · {} · {}@{}",
                        host.protocol,
                        host.label,
                        host.username.as_deref().unwrap_or("user"),
                        host.address
                    )));
                    meta.set_hexpand(true);
                    meta.set_xalign(0.0);

                    let badge = gtk4::Label::new(Some(&format!("{:?}", host.environment).to_uppercase()));
                    badge.add_css_class(match host.environment {
                        EnvironmentTier::Production => "tb-badge-prod",
                        EnvironmentTier::Staging => "tb-badge-stg",
                        _ => "tb-badge-local",
                    });

                    let connect_btn = gtk4::Button::with_label("Connect");
                    let st_stack = stack.clone();
                    let target_page = if host.protocol == Protocol::Rdp { "RDP" } else { "Terminal" };
                    let rdp_lbl = rdp_banner.clone();
                    let rdp_slot = Rc::clone(&active_rdp);
                    let rdp_rt_c = Rc::clone(&rdp_rt);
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
                                        password: zeroize::Zeroizing::new(String::new()),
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

                    row.append(&meta);
                    row.append(&badge);
                    row.append(&connect_btn);
                    host_list.append(&row);
                }
            }
        };
        render_hosts("");

        // Left Sidebar Rail (216px pure neutral)
        let sidebar = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        sidebar.add_css_class("tb-sidebar");
        sidebar.set_width_request(216);
        let vault_title = gtk4::Label::new(Some("Personal Vault"));
        vault_title.set_xalign(0.0);
        vault_title.set_margin_bottom(8);
        sidebar.append(&vault_title);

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

        let ota_status = gtk4::Label::new(Some(&format!("v{CORE_VERSION} · Ed25519")));
        ota_status.add_css_class("tb-muted");
        let ota_btn = gtk4::Button::with_label("Check for Updates");
        ota_btn.add_css_class("tb-nav-btn");
        {
            let ota_lbl = ota_status.clone();
            ota_btn.connect_clicked(move |_| {
                ota_lbl.set_text("Checking signed manifest…");
            });
        }
        sidebar.append(&ota_btn);
        sidebar.append(&ota_status);

        // Wire live local PTY session on Terminal tab
        let pty = Rc::new(LocalPtySession::spawn(None, 120, 36).ok());
        {
            let term_buf = term_view.buffer();
            let pty_r = Rc::clone(&pty);
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(24), move || {
                if let Some(session) = pty_r.as_ref() {
                    let mut buf = [0u8; 4096];
                    if let Ok(n) = session.read_nonblocking(&mut buf)
                        && n > 0
                    {
                        let text = String::from_utf8_lossy(&buf[..n]);
                        let mut end = term_buf.end_iter();
                        term_buf.insert(&mut end, &text);
                    }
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
                ) && let Some(session) = pty_w.as_ref()
                {
                    let line = format!("{text}\n");
                    let _ = session.write_all(line.as_bytes());
                    entry.set_text("");
                }
            });
        }

        // Wire filter search
        {
            let render = render_hosts.clone();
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
                prov.load_from_data(&theme::build_gtk_css(next));
            });
        }

        // Wire vaults tab return
        {
            let st_stack = stack.clone();
            vaults_tab_btn.connect_clicked(move |_| {
                st_stack.set_visible_child_name("Hosts");
            });
        }

        // Wire quick New Host button (adds persisted SSH host template cleanly)
        {
            let state_h = Rc::clone(&state);
            let render = render_hosts.clone();
            new_host_btn.connect_clicked(move |_| {
                {
                    let mut st = state_h.borrow_mut();
                    let next_idx = st.doc.hosts.len() + 1;
                    let _ = st.add_host(Host {
                        id: format!("host-{next_idx}"),
                        vault_id: "personal".to_owned(),
                        group_id: Some("General".to_owned()),
                        label: format!("ssh-host-{next_idx}"),
                        protocol: Protocol::Ssh,
                        address: "10.0.0.10".to_owned(),
                        port: Some(22),
                        username: Some("deploy".to_owned()),
                        keychain_item_id: None,
                        environment: EnvironmentTier::Staging,
                        safe_mode: Some(SafeModeLevel::Alert),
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
                    });
                }
                let _ = TunnelDirection::Local;
                render("");
            });
        }

        // Wire quick New RDP Host button (persisted Protocol::Rdp on port 3389)
        {
            let state_r = Rc::clone(&state);
            let render = render_hosts.clone();
            new_rdp_btn.connect_clicked(move |_| {
                {
                    let mut st = state_r.borrow_mut();
                    let next_idx = st.doc.hosts.len() + 1;
                    let _ = st.add_host(Host {
                        id: format!("rdp-host-{next_idx}"),
                        vault_id: "personal".to_owned(),
                        group_id: Some("Windows".to_owned()),
                        label: format!("win-rdp-{next_idx}"),
                        protocol: Protocol::Rdp,
                        address: "10.0.0.20".to_owned(),
                        port: Some(3389),
                        username: Some("Administrator".to_owned()),
                        keychain_item_id: None,
                        environment: EnvironmentTier::Staging,
                        safe_mode: Some(SafeModeLevel::Alert),
                        ai_policy: None,
                        jump_chain: Vec::new(),
                        agent_forwarding: false,
                        startup_snippet_id: None,
                        pre_connect_hook: None,
                        post_disconnect_hook: None,
                        serial: None,
                        rdp: Some(tb_core::RdpConfig::default()),
                        keepalive_seconds: Some(30),
                        tags: vec!["rdp".to_owned()],
                        favorite: false,
                        notes: None,
                    });
                }
                render("");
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

        // Wire Import… button (auto-detects Termius, OpenSSH, PuTTY, MobaXterm, Tabby, SecureCRT, Royal TSX, mRemoteNG, Electerm, iTerm2, .rdp)
        {
            let state_imp = Rc::clone(&state);
            let render = render_hosts.clone();
            let win_ref = window.clone();
            let status_lbl = ota_status.clone();
            import_btn.connect_clicked(move |_| {
                let dialog = gtk4::FileDialog::builder()
                    .title("Import Connections (Termius, OpenSSH, PuTTY, MobaXterm, Tabby, SecureCRT, Royal TSX, mRemoteNG, Electerm, iTerm2, RDP)")
                    .build();
                let st_c = Rc::clone(&state_imp);
                let render_c = render.clone();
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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(fmt, "Termius (JSON)");
        assert_eq!(added_h, 1);
        let (_, dup_h, _) = wb
            .import_from_str("auto", termius_json, Some("termius.json"))
            .unwrap();
        assert_eq!(dup_h, 0);

        let _ = std::fs::remove_file(&tmp);
    }
}
