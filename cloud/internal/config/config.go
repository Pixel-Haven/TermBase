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

// DefaultSaasUpdateManifestURL is the canonical signed release manifest for TermBase Cloud.
const DefaultSaasUpdateManifestURL = "https://termbase.app/downloads/manifest.json"

// DefaultSwipeMVRPerUSD is the canonical MVR-per-USD conversion rate when unset.
const DefaultSwipeMVRPerUSD = 15.42

// Config holds validated runtime configuration for termbase-cloud.
type Config struct {
	Profile                 Profile
	ListenAddr              string
	PublicOrigin            string
	PublicAccountOrigin     string
	AllowedRedirectOrigins  []string
	DatabaseURL             string
	ClientIPMode            ClientIPMode
	ClientIPHeader          string
	TrustedProxyCIDRs       []netip.Prefix
	SigningSeedB64          string
	OIDCIssuer              string
	OIDCClientID            string
	GoogleOAuthClientID     string
	GoogleOAuthClientSecret string
	GoogleOAuthAuthURL      string
	GoogleOAuthTokenURL     string
	GoogleOAuthJWKSURL      string
	UpdateManifestFile      string
	UpdateManifestURL       string
	SwipeAPIURL             string
	SwipeTokenURL           string
	SwipeClientID           string
	SwipeClientSecret       string
	SwipeWebhookSecret      string
	SwipeMVRPerUSD          float64
	SwipeAmountMinorUnits   bool
	CFAIAccountID           string
	CFAIApiToken            string
	CFAIModel               string
	CFAIDailyLimit          int
	SuperadminEmails        []string
	SuperadminDomains       []string
	AllowedSignupDomains    []string
	Version                 string
}

// DefaultVersion is overridden at release build time via -ldflags.
var DefaultVersion = "1.0.0"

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

	mvrPerUSD := DefaultSwipeMVRPerUSD
	if rawRate := get("SWIPE_MVR_PER_USD", ""); rawRate != "" {
		r, err := strconv.ParseFloat(rawRate, 64)
		if err != nil || r <= 0 {
			return Config{}, fmt.Errorf("invalid SWIPE_MVR_PER_USD %q: must be positive number", rawRate)
		}
		mvrPerUSD = r
	}

	minorUnits := strings.EqualFold(get("SWIPE_AMOUNT_MINOR_UNITS", "false"), "true") ||
		get("SWIPE_AMOUNT_MINOR_UNITS", "0") == "1"

	defaultPublicOrigin := "https://api.termbase.app"
	defaultAccountOrigin := "https://account.termbase.app"
	defaultManifestURL := DefaultSaasUpdateManifestURL
	if profile == ProfileSelfhosted {
		defaultManifestURL = ""
		defaultAccountOrigin = get("PUBLIC_ORIGIN", defaultPublicOrigin)
	}

	publicOrigin := strings.TrimRight(get("PUBLIC_ORIGIN", defaultPublicOrigin), "/")
	publicAccountOrigin := strings.TrimRight(get("PUBLIC_ACCOUNT_ORIGIN", defaultAccountOrigin), "/")
	manifestFile := get("UPDATE_MANIFEST_FILE", "")
	manifestURL := get("UPDATE_MANIFEST_URL", "")
	if profile == ProfileSaas && manifestFile == "" && manifestURL == "" {
		manifestURL = defaultManifestURL
	}

	var extraOrigins []string
	if rawOrigins := get("ALLOWED_REDIRECT_ORIGINS", ""); rawOrigins != "" {
		for part := range strings.SplitSeq(rawOrigins, ",") {
			trimmed := strings.TrimRight(strings.TrimSpace(part), "/")
			if trimmed != "" {
				extraOrigins = append(extraOrigins, trimmed)
			}
		}
	}

	swipeAPIURL := strings.TrimRight(get("SWIPE_API_URL", "https://api.swipe.mv"), "/")
	swipeTokenURL := get("SWIPE_TOKEN_URL", "")
	if swipeTokenURL == "" {
		swipeTokenURL = swipeAPIURL + "/oauth2/token"
	}

	superadminEmails := parseNormalizedList(get("SUPERADMIN_EMAILS", ""), false)
	superadminDomains := parseNormalizedList(get("SUPERADMIN_DOMAINS", ""), true)
	if profile == ProfileSaas {
		hasPH := false
		for _, d := range superadminDomains {
			if d == "pixelhaven.mv" {
				hasPH = true
				break
			}
		}
		if !hasPH {
			superadminDomains = append([]string{"pixelhaven.mv"}, superadminDomains...)
		}
	}
	allowedSignupDomains := parseNormalizedList(get("ALLOWED_SIGNUP_DOMAINS", ""), true)

	cfg := Config{
		Profile:                 profile,
		ListenAddr:              get("LISTEN_ADDR", ":8080"),
		PublicOrigin:            publicOrigin,
		PublicAccountOrigin:     publicAccountOrigin,
		AllowedRedirectOrigins:  extraOrigins,
		DatabaseURL:             get("DATABASE_URL", ""),
		ClientIPMode:            ipMode,
		ClientIPHeader:          get("CLIENT_IP_HEADER", ""),
		TrustedProxyCIDRs:       trusted,
		SigningSeedB64:          get("SIGNING_ED25519_SEED_B64", ""),
		OIDCIssuer:              strings.TrimRight(get("OIDC_ISSUER", ""), "/"),
		OIDCClientID:            get("OIDC_CLIENT_ID", ""),
		GoogleOAuthClientID:     get("GOOGLE_OAUTH_CLIENT_ID", ""),
		GoogleOAuthClientSecret: get("GOOGLE_OAUTH_CLIENT_SECRET", ""),
		GoogleOAuthAuthURL:      get("GOOGLE_OAUTH_AUTH_URL", ""),
		GoogleOAuthTokenURL:     get("GOOGLE_OAUTH_TOKEN_URL", ""),
		GoogleOAuthJWKSURL:      get("GOOGLE_OAUTH_JWKS_URL", ""),
		UpdateManifestFile:      manifestFile,
		UpdateManifestURL:       manifestURL,
		SwipeAPIURL:             swipeAPIURL,
		SwipeTokenURL:           swipeTokenURL,
		SwipeClientID:           get("SWIPE_CLIENT_ID", ""),
		SwipeClientSecret:       get("SWIPE_CLIENT_SECRET", ""),
		SwipeWebhookSecret:      get("SWIPE_WEBHOOK_SECRET", ""),
		SwipeMVRPerUSD:          mvrPerUSD,
		SwipeAmountMinorUnits:   minorUnits,
		CFAIAccountID:           get("CF_AI_ACCOUNT_ID", ""),
		CFAIApiToken:            get("CF_AI_API_TOKEN", ""),
		CFAIModel:               get("CF_AI_MODEL", "@cf/qwen/qwen2.5-coder-32b-instruct"),
		CFAIDailyLimit:          dailyLimit,
		SuperadminEmails:        superadminEmails,
		SuperadminDomains:       superadminDomains,
		AllowedSignupDomains:    allowedSignupDomains,
		Version:                 DefaultVersion,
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
	if c.PublicAccountOrigin != "" {
		au, err := url.Parse(c.PublicAccountOrigin)
		if err != nil || au.Scheme == "" || au.Host == "" {
			return fmt.Errorf("PUBLIC_ACCOUNT_ORIGIN %q must be a valid absolute URL", c.PublicAccountOrigin)
		}
	}
	if (c.ClientIPMode == ClientIPModeXFF || c.ClientIPMode == ClientIPModeHeader) && len(c.TrustedProxyCIDRs) == 0 {
		return fmt.Errorf("CLIENT_IP_MODE=%q requires non-empty TRUSTED_PROXY_CIDRS", c.ClientIPMode)
	}
	if c.ClientIPMode == ClientIPModeHeader && strings.TrimSpace(c.ClientIPHeader) == "" {
		return errors.New("CLIENT_IP_MODE=header requires CLIENT_IP_HEADER")
	}
	return nil
}

