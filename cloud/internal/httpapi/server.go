// Package httpapi wires the canonical /v2 HTTP API surface for termbase-cloud.
package httpapi

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/http"
	"net/netip"
	"strconv"
	"strings"
	"time"

	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/Pixel-Haven/TermBase/cloud/internal/ai"
	"github.com/Pixel-Haven/TermBase/cloud/internal/audit"
	"github.com/Pixel-Haven/TermBase/cloud/internal/billing"
	"github.com/Pixel-Haven/TermBase/cloud/internal/config"
	"github.com/Pixel-Haven/TermBase/cloud/internal/devices"
	"github.com/Pixel-Haven/TermBase/cloud/internal/entitlements"
	"github.com/Pixel-Haven/TermBase/cloud/internal/googleauth"
	"github.com/Pixel-Haven/TermBase/cloud/internal/identity"
	"github.com/Pixel-Haven/TermBase/cloud/internal/mailer"
	"github.com/Pixel-Haven/TermBase/cloud/internal/mfa"
	"github.com/Pixel-Haven/TermBase/cloud/internal/oauth"
	"github.com/Pixel-Haven/TermBase/cloud/internal/orgs"
	"github.com/Pixel-Haven/TermBase/cloud/internal/passkey"
	"github.com/Pixel-Haven/TermBase/cloud/internal/problem"
	tbsync "github.com/Pixel-Haven/TermBase/cloud/internal/sync"
	"github.com/Pixel-Haven/TermBase/cloud/internal/updates"
	"github.com/Pixel-Haven/TermBase/cloud/internal/vaults"
)

// ReadinessCheck verifies backing dependencies such as PostgreSQL 18.
type ReadinessCheck func(ctx context.Context) error

// Dependencies holds live stores and crypto signers backing the /v2 API.
type Dependencies struct {
	Config      config.Config
	Pool        *pgxpool.Pool
	Ready       ReadinessCheck
	Signer      *entitlements.Signer
	Accounts    *identity.Store
	OAuth       *oauth.Service
	GoogleAuth  *googleauth.Client
	Devices     *devices.Store
	Orgs        *orgs.Store
	Sync        *tbsync.Engine
	Audit       *audit.Store
	Updates     *updates.Service
	AI          *ai.Relay
	Mailer      *mailer.Service
	MFA         *mfa.Service
	Passkeys    *passkey.Service
	Adjustments *billing.AdjustmentStore
}

// NewDependencies constructs all M1 service modules backed by PostgreSQL 18 pool.
func NewDependencies(cfg config.Config, pool *pgxpool.Pool) (*Dependencies, error) {
	signer, err := entitlements.NewSigner(cfg.PublicOrigin, cfg.SigningSeedB64)
	if err != nil {
		return nil, err
	}
	var ready ReadinessCheck
	if pool != nil {
		ready = pool.Ping
	}
	accounts := identity.NewStoreWithConfig(pool, cfg)
	mailSvc := mailer.New(mailer.Config{
		Driver:            cfg.MailDriver,
		FromAddress:       cfg.MailFromAddress,
		FromName:          cfg.MailFromName,
		BrandName:         "TermBase",
		PortalURL:         strings.TrimRight(cfg.AccountOrigin(), "/") + "/",
		GmailClientID:     cfg.GmailAPIClientID,
		GmailClientSecret: cfg.GmailAPIClientSecret,
		GmailRefreshToken: cfg.GmailAPIRefreshToken,
		GmailTokenURL:     cfg.GmailAPITokenURL,
		GmailSendURL:      cfg.GmailAPISendURL,
		SMTPHost:          cfg.SMTPHost,
		SMTPPort:          cfg.SMTPPort,
		SMTPUsername:      cfg.SMTPUsername,
		SMTPPassword:      cfg.SMTPPassword,
		SMTPTLS:           cfg.SMTPTLS,
	})
	mfaSvc, err := mfa.New(pool, "TermBase", signer.Seed())
	if err != nil {
		return nil, err
	}
	passkeySvc := passkey.New(pool, passkey.Config{
		RPID:           cfg.WebAuthnRPID,
		RPName:         cfg.WebAuthnRPName,
		AllowedOrigins: cfg.WebAuthnAllowedOrigins(),
	})
	return &Dependencies{
		Config:      cfg,
		Pool:        pool,
		Ready:       ready,
		Signer:      signer,
		Accounts:    accounts,
		OAuth:       oauth.NewService(pool, signer, accounts, cfg.RedirectAllowlist()...),
		GoogleAuth:  googleauth.New(cfg),
		Devices:     devices.NewStore(pool),
		Orgs:        orgs.NewStore(pool),
		Sync:        tbsync.NewEngine(pool),
		Audit:       audit.NewStore(pool),
		Updates:     updates.NewService(cfg, signer),
		AI:          ai.NewRelay(cfg, nil),
		Mailer:      mailSvc,
		MFA:         mfaSvc,
		Passkeys:    passkeySvc,
		Adjustments: billing.NewAdjustmentStore(pool),
	}, nil
}

// NewHandler constructs a lightweight HTTP router (used by unit tests without a DB pool).
func NewHandler(cfg config.Config, ready ReadinessCheck) http.Handler {
	deps, err := NewDependencies(cfg, nil)
	if err != nil {
		panic(err)
	}
	deps.Ready = ready
	return NewServerHandler(deps)
}

