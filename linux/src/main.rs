//! Native Linux GTK 4 + libadwaita TermBase entrypoint directly linked against `termbase-core`.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod theme;

use std::process::ExitCode;

use tb_core::{CORE_VERSION, EnvironmentTier, SafeModeLevel, ThemeVariant};
use tb_safemode::{SafeModeGuard, SafeModeVerdict};
use tb_term::{TerminalDimensions, TerminalEmulator};

fn main() -> ExitCode {
    #[cfg(feature = "gtk4-ui")]
    {
        return launch_gtk_app();
    }
    #[cfg(not(feature = "gtk4-ui"))]
    {
        let css = theme::build_gtk_css(ThemeVariant::Dark);
        if let Ok(dims) = TerminalDimensions::new(120, 36) {
            let mut emu = TerminalEmulator::new(dims);
            emu.feed(b"TermBase Linux Native Core Ready\r\n");
        }
        println!(
            "TermBase Linux {CORE_VERSION} (build with --features gtk4-ui on Linux with libgtk-4-dev & libadwaita-1-dev; CSS {} bytes)",
            css.len()
        );
        ExitCode::SUCCESS
    }
}

#[cfg(feature = "gtk4-ui")]
fn launch_gtk_app() -> ExitCode {
    use gtk4::prelude::*;
    use libadwaita as adw;

    let app = adw::Application::builder()
        .application_id("app.termbase.TermBase")
        .build();

    app.connect_activate(|app| {
        let provider = gtk4::CssProvider::new();
        provider.load_from_data(&theme::build_gtk_css(ThemeVariant::Dark));
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        let header = adw::HeaderBar::new();
        let label = gtk4::Label::new(Some("TermBase Native (GTK 4 + libadwaita + termbase-core)"));
        let vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        vbox.append(&header);
        vbox.append(&label);

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("TermBase")
            .default_width(1200)
            .default_height(740)
            .content(&vbox)
            .build();
        window.present();
    });

    if app.run() == gtk4::glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Helper verifying Linux direct Cargo link to `tb-safemode` + `tb-term` + `tb-pty`.
#[allow(dead_code)]
fn check_linux_core_safemode(cmd: &str) -> bool {
    let Ok(guard) = SafeModeGuard::builtin() else {
        return false;
    };
    matches!(
        guard.evaluate(
            cmd,
            EnvironmentTier::Production,
            SafeModeLevel::Guarded,
            true
        ),
        SafeModeVerdict::Challenge(_)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_direct_link_enforces_safemode_and_pty_protocol() {
        assert!(check_linux_core_safemode("sudo rm -rf /var/lib/postgresql"));
        assert!(!check_linux_core_safemode("ls -la /srv"));
        assert_eq!(tb_pty::PROTOCOL, tb_core::Protocol::LocalPty);
    }
}