// RedirectAllowlist returns the exact HTTPS origins allowed as OAuth2 redirect_uri targets
// and browser CORS origins.
func (c Config) RedirectAllowlist() []string {
	seen := make(map[string]struct{})
	var out []string
	add := func(raw string) {
		trimmed := strings.TrimRight(strings.TrimSpace(raw), "/")
		if trimmed == "" {
			return
		}
		u, err := url.Parse(trimmed)
		if err != nil || u.Scheme == "" || u.Host == "" {
			return
		}
		norm := strings.ToLower(u.Scheme) + "://" + strings.ToLower(u.Host)
		if _, ok := seen[norm]; ok {
			return
		}
		seen[norm] = struct{}{}
		out = append(out, norm)
	}
	add(c.PublicAccountOrigin)
	add(c.PublicOrigin)
	if c.Profile == ProfileSaas {
		add("https://termbase.app")
		add("https://www.termbase.app")
		add("https://account.termbase.app")
	}
	for _, o := range c.AllowedRedirectOrigins {
		add(o)
	}
	return out
}

// AccountOrigin returns the primary web portal origin for links and defaults.
func (c Config) AccountOrigin() string {
	if strings.TrimSpace(c.PublicAccountOrigin) != "" {
		return strings.TrimRight(c.PublicAccountOrigin, "/")
	}
	if c.Profile == ProfileSaas {
		return "https://account.termbase.app"
	}
	return strings.TrimRight(c.PublicOrigin, "/")
}

// MarketingOrigin returns the canonical website origin for privacy/terms/logo links.
func (c Config) MarketingOrigin() string {
	if c.Profile == ProfileSaas {
		return "https://termbase.app"
	}
	return c.AccountOrigin()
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

// GoogleOAuthEnabled reports whether Google Sign-In (OIDC + PKCE) is configured.
// Strictly false when GOOGLE_OAUTH_CLIENT_ID or GOOGLE_OAUTH_CLIENT_SECRET is unset.
func (c Config) GoogleOAuthEnabled() bool {
	return strings.TrimSpace(c.GoogleOAuthClientID) != "" &&
		strings.TrimSpace(c.GoogleOAuthClientSecret) != ""
}

// SwipeConfigured reports whether live Swipe Merchants API OAuth2 credentials are set.
func (c Config) SwipeConfigured() bool {
	return strings.TrimSpace(c.SwipeClientID) != "" &&
		strings.TrimSpace(c.SwipeClientSecret) != ""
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

func parseNormalizedList(raw string, stripAt bool) []string {
	if strings.TrimSpace(raw) == "" {
		return nil
	}
	seen := make(map[string]struct{})
	var out []string
	for part := range strings.SplitSeq(raw, ",") {
		v := strings.ToLower(strings.TrimSpace(part))
		if stripAt {
			v = strings.TrimPrefix(v, "@")
		}
		if v == "" {
			continue
		}
		if _, ok := seen[v]; ok {
			continue
		}
		seen[v] = struct{}{}
		out = append(out, v)
	}
	return out
}
