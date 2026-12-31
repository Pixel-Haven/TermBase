//! Pure-neutral charcoal (`R = G = B`) GTK 4 CSS provider matching `docs/DESIGN_SYSTEM.md`.

use tb_core::{EnvironmentChrome, EnvironmentTier, ThemePalette, ThemeVariant};

/// Builds the GTK 4 CSS stylesheet enforcing pure-neutral surfaces and environment banners.
#[allow(clippy::too_many_lines)]
pub fn build_gtk_css(variant: ThemeVariant) -> String {
    let p = ThemePalette::for_variant(variant);
    let prod = EnvironmentChrome::for_tier(EnvironmentTier::Production);
    let stg = EnvironmentChrome::for_tier(EnvironmentTier::Staging);
    let local = EnvironmentChrome::for_tier(EnvironmentTier::Local);

    format!(
        r"
window, .background {{
    background-color: {canvas};
    color: {text};
}}
headerbar, .tb-tab-strip {{
    background-color: {rail};
    border-bottom: 1px solid {border};
    padding: 0 8px;
}}
.tb-tab {{
    padding: 4px 10px;
    border-radius: 5px;
    background: transparent;
    color: {muted};
    border: none;
    border-top: 2px solid transparent;
}}
.tb-tab-active {{
    background-color: {active_tab};
    color: {text};
    border-top-color: {brand};
}}
.tb-sidebar {{
    background-color: {panel};
    border-right: 1px solid {border};
    padding: 10px;
}}
.tb-nav-btn {{
    padding: 6px 10px;
    border-radius: 5px;
    color: {muted};
    background: transparent;
    border: none;
}}
.tb-nav-btn-active {{
    background-color: {active_tab};
    color: {text};
}}
.tb-toolbar {{
    background-color: {toolbar};
    border-bottom: 1px solid {border};
    padding: 8px 10px;
}}
.tb-command-bar {{
    background-color: {toolbar};
    border-top: 1px solid {border};
    padding: 6px 10px;
}}
.tb-terminal-view, .tb-terminal-view text {{
    background-color: {canvas};
    color: {text};
    font-family: 'JetBrains Mono', monospace;
    font-size: 13px;
}}
.tb-card {{
    background-color: {zebra};
    border: 1px solid {border};
    border-radius: 10px;
    padding: 12px 14px;
}}
.tb-group-card {{
    background-color: {panel};
    border: 1px solid {border};
    border-radius: 10px;
    padding: 12px 14px;
}}
.tb-section-hdr {{
    font-size: 11px;
    font-weight: 700;
    color: {muted};
    letter-spacing: 0.6px;
}}
.tb-env-prod {{
    background-color: {prod_banner};
    border-bottom: 1px solid {prod_border};
    color: #F5F5F5;
    padding: 4px 12px;
}}
.tb-env-stg {{
    background-color: {stg_banner};
    border-bottom: 1px solid {stg_border};
    color: #F5F5F5;
    padding: 4px 12px;
}}
.tb-env-local {{
    background-color: {local_banner};
    color: #F5F5F5;
    padding: 4px 12px;
}}
.tb-proto-badge {{
    background-color: {brand};
    color: #0D0D0D;
    border-radius: 8px;
    font-family: monospace;
    font-size: 12px;
    font-weight: 800;
}}
.tb-host-title {{
    font-size: 13.5px;
    font-weight: 700;
}}
.tb-badge-prod {{
    background-color: alpha({prod_border}, 0.16);
    color: {prod_border};
    border: 1px solid alpha({prod_border}, 0.45);
    border-radius: 999px;
    padding: 2px 8px;
    font-size: 9.5px;
    font-weight: 700;
}}
.tb-badge-stg {{
    background-color: alpha({stg_border}, 0.16);
    color: {stg_border};
    border: 1px solid alpha({stg_border}, 0.45);
    border-radius: 999px;
    padding: 2px 8px;
    font-size: 9.5px;
    font-weight: 700;
}}
.tb-badge-local {{
    background-color: alpha({brand}, 0.16);
    color: {brand};
    border: 1px solid alpha({brand}, 0.45);
    border-radius: 999px;
    padding: 2px 8px;
    font-size: 9.5px;
    font-weight: 700;
}}
.tb-accent {{
    color: {brand};
}}
.tb-muted {{
    color: {muted};
}}
.tb-btn-primary {{
    background-color: {brand};
    color: #0D0D0D;
    border: 1px solid {brand};
    border-radius: 8px;
    padding: 7px 12px;
    font-weight: 700;
}}
.tb-btn-google {{
    background-color: #F5F5F5;
    color: #111111;
    border: 1px solid #D4D4D4;
    border-radius: 8px;
    padding: 8px 14px;
    font-weight: 600;
}}
.tb-btn-neutral {{
    background-color: {canvas};
    color: {text};
    border: 1px solid {border};
    border-radius: 8px;
    padding: 7px 12px;
    font-weight: 600;
}}
.tb-auth-title {{
    font-size: 18px;
    font-weight: 700;
    color: {text};
}}
.tb-auth-sub {{
    font-size: 12px;
    color: {muted};
}}
.tb-tab-pill {{
    padding: 3px 8px;
    border-radius: 7px;
    background-color: {toolbar};
    color: {muted};
    border: 1px solid {border};
    border-bottom: 2px solid transparent;
}}
.tb-tab-pill-active {{
    background-color: {active_tab};
    color: {text};
    border-bottom-color: {brand};
}}
.tb-tab-pill-prod {{
    border-bottom-color: #E5484D;
}}
.tb-tab-pill-stg {{
    border-bottom-color: #D97706;
}}
.tb-btn-ai {{
    background-color: {ai_bg};
    color: {ai_fg};
    border: 1px solid {ai_border};
    border-radius: 6px;
    padding: 4px 8px;
    font-weight: 600;
}}
.tb-toast {{
    background-color: #134E2A;
    color: #FFFFFF;
    border-bottom: 1px solid #22C55E;
    padding: 5px 12px;
    font-size: 12px;
    font-weight: 600;
}}
.tb-status-bar {{
    background-color: {rail};
    border-top: 1px solid {border};
    padding: 3px 10px;
    font-size: 11px;
    color: {muted};
}}
.tb-multiexec-bar {{
    background-color: #2A1F0A;
    border-top: 1px solid #D97706;
    padding: 6px 10px;
}}
.tb-danger-btn {{
    color: #E5484D;
}}
.tb-proto-badge {{
    border-radius: 5px;
    padding: 2px 6px;
    font-size: 10px;
    font-weight: 700;
    font-family: monospace;
    color: #FFFFFF;
    background-color: #16A34A;
}}
.tb-proto-rdp {{ background-color: #0284C7; }}
.tb-proto-mosh {{ background-color: #7C3AED; }}
.tb-proto-telnet {{ background-color: #D97706; }}
.tb-proto-serial {{ background-color: #B45309; }}
.tb-proto-local {{ background-color: #3F3F46; }}
.tb-proto-ssm {{ background-color: #EA580C; }}
.tb-proto-k8s {{ background-color: #2563EB; }}
.tb-ota-card-ready {{
    background-color: {zebra};
    border: 1px solid {brand};
    border-radius: 10px;
    padding: 12px 14px;
}}
.tb-ota-card-err {{
    background-color: {zebra};
    border: 1px solid #E5484D;
    border-radius: 10px;
    padding: 12px 14px;
}}
.tb-ota-sig {{
    background-color: #134E2A;
    color: #4ADE80;
    border-radius: 999px;
    padding: 2px 8px;
    font-size: 10px;
    font-weight: 700;
}}
.tb-ota-pill {{
    background-color: {toolbar};
    color: {muted};
    border-radius: 999px;
    padding: 2px 7px;
    font-size: 10px;
    font-family: monospace;
}}
.tb-ota-progress trough {{
    min-height: 6px;
    border-radius: 999px;
    background-color: {border};
}}
.tb-ota-progress progress {{
    min-height: 6px;
    border-radius: 999px;
    background-color: {brand};
}}
",
        canvas = p.canvas,
        text = p.text,
        rail = p.rail,
        border = p.border,
        panel = p.panel,
        zebra = p.zebra,
        active_tab = p.active_tab,
        toolbar = p.toolbar,
        muted = p.muted,
        prod_banner = prod.banner,
        prod_border = prod.border,
        stg_banner = stg.banner,
        stg_border = stg.border,
        local_banner = local.banner,
        brand = p.brand_accent,
        ai_bg = if variant == ThemeVariant::Dark {
            "#221E33"
        } else {
            "#F3EFFE"
        },
        ai_fg = if variant == ThemeVariant::Dark {
            "#DDD6FE"
        } else {
            "#5B21B6"
        },
        ai_border = if variant == ThemeVariant::Dark {
            "#6D53B8"
        } else {
            "#8B5CF6"
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gtk_css_uses_pure_neutral_dark_and_light_tokens() {
        let dark = build_gtk_css(ThemeVariant::Dark);
        assert!(dark.contains("#191919"));
        assert!(dark.contains("#1E1E1E"));
        assert!(dark.contains("#7A0909"));
        assert!(!dark.contains("#0F172A"));

        let light = build_gtk_css(ThemeVariant::Light);
        assert!(light.contains("#FFFFFF"));
        assert!(light.contains("#EBEBEB"));
    }
}
