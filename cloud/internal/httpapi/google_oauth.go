package httpapi

import (
	"context"
	"crypto/subtle"
	"errors"
	"net/http"
	"net/url"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"

	tbcrypto "github.com/Pixel-Haven/TermBase/cloud/internal/crypto"
	"github.com/Pixel-Haven/TermBase/cloud/internal/googleauth"
	"github.com/Pixel-Haven/TermBase/cloud/internal/identity"
	"github.com/Pixel-Haven/TermBase/cloud/internal/oauth"
	"github.com/Pixel-Haven/TermBase/cloud/internal/problem"
)

const googleTxCookieName = "tb_google_tx"

func handleGetAuthProviders(d *Dependencies, w http.ResponseWriter, _ *http.Request) {
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, http.StatusOK, map[string]bool{
		"password": true,
		"google":   d.GoogleAuth != nil,
	})
}

func handleGoogleOAuthStart(d *Dependencies, w http.ResponseWriter, r *http.Request) {
	q := r.URL.Query()
	scope := strings.TrimSpace(q.Get("scope"))
	if scope == "" {
		scope = "openid email offline_access app"
	}
	startGoogleOAuth(
		d, w, r,
		strings.TrimSpace(q.Get("client_id")),
		strings.TrimSpace(q.Get("redirect_uri")),
		scope,
		strings.TrimSpace(q.Get("state")),
		strings.TrimSpace(q.Get("code_challenge")),
		strings.TrimSpace(q.Get("code_challenge_method")),
		strings.TrimSpace(q.Get("login_hint")),
	)
}

func startGoogleOAuth(
	d *Dependencies,
	w http.ResponseWriter,
	r *http.Request,
	clientID, redirectURI, scope, clientState, codeChallenge, method, loginHint string,
) {
	if d.GoogleAuth == nil {
		problem.Write(w, problem.Details{Status: http.StatusNotFound, Code: "provider_not_configured", Detail: "Google Sign-In is not enabled on this server", Instance: r.URL.Path})
		return
	}
	if d.Pool == nil {
		problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
		return
	}
	if err := d.OAuth.ValidateAuthorizeParams(clientID, redirectURI, scope, clientState, codeChallenge, method); err != nil {
		problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_request", Detail: err.Error(), Instance: r.URL.Path})
		return
	}

	googleState, err := tbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to initialize Google sign-in state", Instance: r.URL.Path})
		return
	}
	googleNonce, err := tbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to initialize Google sign-in nonce", Instance: r.URL.Path})
		return
	}
	googleVerifier, err := tbcrypto.RandomTokenBase64URL(48)
	if err != nil {
		problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to initialize Google PKCE verifier", Instance: r.URL.Path})
		return
	}
	browserBinding, err := tbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to initialize Google browser binding", Instance: r.URL.Path})
		return
	}

	stateHash := tbcrypto.SHA256Hex([]byte(googleState))
	bindingHash := tbcrypto.SHA256Hex([]byte(browserBinding))
	googleChallenge := tbcrypto.SHA256Base64URL([]byte(googleVerifier))
	expiresAt := time.Now().UTC().Add(10 * time.Minute)

	_, _ = d.Pool.Exec(r.Context(), `DELETE FROM oauth_upstream_states WHERE expires_at < now() - INTERVAL '1 hour'`)

	if _, err := d.Pool.Exec(r.Context(), `
		INSERT INTO oauth_upstream_states (
			state_hash, provider, browser_binding_hash,
			client_id, redirect_uri, scope, client_state, code_challenge,
			pkce_verifier, oidc_nonce, expires_at
		) VALUES ($1, 'google', $2, $3, $4, $5, $6, $7, $8, $9, $10)
	`, stateHash, bindingHash, clientID, redirectURI, scope, clientState, codeChallenge, googleVerifier, googleNonce, expiresAt); err != nil {
		problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to persist Google sign-in transaction", Instance: r.URL.Path})
		return
	}

	authURL, err := d.GoogleAuth.AuthURL(googleState, googleNonce, googleChallenge, loginHint)
	if err != nil {
		problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to build Google sign-in URL", Instance: r.URL.Path})
		return
	}

	http.SetCookie(w, &http.Cookie{
		Name:     googleTxCookieName,
		Value:    browserBinding,
		Path:     "/oauth/google/callback",
		HttpOnly: true,
		Secure:   strings.HasPrefix(d.Config.PublicOrigin, "https://"),
		SameSite: http.SameSiteLaxMode,
		MaxAge:   600,
	})
	w.Header().Set("Cache-Control", "no-store")
	http.Redirect(w, r, authURL, http.StatusFound)
}

