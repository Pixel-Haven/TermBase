// Package billing implements real Swipe Merchants API (USD/MVR) OAuth2 subscriptions
// and account-free one-time Donations. Strictly unmounted (404) when PROFILE=selfhosted.
package billing

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math"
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

// Catalog returns the canonical TermBase Cloud USD and MVR plan catalog (prices in minor units).
func Catalog() []Plan {
	return []Plan{
		{PlanCode: "pro_monthly", Name: "TermBase Pro (Monthly)", BillingCycle: "monthly", PerSeat: false, Prices: map[string]int{"USD": 500, "MVR": 7700}},
		{PlanCode: "pro_annual", Name: "TermBase Pro (Annual)", BillingCycle: "annual", PerSeat: false, Prices: map[string]int{"USD": 4800, "MVR": 74000}},
		{PlanCode: "team_monthly", Name: "TermBase Team / Org (Monthly per seat)", BillingCycle: "monthly", PerSeat: true, Prices: map[string]int{"USD": 800, "MVR": 12300}},
		{PlanCode: "team_annual", Name: "TermBase Team / Org (Annual per seat)", BillingCycle: "annual", PerSeat: true, Prices: map[string]int{"USD": 7800, "MVR": 120000}},
	}
}

// AuthExtractor resolves an authenticated account ID from a request for billing routes.
type AuthExtractor func(r *http.Request) (string, error)

// RegisterRoutes mounts SaaS-only Swipe billing & donation routes without a live DB pool.
func RegisterRoutes(mux *http.ServeMux) {
	RegisterRoutesWithDeps(mux, config.Config{Profile: config.ProfileSaas}, nil, nil)
}

