// Package config loads and fail-fast validates termbase-cloud deployment configuration.
package config

import (
	"errors"
	"fmt"
	"net/netip"
	"net/url"
	"os"
	"strconv"
	"strings"
)

// Profile governs dual-mode SaaS vs air-gapped self-hosted module mounting.
type Profile string

const (
	// ProfileSaas enables PixelHaven managed TermBase Cloud modules (including Swipe billing).
	ProfileSaas Profile = "saas"
	// ProfileSelfhosted runs completely air-gapped with zero outbound *.termbase.app calls and billing unmounted.
	ProfileSelfhosted Profile = "selfhosted"
)

// ClientIPMode controls proxy-safe client IP extraction for audit logs and rate limiting.
type ClientIPMode string

const (
	// ClientIPModeNone uses the direct TCP remote address only.
	ClientIPModeNone ClientIPMode = "none"
	// ClientIPModeXFF parses X-Forwarded-For only from TrustedProxyCIDRs.
	ClientIPModeXFF ClientIPMode = "xff"
	// ClientIPModeHeader parses a configured single-value header only from TrustedProxyCIDRs.
	ClientIPModeHeader ClientIPMode = "header"
)

// Config holds validated runtime configuration for termbase-cloud.
type Config struct {
	Profile            Profile
	ListenAddr         string
	PublicOrigin       string
	DatabaseURL        string
	ClientIPMode       ClientIPMode
	ClientIPHeader     string
	TrustedProxyCIDRs  []netip.Prefix
	SigningSeedB64     string
	OIDCIssuer         string
	OIDCClientID       string
	UpdateManifestFile string
	UpdateManifestURL  string
	SwipeAPIURL        string
	SwipeAPIKey        string
	SwipeWebhookSecret string
	CFAIAccountID      string
	CFAIApiToken       string
	CFAIModel          string
	CFAIDailyLimit     int
	Version            string
}

// DefaultVersion is overridden at release build time via -ldflags.
const DefaultVersion = "0.1.0-dev"

// LoadFromEnv loads and validates Config from environment variables.
func LoadFromEnv() (Config, error) {
	return Load(os.LookupEnv)
}

// Load reads and validates Config using the provided lookup function.
func Load(lookup func(string) (string, bool)) (Config, error) {
	get := func(key, fallback string) string {
		if v, ok := lookup(key); ok && strings.TrimSpace(v) != "" {
			return strings.TrimSpace(v)
		}
		return fallback
	}

	rawProfile := strings.ToLower(get("PROFILE", string(ProfileSelfhosted)))
	var profile Profile
	switch rawProfile {
	case string(ProfileSaas):
		profile = ProfileSaas
	case string(ProfileSelfhosted):
		profile = ProfileSelfhosted
	default:
		return Config{}, fmt.Errorf("invalid PROFILE %q: must be %q or %q", rawProfile, ProfileSaas, ProfileSelfhosted)
	}

	rawIPMode := strings.ToLower(get("CLIENT_IP_MODE", string(ClientIPModeNone)))
	var ipMode ClientIPMode
	switch rawIPMode {
	case string(ClientIPModeNone):
		ipMode = ClientIPModeNone
	case string(ClientIPModeXFF):
		ipMode = ClientIPModeXFF
	case string(ClientIPModeHeader):
		ipMode = ClientIPModeHeader
	default:
		return Config{}, fmt.Errorf("invalid CLIENT_IP_MODE %q: must be none, xff, or header", rawIPMode)
	}

	var trusted []netip.Prefix
	if rawCIDRs := get("TRUSTED_PROXY_CIDRS", ""); rawCIDRs != "" {
		for part := range strings.SplitSeq(rawCIDRs, ",") {
			trimmed := strings.TrimSpace(part)
			if trimmed == "" {
				continue
			}
			prefix, err := netip.ParsePrefix(trimmed)
			if err != nil {
				return Config{}, fmt.Errorf("invalid TRUSTED_PROXY_CIDRS entry %q: %w", trimmed, err)
			}
			trusted = append(trusted, prefix)
		}
	}

	dailyLimit := 20
	if rawLimit := get("CF_AI_DAILY_LIMIT", ""); rawLimit != "" {
		n, err := strconv.Atoi(rawLimit)
		if err != nil || n < 1 {
			return Config{}, fmt.Errorf("invalid CF_AI_DAILY_LIMIT %q: must be positive integer", rawLimit)
		}
		dailyLimit = n
	}

	cfg := Config{
		Profile:            profile,
		ListenAddr:         get("LISTEN_ADDR", ":8080"),
		PublicOrigin:       strings.TrimRight(get("PUBLIC_ORIGIN", "https://api.termbase.app"), "/"),
		DatabaseURL:        get("DATABASE_URL", ""),
		ClientIPMode:       ipMode,
		ClientIPHeader:     get("CLIENT_IP_HEADER", ""),
		TrustedProxyCIDRs:  trusted,
		SigningSeedB64:     get("SIGNING_ED25519_SEED_B64", ""),
		OIDCIssuer:         strings.TrimRight(get("OIDC_ISSUER", ""), "/"),
		OIDCClientID:       get("OIDC_CLIENT_ID", ""),
		UpdateManifestFile: get("UPDATE_MANIFEST_FILE", ""),
		UpdateManifestURL:  get("UPDATE_MANIFEST_URL", ""),
		SwipeAPIURL:        strings.TrimRight(get("SWIPE_API_URL", "https://api.swipe.mv"), "/"),
		SwipeAPIKey:        get("SWIPE_API_KEY", ""),
		SwipeWebhookSecret: get("SWIPE_WEBHOOK_SECRET", ""),
		CFAIAccountID:      get("CF_AI_ACCOUNT_ID", ""),
		CFAIApiToken:       get("CF_AI_API_TOKEN", ""),
		CFAIModel:          get("CF_AI_MODEL", "@cf/qwen/qwen2.5-coder-32b-instruct"),
		CFAIDailyLimit:     dailyLimit,
		Version:            DefaultVersion,
	}

	if err := cfg.Validate(); err != nil {
		return Config{}, err
	}
	return cfg, nil
}