type upstreamOAuthTx struct {
	ClientID      string
	RedirectURI   string
	Scope         string
	ClientState   string
	CodeChallenge string
	PKCEVerifier  string
	OIDCNonce     string
}

func consumeGoogleTx(ctx context.Context, d *Dependencies, stateHash, bindingHash string, now time.Time) (upstreamOAuthTx, bool, error) {
	tx, err := d.Pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return upstreamOAuthTx{}, false, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var (
		row        upstreamOAuthTx
		storedBind string
		expiresAt  time.Time
		consumedAt *time.Time
	)
	err = tx.QueryRow(ctx, `
		SELECT browser_binding_hash, client_id, redirect_uri, scope, client_state,
		       code_challenge, pkce_verifier, oidc_nonce, expires_at, consumed_at
		FROM oauth_upstream_states
		WHERE state_hash = $1 AND provider = 'google'
		FOR UPDATE
	`, stateHash).Scan(
		&storedBind, &row.ClientID, &row.RedirectURI, &row.Scope, &row.ClientState,
		&row.CodeChallenge, &row.PKCEVerifier, &row.OIDCNonce, &expiresAt, &consumedAt,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		return upstreamOAuthTx{}, false, nil
	}
	if err != nil {
		return upstreamOAuthTx{}, false, err
	}
	if consumedAt != nil || now.After(expiresAt) {
		return upstreamOAuthTx{}, false, nil
	}
	if subtle.ConstantTimeCompare([]byte(storedBind), []byte(bindingHash)) != 1 {
		return upstreamOAuthTx{}, false, nil
	}
	if _, err := tx.Exec(ctx, `UPDATE oauth_upstream_states SET consumed_at = now() WHERE state_hash = $1`, stateHash); err != nil {
		return upstreamOAuthTx{}, false, err
	}
	if err := tx.Commit(ctx); err != nil {
		return upstreamOAuthTx{}, false, err
	}
	return row, true, nil
}

func redirectClientOAuthError(d *Dependencies, w http.ResponseWriter, r *http.Request, redirectURI, clientState, code, description string) {
	u, err := url.Parse(redirectURI)
	if err != nil {
		problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: code, Detail: description, Instance: r.URL.Path})
		return
	}
	q := u.Query()
	q.Set("error", code)
	if description != "" {
		q.Set("error_description", description)
	}
	q.Set("state", clientState)
	q.Set("iss", d.Config.PublicOrigin)
	u.RawQuery = q.Encode()
	http.Redirect(w, r, u.String(), http.StatusFound)
}