// RegisterRoutesWithDeps mounts real Swipe Merchants API billing & donation routes.
// Callers MUST invoke this ONLY when config.Config.BillingEnabled() is true.
func RegisterRoutesWithDeps(mux *http.ServeMux, cfg config.Config, pool *pgxpool.Pool, authFn AuthExtractor) {
	swipe := NewSwipeClient(SwipeConfig{
		APIBaseURL:       cfg.SwipeAPIURL,
		TokenURL:         cfg.SwipeTokenURL,
		ClientID:         cfg.SwipeClientID,
		ClientSecret:     cfg.SwipeClientSecret,
		WebhookSecret:    cfg.SwipeWebhookSecret,
		MVRPerUSD:        cfg.SwipeMVRPerUSD,
		AmountMinorUnits: cfg.SwipeAmountMinorUnits,
	})

	adjStore := NewAdjustmentStore(pool)

	mux.HandleFunc("GET /v2/pricing", func(w http.ResponseWriter, _ *http.Request) {
		writeJSON(w, http.StatusOK, map[string]any{
			"plans":                   Catalog(),
			"supported_currencies":    []string{"USD", "MVR"},
			"supported_payment_types": []string{"LINK", "QR", "CONTACT"},
			"checkout_ready":          swipe.Config().Enabled(),
			"mvr_per_usd":             swipe.Config().MVRPerUSD,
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
			RecipientVPA   *string `json:"recipient_vpa"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 64*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid checkout JSON", Instance: r.URL.Path})
			return
		}
		currency := strings.ToUpper(strings.TrimSpace(req.Currency))
		if currency == "" {
			currency = "USD"
		}
		payType := strings.ToUpper(strings.TrimSpace(req.PaymentType))
		if payType == "" {
			payType = "LINK"
		}
		plan, ok := findPlan(req.PlanCode)
		if !ok || (currency != "USD" && currency != "MVR") || (payType != "LINK" && payType != "QR" && payType != "CONTACT") {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: "invalid plan_code, currency, or payment_type", Instance: r.URL.Path})
			return
		}
		vpa := ""
		if req.RecipientVPA != nil {
			vpa = strings.TrimSpace(*req.RecipientVPA)
		} else if req.ContactVPA != nil {
			vpa = strings.TrimSpace(*req.ContactVPA)
		}
		seats := max(req.Seats, 1)
		if !plan.PerSeat {
			seats = 1
		}
		amountMinor := int64(plan.Prices[currency] * seats)

		// Honor active superadmin plan adjustment (100% comp, % discount, or custom fixed rate).
		if adj, adjErr := adjStore.ResolveEffectiveAdjustment(r.Context(), accountID); adjErr == nil && adj != nil {
			if planRankTB(adj.PlanCode) >= planRankTB(plan.PlanCode) {
				_, _, adjTotal, _ := ComputeAdjustmentAmounts(plan.PlanCode, seats, currency, adj.DiscountType, adj.DiscountPercent, adj.FixedPriceCents)
				if adjTotal == 0 {
					inv, invErr := adjStore.GenerateBillForAdjustment(r.Context(), adj.ID)
					if invErr != nil {
						problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "billing_error", Detail: "failed to generate adjusted $0.00 bill", Instance: r.URL.Path})
						return
					}
					writeJSON(w, http.StatusCreated, map[string]any{
						"checkout_id":   inv.ID,
						"currency":      inv.Currency,
						"amount_minor":  0,
						"amount":        0,
						"payment_type":  "ADJUSTMENT_COMP",
						"status":        "active",
						"comp_adjusted": true,
						"invoice":       inv,
					})
					return
				}
				if adjTotal < amountMinor {
					amountMinor = adjTotal
				}
			}
		}

		if !swipe.Config().Enabled() {
			problem.ServiceUnavailable(w, r, "billing_not_configured", "Swipe Merchants API credentials (SWIPE_CLIENT_ID / SWIPE_CLIENT_SECRET) are not configured")
			return
		}
		if payType == "CONTACT" && (vpa == "" || !strings.Contains(vpa, "@")) {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: "recipient_vpa (e.g. username@swipe) is required for CONTACT payments", Instance: r.URL.Path})
			return
		}
		amountMajor := math.Round(float64(amountMinor)) / 100.0

		desc := fmt.Sprintf("%s (%d seat)", plan.Name, seats)
		if len(desc) > 140 {
			desc = desc[:140]
		}
		swipeRes, err := swipe.CreatePayment(r.Context(), SwipeCreatePaymentRequest{
			Amount:       amountMajor,
			Currency:     currency,
			Type:         payType,
			Description:  desc,
			RecipientVPA: vpa,
		})
		if err != nil {
			problem.ServiceUnavailable(w, r, "swipe_gateway_error", err.Error())
			return
		}

		subStatus := mapSubStatus(swipeRes.Status)
		var subID string
		var periodEnd *time.Time
		if subStatus == "active" {
			t := subscriptionPeriodEnd(time.Now().UTC(), plan.BillingCycle)
			periodEnd = &t
		}
		err = pool.QueryRow(r.Context(), `
			INSERT INTO subscriptions (
				account_id, organization_id, plan_code, billing_cycle, currency, seats, status,
				payment_type, amount_numeric, swipe_tx_id, swipe_payment_id, swipe_reference,
				swipe_short_code, swipe_payment_url, swipe_qr_data, recipient_vpa, current_period_end
			)
			VALUES ($1::uuid, $2::uuid, $3, $4, $5, $6, $7, $8, $9, NULLIF($10, ''), NULLIF($10, ''), NULLIF($11, ''), NULLIF($12, ''), NULLIF($13, ''), NULLIF($14, ''), NULLIF($15, ''), $16)
			RETURNING id::text
		`, accountID, req.OrganizationID, plan.PlanCode, plan.BillingCycle, currency, seats, subStatus,
			payType, amountMajor, swipeRes.ID, swipeRes.Reference,
			swipeRes.ShortCode, swipeRes.PaymentURL, swipeRes.QRData, vpa, periodEnd).Scan(&subID)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "billing_error", Detail: "failed to persist checkout", Instance: r.URL.Path})
			return
		}

		if subStatus == "active" && periodEnd != nil {
			_ = adjStore.CreatePaymentInvoice(r.Context(), accountID, subID, plan.PlanCode, plan.BillingCycle, seats, currency, amountMajor, payType, time.Now().UTC(), *periodEnd)
		}

		writeJSON(w, http.StatusCreated, map[string]any{
			"checkout_id":      subID,
			"swipe_payment_id": swipeRes.ID,
			"swipe_tx_id":      swipeRes.ID,
			"reference":        swipeRes.Reference,
			"short_code":       swipeRes.ShortCode,
			"currency":         currency,
			"amount_minor":     amountMinor,
			"amount":           amountMajor,
			"payment_type":     payType,
			"payment_url":      swipeRes.PaymentURL,
			"qr_payload":       swipeRes.QRData,
			"status":           subStatus,
			"expires_at":       time.Now().UTC().Add(30 * time.Minute).Format(time.RFC3339),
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
		env := "production"
		if strings.Contains(strings.ToLower(swipe.Config().APIBaseURL), "swipeapp.dev") || strings.Contains(strings.ToLower(swipe.Config().APIBaseURL), "127.0.0.1") {
			env = "sandbox"
		}
		var id, planCode, cycle, currency, status string
		var seats int
		var orgID *string
		var periodEnd *time.Time
		err = pool.QueryRow(r.Context(), `
			SELECT id::text, organization_id::text, plan_code, billing_cycle, currency, seats, status, current_period_end
			FROM subscriptions
			WHERE account_id = $1::uuid
			ORDER BY (CASE WHEN status = 'active' THEN 0 ELSE 1 END), updated_at DESC
			LIMIT 1
		`, accountID).Scan(&id, &orgID, &planCode, &cycle, &currency, &seats, &status, &periodEnd)

		adj, _ := adjStore.ResolveEffectiveAdjustment(r.Context(), accountID)
		invoices, _ := adjStore.ListInvoicesForAccount(r.Context(), accountID, 50)
		if invoices == nil {
			invoices = []InvoiceRecord{}
		}

		base := map[string]any{
			"provider":             "swipe",
			"checkout_ready":       swipe.Config().Enabled(),
			"webhook_ready":        swipe.Config().WebhookEnabled(),
			"environment":          env,
			"supported_currencies": []string{"USD", "MVR"},
			"supported_methods":    []string{"LINK", "QR", "CONTACT"},
			"mvr_per_usd":          swipe.Config().MVRPerUSD,
			"active_adjustment":    adj,
			"invoices":             invoices,
		}
		if errors.Is(err, pgx.ErrNoRows) {
			base["id"] = nil
			base["organization_id"] = nil
			base["plan_code"] = "free"
			base["billing_cycle"] = nil
			base["currency"] = nil
			base["seats"] = 1
			base["status"] = "free"
			base["current_period_end"] = nil
			base["payments"] = []any{}
			if adj != nil {
				base["plan_code"] = adj.PlanCode
				base["billing_cycle"] = adj.BillingCycle
				base["currency"] = adj.Currency
				base["seats"] = adj.Seats
				base["status"] = "active"
				base["organization_id"] = adj.TargetOrgID
			}
			writeJSON(w, http.StatusOK, base)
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
		payments := listRecentPayments(r.Context(), pool, accountID)
		base["id"] = id
		base["organization_id"] = orgID
		base["plan_code"] = planCode
		base["billing_cycle"] = cycle
		base["currency"] = currency
		base["seats"] = seats
		base["status"] = status
		base["current_period_end"] = endStr
		base["payments"] = payments
		if adj != nil && (status != "active" || planRankTB(adj.PlanCode) >= planRankTB(planCode)) {
			base["plan_code"] = adj.PlanCode
			base["billing_cycle"] = adj.BillingCycle
			base["currency"] = adj.Currency
			if adj.Seats > seats {
				base["seats"] = adj.Seats
			}
			base["status"] = "active"
		}
		writeJSON(w, http.StatusOK, base)
	})

	mux.HandleFunc("GET /v2/billing/payments/{payment_id}", func(w http.ResponseWriter, r *http.Request) {
		if authFn == nil || pool == nil {
			problem.ServiceUnavailable(w, r, "billing_not_configured", "billing store not initialized")
			return
		}
		accountID, err := authFn(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: "valid bearer token required", Instance: r.URL.Path})
			return
		}
		paymentID := r.PathValue("payment_id")
		var (
			id, planCode, cycle, currency, status string
			seats                                 int
			amountNumeric                         float64
			swipePayID, payURL, qrData, ref       *string
			periodEnd                             *time.Time
		)
		err = pool.QueryRow(r.Context(), `
			SELECT id::text, plan_code, billing_cycle, currency, seats, status,
			       COALESCE(amount_numeric, 0)::float8, swipe_payment_id, swipe_payment_url,
			       swipe_qr_data, swipe_reference, current_period_end
			FROM subscriptions
			WHERE id = $1::uuid AND account_id = $2::uuid
		`, paymentID, accountID).Scan(&id, &planCode, &cycle, &currency, &seats, &status, &amountNumeric, &swipePayID, &payURL, &qrData, &ref, &periodEnd)
		if errors.Is(err, pgx.ErrNoRows) {
			problem.NotFound(w, r, "payment not found")
			return
		}
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_id", Detail: "invalid payment id", Instance: r.URL.Path})
			return
		}
		if status == "pending" && swipe.Config().Enabled() && swipePayID != nil && *swipePayID != "" {
			if live, err := swipe.GetPaymentStatus(r.Context(), *swipePayID); err == nil {
				mapped := mapSubStatus(live.Status)
				if mapped == "active" && amountMatches(currency, amountNumeric, live.Currency, live.Amount) {
					end := subscriptionPeriodEnd(time.Now().UTC(), cycle)
					nowUTC := time.Now().UTC()
					_, _ = pool.Exec(r.Context(), `
						UPDATE subscriptions
						SET status = 'active', current_period_start = now(), current_period_end = $2,
						    completed_at = now(), swipe_reference = COALESCE(NULLIF($3, ''), swipe_reference), updated_at = now()
						WHERE id = $1::uuid AND status = 'pending'
					`, id, end, live.Reference)
					_ = adjStore.CreatePaymentInvoice(r.Context(), accountID, id, planCode, cycle, seats, currency, amountNumeric, "SWIPE", nowUTC, end)
					status = "active"
					periodEnd = &end
				} else if mapped == "expired" || mapped == "canceled" {
					_, _ = pool.Exec(r.Context(), `UPDATE subscriptions SET status = $2, updated_at = now() WHERE id = $1::uuid AND status = 'pending'`, id, mapped)
					status = mapped
				}
			}
		}
		var endStr *string
		if periodEnd != nil {
			s := periodEnd.UTC().Format(time.RFC3339)
			endStr = &s
		}
		writeJSON(w, http.StatusOK, map[string]any{
			"id": id, "plan_code": planCode, "billing_cycle": cycle, "currency": currency,
			"seats": seats, "amount": amountNumeric, "status": status,
			"swipe_payment_id": swipePayID, "reference": ref, "payment_url": payURL,
			"qr_payload": qrData, "current_period_end": endStr,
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
		whID := r.Header.Get("webhook-id")
		whTS := r.Header.Get("webhook-timestamp")
		whSig := r.Header.Get("webhook-signature")
		if err := VerifyStandardWebhookSignature(cfg.SwipeWebhookSecret, whID, whTS, whSig, body, time.Now().UTC()); err != nil {
			status := http.StatusUnauthorized
			if errors.Is(err, ErrWebhookNotConfigured) {
				status = http.StatusServiceUnavailable
			}
			problem.Write(w, problem.Details{Status: status, Code: "invalid_signature", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		var ev SwipeWebhookEvent
		if err := json.Unmarshal(body, &ev); err != nil || ev.Data.TransactionID == "" {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_webhook", Detail: "invalid Swipe webhook payload", Instance: r.URL.Path})
			return
		}
		evType := strings.TrimSpace(ev.EventType)
		if evType == "" {
			evType = "transaction.state_changed"
		}
		if err := processStandardSwipeWebhook(r.Context(), pool, swipe, whID, evType, ev); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "webhook_error", Detail: "failed to process webhook", Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{"received": true})
	})

	// Account-free one-time Swipe Donations (real Swipe Merchants API)
	mux.HandleFunc("POST /v2/donations", func(w http.ResponseWriter, r *http.Request) {
		if pool == nil {
			problem.ServiceUnavailable(w, r, "billing_not_configured", "donation store not initialized")
			return
		}
		if !swipe.Config().Enabled() {
			problem.ServiceUnavailable(w, r, "billing_not_configured", "Swipe Merchants API credentials are not configured")
			return
		}
		var req struct {
			Currency      string  `json:"currency"`
			AmountMinor   int64   `json:"amount_minor"`
			Amount        float64 `json:"amount"`
			PaymentType   string  `json:"payment_type"`
			RecipientVPA  *string `json:"recipient_vpa"`
			SupporterName *string `json:"supporter_name"`
			Message       *string `json:"message"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 32*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid donation JSON", Instance: r.URL.Path})
			return
		}
		currency := strings.ToUpper(strings.TrimSpace(req.Currency))
		if currency == "" {
			currency = "MVR"
		}
		payType := strings.ToUpper(strings.TrimSpace(req.PaymentType))
		if payType == "" {
			payType = "LINK"
		}
		amountMinor := req.AmountMinor
		if amountMinor <= 0 && req.Amount > 0 {
			amountMinor = int64(math.Round(req.Amount * 100))
		}
		if (currency != "USD" && currency != "MVR") || amountMinor < 100 ||
			(payType != "LINK" && payType != "QR" && payType != "CONTACT") {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: "invalid donation currency, amount, or payment_type", Instance: r.URL.Path})
			return
		}
		if (currency == "MVR" && amountMinor < 1000) || (currency == "USD" && amountMinor < 100) {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: "minimum donation is MVR 10 or USD $1", Instance: r.URL.Path})
			return
		}
		vpa := ""
		if req.RecipientVPA != nil {
			vpa = strings.TrimSpace(*req.RecipientVPA)
		}
		if payType == "CONTACT" && (vpa == "" || !strings.Contains(vpa, "@")) {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: "recipient_vpa is required for CONTACT donations", Instance: r.URL.Path})
			return
		}
		amountMajor := math.Round(float64(amountMinor)) / 100.0
		desc := "TermBase Open-Source Donation"
		if req.SupporterName != nil && strings.TrimSpace(*req.SupporterName) != "" {
			desc = fmt.Sprintf("TermBase Donation — %s", strings.TrimSpace(*req.SupporterName))
		}
		if len(desc) > 140 {
			desc = desc[:140]
		}
		swipeRes, err := swipe.CreatePayment(r.Context(), SwipeCreatePaymentRequest{
			Amount:       amountMajor,
			Currency:     currency,
			Type:         payType,
			Description:  desc,
			RecipientVPA: vpa,
		})
		if err != nil {
			problem.ServiceUnavailable(w, r, "swipe_gateway_error", err.Error())
			return
		}
		status := mapDonationStatus(swipeRes.Status)
		var completedAt *time.Time
		if status == "paid" {
			t := time.Now().UTC()
			completedAt = &t
		}
		var id string
		var createdAt time.Time
		err = pool.QueryRow(r.Context(), `
			INSERT INTO donations (
				currency, amount_minor, payment_type, swipe_tx_id, swipe_payment_id, swipe_reference,
				swipe_short_code, payment_url, qr_payload, recipient_vpa, status, supporter_name, message, completed_at
			)
			VALUES ($1, $2, $3, NULLIF($4, ''), NULLIF($4, ''), NULLIF($5, ''), NULLIF($6, ''), NULLIF($7, ''), NULLIF($8, ''), NULLIF($9, ''), $10, $11, $12, $13)
			RETURNING id::text, created_at
		`, currency, amountMinor, payType, swipeRes.ID, swipeRes.Reference, swipeRes.ShortCode,
			swipeRes.PaymentURL, swipeRes.QRData, vpa, status, req.SupporterName, req.Message, completedAt).Scan(&id, &createdAt)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "donation_error", Detail: "failed to create donation", Instance: r.URL.Path})
			return
		}
		writeJSON(w, http.StatusCreated, map[string]any{
			"id": id, "currency": currency, "amount_minor": amountMinor, "amount": amountMajor,
			"payment_type": payType, "swipe_payment_id": swipeRes.ID, "swipe_tx_id": swipeRes.ID,
			"reference": swipeRes.Reference, "short_code": swipeRes.ShortCode,
			"payment_url": swipeRes.PaymentURL, "qr_payload": swipeRes.QRData,
			"status": status, "supporter_name": req.SupporterName, "message": req.Message,
			"created_at": createdAt.UTC().Format(time.RFC3339),
		})
	})

	mux.HandleFunc("GET /v2/donations/{donation_id}", func(w http.ResponseWriter, r *http.Request) {
		if pool == nil {
			problem.ServiceUnavailable(w, r, "billing_not_configured", "donation store not initialized")
			return
		}
		var id, currency, paymentType, status string
		var amountMinor int64
		var swipePayID, payURL, qr, ref, name, msg *string
		var createdAt time.Time
		err := pool.QueryRow(r.Context(), `
			SELECT id::text, currency, amount_minor, payment_type, swipe_payment_id, payment_url, qr_payload, swipe_reference, status, supporter_name, message, created_at
			FROM donations WHERE id = $1::uuid
		`, r.PathValue("donation_id")).Scan(&id, &currency, &amountMinor, &paymentType, &swipePayID, &payURL, &qr, &ref, &status, &name, &msg, &createdAt)
		if errors.Is(err, pgx.ErrNoRows) {
			problem.NotFound(w, r, "donation not found")
			return
		}
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_id", Detail: "invalid donation id", Instance: r.URL.Path})
			return
		}
		if status == "pending" && swipe.Config().Enabled() && swipePayID != nil && *swipePayID != "" {
			if live, err := swipe.GetPaymentStatus(r.Context(), *swipePayID); err == nil {
				mapped := mapDonationStatus(live.Status)
				if mapped == "paid" && amountMatches(currency, float64(amountMinor)/100.0, live.Currency, live.Amount) {
					_, _ = pool.Exec(r.Context(), `UPDATE donations SET status = 'paid', completed_at = now(), swipe_reference = COALESCE(NULLIF($2, ''), swipe_reference), updated_at = now() WHERE id = $1::uuid AND status = 'pending'`, id, live.Reference)
					status = "paid"
				} else if mapped == "expired" || mapped == "failed" {
					_, _ = pool.Exec(r.Context(), `UPDATE donations SET status = $2, updated_at = now() WHERE id = $1::uuid AND status = 'pending'`, id, mapped)
					status = mapped
				}
			}
		}
		writeJSON(w, http.StatusOK, map[string]any{
			"id": id, "currency": currency, "amount_minor": amountMinor, "amount": float64(amountMinor) / 100.0,
			"payment_type": paymentType, "swipe_payment_id": swipePayID, "swipe_tx_id": swipePayID,
			"reference": ref, "payment_url": payURL, "qr_payload": qr, "status": status,
			"supporter_name": name, "message": msg, "created_at": createdAt.UTC().Format(time.RFC3339),
		})
	})
}

