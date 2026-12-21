// Package entitlements issues and verifies Ed25519-signed termbase-entitlement+jwt tokens
// and serves RFC 7517 / RFC 7638 JWKS at /v2/entitlement-keys.
package entitlements

import "time"

const (
	// TokenType is the JWT typ header for TermBase entitlement tokens.
	TokenType = "termbase-entitlement+jwt"
	// Audience is the required JWT aud claim for TermBase native clients.
	Audience = "termbase-app"
	// MaxOnlineTTL is the maximum standard online entitlement lifetime (14 days).
	MaxOnlineTTL = 14 * 24 * time.Hour
	// MaxOfflineGraceTTL is the maximum offline grace entitlement lifetime (366 days).
	MaxOfflineGraceTTL = 366 * 24 * time.Hour
)
