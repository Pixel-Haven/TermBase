// Package billing implements Swipe Merchants API (USD/MVR) subscriptions and account-free
// one-time Donations. Strictly unmounted (404) when PROFILE=selfhosted.
package billing

import (
	"encoding/json"
	"net/http"
)

// RegisterRoutes mounts SaaS-only billing and donation routes onto mux.
// Callers MUST invoke this ONLY when config.Config.BillingEnabled() is true.
func RegisterRoutes(mux *http.ServeMux) {
	mux.HandleFunc("GET /v2/pricing", func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(http.StatusOK)
		_ = json.NewEncoder(w).Encode(map[string]any{
			"plans":                   []any{},
			"supported_currencies":    []string{"USD", "MVR"},
			"supported_payment_types": []string{"LINK", "QR", "CONTACT"},
		})
	})
}
