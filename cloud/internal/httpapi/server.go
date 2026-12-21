// Package httpapi wires the canonical /v2 HTTP API surface for termbase-cloud.
package httpapi

import (
	"context"
	"encoding/json"
	"net/http"

	"github.com/Pixel-Haven/TermBase/cloud/internal/billing"
	"github.com/Pixel-Haven/TermBase/cloud/internal/config"
	"github.com/Pixel-Haven/TermBase/cloud/internal/problem"
)

// ReadinessCheck verifies backing dependencies such as PostgreSQL 18.
type ReadinessCheck func(ctx context.Context) error

// NewHandler constructs the HTTP router with strict profile-based module mounting.
// In PROFILE=selfhosted, billing and donation routes are strictly unmounted (404).
func NewHandler(cfg config.Config, ready ReadinessCheck) http.Handler {
	mux := http.NewServeMux()

	mux.HandleFunc("GET /healthz", func(w http.ResponseWriter, _ *http.Request) {
		writeJSON(w, http.StatusOK, map[string]any{
			"status":  "ok",
			"profile": cfg.Profile,
			"version": cfg.Version,
		})
	})

	mux.HandleFunc("GET /readyz", func(w http.ResponseWriter, r *http.Request) {
		if ready != nil {
			if err := ready(r.Context()); err != nil {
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

	mux.HandleFunc("GET /.well-known/oauth-protected-resource", func(w http.ResponseWriter, _ *http.Request) {
		writeJSON(w, http.StatusOK, map[string]any{
			"resource":                          cfg.PublicOrigin,
			"authorization_servers":             []string{cfg.PublicOrigin},
			"bearer_methods_supported":          []string{"header"},
			"scopes_supported":                  []string{"openid", "email", "offline_access", "app"},
			"dpop_signing_alg_values_supported": []string{"EdDSA"},
		})
	})

	if cfg.BillingEnabled() {
		billing.RegisterRoutes(mux)
	}

	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		h, pattern := mux.Handler(r)
		if pattern == "" {
			problem.NotFound(w, r, "route not found")
			return
		}
		h.ServeHTTP(w, r)
	})
}

func writeJSON(w http.ResponseWriter, status int, payload any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(payload)
}
