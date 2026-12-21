// Package billing implements Swipe Merchants API (USD/MVR) subscriptions and account-free
// one-time Donations. Strictly unmounted (404) when PROFILE=selfhosted.
package billing

import (
	"context"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/Pixel-Haven/TermBase/cloud/internal/config"
	"github.com/Pixel-Haven/TermBase/cloud/internal/problem"
)

// Plan represents a live USD/MVR subscription tier in the pricing catalog.
type Plan struct {
	PlanCode     string         `json:"plan_code"`
	Name         string         `json:"name"`
	BillingCycle string         `json:"billing_cycle"`
	PerSeat      bool           `json:"per_seat"`
	Prices       map[string]int `json:"prices"`
}

// Catalog returns the canonical TermBase Cloud USD and MVR plan catalog.
func Catalog() []Plan {
	return []Plan{
		{PlanCode: "pro_monthly", Name: "TermBase Pro (Monthly)", BillingCycle: "monthly", PerSeat: false, Prices: map[string]int{"USD": 500, "MVR": 7700}},
		{PlanCode: "pro_annual", Name: "TermBase Pro (Annual)", BillingCycle: "annual", PerSeat: false, Prices: map[string]int{"USD": 4800, "MVR": 74000}},
		{PlanCode: "team_monthly", Name: "TermBase Team / Org (Monthly per seat)", BillingCycle: "monthly", PerSeat: true, Prices: map[string]int{"USD": 800, "MVR": 12300}},
		{PlanCode: "team_annual", Name: "TermBase Team / Org (Annual per seat)", BillingCycle: "annual", PerSeat: true, Prices: map[string]int{"USD": 7800, "MVR": 120000}},
	}
}

// VerifySwipeSignature performs constant-time HMAC-SHA256 verification of X-Swipe-Signature.
func VerifySwipeSignature(secret string, payload []byte, sigHeader string) bool {
	if secret == "" || sigHeader == "" {
		return false
	}
	sigHeader = strings.TrimPrefix(strings.TrimSpace(sigHeader), "sha256=")
	mac := hmac.New(sha256.New, []byte(secret))
	mac.Write(payload)
	expected := hex.EncodeToString(mac.Sum(nil))
	return hmac.Equal([]byte(strings.ToLower(sigHeader)), []byte(expected))
}

// AuthExtractor resolves an authenticated account ID from a request for billing routes.
type AuthExtractor func(r *http.Request) (string, error)

// RegisterRoutes mounts SaaS-only Swipe billing & donation routes onto mux.
// Callers MUST invoke this ONLY when config.Config.BillingEnabled() is true.
func RegisterRoutes(mux *http.ServeMux) {
	RegisterRoutesWithDeps(mux, config.Config{Profile: config.ProfileSaas}, nil, nil)
}

