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
.tb-badge-prod {{
    background-color: {prod_banner};
    color: #F5F5F5;
    border-radius: 4px;
    padding: 2px 6px;
    font-size: 10px;
    font-weight: 700;
}}
.tb-badge-stg {{
    background-color: {stg_banner};
    color: #F5F5F5;
    border-radius: 4px;
    padding: 2px 6px;
    font-size: 10px;
    font-weight: 700;
}}
.tb-badge-local {{
    background-color: {local_banner};
    color: #F5F5F5;
    border-radius: 4px;
    padding: 2px 6px;
    font-size: 10px;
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
