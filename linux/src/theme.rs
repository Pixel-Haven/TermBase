//! Pure-neutral charcoal (`R = G = B`) GTK 4 CSS provider matching `docs/DESIGN_SYSTEM.md`.

use tb_core::{EnvironmentChrome, EnvironmentTier, ThemePalette, ThemeVariant};

/// Builds the GTK 4 CSS stylesheet enforcing pure-neutral surfaces and environment banners.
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
}}
.tb-sidebar {{
    background-color: {panel};
    border-right: 1px solid {border};
}}
.tb-toolbar {{
    background-color: {toolbar};
    border-bottom: 1px solid {border};
}}
.tb-env-prod {{
    background-color: {prod_banner};
    border-bottom: 1px solid {prod_border};
    color: #F5F5F5;
}}
.tb-env-stg {{
    background-color: {stg_banner};
    border-bottom: 1px solid {stg_border};
    color: #F5F5F5;
}}
.tb-env-local {{
    background-color: {local_banner};
    color: #F5F5F5;
}}
.tb-accent {{
    color: {brand};
}}
",
        canvas = p.canvas,
        text = p.text,
        rail = p.rail,
        border = p.border,
        panel = p.panel,
        toolbar = p.toolbar,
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