// RegisterRoutesWithDeps mounts full PostgreSQL-backed Swipe billing & donation routes.
func RegisterRoutesWithDeps(mux *http.ServeMux, cfg config.Config, pool *pgxpool.Pool, authFn AuthExtractor) {
	mux.HandleFunc("GET /v2/pricing", func(w http.ResponseWriter, _ *http.Request) {
		writeJSON(w, http.StatusOK, map[string]any{
			"plans":                   Catalog(),
			"supported_currencies":    []string{"USD", "MVR"},
			"supported_payment_types": []string{"LINK", "QR", "CONTACT"},
		})
	})

	mux.HandleFunc("POST /v2/billing/checkout", func(w http.ResponseWriter, r *http.Request) {
		if authFn == nil || pool == nil {
			problem.ServiceUnavailable(w, r, "billing_not_configured", "billing store not initialized")
			return
		}
		accountID, err := authFn(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: "valid bearer token required", Instance: r.URL.Path})
			return
		}
		var req struct {
			PlanCode       string  `json:"plan_code"`
			Currency       string  `json:"currency"`
			PaymentType    string  `json:"payment_type"`
			Seats          int     `json:"seats"`
			OrganizationID *string `json:"organization_id"`
			ContactVPA     *string `json:"contact_vpa"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 64*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid checkout JSON", Instance: r.URL.Path})
			return
		}
		plan, ok := findPlan(req.PlanCode)
		if !ok || (req.Currency != "USD" && req.Currency != "MVR") || (req.PaymentType != "LINK" && req.PaymentType != "QR" && req.PaymentType != "CONTACT") {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: "invalid plan_code, currency, or payment_type", Instance: r.URL.Path})
			return
		}
		seats := max(req.Seats, 1)
		amountMinor := plan.Prices[req.Currency] * seats
		swipeTxID := "swp_" + randomHex(12)

		var subID string
		err = pool.QueryRow(r.Context(), `
			INSERT INTO subscriptions (account_id, organization_id, plan_code, billing_cycle, currency, seats, status, swipe_tx_id)
			VALUES ($1::uuid, $2::uuid, $3, $4, $5, $6, 'pending', $7)
			RETURNING id::text
		`, accountID, req.OrganizationID, plan.PlanCode, plan.BillingCycle, req.Currency, seats, swipeTxID).Scan(&subID)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "billing_error", Detail: "failed to persist checkout", Instance: r.URL.Path})
			return
		}

		payURL := fmt.Sprintf("https://pay.swipe.mv/tx/%s", swipeTxID)
		writeJSON(w, http.StatusCreated, map[string]any{
			"checkout_id":  subID,
			"swipe_tx_id":  swipeTxID,
			"currency":     req.Currency,
			"amount_minor": amountMinor,
			"payment_type": req.PaymentType,
			"payment_url":  payURL,
			"qr_payload":   "swipe://pay?tx=" + swipeTxID,
			"status":       "pending",
			"expires_at":   time.Now().UTC().Add(30 * time.Minute).Format(time.RFC3339),
		})
	})

	mux.HandleFunc("GET /v2/billing/subscription", func(w http.ResponseWriter, r *http.Request) {
		if authFn == nil || pool == nil {
			problem.ServiceUnavailable(w, r, "billing_not_configured", "billing store not initialized")
			return
		}
		accountID, err := authFn(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: "valid bearer token required", Instance: r.URL.Path})
			return
		}
		var id, planCode, cycle, currency, status string
		var seats int
		var orgID *string
		var periodEnd *time.Time
		err = pool.QueryRow(r.Context(), `
			SELECT id::text, organization_id::text, plan_code, billing_cycle, currency, seats, status, current_period_end
			FROM subscriptions
			WHERE account_id = $1::uuid
			ORDER BY updated_at DESC
			LIMIT 1
		`, accountID).Scan(&id, &orgID, &planCode, &cycle, &currency, &seats, &status, &periodEnd)
		if errors.Is(err, pgx.ErrNoRows) {
			writeJSON(w, http.StatusOK, map[string]any{
				"id": nil, "organization_id": nil, "plan_code": "free", "billing_cycle": nil, "currency": nil, "seats": 1, "status": "free", "current_period_end": nil,
			})
			return
		}
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "billing_error", Detail: "failed to load subscription", Instance: r.URL.Path})
			return
		}
		var endStr *string
		if periodEnd != nil {
			s := periodEnd.UTC().Format(time.RFC3339)
			endStr = &s
		}
		writeJSON(w, http.StatusOK, map[string]any{
			"id": id, "organization_id": orgID, "plan_code": planCode, "billing_cycle": cycle,
			"currency": currency, "seats": seats, "status": status, "current_period_end": endStr,
		})
	})

	mux.HandleFunc("POST /v2/billing/webhooks/swipe", func(w http.ResponseWriter, r *http.Request) {
		if pool == nil {
			problem.ServiceUnavailable(w, r, "billing_not_configured", "billing store not initialized")
			return
		}
		body, err := io.ReadAll(io.LimitReader(r.Body, 256*1024))
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_body", Detail: "failed to read webhook body", Instance: r.URL.Path})
			return
		}
		if !VerifySwipeSignature(cfg.SwipeWebhookSecret, body, r.Header.Get("X-Swipe-Signature")) {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "invalid_signature", Detail: "invalid X-Swipe-Signature HMAC", Instance: r.URL.Path})
			return
		}
		var ev struct {
			EventID       string `json:"event_id"`
			EventType     string `json:"event_type"`
			TransactionID string `json:"transaction_id"`
			Status        string `json:"status"`
		}
		if err := json.Unmarshal(body, &ev); err != nil || ev.EventID == "" || ev.TransactionID == "" {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_webhook", Detail: "missing event_id or transaction_id", Instance: r.URL.Path})
			return
		}
		if err := processSwipeWebhook(r.Context(), pool, ev.EventID, ev.EventType, ev.TransactionID, ev.Status); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "webhook_error", Detail: "failed to process webhook", Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{"received": true})
	})

	// Account-free one-time Swipe Donations
	mux.HandleFunc("POST /v2/donations", func(w http.ResponseWriter, r *http.Request) {
		if pool == nil {
			problem.ServiceUnavailable(w, r, "billing_not_configured", "donation store not initialized")
			return
		}
		var req struct {
			Currency      string  `json:"currency"`
			AmountMinor   int64   `json:"amount_minor"`
			PaymentType   string  `json:"payment_type"`
			SupporterName *string `json:"supporter_name"`
			Message       *string `json:"message"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 32*1024)).Decode(&req); err != nil ||
			(req.Currency != "USD" && req.Currency != "MVR") || req.AmountMinor < 100 ||
			(req.PaymentType != "LINK" && req.PaymentType != "QR" && req.PaymentType != "CONTACT") {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: "invalid donation request", Instance: r.URL.Path})
			return
		}
		swipeTxID := "swp_don_" + randomHex(10)
		payURL := fmt.Sprintf("https://pay.swipe.mv/tx/%s", swipeTxID)
		qr := "swipe://pay?tx=" + swipeTxID

		var id string
		var createdAt time.Time
		err := pool.QueryRow(r.Context(), `
			INSERT INTO donations (currency, amount_minor, payment_type, swipe_tx_id, payment_url, qr_payload, status, supporter_name, message)
			VALUES ($1, $2, $3, $4, $5, $6, 'pending', $7, $8)
			RETURNING id::text, created_at
		`, req.Currency, req.AmountMinor, req.PaymentType, swipeTxID, payURL, qr, req.SupporterName, req.Message).Scan(&id, &createdAt)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "donation_error", Detail: "failed to create donation", Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusCreated, map[string]any{
			"id": id, "currency": req.Currency, "amount_minor": req.AmountMinor, "payment_type": req.PaymentType,
			"swipe_tx_id": swipeTxID, "payment_url": payURL, "qr_payload": qr, "status": "pending",
			"supporter_name": req.SupporterName, "message": req.Message, "created_at": createdAt.UTC().Format(time.RFC3339),
		})
	})

	mux.HandleFunc("GET /v2/donations/{donation_id}", func(w http.ResponseWriter, r *http.Request) {
		if pool == nil {
			problem.ServiceUnavailable(w, r, "billing_not_configured", "donation store not initialized")
			return
		}
		var id, currency, paymentType, status string
		var amountMinor int64
		var swipeTx, payURL, qr, name, msg *string
		var createdAt time.Time
		err := pool.QueryRow(r.Context(), `
			SELECT id::text, currency, amount_minor, payment_type, swipe_tx_id, payment_url, qr_payload, status, supporter_name, message, created_at
			FROM donations WHERE id = $1::uuid
		`, r.PathValue("donation_id")).Scan(&id, &currency, &amountMinor, &paymentType, &swipeTx, &payURL, &qr, &status, &name, &msg, &createdAt)
		if errors.Is(err, pgx.ErrNoRows) {
			problem.NotFound(w, r, "donation not found")
			return
		}
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_id", Detail: "invalid donation id", Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{
			"id": id, "currency": currency, "amount_minor": amountMinor, "payment_type": paymentType,
			"swipe_tx_id": swipeTx, "payment_url": payURL, "qr_payload": qr, "status": status,
			"supporter_name": name, "message": msg, "created_at": createdAt.UTC().Format(time.RFC3339),
		})
	})
}