// Validate enforces profile invariants and proxy safety rules.
func (c Config) Validate() error {
	if c.Profile != ProfileSaas && c.Profile != ProfileSelfhosted {
		return fmt.Errorf("unsupported profile %q", c.Profile)
	}
	if strings.TrimSpace(c.ListenAddr) == "" {
		return errors.New("LISTEN_ADDR must be non-empty")
	}
	u, err := url.Parse(c.PublicOrigin)
	if err != nil || u.Scheme == "" || u.Host == "" {
		return fmt.Errorf("PUBLIC_ORIGIN %q must be a valid absolute URL", c.PublicOrigin)
	}
	if (c.ClientIPMode == ClientIPModeXFF || c.ClientIPMode == ClientIPModeHeader) && len(c.TrustedProxyCIDRs) == 0 {
		return fmt.Errorf("CLIENT_IP_MODE=%q requires non-empty TRUSTED_PROXY_CIDRS", c.ClientIPMode)
	}
	if c.ClientIPMode == ClientIPModeHeader && strings.TrimSpace(c.ClientIPHeader) == "" {
		return errors.New("CLIENT_IP_MODE=header requires CLIENT_IP_HEADER")
	}
	return nil
}

// BillingEnabled reports whether Swipe subscription billing routes are mounted.
// Strictly false in PROFILE=selfhosted.
func (c Config) BillingEnabled() bool {
	return c.Profile == ProfileSaas
}

// DonationsEnabled reports whether account-free Swipe donation routes are mounted.
// Strictly false in PROFILE=selfhosted.
func (c Config) DonationsEnabled() bool {
	return c.Profile == ProfileSaas
}

// AIFreeRelayEnabled reports whether the Cloudflare Workers AI free relay is active.
// Disabled by default in PROFILE=selfhosted unless explicitly configured by the operator.
func (c Config) AIFreeRelayEnabled() bool {
	return c.CFAIAccountID != "" && c.CFAIApiToken != ""
}

// OTAUpdatesEnabled reports whether OTA update metadata is served.
func (c Config) OTAUpdatesEnabled() bool {
	if c.Profile == ProfileSaas {
		return true
	}
	return c.UpdateManifestFile != "" || c.UpdateManifestURL != ""
}

// OIDCSSOEnabled reports whether upstream enterprise OIDC federation is configured.
func (c Config) OIDCSSOEnabled() bool {
	return c.OIDCIssuer != "" && c.OIDCClientID != ""
}
