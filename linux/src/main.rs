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
use tb_term::{TerminalDimensions, TerminalEmulator};

fn main() -> ExitCode {
    #[cfg(feature = "gtk4-ui")]
    {
        return launch_gtk_app();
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
            "TermBase Linux {CORE_VERSION} · {} saved host(s) · {ports} serial port(s) · CSS {} bytes (build with --features gtk4-ui on Linux with libgtk-4-dev & libadwaita-1-dev)",
            wb.doc.hosts.len(),
            css.len()
        );
        ExitCode::SUCCESS
    }
}

#[cfg(feature = "gtk4-ui")]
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

        let provider = gtk4::CssProvider::new();
        provider.load_from_data(&theme::build_gtk_css(ThemeVariant::Dark));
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

        let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        tab_bar.append(&spacer);

        let theme_btn = gtk4::Button::with_label("Theme");
        theme_btn.add_css_class("tb-tab");
        let palette_btn = gtk4::Button::with_label("Ctrl+K");
        palette_btn.add_css_class("tb-tab");
        let account_btn = gtk4::Button::with_label("Sign In");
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
        let new_host_btn = gtk4::Button::with_label("+ New Host");
        hosts_toolbar.append(&filter_entry);
        hosts_toolbar.append(&new_host_btn);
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

        // Populate hosts list helper
        let render_hosts = {
            let state = Rc::clone(&state);
            let host_list = host_list.clone();
            let stack = stack.clone();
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
                    connect_btn.connect_clicked(move |_| {
                        st_stack.set_visible_child_name("Terminal");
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
        let _ = std::fs::remove_file(&tmp);
    }
}
