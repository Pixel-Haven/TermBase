package config

import "testing"

func mapLookup(vals map[string]string) func(string) (string, bool) {
	return func(k string) (string, bool) {
		v, ok := vals[k]
		return v, ok
	}
}

func TestLoadSelfhostedDefaultsAreAirGapped(t *testing.T) {
	t.Parallel()

	cfg, err := Load(mapLookup(map[string]string{
		"PROFILE":       "selfhosted",
		"PUBLIC_ORIGIN": "https://termbase.acme.internal/",
	}))
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if cfg.Profile != ProfileSelfhosted {
		t.Fatalf("expected selfhosted profile, got %q", cfg.Profile)
	}
	if cfg.PublicOrigin != "https://termbase.acme.internal" {
		t.Fatalf("expected trimmed public origin, got %q", cfg.PublicOrigin)
	}
	if cfg.BillingEnabled() {
		t.Fatal("billing must be strictly disabled in PROFILE=selfhosted")
	}
	if cfg.DonationsEnabled() {
		t.Fatal("donations must be strictly disabled in PROFILE=selfhosted")
	}
	if cfg.AIFreeRelayEnabled() {
		t.Fatal("AI relay must be disabled by default in PROFILE=selfhosted")
	}
	if cfg.OTAUpdatesEnabled() {
		t.Fatal("OTA updates must be disabled by default in PROFILE=selfhosted without local/internal manifest")
	}
}

func TestLoadSaasEnablesBillingAndRejectsInvalidProxyConfig(t *testing.T) {
	t.Parallel()

	cfg, err := Load(mapLookup(map[string]string{
		"PROFILE":             "saas",
		"PUBLIC_ORIGIN":       "https://api.termbase.app",
		"CLIENT_IP_MODE":      "xff",
		"TRUSTED_PROXY_CIDRS": "10.0.0.0/8, 172.16.0.0/12",
	}))
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if !cfg.BillingEnabled() || !cfg.DonationsEnabled() || !cfg.OTAUpdatesEnabled() {
		t.Fatal("expected billing, donations, and OTA updates enabled in PROFILE=saas")
	}
	if len(cfg.TrustedProxyCIDRs) != 2 {
		t.Fatalf("expected 2 trusted proxy CIDRs, got %d", len(cfg.TrustedProxyCIDRs))
	}

	// Missing TRUSTED_PROXY_CIDRS for xff must fail fast.
	if _, err := Load(mapLookup(map[string]string{
		"PROFILE":        "selfhosted",
		"CLIENT_IP_MODE": "xff",
	})); err == nil {
		t.Fatal("expected error when CLIENT_IP_MODE=xff without TRUSTED_PROXY_CIDRS")
	}

	// Invalid profile must fail fast.
	if _, err := Load(mapLookup(map[string]string{
		"PROFILE": "unknown",
	})); err == nil {
		t.Fatal("expected error for unknown PROFILE")
	}

	// Enabling magic_link or both MUST require outbound email configuration first.
	for _, mode := range []string{"magic_link", "both"} {
		if _, err := Load(mapLookup(map[string]string{
			"PROFILE":               "selfhosted",
			"PUBLIC_ORIGIN":         "https://termbase.acme.internal",
			"AUTH_EMAIL_LOGIN_MODE": mode,
		})); err == nil {
			t.Fatalf("expected error for AUTH_EMAIL_LOGIN_MODE=%q without outbound email", mode)
		}
		okCfg, err := Load(mapLookup(map[string]string{
			"PROFILE":               "selfhosted",
			"PUBLIC_ORIGIN":         "https://termbase.acme.internal",
			"AUTH_EMAIL_LOGIN_MODE": mode,
			"MAIL_DRIVER":           "smtp",
			"MAIL_FROM_ADDRESS":     "auth@acme.internal",
			"SMTP_HOST":             "smtp.acme.internal",
		}))
		if err != nil || !okCfg.MailConfigured() || okCfg.AuthEmailLoginMode != mode {
			t.Fatalf("expected AUTH_EMAIL_LOGIN_MODE=%q to pass once SMTP configured: err=%v", mode, err)
		}
	}
}
