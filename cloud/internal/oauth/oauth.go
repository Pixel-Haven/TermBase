// Package oauth implements OAuth2 Authorization Code + PKCE (S256), RFC 9207 iss,
// RFC 9728 discovery metadata, single-use rotating refresh tokens with reuse detection,
// strict redirect_uri allowlisting, and RFC 7009 token-family revocation.
package oauth

import (
	"context"
	"errors"
	"fmt"
	"net/url"
	"slices"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	tbcrypto "github.com/Pixel-Haven/TermBase/cloud/internal/crypto"
	"github.com/Pixel-Haven/TermBase/cloud/internal/entitlements"
	"github.com/Pixel-Haven/TermBase/cloud/internal/identity"
)

// PublicClientIDs lists the built-in public OAuth2 PKCE clients across TermBase native platforms.
var PublicClientIDs = []string{
	"termbase-macos",
	"termbase-ios",
	"termbase-linux",
	"termbase-windows",
	"termbase-desktop",
	"termbase-cli",
	"termbase-web",
}

// TokenResponse conforms to core/openapi/v2.openapi.json OAuthTokenResponse.
type TokenResponse struct {
	AccessToken  string `json:"access_token"`
	TokenType    string `json:"token_type"`
	ExpiresIn    int    `json:"expires_in"`
	RefreshToken string `json:"refresh_token,omitempty"`
	Scope        string `json:"scope"`
}

// Sentinel OAuth2 errors.
var (
	ErrInvalidGrant       = errors.New("invalid_grant")
	ErrInvalidRedirectURI = errors.New("invalid redirect_uri")
	ErrInvalidRequest     = errors.New("invalid_request")
)

// Service handles OAuth2 PKCE issuance, token rotation, and family revocation.
type Service struct {
	pool           *pgxpool.Pool
	signer         *entitlements.Signer
	accounts       *identity.Store
	allowedOrigins []string
	nowFn          func() time.Time
}

// NewService creates an OAuth2 Service with explicit allowed HTTPS redirect origins.
func NewService(pool *pgxpool.Pool, signer *entitlements.Signer, accounts *identity.Store, allowedOrigins ...string) *Service {
	normalized := make([]string, 0, len(allowedOrigins))
	for _, raw := range allowedOrigins {
		if norm, ok := normalizeOrigin(raw); ok {
			normalized = append(normalized, norm)
		}
	}
	return &Service{
		pool:           pool,
		signer:         signer,
		accounts:       accounts,
		allowedOrigins: normalized,
		nowFn:          time.Now,
	}
}

// IsValidClientID checks whether clientID is an allowed public TermBase client.
func IsValidClientID(clientID string) bool {
	return slices.Contains(PublicClientIDs, clientID)
}

// IsValidRedirectURI strictly enforces native custom-scheme (`app.termbase:/oauth/callback`
// or `app.termbase://oauth/callback`), RFC 8252 loopback HTTP, or explicitly allowlisted HTTPS origins.
func IsValidRedirectURI(raw string, allowedOrigins ...string) bool {
	u, err := url.Parse(raw)
	if err != nil || u.Scheme == "" || u.User != nil || u.Fragment != "" {
		return false
	}
	scheme := strings.ToLower(u.Scheme)
	switch scheme {
	case "app.termbase", "termbase":
		// Accept both RFC 8252 single-slash (`app.termbase:/oauth/callback`)
		// and double-slash (`app.termbase://oauth/callback` or `termbase://oauth/callback`).
		if u.Host == "" && u.Path == "/oauth/callback" {
			return true
		}
		if strings.EqualFold(u.Host, "oauth") && u.Path == "/callback" {
			return true
		}
		return false
	case "http":
		host := strings.ToLower(u.Hostname())
		return host == "127.0.0.1" || host == "::1" || host == "localhost"
	case "https":
		origin, ok := normalizeOrigin(raw)
		if !ok {
			return false
		}
		for _, allowed := range allowedOrigins {
			if norm, valid := normalizeOrigin(allowed); valid && norm == origin {
				return true
			}
		}
		return false
	default:
		return false
	}
}

func normalizeOrigin(raw string) (string, bool) {
	u, err := url.Parse(strings.TrimSpace(raw))
	if err != nil || u.Scheme == "" || u.Host == "" || u.User != nil {
		return "", false
	}
	return strings.ToLower(u.Scheme) + "://" + strings.ToLower(u.Host), true
}

