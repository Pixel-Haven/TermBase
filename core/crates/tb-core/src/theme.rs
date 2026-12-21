//! Pure-neutral charcoal (`R = G = B`) UI design tokens and dynamic environment chrome accents.
//!
//! Enforces the Design System contract: zero Tailwind slate, navy, or blue-tinted grays.

use serde::{Deserialize, Serialize};

use crate::host::EnvironmentTier;

/// UI color scheme variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeVariant {
    /// Pure-neutral charcoal dark mode (`#191919`–`#2D2D2D`).
    #[default]
    Dark,
    /// Pure-neutral white/gray light mode (`#FFFFFF`–`#EBEBEB`).
    Light,
}

/// Canonical pure-neutral structural color tokens (all surfaces strictly `R = G = B`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePalette {
    /// Tab strip backdrop, vault rail, and bottom status bar.
    pub rail: &'static str,
    /// Top active toolbar, split pane header, and MultiExec bar.
    pub toolbar: &'static str,
    /// Primary terminal background and SFTP file canvas.
    pub canvas: &'static str,
    /// Vault sidebar, Keychain inspector, Command Palette, and modals.
    pub panel: &'static str,
    /// Alternating list rows.
    pub zebra: &'static str,
    /// Subtle row/tab/button hover state.
    pub hover: &'static str,
    /// Active horizontal tab pill.
    pub active_tab: &'static str,
    /// Crisp 1px pure-neutral hairline divider.
    pub border: &'static str,
    /// Primary UI and default terminal foreground.
    pub text: &'static str,
    /// Secondary metadata, host IPs, and timestamps.
    pub muted: &'static str,
    /// Disabled controls and empty-state hints.
    pub subtle: &'static str,
    /// TermBase emerald brand accent.
    pub brand_accent: &'static str,
}

impl ThemePalette {
    /// Canonical pure-neutral Dark Mode palette (`docs/DESIGN_SYSTEM.md`).
    pub const DARK: Self = Self {
        rail: "#191919",
        toolbar: "#1D1D1D",
        canvas: "#1E1E1E",
        panel: "#222222",
        zebra: "#232323",
        hover: "#2A2A2A",
        active_tab: "#2D2D2D",
        border: "#333333",
        text: "#E5E5E5",
        muted: "#8E8E8E",
        subtle: "#555555",
        brand_accent: "#22C55E",
    };

    /// Canonical pure-neutral Light Mode palette (`docs/DESIGN_SYSTEM.md`).
    pub const LIGHT: Self = Self {
        rail: "#EBEBEB",
        toolbar: "#F2F2F2",
        canvas: "#FFFFFF",
        panel: "#F5F5F5",
        zebra: "#F9F9F9",
        hover: "#E8E8E8",
        active_tab: "#FFFFFF",
        border: "#DCDCDC",
        text: "#1A1A1A",
        muted: "#737373",
        subtle: "#A3A3A3",
        brand_accent: "#16A34A",
    };

    /// Returns the palette for the requested theme variant.
    pub const fn for_variant(variant: ThemeVariant) -> Self {
        match variant {
            ThemeVariant::Dark => Self::DARK,
            ThemeVariant::Light => Self::LIGHT,
        }
    }
}

/// Dynamic environment chrome colors for tabs, banners, and Safe Mode pills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnvironmentChrome {
    /// Full-width session banner background hex.
    pub banner: &'static str,
    /// Border highlight hex.
    pub border: &'static str,
    /// Tab strip indicator and badge accent hex.
    pub accent: &'static str,
}

impl EnvironmentChrome {
    /// Resolves the canonical environment chrome tokens for a host tier.
    pub const fn for_tier(tier: EnvironmentTier) -> Self {
        match tier {
            EnvironmentTier::Production => Self {
                banner: "#7A0909",
                border: "#B91C1C",
                accent: "#E5484D",
            },
            EnvironmentTier::Staging => Self {
                banner: "#78350F",
                border: "#B45309",
                accent: "#D97706",
            },
            EnvironmentTier::Local => Self {
                banner: "#134E2A",
                border: "#22C55E",
                accent: "#22C55E",
            },
            EnvironmentTier::Default => Self {
                banner: "#1D1D1D",
                border: "#333333",
                accent: "#22C55E",
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_pure_neutral_hex(hex: &str) {
        let raw = hex.strip_prefix('#').expect("hex must start with #");
        assert_eq!(raw.len(), 6, "hex {hex} must be #RRGGBB");
        let r = &raw[0..2];
        let g = &raw[2..4];
        let b = &raw[4..6];
        assert_eq!(r, g, "surface {hex} violates pure-neutral R=G=B contract");
        assert_eq!(g, b, "surface {hex} violates pure-neutral R=G=B contract");
    }

    #[test]
    fn dark_and_light_structural_tokens_are_pure_neutral() {
        for palette in [ThemePalette::DARK, ThemePalette::LIGHT] {
            for surface in [
                palette.rail,
                palette.toolbar,
                palette.canvas,
                palette.panel,
                palette.zebra,
                palette.hover,
                palette.active_tab,
                palette.border,
                palette.text,
                palette.muted,
                palette.subtle,
            ] {
                assert_pure_neutral_hex(surface);
            }
        }
    }

    #[test]
    fn environment_chrome_tokens_match_design_system() {
        let prod = EnvironmentChrome::for_tier(EnvironmentTier::Production);
        assert_eq!(prod.banner, "#7A0909");
        assert_eq!(prod.accent, "#E5484D");
        let stg = EnvironmentChrome::for_tier(EnvironmentTier::Staging);
        assert_eq!(stg.banner, "#78350F");
        assert_eq!(stg.accent, "#D97706");
        let local = EnvironmentChrome::for_tier(EnvironmentTier::Local);
        assert_eq!(local.banner, "#134E2A");
        assert_eq!(local.accent, "#22C55E");
    }
}