// NewServerHandler constructs the complete /v2 HTTP API router with strict profile-based module mounting.
// In PROFILE=selfhosted, billing and donation routes are strictly unmounted (404).
func NewServerHandler(d *Dependencies) http.Handler {
	mux := http.NewServeMux()
	cfg := d.Config

	// --- Health & Readiness ---
	mux.HandleFunc("GET /healthz", func(w http.ResponseWriter, _ *http.Request) {
		writeJSON(w, http.StatusOK, map[string]any{
			"status":  "ok",
			"profile": cfg.Profile,
			"version": cfg.Version,
		})
	})

	mux.HandleFunc("GET /readyz", func(w http.ResponseWriter, r *http.Request) {
		if d.Ready != nil {
			if err := d.Ready(r.Context()); err != nil {
				problem.ServiceUnavailable(w, r, "database_unavailable", "database readiness probe failed")
				return
			}
		}
		writeJSON(w, http.StatusOK, map[string]any{
			"status":   "ready",
			"profile":  cfg.Profile,
			"database": "ok",
		})
	})

	// --- RFC 9728 & OIDC / RFC 9207 Discovery ---
	mux.HandleFunc("GET /.well-known/oauth-protected-resource", func(w http.ResponseWriter, _ *http.Request) {
		writeJSON(w, http.StatusOK, map[string]any{
			"resource":                          cfg.PublicOrigin,
			"authorization_servers":             []string{cfg.PublicOrigin},
			"bearer_methods_supported":          []string{"header"},
			"scopes_supported":                  []string{"openid", "email", "offline_access", "app"},
			"dpop_signing_alg_values_supported": []string{"EdDSA"},
		})
	})

	mux.HandleFunc("GET /.well-known/openid-configuration", func(w http.ResponseWriter, _ *http.Request) {
		writeJSON(w, http.StatusOK, map[string]any{
			"issuer":                                         cfg.PublicOrigin,
			"authorization_endpoint":                         cfg.PublicOrigin + "/oauth/authorize",
			"token_endpoint":                                 cfg.PublicOrigin + "/oauth/token",
			"revocation_endpoint":                            cfg.PublicOrigin + "/oauth/revoke",
			"jwks_uri":                                       cfg.PublicOrigin + "/v2/entitlement-keys",
			"response_types_supported":                       []string{"code"},
			"grant_types_supported":                          []string{"authorization_code", "refresh_token"},
			"code_challenge_methods_supported":               []string{"S256"},
			"dpop_signing_alg_values_supported":              []string{"EdDSA"},
			"scopes_supported":                               []string{"openid", "email", "offline_access", "app"},
			"authorization_response_iss_parameter_supported": true,
		})
	})

	// --- Auth Providers & OAuth2 PKCE (S256) + Google Sign-In + Email OTP ---
	mux.HandleFunc("GET /v2/auth/providers", func(w http.ResponseWriter, r *http.Request) {
		handleGetAuthProviders(d, w, r)
	})
	mux.HandleFunc("GET /oauth/authorize", func(w http.ResponseWriter, r *http.Request) {
		handleOAuthAuthorizeGet(d, w, r)
	})
	mux.HandleFunc("POST /oauth/authorize", func(w http.ResponseWriter, r *http.Request) {
		handleOAuthAuthorizeSubmit(d, w, r)
	})
	mux.HandleFunc("GET /oauth/google/start", func(w http.ResponseWriter, r *http.Request) {
		handleGoogleOAuthStart(d, w, r)
	})
	mux.HandleFunc("GET /oauth/google/callback", func(w http.ResponseWriter, r *http.Request) {
		handleGoogleOAuthCallback(d, w, r)
	})

	mux.HandleFunc("POST /oauth/token", func(w http.ResponseWriter, r *http.Request) {
		if d.Pool == nil {
			problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
			return
		}
		if err := r.ParseForm(); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_request", Detail: "malformed form body", Instance: r.URL.Path})
			return
		}
		grantType := r.FormValue("grant_type")
		clientID := r.FormValue("client_id")

		var resp oauth.TokenResponse
		var err error
		switch grantType {
		case "authorization_code":
			resp, err = d.OAuth.ExchangeAuthorizationCode(r.Context(), clientID, r.FormValue("code"), r.FormValue("redirect_uri"), r.FormValue("code_verifier"))
		case "refresh_token":
			resp, err = d.OAuth.RotateRefreshToken(r.Context(), clientID, r.FormValue("refresh_token"))
		default:
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "unsupported_grant_type", Detail: "grant_type must be authorization_code or refresh_token", Instance: r.URL.Path})
			return
		}
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "invalid_grant", Detail: "invalid, expired, or revoked OAuth2 grant", Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusOK, resp)
	})

	mux.HandleFunc("POST /oauth/revoke", func(w http.ResponseWriter, r *http.Request) {
		if d.Pool == nil {
			problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
			return
		}
		_ = r.ParseForm()
		_ = d.OAuth.RevokeToken(r.Context(), r.FormValue("token"))
		w.WriteHeader(http.StatusOK)
	})

	// --- Public Ed25519 JWKS ---
	mux.HandleFunc("GET /v2/entitlement-keys", func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Cache-Control", "public, max-age=300")
		w.Header().Set("ETag", `"`+d.Signer.Kid()+`"`)
		writeJSON(w, http.StatusOK, d.Signer.JWKS())
	})

	// --- Ed25519-Signed OTA Updates ---
	handleUpdateCheck := func(w http.ResponseWriter, r *http.Request) {
		q := r.URL.Query()
		curVer := q.Get("current_version")
		if curVer == "" {
			curVer = q.Get("current")
		}
		var curBuild int64
		rawBuild := q.Get("current_build")
		if rawBuild == "" {
			rawBuild = q.Get("build")
		}
		if rawBuild != "" {
			if parsed, err := strconv.ParseInt(rawBuild, 10, 64); err == nil && parsed > 0 {
				curBuild = parsed
			}
		}
		res, err := d.Updates.CheckWithFormat(r.Context(), q.Get("platform"), q.Get("arch"), q.Get("format"), curVer, curBuild)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusOK, res)
	}
	mux.HandleFunc("GET /v2/updates/check", handleUpdateCheck)
	mux.HandleFunc("GET /v2/updates/latest", handleUpdateCheck)

	// Helper: authenticate Bearer JWT
	authenticate := func(r *http.Request) (entitlements.AccessClaims, string, error) {
		rawAuth := r.Header.Get("Authorization")
		token, ok := strings.CutPrefix(rawAuth, "Bearer ")
		if !ok || strings.TrimSpace(token) == "" {
			return entitlements.AccessClaims{}, "", errors.New("missing bearer token")
		}
		claims, err := d.Signer.VerifyAccessToken(strings.TrimSpace(token), time.Now())
		if err != nil {
			return entitlements.AccessClaims{}, "", err
		}
		return claims, strings.TrimSpace(token), nil
	}

	// Helper: verify RFC 9449 DPoP proof bound to caller's active registered device DSK
	verifyDPoPDevice := func(r *http.Request, accountID, accessToken string) (devices.Device, error) {
		dpop := r.Header.Get("DPoP")
		if strings.TrimSpace(dpop) == "" {
			return devices.Device{}, errors.New("DPoP header required")
		}
		htu := cfg.PublicOrigin + r.URL.Path
		pub, err := entitlements.VerifyDPoPProof(dpop, r.Method, htu, accessToken, time.Now())
		if err != nil {
			return devices.Device{}, err
		}
		return d.Devices.FindActiveByDSK(r.Context(), accountID, pub)
	}

	// --- Email Verification OTP API ---
	mux.HandleFunc("POST /v2/auth/email-verification/resend", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		handleResendEmailVerification(d, w, r, claims.Sub)
	})
	mux.HandleFunc("POST /v2/auth/email-verification/verify", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		handleVerifyEmailOTP(d, w, r, claims.Sub)
	})

	// --- /v2/me ---
	mux.HandleFunc("GET /v2/me", func(w http.ResponseWriter, r *http.Request) {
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
		orgList, err := d.Orgs.ListForAccount(r.Context(), acc.ID)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to load organizations", Instance: r.URL.Path})
			return
		}
		scopesResp, _, err := d.Sync.ListScopes(r.Context(), acc.ID)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to load vaults", Instance: r.URL.Path})
			return
		}
		vaultList := make([]map[string]any, 0, len(scopesResp.Scopes))
		for _, sc := range scopesResp.Scopes {
			vaultList = append(vaultList, map[string]any{
				"scope": sc.Scope,
				"name":  sc.Scope,
				"role":  sc.Role,
				"epoch": sc.Epoch,
			})
		}
		linkedServers, err := d.Accounts.ListLinkedServers(r.Context(), claims.Sub)
		if err != nil {
			linkedServers = []identity.LinkedServer{}
		}
		writeJSON(w, http.StatusOK, map[string]any{
			"account_id":     acc.ID,
			"email":          acc.Email,
			"display_name":   acc.DisplayName,
			"email_verified": acc.EmailVerified,
			"is_superadmin":  d.Accounts.IsSuperadmin(r.Context(), acc),
			"capabilities": map[string]any{
				"profile":               cfg.Profile,
				"billing_enabled":       cfg.BillingEnabled(),
				"donations_enabled":     cfg.DonationsEnabled(),
				"google_oauth_enabled":  cfg.GoogleOAuthEnabled(),
				"ai_free_relay_enabled": cfg.AIFreeRelayEnabled(),
				"oidc_sso_enabled":      cfg.OIDCSSOEnabled(),
				"ota_updates_enabled":   cfg.OTAUpdatesEnabled(),
			},
			"organizations":  orgList,
			"vaults":         vaultList,
			"linked_servers": linkedServers,
		})
	})

	// --- Account-Synced Linked Self-Hosted Servers ---
	mux.HandleFunc("GET /v2/account/linked-servers", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		list, err := d.Accounts.ListLinkedServers(r.Context(), claims.Sub)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to list linked servers", Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{"linked_servers": list})
	})

	mux.HandleFunc("POST /v2/account/linked-servers", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var req struct {
			Origin               string `json:"origin"`
			Label                string `json:"label"`
			IncludePersonalVault bool   `json:"include_personal_vault"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 16*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid linked server JSON", Instance: r.URL.Path})
			return
		}
		// Prevent linking the same server to itself
		normIn, _, normErr := identity.NormalizeServerOrigin(req.Origin)
		if normErr != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: normErr.Error(), Instance: r.URL.Path})
			return
		}
		if selfNorm, _, selfErr := identity.NormalizeServerOrigin(cfg.PublicOrigin); selfErr == nil && strings.EqualFold(normIn, selfNorm) {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: "cannot link this server to itself as a secondary server", Instance: r.URL.Path})
			return
		}
		srv, err := d.Accounts.UpsertLinkedServer(r.Context(), claims.Sub, req.Origin, req.Label, req.IncludePersonalVault)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusCreated, srv)
	})

	mux.HandleFunc("PATCH /v2/account/linked-servers/{server_id}", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var req struct {
			Label                *string `json:"label"`
			IncludePersonalVault *bool   `json:"include_personal_vault"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 16*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid linked server update JSON", Instance: r.URL.Path})
			return
		}
		srv, err := d.Accounts.UpdateLinkedServer(r.Context(), claims.Sub, r.PathValue("server_id"), req.Label, req.IncludePersonalVault)
		if errors.Is(err, identity.ErrNotFound) {
			problem.NotFound(w, r, "linked server not found")
			return
		}
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusOK, srv)
	})

	mux.HandleFunc("DELETE /v2/account/linked-servers/{server_id}", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		if err := d.Accounts.DeleteLinkedServer(r.Context(), claims.Sub, r.PathValue("server_id")); errors.Is(err, identity.ErrNotFound) {
			problem.NotFound(w, r, "linked server not found")
			return
		} else if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to remove linked server", Instance: r.URL.Path})
			return
		}
		w.WriteHeader(http.StatusNoContent)
	})

	// --- Devices & Ed25519 Entitlements ---
	mux.HandleFunc("GET /v2/devices", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		list, err := d.Devices.List(r.Context(), claims.Sub)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to list devices", Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{"devices": list})
	})

	mux.HandleFunc("POST /v2/devices", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var in devices.RegisterInput
		if err := json.NewDecoder(io.LimitReader(r.Body, 64*1024)).Decode(&in); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid device registration JSON", Instance: r.URL.Path})
			return
		}
		dev, err := d.Devices.Register(r.Context(), claims.Sub, in)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusCreated, dev)
	})

	mux.HandleFunc("PATCH /v2/devices/{device_id}", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var in devices.UpdateInput
		if err := json.NewDecoder(io.LimitReader(r.Body, 32*1024)).Decode(&in); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid device update JSON", Instance: r.URL.Path})
			return
		}
		dev, err := d.Devices.Update(r.Context(), claims.Sub, r.PathValue("device_id"), in)
		if errors.Is(err, devices.ErrNotFound) {
			problem.NotFound(w, r, "device not found")
			return
		}
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusOK, dev)
	})

	mux.HandleFunc("DELETE /v2/devices/{device_id}", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		devID := r.PathValue("device_id")
		if err := d.Devices.Revoke(r.Context(), claims.Sub, devID); errors.Is(err, devices.ErrNotFound) {
			problem.NotFound(w, r, "device not found")
			return
		} else if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to revoke device", Instance: r.URL.Path})
			return
		}
		w.WriteHeader(http.StatusNoContent)
	})

	mux.HandleFunc("POST /v2/devices/{device_id}/entitlement", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var req struct {
			MachineIDHash         string `json:"machine_id_hash"`
			OfflineGraceRequested bool   `json:"offline_grace_requested"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 16*1024)).Decode(&req); err != nil || req.MachineIDHash == "" {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: "machine_id_hash is required", Instance: r.URL.Path})
			return
		}
		dev, err := d.Devices.Get(r.Context(), claims.Sub, r.PathValue("device_id"))
		if errors.Is(err, devices.ErrNotFound) {
			problem.NotFound(w, r, "device not found")
			return
		}
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "device_lookup_error", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		if dev.RevokedAt != nil {
			problem.Write(w, problem.Details{Status: http.StatusForbidden, Code: "device_revoked", Detail: "device is revoked", Instance: r.URL.Path})
			return
		}
		if dev.MachineIDHash != req.MachineIDHash {
			problem.Write(w, problem.Details{Status: http.StatusForbidden, Code: "machine_mismatch", Detail: "machine_id_hash does not match registered device", Instance: r.URL.Path})
			return
		}

		plan := "pro"
		features := []string{"personal_sync", "org_vaults", "team_vaults", "audit_logs"}
		if cfg.Profile == config.ProfileSelfhosted {
			plan = "selfhosted"
		} else if d.Adjustments != nil {
			if adj, adjErr := d.Adjustments.ResolveEffectiveAdjustment(r.Context(), claims.Sub); adjErr == nil && adj != nil {
				if strings.HasPrefix(strings.ToLower(adj.PlanCode), "team") {
					plan = "team"
				} else if strings.HasPrefix(strings.ToLower(adj.PlanCode), "pro") {
					plan = "pro"
				}
			}
		}
		res, err := d.Signer.IssueEntitlement(claims.Sub, dev.ID, req.MachineIDHash, plan, features, req.OfflineGraceRequested, time.Now())
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "entitlement_error", Detail: "failed to sign entitlement", Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusOK, res)
	})

	// --- Organizations, Team Vaults, Invitations & Audit Logs ---
	mux.HandleFunc("GET /v2/orgs", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		list, err := d.Orgs.ListForAccount(r.Context(), claims.Sub)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to list orgs", Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{"organizations": list})
	})

	mux.HandleFunc("POST /v2/orgs", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var req struct {
			Name   string         `json:"name"`
			Slug   string         `json:"slug"`
			Policy *vaults.Policy `json:"policy"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 32*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid organization JSON", Instance: r.URL.Path})
			return
		}
		org, err := d.Orgs.Create(r.Context(), claims.Sub, req.Name, req.Slug, req.Policy)
		if errors.Is(err, orgs.ErrConflict) {
			problem.Write(w, problem.Details{Status: http.StatusConflict, Code: "slug_conflict", Detail: "organization slug already exists", Instance: r.URL.Path})
			return
		}
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		ip := extractClientIP(cfg, r)
		_ = d.Audit.Record(r.Context(), audit.Entry{
			OrganizationID: &org.ID,
			ActorAccountID: &claims.Sub,
			Action:         "org.created",
			TargetType:     "organization",
			TargetID:       &org.ID,
			Metadata:       map[string]any{"slug": org.Slug},
			IPAddr:         &ip,
		})
		writeJSON(w, http.StatusCreated, org)
	})

	mux.HandleFunc("GET /v2/orgs/{org_id}", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		org, err := d.Orgs.GetDetail(r.Context(), claims.Sub, r.PathValue("org_id"))
		if err != nil {
			writeOrgError(w, r, err)
			return
		}
		writeJSON(w, http.StatusOK, org)
	})

	mux.HandleFunc("PATCH /v2/orgs/{org_id}", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var req struct {
			Name   *string        `json:"name"`
			Policy *vaults.Policy `json:"policy"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 32*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid org update JSON", Instance: r.URL.Path})
			return
		}
		org, err := d.Orgs.Update(r.Context(), claims.Sub, r.PathValue("org_id"), req.Name, req.Policy)
		if err != nil {
			writeOrgError(w, r, err)
			return
		}
		ip := extractClientIP(cfg, r)
		_ = d.Audit.Record(r.Context(), audit.Entry{
			OrganizationID: &org.ID,
			ActorAccountID: &claims.Sub,
			Action:         "org.policy_updated",
			TargetType:     "organization",
			TargetID:       &org.ID,
			Metadata:       map[string]any{"policy": org.Policy},
			IPAddr:         &ip,
		})
		writeJSON(w, http.StatusOK, org)
	})

	mux.HandleFunc("DELETE /v2/orgs/{org_id}", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		if !hasRecentStepUp(claims) {
			problem.Write(w, problem.Details{Status: http.StatusForbidden, Code: "step_up_required", Detail: "step-up authentication (max_age=0) required", Instance: r.URL.Path})
			return
		}
		if err := d.Orgs.Delete(r.Context(), claims.Sub, r.PathValue("org_id")); err != nil {
			writeOrgError(w, r, err)
			return
		}
		w.WriteHeader(http.StatusNoContent)
	})

	mux.HandleFunc("GET /v2/orgs/{org_id}/members", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		members, err := d.Orgs.ListMembers(r.Context(), claims.Sub, r.PathValue("org_id"))
		if err != nil {
			writeOrgError(w, r, err)
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{"members": members})
	})

	mux.HandleFunc("POST /v2/orgs/{org_id}/members", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var req struct {
			AccountID string    `json:"account_id"`
			Role      orgs.Role `json:"role"`
			HasSeat   *bool     `json:"has_seat"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 32*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid member JSON", Instance: r.URL.Path})
			return
		}
		hasSeat := true
		if req.HasSeat != nil {
			hasSeat = *req.HasSeat
		}
		orgID := r.PathValue("org_id")
		m, err := d.Orgs.AddMember(r.Context(), claims.Sub, orgID, req.AccountID, req.Role, hasSeat)
		if err != nil {
			writeOrgError(w, r, err)
			return
		}
		ip := extractClientIP(cfg, r)
		_ = d.Audit.Record(r.Context(), audit.Entry{
			OrganizationID: &orgID,
			ActorAccountID: &claims.Sub,
			Action:         "org.member_added",
			TargetType:     "org_member",
			TargetID:       &m.ID,
			Metadata:       map[string]any{"account_id": m.AccountID, "role": m.Role},
			IPAddr:         &ip,
		})
		writeJSON(w, http.StatusCreated, m)
	})

	mux.HandleFunc("PATCH /v2/orgs/{org_id}/members/{member_id}", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		if !hasRecentStepUp(claims) {
			problem.Write(w, problem.Details{Status: http.StatusForbidden, Code: "step_up_required", Detail: "step-up authentication (max_age=0) required for RBAC changes", Instance: r.URL.Path})
			return
		}
		var req struct {
			Role    *orgs.Role `json:"role"`
			HasSeat *bool      `json:"has_seat"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 16*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid member update JSON", Instance: r.URL.Path})
			return
		}
		orgID := r.PathValue("org_id")
		m, rot, err := d.Orgs.UpdateMemberRole(r.Context(), claims.Sub, orgID, r.PathValue("member_id"), req.Role, req.HasSeat)
		if err != nil {
			writeOrgError(w, r, err)
			return
		}
		ip := extractClientIP(cfg, r)
		_ = d.Audit.Record(r.Context(), audit.Entry{
			OrganizationID: &orgID,
			ActorAccountID: &claims.Sub,
			Action:         "org.member_role_changed",
			TargetType:     "org_member",
			TargetID:       &m.ID,
			Metadata:       map[string]any{"role": m.Role, "vault_key_rotation_required": rot},
			IPAddr:         &ip,
		})
		writeJSON(w, http.StatusOK, map[string]any{"member": m, "vault_key_rotation_required": rot})
	})

	mux.HandleFunc("DELETE /v2/orgs/{org_id}/members/{member_id}", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		if !hasRecentStepUp(claims) {
			problem.Write(w, problem.Details{Status: http.StatusForbidden, Code: "step_up_required", Detail: "step-up authentication (max_age=0) required for member removal", Instance: r.URL.Path})
			return
		}
		orgID := r.PathValue("org_id")
		memberID := r.PathValue("member_id")
		affected, err := d.Orgs.RemoveMember(r.Context(), claims.Sub, orgID, memberID)
		if err != nil {
			writeOrgError(w, r, err)
			return
		}
		ip := extractClientIP(cfg, r)
		_ = d.Audit.Record(r.Context(), audit.Entry{
			OrganizationID: &orgID,
			ActorAccountID: &claims.Sub,
			Action:         "org.member_removed",
			TargetType:     "org_member",
			TargetID:       &memberID,
			Metadata:       map[string]any{"affected_scopes": affected, "vault_key_rotation_required": true},
			IPAddr:         &ip,
		})
		writeJSON(w, http.StatusOK, map[string]any{
			"removed":                     true,
			"vault_key_rotation_required": true,
			"affected_scopes":             affected,
		})
	})

	mux.HandleFunc("GET /v2/orgs/{org_id}/teams", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		teams, err := d.Orgs.ListTeams(r.Context(), claims.Sub, r.PathValue("org_id"))
		if err != nil {
			writeOrgError(w, r, err)
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{"teams": teams})
	})

	mux.HandleFunc("POST /v2/orgs/{org_id}/teams", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var req struct {
			Name         string  `json:"name"`
			Slug         string  `json:"slug"`
			ParentTeamID *string `json:"parent_team_id"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 16*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid team JSON", Instance: r.URL.Path})
			return
		}
		orgID := r.PathValue("org_id")
		team, err := d.Orgs.CreateTeam(r.Context(), claims.Sub, orgID, req.Name, req.Slug, req.ParentTeamID)
		if err != nil {
			writeOrgError(w, r, err)
			return
		}
		ip := extractClientIP(cfg, r)
		_ = d.Audit.Record(r.Context(), audit.Entry{
			OrganizationID: &orgID,
			ActorAccountID: &claims.Sub,
			Action:         "team.created",
			TargetType:     "team",
			TargetID:       &team.ID,
			Metadata:       map[string]any{"sync_scope": team.SyncScope, "parent_team_id": team.ParentTeamID},
			IPAddr:         &ip,
		})
		writeJSON(w, http.StatusCreated, team)
	})

	mux.HandleFunc("GET /v2/orgs/{org_id}/teams/{team_id}/members", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		members, err := d.Orgs.ListTeamMembers(r.Context(), claims.Sub, r.PathValue("org_id"), r.PathValue("team_id"))
		if err != nil {
			writeOrgError(w, r, err)
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{"members": members})
	})

	mux.HandleFunc("POST /v2/orgs/{org_id}/teams/{team_id}/members", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var req struct {
			AccountID string    `json:"account_id"`
			Role      orgs.Role `json:"role"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 16*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid team member JSON", Instance: r.URL.Path})
			return
		}
		tm, err := d.Orgs.AddTeamMember(r.Context(), claims.Sub, r.PathValue("org_id"), r.PathValue("team_id"), req.AccountID, req.Role)
		if err != nil {
			writeOrgError(w, r, err)
			return
		}
		writeJSON(w, http.StatusCreated, tm)
	})

	mux.HandleFunc("DELETE /v2/orgs/{org_id}/teams/{team_id}/members/{member_id}", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		affected, err := d.Orgs.RemoveTeamMember(r.Context(), claims.Sub, r.PathValue("org_id"), r.PathValue("team_id"), r.PathValue("member_id"))
		if err != nil {
			writeOrgError(w, r, err)
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{
			"removed":                     true,
			"vault_key_rotation_required": true,
			"affected_scopes":             affected,
		})
	})

	mux.HandleFunc("POST /v2/orgs/{org_id}/invitations", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var req struct {
			Email  string    `json:"email"`
			Role   orgs.Role `json:"role"`
			TeamID *string   `json:"team_id"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 16*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid invitation JSON", Instance: r.URL.Path})
			return
		}
		inv, err := d.Orgs.CreateInvitation(r.Context(), claims.Sub, r.PathValue("org_id"), req.TeamID, req.Email, req.Role)
		if err != nil {
			writeOrgError(w, r, err)
			return
		}
		targetName := "a TermBase organization"
		if det, dErr := d.Orgs.GetDetail(r.Context(), claims.Sub, r.PathValue("org_id")); dErr == nil && det.Name != "" {
			targetName = det.Name
			if req.TeamID != nil {
				for _, t := range det.Teams {
					if t.ID == *req.TeamID && t.Name != "" {
						targetName = det.Name + " / " + t.Name
						break
					}
				}
			}
		}
		inviterName := ""
		if caller, cErr := d.Accounts.GetByID(r.Context(), claims.Sub); cErr == nil {
			inviterName = caller.DisplayName
		}
		dispatchInvitationEmailAsync(d, inv.Email, targetName, inviterName, string(inv.Role))
		writeJSON(w, http.StatusCreated, inv)
	})

	mux.HandleFunc("GET /v2/orgs/{org_id}/invitations", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		list, err := d.Orgs.ListInvitations(r.Context(), claims.Sub, r.PathValue("org_id"))
		if err != nil {
			writeOrgError(w, r, err)
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{"invitations": list})
	})

	mux.HandleFunc("DELETE /v2/orgs/{org_id}/invitations/{invitation_id}", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		if err := d.Orgs.RevokeInvitation(r.Context(), claims.Sub, r.PathValue("org_id"), r.PathValue("invitation_id")); err != nil {
			writeOrgError(w, r, err)
			return
		}
		w.WriteHeader(http.StatusNoContent)
	})

	mux.HandleFunc("GET /v2/invitations", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		list, err := d.Orgs.ListIncomingInvitations(r.Context(), claims.Sub)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to list incoming invitations", Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{"invitations": list})
	})

	mux.HandleFunc("POST /v2/invitations/{kind}/{invitation_id}/accept", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		kind := r.PathValue("kind")
		orgID, teamID, role, scopes, err := d.Orgs.AcceptIncomingInvitation(r.Context(), claims.Sub, kind, r.PathValue("invitation_id"))
		if err != nil {
			writeOrgError(w, r, err)
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{
			"kind":            kind,
			"organization_id": orgID,
			"team_id":         teamID,
			"role":            role,
			"sync_scopes":     scopes,
		})
	})

	mux.HandleFunc("POST /v2/invitations/{kind}/{invitation_id}/decline", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		if err := d.Orgs.DeclineIncomingInvitation(r.Context(), claims.Sub, r.PathValue("kind"), r.PathValue("invitation_id")); err != nil {
			writeOrgError(w, r, err)
			return
		}
		w.WriteHeader(http.StatusNoContent)
	})

	mux.HandleFunc("POST /v2/invitations/{invitation_id}/accept", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var req struct {
			Token string `json:"token"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 16*1024)).Decode(&req); err != nil || len(req.Token) < 16 {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: "valid invitation token required", Instance: r.URL.Path})
			return
		}
		orgID, teamID, role, scopes, err := d.Orgs.AcceptInvitation(r.Context(), claims.Sub, r.PathValue("invitation_id"), req.Token)
		if err != nil {
			writeOrgError(w, r, err)
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{
			"organization_id": orgID,
			"team_id":         teamID,
			"role":            role,
			"sync_scopes":     scopes,
		})
	})

	mux.HandleFunc("GET /v2/orgs/{org_id}/audit-events", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		orgID := r.PathValue("org_id")
		org, err := d.Orgs.Get(r.Context(), claims.Sub, orgID)
		if err != nil {
			writeOrgError(w, r, err)
			return
		}
		if !org.CallerRole.CanManageMembers() {
			problem.Write(w, problem.Details{Status: http.StatusForbidden, Code: "forbidden", Detail: "owner or admin role required to read audit logs", Instance: r.URL.Path})
			return
		}
		q := r.URL.Query()
		limit, _ := strconv.Atoi(q.Get("limit"))
		events, err := d.Audit.List(r.Context(), audit.QueryFilter{
			OrganizationID: orgID,
			Action:         q.Get("action"),
			ActorAccountID: q.Get("actor_account_id"),
			TargetType:     q.Get("target_type"),
			Limit:          limit,
		})
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "audit_error", Detail: "failed to query audit log", Instance: r.URL.Path})
			return
		}
		if strings.EqualFold(q.Get("format"), "csv") {
			csvBytes, err := audit.FormatCSV(events)
			if err != nil {
				problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "audit_error", Detail: "failed to export CSV", Instance: r.URL.Path})
				return
			}
			w.Header().Set("Content-Type", "text/csv")
			w.WriteHeader(http.StatusOK)
			_, _ = w.Write(csvBytes)
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{"events": events, "next_cursor": nil})
	})

	// --- Zero-Knowledge E2EE Sync Engine (/v2/sync/*) ---
	mux.HandleFunc("GET /v2/sync/scopes", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		resp, etag, err := d.Sync.ListScopes(r.Context(), claims.Sub)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "sync_error", Detail: "failed to list sync scopes", Instance: r.URL.Path})
			return
		}
		w.Header().Set("ETag", etag)
		if r.Header.Get("If-None-Match") == etag {
			w.WriteHeader(http.StatusNotModified)
			return
		}
		writeJSON(w, http.StatusOK, resp)
	})

	mux.HandleFunc("GET /v2/sync/scopes/{scope}/recipients", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		list, err := d.Sync.ListScopeRecipients(r.Context(), claims.Sub, r.PathValue("scope"))
		if errors.Is(err, tbsync.ErrForbiddenScope) {
			problem.Write(w, problem.Details{Status: http.StatusForbidden, Code: "forbidden_scope", Detail: "not authorized for sync scope", Instance: r.URL.Path})
			return
		}
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "sync_error", Detail: "failed to list scope recipients", Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{"recipients": list})
	})

	mux.HandleFunc("GET /v2/sync/scopes/{scope}/changes", func(w http.ResponseWriter, r *http.Request) {
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		limit, _ := strconv.Atoi(r.URL.Query().Get("limit"))
		page, err := d.Sync.PullChanges(r.Context(), claims.Sub, r.PathValue("scope"), r.URL.Query().Get("cursor"), limit)
		if errors.Is(err, tbsync.ErrForbiddenScope) {
			problem.Write(w, problem.Details{Status: http.StatusForbidden, Code: "forbidden_scope", Detail: "not authorized for sync scope", Instance: r.URL.Path})
			return
		}
		if errors.Is(err, tbsync.ErrCursorExpired) {
			problem.Write(w, problem.Details{Status: http.StatusUnprocessableEntity, Code: "cursor_expired", Detail: "sync cursor is expired or belongs to another epoch; perform a fresh snapshot pull", Instance: r.URL.Path})
			return
		}
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "sync_error", Detail: "failed to pull sync changes", Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusOK, page)
	})

	mux.HandleFunc("POST /v2/sync/scopes/{scope}/changes", func(w http.ResponseWriter, r *http.Request) {
		claims, accessToken, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		dev, err := verifyDPoPDevice(r, claims.Sub, accessToken)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "dpop_invalid", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		idemKey := strings.TrimSpace(r.Header.Get("Idempotency-Key"))
		if len(idemKey) < 16 || len(idemKey) > 128 {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "missing_idempotency_key", Detail: "Idempotency-Key header (16..128 chars) is required", Instance: r.URL.Path})
			return
		}

		// Enforce strict 4 MiB request payload ceiling.
		rawBody, err := io.ReadAll(io.LimitReader(r.Body, tbsync.MaxRequestBytes+1))
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_body", Detail: "failed to read request body", Instance: r.URL.Path})
			return
		}
		if len(rawBody) > tbsync.MaxRequestBytes {
			problem.Write(w, problem.Details{Status: http.StatusRequestEntityTooLarge, Code: "payload_too_large", Detail: "sync push exceeds 4 MiB limit", Instance: r.URL.Path})
			return
		}

		var pushReq tbsync.PushRequest
		if err := json.Unmarshal(rawBody, &pushReq); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid sync push JSON", Instance: r.URL.Path})
			return
		}
		if len(pushReq.Changes) == 0 || len(pushReq.Changes) > tbsync.MaxBatchItems {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_batch_size", Detail: "changes batch must contain 1..500 items", Instance: r.URL.Path})
			return
		}

		resp, statusCode, err := d.Sync.PushChanges(r.Context(), claims.Sub, dev.KeyDeviceID, r.PathValue("scope"), idemKey, rawBody, pushReq)
		if errors.Is(err, tbsync.ErrForbiddenScope) {
			problem.Write(w, problem.Details{Status: http.StatusForbidden, Code: "forbidden_scope", Detail: "not authorized for sync scope", Instance: r.URL.Path})
			return
		}
		if errors.Is(err, tbsync.ErrReadonlyScope) {
			problem.Write(w, problem.Details{Status: http.StatusForbidden, Code: "readonly_scope", Detail: "readonly vault members cannot push mutations", Instance: r.URL.Path})
			return
		}
		if errors.Is(err, tbsync.ErrIdempotencyConflict) {
			problem.Write(w, problem.Details{Status: http.StatusConflict, Code: "idempotency_conflict", Detail: "Idempotency-Key already used with a different request payload", Instance: r.URL.Path})
			return
		}
		if errors.Is(err, tbsync.ErrEpochMismatch) {
			problem.Write(w, problem.Details{Status: http.StatusUnprocessableEntity, Code: "cursor_expired", Detail: "sync epoch mismatch; refresh scope snapshot", Instance: r.URL.Path})
			return
		}
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "sync_error", Detail: "failed to apply sync batch", Instance: r.URL.Path})
			return
		}
		writeJSON(w, statusCode, resp)
	})

	mux.HandleFunc("PUT /v2/sync/scopes/{scope}/stopped", func(w http.ResponseWriter, r *http.Request) {
		claims, accessToken, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		dev, err := verifyDPoPDevice(r, claims.Sub, accessToken)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "dpop_invalid", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var req struct {
			Reason string `json:"reason"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 8*1024)).Decode(&req); err != nil || strings.TrimSpace(req.Reason) == "" {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: "reason is required", Instance: r.URL.Path})
			return
		}
		res, err := d.Sync.SetStopped(r.Context(), claims.Sub, dev.KeyDeviceID, r.PathValue("scope"), req.Reason)
		if errors.Is(err, tbsync.ErrForbiddenScope) {
			problem.Write(w, problem.Details{Status: http.StatusForbidden, Code: "forbidden_scope", Detail: "not authorized for sync scope", Instance: r.URL.Path})
			return
		}
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "sync_error", Detail: "failed to record stopped state", Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusOK, res)
	})

	mux.HandleFunc("DELETE /v2/sync/scopes/{scope}/stopped", func(w http.ResponseWriter, r *http.Request) {
		claims, accessToken, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		dev, err := verifyDPoPDevice(r, claims.Sub, accessToken)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "dpop_invalid", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		if err := d.Sync.ClearStopped(r.Context(), claims.Sub, dev.KeyDeviceID, r.PathValue("scope")); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusForbidden, Code: "forbidden_scope", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		w.WriteHeader(http.StatusNoContent)
	})

	mux.HandleFunc("DELETE /v2/sync/key-device", func(w http.ResponseWriter, r *http.Request) {
		claims, accessToken, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		dev, err := verifyDPoPDevice(r, claims.Sub, accessToken)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "dpop_invalid", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		_ = d.Devices.RevokeByKeyDeviceID(r.Context(), claims.Sub, dev.KeyDeviceID)
		w.WriteHeader(http.StatusNoContent)
	})

	// --- Optional Cloudflare Workers AI Daily Free Relay (Disabled by default in PROFILE=selfhosted) ---
	if cfg.AIFreeRelayEnabled() {
		mux.HandleFunc("POST /v2/ai/free-complete", func(w http.ResponseWriter, r *http.Request) {
			claims, _, err := authenticate(r)
			if err != nil {
				problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
				return
			}
			var req ai.CompleteRequest
			if err := json.NewDecoder(io.LimitReader(r.Body, 16*1024)).Decode(&req); err != nil {
				problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid AI request JSON", Instance: r.URL.Path})
				return
			}
			res, retryAfter, err := d.AI.Complete(r.Context(), claims.Sub, req)
			if errors.Is(err, ai.ErrQuotaExceeded) {
				problem.Write(w, problem.Details{
					Status:            http.StatusTooManyRequests,
					Code:              "ai_quota_exceeded",
					Detail:            "daily free AI completion quota exceeded",
					Instance:          r.URL.Path,
					RetryAfterSeconds: &retryAfter,
				})
				return
			}
			if err != nil {
				problem.ServiceUnavailable(w, r, "ai_upstream_unavailable", "AI relay failed to generate completion")
				return
			}
			writeJSON(w, http.StatusOK, res)
		})
	}

	// --- Account Security (TOTP MFA + Passkeys) & Magic Link / Passkey / MFA OAuth Flows ---
	registerSecurityAndAuthFlowRoutes(mux, d, authenticate)

	// --- Superadmin Governance, Adjusted Plans & Generated Bills (Both SaaS and Self-Hosted) ---
	registerAdminAndInvoiceRoutes(mux, d, authenticate)

	// --- Swipe Billing & Account-Free Donations (Strictly PROFILE=saas ONLY; 404 in PROFILE=selfhosted) ---
	if cfg.BillingEnabled() {
		billing.RegisterRoutesWithDeps(mux, cfg, d.Pool, func(r *http.Request) (string, error) {
			claims, _, err := authenticate(r)
			if err != nil {
				return "", err
			}
			return claims.Sub, nil
		})
	}

	allowedCORS := make(map[string]struct{})
	for _, o := range cfg.RedirectAllowlist() {
		allowedCORS[o] = struct{}{}
	}
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if origin := strings.TrimRight(strings.ToLower(r.Header.Get("Origin")), "/"); origin != "" {
			if _, ok := allowedCORS[origin]; ok || strings.HasPrefix(origin, "http://127.0.0.1:") || strings.HasPrefix(origin, "http://localhost:") {
				w.Header().Set("Access-Control-Allow-Origin", r.Header.Get("Origin"))
				w.Header().Set("Vary", "Origin")
				w.Header().Set("Access-Control-Allow-Methods", "GET, POST, PUT, PATCH, DELETE, OPTIONS")
				w.Header().Set("Access-Control-Allow-Headers", "Authorization, Content-Type, DPoP, Idempotency-Key, If-None-Match")
				w.Header().Set("Access-Control-Expose-Headers", "ETag")
				w.Header().Set("Access-Control-Max-Age", "600")
				if r.Method == http.MethodOptions {
					w.WriteHeader(http.StatusNoContent)
					return
				}
			}
		}
		_, pattern := mux.Handler(r)
		if pattern == "" {
			problem.NotFound(w, r, "route not found")
			return
		}
		mux.ServeHTTP(w, r)
	})
}