// ValidateAuthorizeParams checks all OAuth2 PKCE (S256) authorization parameters against strict policy.
func (s *Service) ValidateAuthorizeParams(clientID, redirectURI, _ string, state, codeChallenge, method string) error {
	if !IsValidClientID(clientID) {
		return fmt.Errorf("%w: unsupported client_id %q", ErrInvalidRequest, clientID)
	}
	if !IsValidRedirectURI(redirectURI, s.allowedOrigins...) {
		return fmt.Errorf("%w: redirect_uri is not allowed", ErrInvalidRedirectURI)
	}
	if method != "S256" {
		return fmt.Errorf("%w: code_challenge_method must be S256", ErrInvalidRequest)
	}
	if len(codeChallenge) < 43 || len(codeChallenge) > 128 {
		return fmt.Errorf("%w: invalid PKCE S256 code_challenge length", ErrInvalidRequest)
	}
	if len(state) < 16 || len(state) > 512 {
		return fmt.Errorf("%w: state must be at least 16 characters", ErrInvalidRequest)
	}
	return nil
}

// IssueAuthorizationCode stores a short-lived (5m) single-use PKCE S256 authorization code.
func (s *Service) IssueAuthorizationCode(ctx context.Context, accountID, clientID, redirectURI, scope, codeChallenge string) (string, error) {
	if !IsValidClientID(clientID) {
		return "", fmt.Errorf("%w: unsupported client_id %q", ErrInvalidRequest, clientID)
	}
	if !IsValidRedirectURI(redirectURI, s.allowedOrigins...) {
		return "", fmt.Errorf("%w: redirect_uri is not allowed", ErrInvalidRedirectURI)
	}
	if len(codeChallenge) < 43 || len(codeChallenge) > 128 {
		return "", fmt.Errorf("%w: invalid PKCE S256 code_challenge length", ErrInvalidRequest)
	}
	code, err := tbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return "", err
	}
	now := s.nowFn().UTC()
	if scope == "" {
		scope = "openid email offline_access app"
	}
	_, err = s.pool.Exec(ctx, `
		INSERT INTO oauth_auth_codes (code_hash, account_id, client_id, redirect_uri, scope, code_challenge, auth_time, expires_at)
		VALUES ($1, $2::uuid, $3, $4, $5, $6, $7, $8)
	`, tbcrypto.SHA256Hex([]byte(code)), accountID, clientID, redirectURI, scope, codeChallenge, now, now.Add(5*time.Minute))
	if err != nil {
		return "", err
	}
	return code, nil
}

// IssueAuthorizationCodeRedirect mints a single-use authorization code and returns the safe RFC 9207 redirect URL.
func (s *Service) IssueAuthorizationCodeRedirect(ctx context.Context, accountID, clientID, redirectURI, scope, state, codeChallenge string) (string, string, error) {
	code, err := s.IssueAuthorizationCode(ctx, accountID, clientID, redirectURI, scope, codeChallenge)
	if err != nil {
		return "", "", err
	}
	u, err := url.Parse(redirectURI)
	if err != nil {
		return "", "", fmt.Errorf("%w: malformed redirect_uri", ErrInvalidRedirectURI)
	}
	q := u.Query()
	q.Set("code", code)
	q.Set("state", state)
	q.Set("iss", s.signer.Issuer())
	u.RawQuery = q.Encode()
	return code, u.String(), nil
}

// ExchangeAuthorizationCode verifies PKCE S256 and mints an access JWT + rotating refresh token.
func (s *Service) ExchangeAuthorizationCode(ctx context.Context, clientID, code, redirectURI, codeVerifier string) (TokenResponse, error) {
	if !IsValidClientID(clientID) || code == "" || len(codeVerifier) < 43 || len(codeVerifier) > 128 {
		return TokenResponse{}, ErrInvalidGrant
	}
	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return TokenResponse{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	codeHash := tbcrypto.SHA256Hex([]byte(code))
	var accountID, storedClient, storedRedirect, scope, challenge string
	var authTime, expiresAt time.Time
	var usedAt *time.Time
	err = tx.QueryRow(ctx, `
		SELECT account_id::text, client_id, redirect_uri, scope, code_challenge, auth_time, expires_at, used_at
		FROM oauth_auth_codes
		WHERE code_hash = $1
		FOR UPDATE
	`, codeHash).Scan(&accountID, &storedClient, &storedRedirect, &scope, &challenge, &authTime, &expiresAt, &usedAt)
	if errors.Is(err, pgx.ErrNoRows) {
		return TokenResponse{}, ErrInvalidGrant
	}
	if err != nil {
		return TokenResponse{}, err
	}

	now := s.nowFn().UTC()
	if usedAt != nil || now.After(expiresAt) || storedClient != clientID || storedRedirect != redirectURI {
		return TokenResponse{}, ErrInvalidGrant
	}
	if !tbcrypto.VerifyPKCES256(codeVerifier, challenge) {
		return TokenResponse{}, ErrInvalidGrant
	}

	if _, err := tx.Exec(ctx, `UPDATE oauth_auth_codes SET used_at = $1 WHERE code_hash = $2`, now, codeHash); err != nil {
		return TokenResponse{}, err
	}

	acc, err := s.accounts.GetByID(ctx, accountID)
	if err != nil {
		return TokenResponse{}, ErrInvalidGrant
	}

	refreshToken, err := tbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return TokenResponse{}, err
	}
	if _, err := tx.Exec(ctx, `
		INSERT INTO oauth_refresh_tokens (token_hash, family_id, account_id, client_id, scope, auth_time, expires_at)
		VALUES ($1, uuidv7(), $2::uuid, $3, $4, $5, $6)
	`, tbcrypto.SHA256Hex([]byte(refreshToken)), accountID, clientID, scope, authTime, now.Add(30*24*time.Hour)); err != nil {
		return TokenResponse{}, err
	}

	accessToken, expiresIn, err := s.signer.IssueAccessToken(acc.ID, acc.Email, scope, clientID, authTime, now)
	if err != nil {
		return TokenResponse{}, err
	}

	if err := tx.Commit(ctx); err != nil {
		return TokenResponse{}, err
	}
	return TokenResponse{
		AccessToken:  accessToken,
		TokenType:    "Bearer",
		ExpiresIn:    expiresIn,
		RefreshToken: refreshToken,
		Scope:        scope,
	}, nil
}