func processStandardSwipeWebhook(ctx context.Context, pool *pgxpool.Pool, swipe *SwipeClient, whID, evType string, ev SwipeWebhookEvent) error {
	tx, err := pool.Begin(ctx)
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	tag, err := tx.Exec(ctx, `
		INSERT INTO swipe_webhook_events (event_id, event_type, transaction_id)
		VALUES ($1, $2, $3)
		ON CONFLICT (event_id) DO NOTHING
	`, whID, evType, ev.Data.TransactionID)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return tx.Commit(ctx)
	}
	if ev.Data.EntryType != "" && !strings.EqualFold(ev.Data.EntryType, "CREDIT") {
		return tx.Commit(ctx)
	}

	subStatus := mapSubStatus(ev.Data.Status)
	donStatus := mapDonationStatus(ev.Data.Status)

	// Try matching subscription checkout directly.
	var subID, subAccID, subPlan, cycle, subCur, subPayType string
	var subSeats int
	var subAmt float64
	err = tx.QueryRow(ctx, `
		SELECT id::text, account_id::text, plan_code, billing_cycle, currency, seats, payment_type, COALESCE(amount_numeric, 0)::float8
		FROM subscriptions
		WHERE (swipe_reference IS NOT NULL AND swipe_reference = $1)
		   OR (swipe_short_code IS NOT NULL AND swipe_short_code = $1)
		   OR (swipe_payment_id IS NOT NULL AND swipe_payment_id = $2)
		FOR UPDATE
	`, ev.Data.TransactionCode, ev.Data.TransactionID).Scan(&subID, &subAccID, &subPlan, &cycle, &subCur, &subSeats, &subPayType, &subAmt)
	if err == nil {
		paidNow := false
		var end time.Time
		if subStatus == "active" && amountMatches(subCur, subAmt, ev.Data.Currency, ev.Data.Amount) {
			end = subscriptionPeriodEnd(time.Now().UTC(), cycle)
			tagUpd, err := tx.Exec(ctx, `
				UPDATE subscriptions
				SET status = 'active', current_period_start = now(), current_period_end = $2,
				    completed_at = now(), sender_vpa = COALESCE(NULLIF($3, ''), sender_vpa),
				    net_amount = $4, fee_amount = $5, gross_amount = $6, updated_at = now()
				WHERE id = $1::uuid AND status <> 'active'
			`, subID, end, ev.Data.SenderVPA, ev.Data.NetAmount, ev.Data.FeeAmount, ev.Data.GrossAmount)
			if err != nil {
				return err
			}
			paidNow = tagUpd.RowsAffected() > 0
		} else if subStatus == "expired" || subStatus == "canceled" {
			_, _ = tx.Exec(ctx, `UPDATE subscriptions SET status = $2, updated_at = now() WHERE id = $1::uuid AND status = 'pending'`, subID, subStatus)
		}
		if err := tx.Commit(ctx); err != nil {
			return err
		}
		if paidNow {
			_ = NewAdjustmentStore(pool).CreatePaymentInvoice(ctx, subAccID, subID, subPlan, cycle, subSeats, subCur, subAmt, subPayType, time.Now().UTC(), end)
		}
		return nil
	}

	// Try matching donation directly.
	var donID, donCur string
	var donMinor int64
	err = tx.QueryRow(ctx, `
		SELECT id::text, currency, amount_minor
		FROM donations
		WHERE (swipe_reference IS NOT NULL AND swipe_reference = $1)
		   OR (swipe_short_code IS NOT NULL AND swipe_short_code = $1)
		   OR (swipe_payment_id IS NOT NULL AND swipe_payment_id = $2)
		FOR UPDATE
	`, ev.Data.TransactionCode, ev.Data.TransactionID).Scan(&donID, &donCur, &donMinor)
	if err == nil {
		if donStatus == "paid" && amountMatches(donCur, float64(donMinor)/100.0, ev.Data.Currency, ev.Data.Amount) {
			_, err = tx.Exec(ctx, `
				UPDATE donations
				SET status = 'paid', completed_at = now(), sender_vpa = COALESCE(NULLIF($2, ''), sender_vpa),
				    net_amount = $3, fee_amount = $4, gross_amount = $5, updated_at = now()
				WHERE id = $1::uuid AND status <> 'paid'
			`, donID, ev.Data.SenderVPA, ev.Data.NetAmount, ev.Data.FeeAmount, ev.Data.GrossAmount)
			if err != nil {
				return err
			}
		} else if donStatus == "expired" || donStatus == "failed" {
			_, _ = tx.Exec(ctx, `UPDATE donations SET status = $2, updated_at = now() WHERE id = $1::uuid AND status = 'pending'`, donID, donStatus)
		}
		return tx.Commit(ctx)
	}

	if err := tx.Commit(ctx); err != nil {
		return err
	}

	// Fallback reconciliation: Swipe may omit `reference` on creation until payment completes.
	if donStatus == "paid" && swipe.Config().Enabled() {
		reconcilePendingFromWebhook(ctx, pool, swipe, ev)
	}
	return nil
}