func processSwipeWebhook(ctx context.Context, pool *pgxpool.Pool, eventID, eventType, txID, status string) error {
	tx, err := pool.Begin(ctx)
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	tag, err := tx.Exec(ctx, `
		INSERT INTO swipe_webhook_events (event_id, event_type, transaction_id)
		VALUES ($1, $2, $3)
		ON CONFLICT (event_id) DO NOTHING
	`, eventID, eventType, txID)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		// Already processed idempotently.
		return tx.Commit(ctx)
	}

	if strings.EqualFold(status, "paid") || strings.EqualFold(status, "completed") {
		periodEnd := time.Now().UTC().Add(30 * 24 * time.Hour)
		_, _ = tx.Exec(ctx, `
			UPDATE subscriptions
			SET status = 'active', current_period_end = $2, updated_at = now()
			WHERE swipe_tx_id = $1
		`, txID, periodEnd)
		_, _ = tx.Exec(ctx, `
			UPDATE donations SET status = 'paid' WHERE swipe_tx_id = $1
		`, txID)
	}
	return tx.Commit(ctx)
}

func findPlan(code string) (Plan, bool) {
	for _, p := range Catalog() {
		if p.PlanCode == code {
			return p, true
		}
	}
	return Plan{}, false
}

func randomHex(n int) string {
	b := make([]byte, n)
	_, _ = rand.Read(b)
	return hex.EncodeToString(b)
}

func writeJSON(w http.ResponseWriter, status int, payload any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(payload)
}