// RotateRefreshToken enforces single-use refresh tokens with immediate token-family revocation on reuse.
func (s *Service) RotateRefreshToken(ctx context.Context, clientID, rawRefresh string) (TokenResponse, error) {
	if !IsValidClientID(clientID) || rawRefresh == "" {
		return TokenResponse{}, ErrInvalidGrant
	}
	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return TokenResponse{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var tokenID, familyID, accountID, storedClient, scope string
	var authTime, expiresAt time.Time
	var usedAt, revokedAt *time.Time
	err = tx.QueryRow(ctx, `
		SELECT id::text, family_id::text, account_id::text, client_id, scope, auth_time, expires_at, used_at, revoked_at
		FROM oauth_refresh_tokens
		WHERE token_hash = $1
		FOR UPDATE
	`, tbcrypto.SHA256Hex([]byte(rawRefresh))).Scan(&tokenID, &familyID, &accountID, &storedClient, &scope, &authTime, &expiresAt, &usedAt, &revokedAt)
	if errors.Is(err, pgx.ErrNoRows) {
		return TokenResponse{}, ErrInvalidGrant
	}
	if err != nil {
		return TokenResponse{}, err
	}

	now := s.nowFn().UTC()
	// Reuse detection: presenting an already-used refresh token compromises the family -> revoke ALL tokens in family.
	if usedAt != nil {
		_, _ = tx.Exec(ctx, `UPDATE oauth_refresh_tokens SET revoked_at = COALESCE(revoked_at, $1) WHERE family_id = $2::uuid`, now, familyID)
		_ = tx.Commit(ctx)
		return TokenResponse{}, ErrInvalidGrant
	}
	if revokedAt != nil || now.After(expiresAt) || storedClient != clientID {
		return TokenResponse{}, ErrInvalidGrant
	}

	if _, err := tx.Exec(ctx, `UPDATE oauth_refresh_tokens SET used_at = $1 WHERE id = $2::uuid`, now, tokenID); err != nil {
		return TokenResponse{}, err
	}

	acc, err := s.accounts.GetByID(ctx, accountID)
	if err != nil {
		return TokenResponse{}, ErrInvalidGrant
	}

	nextRefresh, err := tbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return TokenResponse{}, err
	}
	if _, err := tx.Exec(ctx, `
		INSERT INTO oauth_refresh_tokens (token_hash, family_id, account_id, client_id, scope, auth_time, expires_at)
		VALUES ($1, $2::uuid, $3::uuid, $4, $5, $6, $7)
	`, tbcrypto.SHA256Hex([]byte(nextRefresh)), familyID, accountID, clientID, scope, authTime, now.Add(30*24*time.Hour)); err != nil {
		return TokenResponse{}, err
	}

	accessToken, expiresIn, err := s.signer.IssueAccessToken(acc.ID, acc.Email, scope, clientID, authTime, now)
	if err != nil {
		return TokenResponse{}, err
	}
	if err := tx.Commit(ctx); err != nil {
		return TokenResponse{}, err
	}
	return TokenResponse{
		AccessToken:  accessToken,
		TokenType:    "Bearer",
		ExpiresIn:    expiresIn,
		RefreshToken: nextRefresh,
		Scope:        scope,
	}, nil
}

// RevokeToken revokes the presented refresh token and its entire token family (RFC 7009).
func (s *Service) RevokeToken(ctx context.Context, rawToken string) error {
	if rawToken == "" {
		return nil
	}
	now := s.nowFn().UTC()
	_, err := s.pool.Exec(ctx, `
		UPDATE oauth_refresh_tokens
		SET revoked_at = COALESCE(revoked_at, $1)
		WHERE family_id IN (
			SELECT family_id FROM oauth_refresh_tokens WHERE token_hash = $2
		)
	`, now, tbcrypto.SHA256Hex([]byte(rawToken)))
	return err
}