func reconcilePendingFromWebhook(ctx context.Context, pool *pgxpool.Pool, swipe *SwipeClient, ev SwipeWebhookEvent) {
	rows, err := pool.Query(ctx, `
		SELECT id::text, account_id::text, plan_code, billing_cycle, currency, seats, payment_type, COALESCE(amount_numeric, 0)::float8, swipe_payment_id
		FROM subscriptions
		WHERE status = 'pending' AND swipe_payment_id IS NOT NULL
		  AND UPPER(currency) = UPPER($1) AND ABS(COALESCE(amount_numeric, 0)::float8 - $2) <= 0.015
		  AND created_at > now() - INTERVAL '48 hours'
		ORDER BY created_at DESC LIMIT 10
	`, ev.Data.Currency, ev.Data.Amount)
	if err == nil {
		type item struct {
			id, accID, plan, cycle, cur, payType, payID string
			seats                                       int
			amt                                         float64
		}
		var items []item
		for rows.Next() {
			var it item
			if rows.Scan(&it.id, &it.accID, &it.plan, &it.cycle, &it.cur, &it.seats, &it.payType, &it.amt, &it.payID) == nil {
				items = append(items, it)
			}
		}
		rows.Close()
		for _, it := range items {
			live, err := swipe.GetPaymentStatus(ctx, it.payID)
			if err != nil || mapSubStatus(live.Status) != "active" {
				continue
			}
			nowUTC := time.Now().UTC()
			end := subscriptionPeriodEnd(nowUTC, it.cycle)
			tagUpd, _ := pool.Exec(ctx, `
				UPDATE subscriptions
				SET status = 'active', current_period_start = now(), current_period_end = $2,
				    completed_at = now(), swipe_reference = COALESCE(NULLIF($3, ''), swipe_reference), updated_at = now()
				WHERE id = $1::uuid AND status = 'pending'
			`, it.id, end, ev.Data.TransactionCode)
			if tagUpd.RowsAffected() > 0 {
				_ = NewAdjustmentStore(pool).CreatePaymentInvoice(ctx, it.accID, it.id, it.plan, it.cycle, it.seats, it.cur, it.amt, it.payType, nowUTC, end)
			}
			return
		}
	}

	dRows, err := pool.Query(ctx, `
		SELECT id::text, swipe_payment_id
		FROM donations
		WHERE status = 'pending' AND swipe_payment_id IS NOT NULL
		  AND UPPER(currency) = UPPER($1) AND ABS((amount_minor::float8 / 100.0) - $2) <= 0.015
		  AND created_at > now() - INTERVAL '48 hours'
		ORDER BY created_at DESC LIMIT 10
	`, ev.Data.Currency, ev.Data.Amount)
	if err == nil {
		type item struct{ id, payID string }
		var items []item
		for dRows.Next() {
			var it item
			if dRows.Scan(&it.id, &it.payID) == nil {
				items = append(items, it)
			}
		}
		dRows.Close()
		for _, it := range items {
			live, err := swipe.GetPaymentStatus(ctx, it.payID)
			if err != nil || mapDonationStatus(live.Status) != "paid" {
				continue
			}
			_, _ = pool.Exec(ctx, `
				UPDATE donations
				SET status = 'paid', completed_at = now(), swipe_reference = COALESCE(NULLIF($2, ''), swipe_reference), updated_at = now()
				WHERE id = $1::uuid AND status = 'pending'
			`, it.id, ev.Data.TransactionCode)
			return
		}
	}
}

