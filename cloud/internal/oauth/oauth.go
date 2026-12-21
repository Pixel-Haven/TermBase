// Package oauth implements OAuth2 Authorization Code + PKCE (S256), RFC 9207 iss,
// RFC 9728 discovery metadata, single-use rotating refresh tokens with reuse detection,
// and RFC 7009 token-family revocation.
package oauth

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/base64"
	"encoding/hex"
	"errors"
	"fmt"
	"net/url"
	"slices"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/Pixel-Haven/TermBase/cloud/internal/entitlements"
	"github.com/Pixel-Haven/TermBase/cloud/internal/identity"
)

// PublicClientIDs lists the built-in public OAuth2 PKCE clients across TermBase native platforms.
var PublicClientIDs = []string{
	"termbase-macos",
	"termbase-ios",
	"termbase-linux",
	"termbase-windows",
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

// ErrInvalidGrant indicates invalid PKCE verifier, expired/reused code, or revoked refresh token.
var ErrInvalidGrant = errors.New("invalid_grant")

// Service handles OAuth2 PKCE issuance, token rotation, and family revocation.
type Service struct {
	pool     *pgxpool.Pool
	signer   *entitlements.Signer
	accounts *identity.Store
	nowFn    func() time.Time
}

// NewService creates an OAuth2 Service.
func NewService(pool *pgxpool.Pool, signer *entitlements.Signer, accounts *identity.Store) *Service {
	return &Service{
		pool:     pool,
		signer:   signer,
		accounts: accounts,
		nowFn:    time.Now,
	}
}

// IsValidClientID checks whether clientID is an allowed public TermBase client.
func IsValidClientID(clientID string) bool {
	return slices.Contains(PublicClientIDs, clientID)
}

// IsValidRedirectURI enforces native custom-scheme, RFC 8252 loopback, or HTTPS callback URIs.
func IsValidRedirectURI(raw string) bool {
	u, err := url.Parse(raw)
	if err != nil || u.Scheme == "" {
		return false
	}
	switch u.Scheme {
	case "app.termbase":
		return u.Path == "/oauth/callback"
	case "http":
		host := u.Hostname()
		return host == "127.0.0.1" || host == "::1" || host == "localhost"
	case "https":
		return u.Host != ""
	default:
		return false
	}
}

// IssueAuthorizationCode stores a short-lived (5m) single-use PKCE S256 authorization code.
func (s *Service) IssueAuthorizationCode(ctx context.Context, accountID, clientID, redirectURI, scope, codeChallenge string) (string, error) {
	if !IsValidClientID(clientID) {
		return "", fmt.Errorf("unsupported client_id %q", clientID)
	}
	if !IsValidRedirectURI(redirectURI) {
		return "", fmt.Errorf("invalid redirect_uri %q", redirectURI)
	}
	if len(codeChallenge) < 43 || len(codeChallenge) > 128 {
		return "", errors.New("invalid PKCE S256 code_challenge length")
	}
	code, err := randomSecret(32)
	if err != nil {
		return "", err
	}
	now := s.nowFn().UTC()
	_, err = s.pool.Exec(ctx, `
		INSERT INTO oauth_auth_codes (code_hash, account_id, client_id, redirect_uri, scope, code_challenge, auth_time, expires_at)
		VALUES ($1, $2::uuid, $3, $4, $5, $6, $7, $8)
	`, hashToken(code), accountID, clientID, redirectURI, scope, codeChallenge, now, now.Add(5*time.Minute))
	if err != nil {
		return "", err
	}
	return code, nil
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

	var accountID, storedClient, storedRedirect, scope, challenge string
	var authTime, expiresAt time.Time
	var usedAt *time.Time
	err = tx.QueryRow(ctx, `
		SELECT account_id::text, client_id, redirect_uri, scope, code_challenge, auth_time, expires_at, used_at
		FROM oauth_auth_codes
		WHERE code_hash = $1
		FOR UPDATE
	`, hashToken(code)).Scan(&accountID, &storedClient, &storedRedirect, &scope, &challenge, &authTime, &expiresAt, &usedAt)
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

	computed := pkceS256(codeVerifier)
	if subtle.ConstantTimeCompare([]byte(computed), []byte(challenge)) != 1 {
		return TokenResponse{}, ErrInvalidGrant
	}

	if _, err := tx.Exec(ctx, `UPDATE oauth_auth_codes SET used_at = $1 WHERE code_hash = $2`, now, hashToken(code)); err != nil {
		return TokenResponse{}, err
	}

	acc, err := s.accounts.GetByID(ctx, accountID)
	if err != nil {
		return TokenResponse{}, ErrInvalidGrant
	}

	refreshToken, err := randomSecret(32)
	if err != nil {
		return TokenResponse{}, err
	}
	if _, err := tx.Exec(ctx, `
		INSERT INTO oauth_refresh_tokens (token_hash, family_id, account_id, client_id, scope, auth_time, expires_at)
		VALUES ($1, uuidv7(), $2::uuid, $3, $4, $5, $6)
	`, hashToken(refreshToken), accountID, clientID, scope, authTime, now.Add(30*24*time.Hour)); err != nil {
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
	`, hashToken(rawRefresh)).Scan(&tokenID, &familyID, &accountID, &storedClient, &scope, &authTime, &expiresAt, &usedAt, &revokedAt)
	if errors.Is(err, pgx.ErrNoRows) {
		return TokenResponse{}, ErrInvalidGrant
	}
	if err != nil {
		return TokenResponse{}, err
	}

	now := s.nowFn().UTC()
	// Reuse detection: presenting an already-used refresh token compromises the family -> revoke ALL tokens in family!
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

	nextRefresh, err := randomSecret(32)
	if err != nil {
		return TokenResponse{}, err
	}
	if _, err := tx.Exec(ctx, `
		INSERT INTO oauth_refresh_tokens (token_hash, family_id, account_id, client_id, scope, auth_time, expires_at)
		VALUES ($1, $2::uuid, $3::uuid, $4, $5, $6, $7)
	`, hashToken(nextRefresh), familyID, accountID, clientID, scope, authTime, now.Add(30*24*time.Hour)); err != nil {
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
	`, now, hashToken(rawToken))
	return err
}

func pkceS256(verifier string) string {
	sum := sha256.Sum256([]byte(verifier))
	return base64.RawURLEncoding.EncodeToString(sum[:])
}

func hashToken(raw string) string {
	sum := sha256.Sum256([]byte(raw))
	return hex.EncodeToString(sum[:])
}

func randomSecret(numBytes int) (string, error) {
	buf := make([]byte, numBytes)
	if _, err := rand.Read(buf); err != nil {
		return "", err
	}
	return base64.RawURLEncoding.EncodeToString(buf), nil
}
