// Package identity manages account profiles, passkey/OAuth logins (PROFILE=saas),
// and upstream OIDC Authorization Code + PKCE identity federation (PROFILE=selfhosted).
package identity

// Account represents a TermBase user account backed by PostgreSQL 18 uuidv7() primary keys.
type Account struct {
	ID            string
	Email         string
	DisplayName   string
	EmailVerified bool
}