func listRecentPayments(ctx context.Context, pool *pgxpool.Pool, accountID string) []map[string]any {
	rows, err := pool.Query(ctx, `
		SELECT id::text, plan_code, billing_cycle, currency, seats, status,
		       COALESCE(amount_numeric, 0)::float8, swipe_payment_id, swipe_payment_url,
		       swipe_qr_data, created_at, completed_at
		FROM subscriptions
		WHERE account_id = $1::uuid
		ORDER BY created_at DESC LIMIT 20
	`, accountID)
	if err != nil {
		return []map[string]any{}
	}
	defer rows.Close()
	out := make([]map[string]any, 0)
	for rows.Next() {
		var id, plan, cycle, cur, status string
		var seats int
		var amt float64
		var payID, payURL, qr *string
		var createdAt time.Time
		var completedAt *time.Time
		if rows.Scan(&id, &plan, &cycle, &cur, &seats, &status, &amt, &payID, &payURL, &qr, &createdAt, &completedAt) == nil {
			var compStr *string
			if completedAt != nil {
				s := completedAt.UTC().Format(time.RFC3339)
				compStr = &s
			}
			out = append(out, map[string]any{
				"id": id, "plan_code": plan, "billing_cycle": cycle, "currency": cur,
				"seats": seats, "status": status, "amount": amt, "swipe_payment_id": payID,
				"payment_url": payURL, "qr_payload": qr,
				"created_at": createdAt.UTC().Format(time.RFC3339), "completed_at": compStr,
			})
		}
	}
	return out
}

