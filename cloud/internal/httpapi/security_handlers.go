package httpapi

import (
	"context"
	"crypto/subtle"
	"encoding/json"
	"errors"
	"fmt"
	"html/template"
	"io"
	"net/http"
	"net/url"
	"strings"
	"time"

	"github.com/Pixel-Haven/TermBase/cloud/internal/audit"
	tbcrypto "github.com/Pixel-Haven/TermBase/cloud/internal/crypto"
	"github.com/Pixel-Haven/TermBase/cloud/internal/entitlements"
	"github.com/Pixel-Haven/TermBase/cloud/internal/identity"
	"github.com/Pixel-Haven/TermBase/cloud/internal/mfa"
	"github.com/Pixel-Haven/TermBase/cloud/internal/oauth"
	"github.com/Pixel-Haven/TermBase/cloud/internal/passkey"
	"github.com/Pixel-Haven/TermBase/cloud/internal/problem"
)

const (
	oauthMFACookieName = "tb_oauth_mfa"
	maxMFAAttempts     = 5
)

type oauthFlowParams struct {
	ClientID      string
	RedirectURI   string
	Scope         string
	State         string
	CodeChallenge string
}

func registerSecurityAndAuthFlowRoutes(
	mux *http.ServeMux,
	d *Dependencies,
	authenticate func(r *http.Request) (entitlements.AccessClaims, string, error),
) {
	// --- Authenticated Account Security (TOTP MFA + Recovery Codes + WebAuthn Passkeys) ---
	mux.HandleFunc("GET /v2/account/security", func(w http.ResponseWriter, r *http.Request) {
		if d.Pool == nil {
			problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
			return
		}
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		mfaStatus, err := d.MFA.GetStatus(r.Context(), claims.Sub)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to load MFA status", Instance: r.URL.Path})
			return
		}
		passkeys, err := d.Passkeys.List(r.Context(), claims.Sub)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to list passkeys", Instance: r.URL.Path})
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusOK, map[string]any{
			"mfa":      mfaStatus,
			"passkeys": passkeys,
			"rp_id":    d.Passkeys.RPID(),
		})
	})

	mux.HandleFunc("POST /v2/account/mfa/totp/setup", func(w http.ResponseWriter, r *http.Request) {
		if d.Pool == nil {
			problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
			return
		}
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		acc, err := d.Accounts.GetByID(r.Context(), claims.Sub)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: "account unavailable", Instance: r.URL.Path})
			return
		}
		chal, err := d.MFA.BeginSetup(r.Context(), acc.ID, acc.Email)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to start TOTP setup", Instance: r.URL.Path})
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusOK, chal)
	})

	mux.HandleFunc("POST /v2/account/mfa/totp/confirm", func(w http.ResponseWriter, r *http.Request) {
		if d.Pool == nil {
			problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
			return
		}
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var req struct {
			Code string `json:"code"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 8*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid request body", Instance: r.URL.Path})
			return
		}
		codes, err := d.MFA.ConfirmSetup(r.Context(), claims.Sub, req.Code)
		if err != nil {
			code := "invalid_mfa_code"
			if errors.Is(err, mfa.ErrPendingAbsent) {
				code = "mfa_setup_missing"
			}
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: code, Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		ip := extractClientIP(d.Config, r)
		_ = d.Audit.Record(r.Context(), audit.Entry{
			ActorAccountID: &claims.Sub,
			Action:         "account.mfa.totp_enabled",
			TargetType:     "account",
			TargetID:       &claims.Sub,
			IPAddr:         &ip,
		})
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusOK, map[string]any{"enabled": true, "recovery_codes": codes})
	})

	mux.HandleFunc("POST /v2/account/mfa/totp/disable", func(w http.ResponseWriter, r *http.Request) {
		if d.Pool == nil {
			problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
			return
		}
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var req struct {
			Code string `json:"code"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 8*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid request body", Instance: r.URL.Path})
			return
		}
		if err := d.MFA.Disable(r.Context(), claims.Sub, req.Code); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_mfa_code", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		ip := extractClientIP(d.Config, r)
		_ = d.Audit.Record(r.Context(), audit.Entry{
			ActorAccountID: &claims.Sub,
			Action:         "account.mfa.totp_disabled",
			TargetType:     "account",
			TargetID:       &claims.Sub,
			IPAddr:         &ip,
		})
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusOK, map[string]any{"enabled": false})
	})

	mux.HandleFunc("POST /v2/account/mfa/recovery-codes/regenerate", func(w http.ResponseWriter, r *http.Request) {
		if d.Pool == nil {
			problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
			return
		}
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var req struct {
			Code string `json:"code"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 8*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid request body", Instance: r.URL.Path})
			return
		}
		codes, err := d.MFA.RegenerateRecoveryCodes(r.Context(), claims.Sub, req.Code)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_mfa_code", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusOK, map[string]any{"recovery_codes": codes})
	})

	mux.HandleFunc("POST /v2/account/passkeys/begin", func(w http.ResponseWriter, r *http.Request) {
		if d.Pool == nil {
			problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
			return
		}
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		acc, err := d.Accounts.GetByID(r.Context(), claims.Sub)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: "account unavailable", Instance: r.URL.Path})
			return
		}
		resp, err := d.Passkeys.BeginRegistration(r.Context(), acc.ID, acc.Email, acc.DisplayName)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to begin passkey registration", Instance: r.URL.Path})
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusOK, resp)
	})

	mux.HandleFunc("POST /v2/account/passkeys/finish", func(w http.ResponseWriter, r *http.Request) {
		if d.Pool == nil {
			problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
			return
		}
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var req passkey.FinishRegistrationRequest
		if err := json.NewDecoder(io.LimitReader(r.Body, 64*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid passkey registration JSON", Instance: r.URL.Path})
			return
		}
		pk, err := d.Passkeys.FinishRegistration(r.Context(), claims.Sub, req)
		if err != nil {
			status := http.StatusBadRequest
			code := "invalid_passkey_response"
			if errors.Is(err, passkey.ErrCredentialExists) {
				status = http.StatusConflict
				code = "passkey_exists"
			} else if errors.Is(err, passkey.ErrInvalidChallenge) {
				code = "invalid_challenge"
			}
			problem.Write(w, problem.Details{Status: status, Code: code, Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		ip := extractClientIP(d.Config, r)
		_ = d.Audit.Record(r.Context(), audit.Entry{
			ActorAccountID: &claims.Sub,
			Action:         "account.passkey.registered",
			TargetType:     "passkey",
			TargetID:       &pk.ID,
			Metadata:       map[string]any{"name": pk.Name, "algorithm": pk.Algorithm},
			IPAddr:         &ip,
		})
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusCreated, pk)
	})

	mux.HandleFunc("DELETE /v2/account/passkeys/{passkeyId}", func(w http.ResponseWriter, r *http.Request) {
		if d.Pool == nil {
			problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
			return
		}
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		pkID := strings.TrimSpace(r.PathValue("passkeyId"))
		if err := d.Passkeys.Delete(r.Context(), claims.Sub, pkID); err != nil {
			if errors.Is(err, passkey.ErrNotFound) {
				problem.NotFound(w, r, "passkey not found")
				return
			}
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		w.WriteHeader(http.StatusNoContent)
	})

	// --- OAuth Passkey Sign-In, Magic Link Verification & Unified MFA Challenge ---
	mux.HandleFunc("POST /oauth/passkey/begin", func(w http.ResponseWriter, r *http.Request) {
		handleOAuthPasskeyBegin(d, w, r)
	})
	mux.HandleFunc("POST /oauth/passkey/finish", func(w http.ResponseWriter, r *http.Request) {
		handleOAuthPasskeyFinish(d, w, r)
	})
	mux.HandleFunc("GET /oauth/magic/verify", func(w http.ResponseWriter, r *http.Request) {
		handleOAuthMagicVerifyGet(d, w, r)
	})
	mux.HandleFunc("POST /oauth/magic/verify", func(w http.ResponseWriter, r *http.Request) {
		handleOAuthMagicVerifyPost(d, w, r)
	})
	mux.HandleFunc("GET /oauth/mfa", func(w http.ResponseWriter, r *http.Request) {
		handleOAuthMFAGet(d, w, r)
	})
	mux.HandleFunc("POST /oauth/mfa", func(w http.ResponseWriter, r *http.Request) {
		handleOAuthMFAPost(d, w, r)
	})
}

func handleOAuthPasskeyBegin(d *Dependencies, w http.ResponseWriter, r *http.Request) {
	if d.Pool == nil {
		problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
		return
	}
	var req struct {
		ClientID            string `json:"client_id"`
		RedirectURI         string `json:"redirect_uri"`
		Scope               string `json:"scope"`
		State               string `json:"state"`
		CodeChallenge       string `json:"code_challenge"`
		CodeChallengeMethod string `json:"code_challenge_method"`
		Email               string `json:"email"`
	}
	if err := json.NewDecoder(io.LimitReader(r.Body, 16*1024)).Decode(&req); err != nil {
		problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid JSON body", Instance: r.URL.Path})
		return
	}
	if strings.TrimSpace(req.Scope) == "" {
		req.Scope = "openid email offline_access app"
	}
	if err := d.OAuth.ValidateAuthorizeParams(req.ClientID, req.RedirectURI, req.Scope, req.State, req.CodeChallenge, req.CodeChallengeMethod); err != nil {
		problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_request", Detail: err.Error(), Instance: r.URL.Path})
		return
	}
	var accID *string
	if strings.TrimSpace(req.Email) != "" {
		if acc, err := d.Accounts.GetByEmail(r.Context(), req.Email); err == nil && acc.LockedAt == nil {
			accID = &acc.ID
		}
	}
	resp, err := d.Passkeys.BeginAuthentication(r.Context(), passkey.OAuthContext{
		ClientID:      req.ClientID,
		RedirectURI:   req.RedirectURI,
		Scope:         req.Scope,
		State:         req.State,
		CodeChallenge: req.CodeChallenge,
	}, accID)
	if err != nil {
		problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to begin passkey sign-in", Instance: r.URL.Path})
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, http.StatusOK, resp)
}

func handleOAuthPasskeyFinish(d *Dependencies, w http.ResponseWriter, r *http.Request) {
	if d.Pool == nil {
		problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
		return
	}
	var req passkey.FinishAuthenticationRequest
	if err := json.NewDecoder(io.LimitReader(r.Body, 64*1024)).Decode(&req); err != nil {
		problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid passkey assertion JSON", Instance: r.URL.Path})
		return
	}
	res, err := d.Passkeys.FinishAuthentication(r.Context(), req)
	if err != nil {
		status := http.StatusUnauthorized
		code := "invalid_passkey_assertion"
		if errors.Is(err, passkey.ErrInvalidChallenge) {
			status = http.StatusBadRequest
			code = "invalid_challenge"
		} else if errors.Is(err, passkey.ErrNotFound) {
			code = "passkey_not_recognized"
		}
		problem.Write(w, problem.Details{Status: status, Code: code, Detail: err.Error(), Instance: r.URL.Path})
		return
	}
	acc, err := d.Accounts.GetByID(r.Context(), res.AccountID)
	if err != nil || acc.LockedAt != nil {
		problem.Write(w, problem.Details{Status: http.StatusForbidden, Code: "account_locked", Detail: "account is unavailable or locked", Instance: r.URL.Path})
		return
	}
	if err := d.Accounts.CheckEmailDomainAllowed(r.Context(), acc.Email); err != nil {
		problem.Write(w, problem.Details{Status: http.StatusForbidden, Code: "domain_not_allowed", Detail: err.Error(), Instance: r.URL.Path})
		return
	}

	flow := oauthFlowParams{
		ClientID:      res.OAuth.ClientID,
		RedirectURI:   res.OAuth.RedirectURI,
		Scope:         res.OAuth.Scope,
		State:         res.OAuth.State,
		CodeChallenge: res.OAuth.CodeChallenge,
	}
	if !res.UserVerified {
		if enabled, _ := d.MFA.IsEnabled(r.Context(), acc.ID); enabled {
			mfaURL, err := startOAuthMFAChallenge(d, w, r, acc, flow)
			if err != nil {
				problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to initialize MFA verification", Instance: r.URL.Path})
				return
			}
			writeJSON(w, http.StatusOK, map[string]any{"redirect_url": mfaURL, "mfa_required": true})
			return
		}
	}
	_, redirectURL, err := d.OAuth.IssueAuthorizationCodeRedirect(
		r.Context(), acc.ID, flow.ClientID, flow.RedirectURI, flow.Scope, flow.State, flow.CodeChallenge,
	)
	if err != nil {
		problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to issue authorization code", Instance: r.URL.Path})
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, http.StatusOK, map[string]any{"redirect_url": redirectURL})
}

func createAndSendMagicLink(ctx context.Context, d *Dependencies, email string, flow oauthFlowParams) (int, error) {
	if d.Mailer == nil || !d.Mailer.Enabled() {
		return 0, identity.ErrEmailConfigRequired
	}
	normEmail := strings.ToLower(strings.TrimSpace(email))
	if err := d.Accounts.CheckEmailDomainAllowed(ctx, normEmail); err != nil {
		return 0, err
	}

	_, _ = d.Pool.Exec(ctx, `DELETE FROM email_magic_links WHERE expires_at < now() - INTERVAL '24 hours'`)

	var lastCreated time.Time
	err := d.Pool.QueryRow(ctx, `
		SELECT created_at FROM email_magic_links
		WHERE lower(email) = $1
		ORDER BY created_at DESC LIMIT 1
	`, normEmail).Scan(&lastCreated)
	if err == nil {
		if elapsed := time.Since(lastCreated); elapsed < 45*time.Second {
			return int((45*time.Second - elapsed).Seconds()) + 1, identity.ErrOTPCooldown
		}
	}

	var accID *string
	displayName := ""
	if existing, lErr := d.Accounts.GetByEmail(ctx, normEmail); lErr == nil {
		if existing.LockedAt != nil {
			return 0, identity.ErrAccountLocked
		}
		accID = &existing.ID
		displayName = existing.DisplayName
	}

	rawToken, err := tbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return 0, err
	}
	const ttl = 15 * time.Minute
	if _, err := d.Pool.Exec(ctx, `
		INSERT INTO email_magic_links (
			token_hash, account_id, email, client_id, redirect_uri, scope, state, code_challenge, expires_at
		) VALUES ($1, $2::uuid, $3, $4, $5, $6, $7, $8, $9)
	`, tbcrypto.SHA256Hex([]byte(rawToken)), accID, normEmail, flow.ClientID, flow.RedirectURI, flow.Scope, flow.State, flow.CodeChallenge, time.Now().UTC().Add(ttl)); err != nil {
		return 0, fmt.Errorf("store magic link: %w", err)
	}

	magicURL := strings.TrimRight(d.Config.PublicOrigin, "/") + "/oauth/magic/verify?token=" + url.QueryEscape(rawToken)
	if err := d.Mailer.SendMagicLink(ctx, normEmail, displayName, magicURL, ttl); err != nil {
		return 0, err
	}
	return 0, nil
}

var magicConfirmTmpl = template.Must(template.New("tb_magic_confirm").Parse(`<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="referrer" content="no-referrer">
<title>Confirm Sign-In — TermBase</title>
<style>
  :root { color-scheme: dark; } * { box-sizing: border-box; }
  body { margin: 0; min-height: 100vh; display: flex; align-items: center; justify-content: center; padding: 20px; background: #191919; color: #e5e5e5; font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Manrope", system-ui, sans-serif; }
  .card { width: 100%; max-width: 416px; background: #222222; border: 1px solid #333333; border-radius: 14px; padding: 28px; box-shadow: 0 24px 48px rgba(0,0,0,0.48); }
  h1 { margin: 0 0 8px; font-size: 20px; font-weight: 700; color: #f5f5f5; }
  .sub { margin: 0 0 18px; font-size: 13px; color: #9a9a9a; line-height: 1.5; }
  .err { margin: 0 0 16px; padding: 10px 12px; border-radius: 8px; font-size: 12.5px; background: rgba(229,72,77,0.12); border: 1px solid rgba(229,72,77,0.4); color: #f87171; }
  .btn { width: 100%; height: 40px; border: 0; border-radius: 8px; background: #22c55e; color: #052e16; font-size: 14px; font-weight: 600; cursor: pointer; }
  .btn:hover { background: #16a34a; }
  code { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 12px; color: #e5e5e5; }
</style>
</head>
<body>
  <div class="card">
    <h1>{{if .Error}}Sign-in link unavailable{{else}}Complete your sign-in{{end}}</h1>
    {{if .Error}}
      <div class="err">{{.Error}}</div>
      <p class="sub">Return to TermBase and request a fresh magic link.</p>
    {{else}}
      <p class="sub">Sign in as <code>{{.Email}}</code> and continue to <code>{{.ClientID}}</code>.</p>
      <form method="POST" action="/oauth/magic/verify">
        <input type="hidden" name="token" value="{{.Token}}">
        <button class="btn" type="submit">Continue Sign-In</button>
      </form>
    {{end}}
  </div>
</body>
</html>`))

func handleOAuthMagicVerifyGet(d *Dependencies, w http.ResponseWriter, r *http.Request) {
	token := strings.TrimSpace(r.URL.Query().Get("token"))
	w.Header().Set("Content-Type", "text/html; charset=utf-8")
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'")
	if d.Pool == nil || token == "" {
		w.WriteHeader(http.StatusBadRequest)
		_ = magicConfirmTmpl.Execute(w, map[string]string{"Error": "Missing magic sign-in token."})
		return
	}
	var (
		email      string
		clientID   string
		expiresAt  time.Time
		consumedAt *time.Time
	)
	err := d.Pool.QueryRow(r.Context(), `
		SELECT email, client_id, expires_at, consumed_at
		FROM email_magic_links
		WHERE token_hash = $1
	`, tbcrypto.SHA256Hex([]byte(token))).Scan(&email, &clientID, &expiresAt, &consumedAt)
	if err != nil || consumedAt != nil || time.Now().UTC().After(expiresAt) {
		w.WriteHeader(http.StatusBadRequest)
		_ = magicConfirmTmpl.Execute(w, map[string]string{"Error": "This magic link has expired or has already been used."})
		return
	}
	w.WriteHeader(http.StatusOK)
	_ = magicConfirmTmpl.Execute(w, map[string]string{"Token": token, "Email": email, "ClientID": clientID})
}

func handleOAuthMagicVerifyPost(d *Dependencies, w http.ResponseWriter, r *http.Request) {
	if d.Pool == nil {
		problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
		return
	}
	r.Body = http.MaxBytesReader(w, r.Body, 8*1024)
	if err := r.ParseForm(); err != nil {
		problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_request", Detail: "malformed form body", Instance: r.URL.Path})
		return
	}
	token := strings.TrimSpace(r.PostForm.Get("token"))
	if token == "" {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.WriteHeader(http.StatusBadRequest)
		_ = magicConfirmTmpl.Execute(w, map[string]string{"Error": "Missing magic sign-in token."})
		return
	}

	tx, err := d.Pool.Begin(r.Context())
	if err != nil {
		problem.ServiceUnavailable(w, r, "database_unavailable", "database error")
		return
	}
	defer func() { _ = tx.Rollback(r.Context()) }()

	var (
		linkID     string
		email      string
		flow       oauthFlowParams
		expiresAt  time.Time
		consumedAt *time.Time
	)
	err = tx.QueryRow(r.Context(), `
		SELECT id::text, email, client_id, redirect_uri, scope, state, code_challenge, expires_at, consumed_at
		FROM email_magic_links
		WHERE token_hash = $1
		FOR UPDATE
	`, tbcrypto.SHA256Hex([]byte(token))).Scan(
		&linkID, &email, &flow.ClientID, &flow.RedirectURI, &flow.Scope, &flow.State, &flow.CodeChallenge, &expiresAt, &consumedAt,
	)
	if err != nil || consumedAt != nil || time.Now().UTC().After(expiresAt) {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.WriteHeader(http.StatusBadRequest)
		_ = magicConfirmTmpl.Execute(w, map[string]string{"Error": "This magic link has expired or has already been used."})
		return
	}
	if _, err := tx.Exec(r.Context(), `UPDATE email_magic_links SET consumed_at = now() WHERE id = $1::uuid`, linkID); err != nil {
		problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to consume magic link", Instance: r.URL.Path})
		return
	}
	if err := tx.Commit(r.Context()); err != nil {
		problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to complete magic link", Instance: r.URL.Path})
		return
	}

	acc, err := d.Accounts.FindOrCreatePasswordlessAccount(r.Context(), email)
	if err != nil {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.WriteHeader(http.StatusForbidden)
		_ = magicConfirmTmpl.Execute(w, map[string]string{"Error": err.Error()})
		return
	}
	completeOAuthLoginOrMFA(d, w, r, acc, flow, false)
}

func startOAuthMFAChallenge(d *Dependencies, w http.ResponseWriter, r *http.Request, acc identity.Account, flow oauthFlowParams) (string, error) {
	rawToken, err := tbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return "", err
	}
	rawBinding, err := tbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return "", err
	}
	_, _ = d.Pool.Exec(r.Context(), `DELETE FROM oauth_mfa_challenges WHERE expires_at < now() - INTERVAL '1 hour'`)
	if _, err := d.Pool.Exec(r.Context(), `
		INSERT INTO oauth_mfa_challenges (
			challenge_hash, binding_hash, account_id, email,
			client_id, redirect_uri, scope, state, code_challenge, expires_at
		) VALUES ($1, $2, $3::uuid, $4, $5, $6, $7, $8, $9, $10)
	`, tbcrypto.SHA256Hex([]byte(rawToken)), tbcrypto.SHA256Hex([]byte(rawBinding)),
		acc.ID, acc.Email, flow.ClientID, flow.RedirectURI, flow.Scope, flow.State, flow.CodeChallenge,
		time.Now().UTC().Add(5*time.Minute),
	); err != nil {
		return "", err
	}
	http.SetCookie(w, &http.Cookie{
		Name:     oauthMFACookieName,
		Value:    rawBinding,
		Path:     "/oauth",
		HttpOnly: true,
		Secure:   strings.HasPrefix(d.Config.PublicOrigin, "https://"),
		SameSite: http.SameSiteLaxMode,
		MaxAge:   300,
	})
	return "/oauth/mfa?token=" + url.QueryEscape(rawToken), nil
}

func completeOAuthLoginOrMFA(d *Dependencies, w http.ResponseWriter, r *http.Request, acc identity.Account, flow oauthFlowParams, skipMFA bool) {
	if !skipMFA && d.MFA != nil {
		if enabled, err := d.MFA.IsEnabled(r.Context(), acc.ID); err == nil && enabled {
			mfaURL, err := startOAuthMFAChallenge(d, w, r, acc, flow)
			if err != nil {
				problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to initialize MFA verification", Instance: r.URL.Path})
				return
			}
			http.Redirect(w, r, mfaURL, http.StatusFound)
			return
		}
	}

	_, redirectURL, err := d.OAuth.IssueAuthorizationCodeRedirect(
		r.Context(), acc.ID, flow.ClientID, flow.RedirectURI, flow.Scope, flow.State, flow.CodeChallenge,
	)
	if err != nil {
		if errors.Is(err, oauth.ErrInvalidRedirectURI) || errors.Is(err, oauth.ErrInvalidRequest) {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_request", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to issue authorization code", Instance: r.URL.Path})
		return
	}

	http.SetCookie(w, &http.Cookie{
		Name:     oauthCSRFCookieName,
		Value:    "",
		Path:     "/oauth/authorize",
		HttpOnly: true,
		Secure:   strings.HasPrefix(d.Config.PublicOrigin, "https://"),
		SameSite: http.SameSiteLaxMode,
		MaxAge:   -1,
	})
	http.Redirect(w, r, redirectURL, http.StatusFound)
}

var mfaVerifyTmpl = template.Must(template.New("tb_mfa_verify").Parse(`<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="referrer" content="no-referrer">
<title>Two-Factor Verification — TermBase</title>
<style>
  :root { color-scheme: dark; } * { box-sizing: border-box; }
  body { margin: 0; min-height: 100vh; display: flex; align-items: center; justify-content: center; padding: 20px; background: #191919; color: #e5e5e5; font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Manrope", system-ui, sans-serif; }
  .card { width: 100%; max-width: 416px; background: #222222; border: 1px solid #333333; border-radius: 14px; padding: 28px; box-shadow: 0 24px 48px rgba(0,0,0,0.48); }
  h1 { margin: 0 0 6px; font-size: 20px; font-weight: 700; color: #f5f5f5; }
  .sub { margin: 0 0 18px; font-size: 13px; color: #9a9a9a; line-height: 1.5; }
  .err { margin: 0 0 16px; padding: 10px 12px; border-radius: 8px; font-size: 12.5px; background: rgba(229,72,77,0.12); border: 1px solid rgba(229,72,77,0.4); color: #f87171; }
  label { display: block; font-size: 12px; font-weight: 500; color: #b5b5b5; margin-bottom: 6px; }
  input[type=text] { width: 100%; height: 44px; padding: 0 12px; margin-bottom: 14px; border-radius: 8px; border: 1px solid #383838; background: #191919; color: #f5f5f5; font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 18px; letter-spacing: 0.16em; text-align: center; outline: none; }
  input:focus { border-color: #22c55e; }
  .btn { width: 100%; height: 40px; border: 0; border-radius: 8px; background: #22c55e; color: #052e16; font-size: 14px; font-weight: 600; cursor: pointer; }
  .btn:hover { background: #16a34a; }
  code { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 11.5px; color: #d4d4d4; }
</style>
</head>
<body>
  <div class="card">
    <h1>Two-Factor Authentication</h1>
    {{if .Fatal}}
      <div class="err">{{.Error}}</div>
      <p class="sub">Please close this tab and start signing in again.</p>
    {{else}}
      <p class="sub">Enter the 6-digit code from your authenticator app or a recovery code (<code>XXXX-XXXX</code>) for <code>{{.Email}}</code>.</p>
      {{if .Error}}<div class="err">{{.Error}}</div>{{end}}
      <form method="POST" action="/oauth/mfa">
        <input type="hidden" name="token" value="{{.Token}}">
        <label for="mfa_code">Authenticator or Recovery Code</label>
        <input id="mfa_code" name="code" type="text" maxlength="16" placeholder="000000" required autofocus autocomplete="one-time-code">
        <button class="btn" type="submit">Verify &amp; Continue</button>
      </form>
    {{end}}
  </div>
</body>
</html>`))

func renderMFAPage(w http.ResponseWriter, status int, token, email, errMsg string, fatal bool) {
	w.Header().Set("Content-Type", "text/html; charset=utf-8")
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'")
	w.WriteHeader(status)
	_ = mfaVerifyTmpl.Execute(w, map[string]any{"Token": token, "Email": email, "Error": errMsg, "Fatal": fatal})
}

func handleOAuthMFAGet(d *Dependencies, w http.ResponseWriter, r *http.Request) {
	if d.Pool == nil {
		renderMFAPage(w, http.StatusServiceUnavailable, "", "", "Database unavailable.", true)
		return
	}
	token := strings.TrimSpace(r.URL.Query().Get("token"))
	bindCookie, err := r.Cookie(oauthMFACookieName)
	if token == "" || err != nil || strings.TrimSpace(bindCookie.Value) == "" {
		renderMFAPage(w, http.StatusBadRequest, "", "", "Your two-factor verification session expired.", true)
		return
	}
	var (
		email      string
		storedBind string
		expiresAt  time.Time
		consumedAt *time.Time
		attempts   int
	)
	qErr := d.Pool.QueryRow(r.Context(), `
		SELECT email, binding_hash, expires_at, consumed_at, attempts
		FROM oauth_mfa_challenges
		WHERE challenge_hash = $1
	`, tbcrypto.SHA256Hex([]byte(token))).Scan(&email, &storedBind, &expiresAt, &consumedAt, &attempts)
	if qErr != nil || consumedAt != nil || time.Now().UTC().After(expiresAt) || attempts >= maxMFAAttempts ||
		subtle.ConstantTimeCompare([]byte(storedBind), []byte(tbcrypto.SHA256Hex([]byte(bindCookie.Value)))) != 1 {
		renderMFAPage(w, http.StatusBadRequest, "", "", "Your two-factor verification session expired or is invalid.", true)
		return
	}
	renderMFAPage(w, http.StatusOK, token, email, "", false)
}

func handleOAuthMFAPost(d *Dependencies, w http.ResponseWriter, r *http.Request) {
	if d.Pool == nil {
		renderMFAPage(w, http.StatusServiceUnavailable, "", "", "Database unavailable.", true)
		return
	}
	r.Body = http.MaxBytesReader(w, r.Body, 8*1024)
	if err := r.ParseForm(); err != nil {
		renderMFAPage(w, http.StatusBadRequest, "", "", "Malformed verification submission.", true)
		return
	}
	token := strings.TrimSpace(r.PostForm.Get("token"))
	code := strings.TrimSpace(r.PostForm.Get("code"))
	bindCookie, err := r.Cookie(oauthMFACookieName)
	if token == "" || err != nil || strings.TrimSpace(bindCookie.Value) == "" {
		renderMFAPage(w, http.StatusBadRequest, "", "", "Your two-factor verification session expired.", true)
		return
	}

	tx, err := d.Pool.Begin(r.Context())
	if err != nil {
		renderMFAPage(w, http.StatusInternalServerError, token, "", "Temporary verification error. Please try again.", false)
		return
	}
	defer func() { _ = tx.Rollback(r.Context()) }()

	var (
		chalID     string
		accountID  string
		email      string
		storedBind string
		flow       oauthFlowParams
		attempts   int
		expiresAt  time.Time
		consumedAt *time.Time
	)
	qErr := tx.QueryRow(r.Context(), `
		SELECT id::text, account_id::text, email, binding_hash, client_id, redirect_uri, scope, state, code_challenge, attempts, expires_at, consumed_at
		FROM oauth_mfa_challenges
		WHERE challenge_hash = $1
		FOR UPDATE
	`, tbcrypto.SHA256Hex([]byte(token))).Scan(
		&chalID, &accountID, &email, &storedBind,
		&flow.ClientID, &flow.RedirectURI, &flow.Scope, &flow.State, &flow.CodeChallenge,
		&attempts, &expiresAt, &consumedAt,
	)
	if qErr != nil || consumedAt != nil || time.Now().UTC().After(expiresAt) || attempts >= maxMFAAttempts ||
		subtle.ConstantTimeCompare([]byte(storedBind), []byte(tbcrypto.SHA256Hex([]byte(bindCookie.Value)))) != 1 {
		renderMFAPage(w, http.StatusBadRequest, "", "", "Your two-factor verification session expired or exceeded max attempts.", true)
		return
	}

	if _, verifyErr := d.MFA.VerifyAccountCode(r.Context(), accountID, code); verifyErr != nil {
		nextAttempts := attempts + 1
		if nextAttempts >= maxMFAAttempts {
			_, _ = tx.Exec(r.Context(), `UPDATE oauth_mfa_challenges SET attempts = $2, consumed_at = now() WHERE id = $1::uuid`, chalID, nextAttempts)
			_ = tx.Commit(r.Context())
			renderMFAPage(w, http.StatusUnauthorized, "", email, "Too many invalid codes. Please sign in again.", true)
			return
		}
		_, _ = tx.Exec(r.Context(), `UPDATE oauth_mfa_challenges SET attempts = $2 WHERE id = $1::uuid`, chalID, nextAttempts)
		_ = tx.Commit(r.Context())
		renderMFAPage(w, http.StatusUnauthorized, token, email, "Invalid authenticator or recovery code. Please try again.", false)
		return
	}

	if _, err := tx.Exec(r.Context(), `UPDATE oauth_mfa_challenges SET consumed_at = now() WHERE id = $1::uuid`, chalID); err != nil {
		renderMFAPage(w, http.StatusInternalServerError, token, email, "Failed to finalize verification.", false)
		return
	}
	if err := tx.Commit(r.Context()); err != nil {
		renderMFAPage(w, http.StatusInternalServerError, token, email, "Failed to finalize verification.", false)
		return
	}

	http.SetCookie(w, &http.Cookie{
		Name:     oauthMFACookieName,
		Value:    "",
		Path:     "/oauth",
		HttpOnly: true,
		Secure:   strings.HasPrefix(d.Config.PublicOrigin, "https://"),
		SameSite: http.SameSiteLaxMode,
		MaxAge:   -1,
	})

	_, redirectURL, err := d.OAuth.IssueAuthorizationCodeRedirect(
		r.Context(), accountID, flow.ClientID, flow.RedirectURI, flow.Scope, flow.State, flow.CodeChallenge,
	)
	if err != nil {
		problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to issue authorization code", Instance: r.URL.Path})
		return
	}
	http.Redirect(w, r, redirectURL, http.StatusFound)
}