func handleGoogleOAuthCallback(d *Dependencies, w http.ResponseWriter, r *http.Request) {
	http.SetCookie(w, &http.Cookie{
		Name:     googleTxCookieName,
		Value:    "",
		Path:     "/oauth/google/callback",
		HttpOnly: true,
		Secure:   strings.HasPrefix(d.Config.PublicOrigin, "https://"),
		SameSite: http.SameSiteLaxMode,
		MaxAge:   -1,
	})
	w.Header().Set("Cache-Control", "no-store")

	if d.GoogleAuth == nil {
		problem.Write(w, problem.Details{Status: http.StatusNotFound, Code: "provider_not_configured", Detail: "Google Sign-In is not enabled on this server", Instance: r.URL.Path})
		return
	}
	if d.Pool == nil {
		problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
		return
	}

	q := r.URL.Query()
	googleState := strings.TrimSpace(q.Get("state"))
	googleCode := strings.TrimSpace(q.Get("code"))
	googleErr := strings.TrimSpace(q.Get("error"))

	txCookie, err := r.Cookie(googleTxCookieName)
	if err != nil || strings.TrimSpace(txCookie.Value) == "" || googleState == "" {
		problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_oauth_state", Detail: "Missing or expired Google sign-in session. Please try signing in again.", Instance: r.URL.Path})
		return
	}

	now := time.Now().UTC()
	txRow, ok, err := consumeGoogleTx(r.Context(), d, tbcrypto.SHA256Hex([]byte(googleState)), tbcrypto.SHA256Hex([]byte(txCookie.Value)), now)
	if err != nil {
		problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to verify Google sign-in session", Instance: r.URL.Path})
		return
	}
	if !ok {
		problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_oauth_state", Detail: "Invalid, expired, or already-used Google sign-in session. Please try again.", Instance: r.URL.Path})
		return
	}

	if googleErr != "" {
		desc := "Google sign-in was cancelled."
		if googleErr != "access_denied" {
			desc = "Google sign-in failed. Please try again."
		}
		redirectClientOAuthError(d, w, r, txRow.RedirectURI, txRow.ClientState, "access_denied", desc)
		return
	}
	if googleCode == "" {
		redirectClientOAuthError(d, w, r, txRow.RedirectURI, txRow.ClientState, "invalid_request", "Google did not return an authorization code.")
		return
	}

	claims, err := d.GoogleAuth.ExchangeAndVerify(r.Context(), googleCode, txRow.PKCEVerifier, txRow.OIDCNonce, now)
	if err != nil {
		if errors.Is(err, googleauth.ErrUnverifiedMail) {
			redirectClientOAuthError(d, w, r, txRow.RedirectURI, txRow.ClientState, "access_denied", "Your Google email address must be verified before signing in.")
			return
		}
		redirectClientOAuthError(d, w, r, txRow.RedirectURI, txRow.ClientState, "server_error", "Could not verify your Google sign-in. Please try again.")
		return
	}

	acc, err := d.Accounts.UpsertFromIdentity(
		r.Context(),
		claims.Email,
		claims.Name,
		"google",
		googleauth.CanonicalIssuer,
		claims.Sub,
		claims.EmailVerified,
	)
	if err != nil {
		switch {
		case errors.Is(err, identity.ErrDomainNotAllowed):
			redirectClientOAuthError(d, w, r, txRow.RedirectURI, txRow.ClientState, "access_denied", err.Error())
		case errors.Is(err, identity.ErrAccountLocked):
			redirectClientOAuthError(d, w, r, txRow.RedirectURI, txRow.ClientState, "access_denied", "This account has been locked.")
		case errors.Is(err, identity.ErrEmailUnverified):
			redirectClientOAuthError(d, w, r, txRow.RedirectURI, txRow.ClientState, "access_denied", "Email verification is required before linking this account.")
		default:
			redirectClientOAuthError(d, w, r, txRow.RedirectURI, txRow.ClientState, "server_error", "Could not complete account sign-in.")
		}
		return
	}

	_, redirectURL, err := d.OAuth.IssueAuthorizationCodeRedirect(
		r.Context(),
		acc.ID,
		txRow.ClientID,
		txRow.RedirectURI,
		txRow.Scope,
		txRow.ClientState,
		txRow.CodeChallenge,
	)
	if err != nil {
		if errors.Is(err, oauth.ErrInvalidRedirectURI) || errors.Is(err, oauth.ErrInvalidRequest) {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_request", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to issue authorization code", Instance: r.URL.Path})
		return
	}

	http.Redirect(w, r, redirectURL, http.StatusFound)
}