func mapSubStatus(raw string) string {
	switch strings.ToUpper(strings.TrimSpace(raw)) {
	case "COMPLETED", "PAID", "SETTLED", "SUCCESS", "ACTIVE":
		return "active"
	case "EXPIRED":
		return "expired"
	case "CANCELLED", "CANCELED", "FAILED":
		return "canceled"
	default:
		return "pending"
	}
}

func mapDonationStatus(raw string) string {
	switch strings.ToUpper(strings.TrimSpace(raw)) {
	case "COMPLETED", "PAID", "SETTLED", "SUCCESS":
		return "paid"
	case "EXPIRED":
		return "expired"
	case "CANCELLED", "CANCELED", "FAILED":
		return "failed"
	default:
		return "pending"
	}
}

func subscriptionPeriodEnd(now time.Time, cycle string) time.Time {
	if cycle == "annual" {
		return now.Add(366 * 24 * time.Hour)
	}
	return now.Add(31 * 24 * time.Hour)
}

func amountMatches(wantCur string, wantAmt float64, gotCur string, gotAmt float64) bool {
	if wantAmt <= 0 {
		return true
	}
	if !strings.EqualFold(wantCur, gotCur) {
		return false
	}
	return math.Abs(wantAmt-gotAmt) <= 0.015
}

func findPlan(code string) (Plan, bool) {
	for _, p := range Catalog() {
		if p.PlanCode == code {
			return p, true
		}
	}
	return Plan{}, false
}

func writeJSON(w http.ResponseWriter, status int, payload any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(payload)
}