func hasRecentStepUp(claims entitlements.AccessClaims) bool {
	// Require auth_time within the last 15 minutes for destructive/RBAC mutations.
	return time.Now().UTC().Unix()-claims.AuthTime <= 900
}

func extractClientIP(cfg config.Config, r *http.Request) string {
	host, _, err := net.SplitHostPort(r.RemoteAddr)
	if err != nil {
		host = r.RemoteAddr
	}
	remoteAddr, err := netip.ParseAddr(host)
	if err != nil {
		return host
	}
	if cfg.ClientIPMode == config.ClientIPModeNone {
		return remoteAddr.String()
	}
	trusted := false
	for _, p := range cfg.TrustedProxyCIDRs {
		if p.Contains(remoteAddr) {
			trusted = true
			break
		}
	}
	if !trusted {
		return remoteAddr.String()
	}
	if cfg.ClientIPMode == config.ClientIPModeXFF {
		if xff := r.Header.Get("X-Forwarded-For"); xff != "" {
			first := strings.TrimSpace(strings.Split(xff, ",")[0])
			if parsed, err := netip.ParseAddr(first); err == nil {
				return parsed.String()
			}
		}
	}
	if cfg.ClientIPMode == config.ClientIPModeHeader && cfg.ClientIPHeader != "" {
		if v := strings.TrimSpace(r.Header.Get(cfg.ClientIPHeader)); v != "" {
			if parsed, err := netip.ParseAddr(v); err == nil {
				return parsed.String()
			}
		}
	}
	return remoteAddr.String()
}

func writeOrgError(w http.ResponseWriter, r *http.Request, err error) {
	switch {
	case errors.Is(err, orgs.ErrNotFound):
		problem.NotFound(w, r, err.Error())
	case errors.Is(err, orgs.ErrForbidden):
		problem.Write(w, problem.Details{Status: http.StatusForbidden, Code: "forbidden", Detail: err.Error(), Instance: r.URL.Path})
	case errors.Is(err, orgs.ErrConflict):
		problem.Write(w, problem.Details{Status: http.StatusConflict, Code: "conflict", Detail: err.Error(), Instance: r.URL.Path})
	default:
		problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: err.Error(), Instance: r.URL.Path})
	}
}

func writeJSON(w http.ResponseWriter, status int, payload any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(payload)
}
