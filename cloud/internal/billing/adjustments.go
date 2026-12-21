package billing

import (
	"context"
	"errors"
	"fmt"
	"math"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"
)

// PlanAdjustment represents a superadmin-configured pricing or plan override for a TermBase account or organization.
type PlanAdjustment struct {
	ID              string     `json:"id"`
	TargetType      string     `json:"target_type"` // "account" | "org"
	TargetAccountID *string    `json:"target_account_id,omitempty"`
	TargetEmail     string     `json:"target_email,omitempty"`
	TargetOrgID     *string    `json:"target_org_id,omitempty"`
	TargetName      string     `json:"target_name,omitempty"`
	PlanCode        string     `json:"plan_code"`
	BillingCycle    string     `json:"billing_cycle"`
	Seats           int        `json:"seats"`
	DiscountType    string     `json:"discount_type"` // "comp" | "percent" | "fixed"
	DiscountPercent float64    `json:"discount_percent"`
	FixedPriceCents *int64     `json:"fixed_price_cents,omitempty"`
	Currency        string     `json:"currency"`
	SubtotalCents   int64      `json:"subtotal_cents"`
	DiscountCents   int64      `json:"discount_cents"`
	FinalTotalCents int64      `json:"final_total_cents"`
	Reason          string     `json:"reason"`
	Active          bool       `json:"active"`
	EffectiveFrom   time.Time  `json:"effective_from"`
	ExpiresAt       *time.Time `json:"expires_at,omitempty"`
	CreatedAt       time.Time  `json:"created_at"`
}

// CreatePlanAdjustmentRequest is accepted by POST /v2/admin/plan-adjustments.
type CreatePlanAdjustmentRequest struct {
	TargetType      string     `json:"target_type"` // "account" | "org"
	TargetEmail     string     `json:"target_email,omitempty"`
	TargetAccountID *string    `json:"target_account_id,omitempty"`
	TargetOrgID     *string    `json:"target_org_id,omitempty"`
	PlanCode        string     `json:"plan_code"`
	BillingCycle    string     `json:"billing_cycle,omitempty"`
	Seats           int        `json:"seats"`
	DiscountType    string     `json:"discount_type"` // "comp" | "percent" | "fixed"
	DiscountPercent float64    `json:"discount_percent"`
	FixedPriceCents *int64     `json:"fixed_price_cents,omitempty"`
	Currency        string     `json:"currency,omitempty"`
	Reason          string     `json:"reason"`
	ExpiresAt       *time.Time `json:"expires_at,omitempty"`
	GenerateBill    *bool      `json:"generate_bill,omitempty"`
}

// InvoiceRecord represents an itemized bill generated for a paid or adjusted (including $0.00 comp) billing cycle.
type InvoiceRecord struct {
	ID              string     `json:"id"`
	InvoiceNumber   string     `json:"invoice_number"`
	TargetType      string     `json:"target_type"`
	AccountID       *string    `json:"account_id,omitempty"`
	OrgID           *string    `json:"org_id,omitempty"`
	BilledToEmail   string     `json:"billed_to_email"`
	BilledToName    string     `json:"billed_to_name"`
	PlanCode        string     `json:"plan_code"`
	PlanName        string     `json:"plan_name"`
	BillingCycle    string     `json:"billing_cycle"`
	Seats           int        `json:"seats"`
	Currency        string     `json:"currency"`
	SubtotalCents   int64      `json:"subtotal_cents"`
	DiscountCents   int64      `json:"discount_cents"`
	TotalCents      int64      `json:"total_cents"`
	DiscountType    string     `json:"discount_type"`
	DiscountPercent float64    `json:"discount_percent"`
	DiscountLabel   string     `json:"discount_label"`
	AdjustmentID    *string    `json:"adjustment_id,omitempty"`
	SubscriptionID  *string    `json:"subscription_id,omitempty"`
	PaymentMethod   string     `json:"payment_method"`
	Status          string     `json:"status"`
	PeriodStart     time.Time  `json:"period_start"`
	PeriodEnd       time.Time  `json:"period_end"`
	IssuedAt        time.Time  `json:"issued_at"`
	PaidAt          *time.Time `json:"paid_at,omitempty"`
	Notes           string     `json:"notes,omitempty"`
}

// AdjustmentStore manages custom plan adjustments and itemized billing invoices locally in PostgreSQL 18.
type AdjustmentStore struct {
	pool *pgxpool.Pool
}

// NewAdjustmentStore creates a PostgreSQL-backed AdjustmentStore.
func NewAdjustmentStore(pool *pgxpool.Pool) *AdjustmentStore {
	return &AdjustmentStore{pool: pool}
}

func normalizePlanCodeAndCycle(planCode, cycle string) (string, string, string, int, bool) {
	code := strings.ToLower(strings.TrimSpace(planCode))
	cyc := strings.ToLower(strings.TrimSpace(cycle))
	if cyc != "monthly" && cyc != "annual" {
		if strings.HasSuffix(code, "_monthly") {
			cyc = "monthly"
		} else {
			cyc = "annual"
		}
	}
	switch code {
	case "pro":
		code = "pro_" + cyc
	case "team":
		code = "team_" + cyc
	case "free":
		return "free", cyc, "Free Local / Personal", 0, true
	}
	p, ok := findPlan(code)
	if !ok {
		return "", "", "", 0, false
	}
	return p.PlanCode, p.BillingCycle, p.Name, p.Prices["USD"], true
}

func planRankTB(planCode string) int {
	low := strings.ToLower(strings.TrimSpace(planCode))
	switch {
	case strings.HasPrefix(low, "team"):
		return 3
	case strings.HasPrefix(low, "pro"):
		return 2
	default:
		return 1
	}
}

// ComputeAdjustmentAmounts calculates (subtotalCents, discountCents, finalTotalCents, effectivePercent).
func ComputeAdjustmentAmounts(
	planCode string,
	seats int,
	currency string,
	discountType string,
	discountPercent float64,
	fixedPriceCents *int64,
) (int64, int64, int64, float64) {
	if seats < 1 {
		seats = 1
	}
	if planCode == "free" {
		return 0, 0, 0, 0
	}
	cur := strings.ToUpper(strings.TrimSpace(currency))
	if cur != "MVR" {
		cur = "USD"
	}
	p, ok := findPlan(planCode)
	if !ok {
		return 0, 0, 0, 0
	}
	effSeats := seats
	if !p.PerSeat {
		effSeats = 1
	}
	subtotal := int64(p.Prices[cur] * effSeats)
	switch discountType {
	case "comp":
		return subtotal, subtotal, 0, 100
	case "fixed":
		final := int64(0)
		if fixedPriceCents != nil && *fixedPriceCents >= 0 {
			final = *fixedPriceCents
		}
		if final > subtotal {
			return final, 0, final, 0
		}
		disc := subtotal - final
		pct := 0.0
		if subtotal > 0 {
			pct = math.Round((float64(disc)/float64(subtotal))*10000) / 100
		}
		return subtotal, disc, final, pct
	case "percent":
		pct := math.Max(0, math.Min(100, discountPercent))
		disc := int64(math.Round(float64(subtotal) * (pct / 100.0)))
		if disc > subtotal {
			disc = subtotal
		}
		return subtotal, disc, subtotal - disc, pct
	default:
		return subtotal, 0, subtotal, 0
	}
}

func formatDiscountLabel(discountType string, pct float64, reason string) string {
	r := strings.TrimSpace(reason)
	switch discountType {
	case "comp":
		if r != "" {
			return fmt.Sprintf("%s (100%% Comp)", r)
		}
		return "100% Complimentary Plan Adjustment"
	case "percent":
		if r != "" {
			return fmt.Sprintf("%s (%.0f%% off)", r, pct)
		}
		return fmt.Sprintf("Adjusted Plan Discount (%.0f%% off)", pct)
	case "fixed":
		if r != "" {
			return fmt.Sprintf("%s (Custom Negotiated Rate)", r)
		}
		return "Custom Negotiated Rate"
	default:
		return r
	}
}

func enrichAdjustment(adj *PlanAdjustment) {
	sub, disc, total, effPct := ComputeAdjustmentAmounts(
		adj.PlanCode, adj.Seats, adj.Currency, adj.DiscountType, adj.DiscountPercent, adj.FixedPriceCents,
	)
	adj.SubtotalCents = sub
	adj.DiscountCents = disc
	adj.FinalTotalCents = total
	if adj.DiscountType == "comp" {
		adj.DiscountPercent = 100
	} else if adj.DiscountType == "fixed" {
		adj.DiscountPercent = effPct
	}
}

// SeedCreatorAdjustments idempotently seeds 100% comp Team plans + itemized $0.00 bills for the
// founding Pixel Haven creators on PixelHaven-hosted TermBase Cloud (PROFILE=saas ONLY).
func (s *AdjustmentStore) SeedCreatorAdjustments(ctx context.Context) error {
	if s == nil || s.pool == nil {
		return nil
	}
	creators := []struct {
		email  string
		reason string
	}{
		{email: "hello@pixelhaven.mv", reason: "Founding Creator — Pixel Haven"},
		{email: "masigning@gmail.com", reason: "Founding Creator — Pixel Haven"},
	}

	for _, c := range creators {
		var existingID string
		err := s.pool.QueryRow(ctx, `
			SELECT id::text
			FROM billing_plan_adjustments
			WHERE target_type = 'account' AND LOWER(target_email) = LOWER($1) AND active = TRUE
			LIMIT 1
		`, c.email).Scan(&existingID)
		if errors.Is(err, pgx.ErrNoRows) {
			var accID *string
			var foundID string
			if aErr := s.pool.QueryRow(ctx, `SELECT id::text FROM accounts WHERE LOWER(email) = LOWER($1)`, c.email).Scan(&foundID); aErr == nil {
				accID = &foundID
			}
			genBill := true
			_, _, createErr := s.CreateAdjustment(ctx, nil, CreatePlanAdjustmentRequest{
				TargetType:      "account",
				TargetEmail:     c.email,
				TargetAccountID: accID,
				PlanCode:        "team_annual",
				BillingCycle:    "annual",
				Seats:           10,
				DiscountType:    "comp",
				DiscountPercent: 100,
				Currency:        "USD",
				Reason:          c.reason,
				GenerateBill:    &genBill,
			})
			if createErr != nil {
				return fmt.Errorf("seed creator adjustment %s: %w", c.email, createErr)
			}
		} else if err == nil {
			var hasBill bool
			if bErr := s.pool.QueryRow(ctx, `SELECT EXISTS(SELECT 1 FROM billing_invoices WHERE adjustment_id = $1::uuid)`, existingID).Scan(&hasBill); bErr == nil && !hasBill {
				_, _ = s.GenerateBillForAdjustment(ctx, existingID)
			}
		}
	}
	return nil
}

// ResolveEffectiveAdjustment finds the highest-tier active adjustment for accountID (direct account, email, or org).
func (s *AdjustmentStore) ResolveEffectiveAdjustment(ctx context.Context, accountID string) (*PlanAdjustment, error) {
	if s == nil || s.pool == nil || strings.TrimSpace(accountID) == "" {
		return nil, nil
	}
	var email string
	if err := s.pool.QueryRow(ctx, `SELECT email FROM accounts WHERE id = $1::uuid`, accountID).Scan(&email); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return nil, nil
		}
		return nil, err
	}

	// Opportunistically link pre-assigned email adjustments & bills once the user signs in.
	_, _ = s.pool.Exec(ctx, `
		UPDATE billing_plan_adjustments
		SET target_account_id = $1::uuid, updated_at = now()
		WHERE target_type = 'account' AND target_account_id IS NULL AND LOWER(target_email) = LOWER($2)
	`, accountID, email)
	_, _ = s.pool.Exec(ctx, `
		UPDATE billing_invoices
		SET account_id = $1::uuid
		WHERE target_type = 'account' AND account_id IS NULL AND LOWER(billed_to_email) = LOWER($2)
	`, accountID, email)

	rows, err := s.pool.Query(ctx, `
		SELECT a.id::text, a.target_type, a.target_account_id::text, COALESCE(a.target_email, ''), a.target_org_id::text,
		       COALESCE(o.name, acc.display_name, a.target_email, ''),
		       a.plan_code, a.billing_cycle, a.seats, a.discount_type, a.discount_percent::float8,
		       a.fixed_price_cents, a.currency, a.reason, a.active, a.effective_from, a.expires_at, a.created_at
		FROM billing_plan_adjustments a
		LEFT JOIN organizations o ON o.id = a.target_org_id
		LEFT JOIN accounts acc ON acc.id = a.target_account_id
		WHERE a.active = TRUE
		  AND (a.expires_at IS NULL OR a.expires_at > now())
		  AND (
		      (a.target_type = 'account' AND (a.target_account_id = $1::uuid OR LOWER(a.target_email) = LOWER($2)))
		      OR
		      (a.target_type = 'org' AND a.target_org_id IN (SELECT organization_id FROM org_members WHERE account_id = $1::uuid))
		  )
		ORDER BY a.created_at DESC
	`, accountID, email)
	if err != nil {
		if strings.Contains(err.Error(), "billing_plan_adjustments") && strings.Contains(err.Error(), "does not exist") {
			return nil, nil
		}
		return nil, err
	}
	defer rows.Close()

	var best *PlanAdjustment
	for rows.Next() {
		var adj PlanAdjustment
		if err := rows.Scan(
			&adj.ID, &adj.TargetType, &adj.TargetAccountID, &adj.TargetEmail, &adj.TargetOrgID,
			&adj.TargetName, &adj.PlanCode, &adj.BillingCycle, &adj.Seats, &adj.DiscountType,
			&adj.DiscountPercent, &adj.FixedPriceCents, &adj.Currency, &adj.Reason,
			&adj.Active, &adj.EffectiveFrom, &adj.ExpiresAt, &adj.CreatedAt,
		); err != nil {
			return nil, err
		}
		enrichAdjustment(&adj)
		if best == nil || planRankTB(adj.PlanCode) > planRankTB(best.PlanCode) ||
			(planRankTB(adj.PlanCode) == planRankTB(best.PlanCode) && adj.FinalTotalCents < best.FinalTotalCents) {
			cp := adj
			best = &cp
		}
	}
	return best, rows.Err()
}

// CreateAdjustment creates a new account or org plan adjustment and optionally generates an itemized bill immediately.
func (s *AdjustmentStore) CreateAdjustment(
	ctx context.Context,
	actorID *string,
	req CreatePlanAdjustmentRequest,
) (PlanAdjustment, *InvoiceRecord, error) {
	if s.pool == nil {
		return PlanAdjustment{}, nil, errors.New("database not initialized")
	}
	targetType := strings.ToLower(strings.TrimSpace(req.TargetType))
	if targetType != "account" && targetType != "org" {
		return PlanAdjustment{}, nil, errors.New("target_type must be 'account' or 'org'")
	}
	planCode, cycle, _, _, ok := normalizePlanCodeAndCycle(req.PlanCode, req.BillingCycle)
	if !ok {
		return PlanAdjustment{}, nil, errors.New("invalid plan_code (expected free, pro_monthly, pro_annual, team_monthly, or team_annual)")
	}
	seats := max(req.Seats, 1)
	if strings.HasPrefix(planCode, "pro") {
		seats = 1
	}
	discType := strings.ToLower(strings.TrimSpace(req.DiscountType))
	if discType == "" {
		discType = "comp"
	}
	if discType != "comp" && discType != "percent" && discType != "fixed" {
		return PlanAdjustment{}, nil, errors.New("discount_type must be comp, percent, or fixed")
	}
	discPct := req.DiscountPercent
	if discType == "comp" {
		discPct = 100
	} else if discType == "percent" && (discPct < 0 || discPct > 100) {
		return PlanAdjustment{}, nil, errors.New("discount_percent must be between 0 and 100")
	}
	if discType == "fixed" && (req.FixedPriceCents == nil || *req.FixedPriceCents < 0) {
		return PlanAdjustment{}, nil, errors.New("fixed_price_cents >= 0 is required for fixed discount_type")
	}
	currency := strings.ToUpper(strings.TrimSpace(req.Currency))
	if currency == "" {
		currency = "USD"
	}
	if currency != "USD" && currency != "MVR" {
		return PlanAdjustment{}, nil, errors.New("currency must be USD or MVR")
	}

	var (
		targetAccID *string = req.TargetAccountID
		targetEmail string  = strings.ToLower(strings.TrimSpace(req.TargetEmail))
		targetOrgID *string = req.TargetOrgID
		targetName  string
	)
	if targetType == "account" {
		targetOrgID = nil
		if targetAccID != nil && strings.TrimSpace(*targetAccID) != "" {
			var em, dn string
			if err := s.pool.QueryRow(ctx, `SELECT email, display_name FROM accounts WHERE id = $1::uuid`, *targetAccID).Scan(&em, &dn); err != nil {
				return PlanAdjustment{}, nil, errors.New("target account not found")
			}
			targetEmail = strings.ToLower(em)
			targetName = dn
		} else {
			if targetEmail == "" || !strings.Contains(targetEmail, "@") {
				return PlanAdjustment{}, nil, errors.New("valid target_email is required for account adjustments")
			}
			var foundID, dn string
			if err := s.pool.QueryRow(ctx, `SELECT id::text, display_name FROM accounts WHERE LOWER(email) = LOWER($1)`, targetEmail).Scan(&foundID, &dn); err == nil {
				targetAccID = &foundID
				targetName = dn
			} else {
				targetName = targetEmail
			}
		}
		_, _ = s.pool.Exec(ctx, `
			UPDATE billing_plan_adjustments
			SET active = FALSE, updated_at = now()
			WHERE target_type = 'account' AND active = TRUE
			  AND ((target_account_id IS NOT NULL AND target_account_id = $1::uuid) OR LOWER(target_email) = LOWER($2))
		`, targetAccID, targetEmail)
	} else {
		targetAccID = nil
		targetEmail = ""
		if targetOrgID == nil || strings.TrimSpace(*targetOrgID) == "" {
			return PlanAdjustment{}, nil, errors.New("target_org_id is required for org adjustments")
		}
		if err := s.pool.QueryRow(ctx, `SELECT name FROM organizations WHERE id = $1::uuid`, *targetOrgID).Scan(&targetName); err != nil {
			return PlanAdjustment{}, nil, errors.New("target organization not found")
		}
		_, _ = s.pool.Exec(ctx, `
			UPDATE billing_plan_adjustments
			SET active = FALSE, updated_at = now()
			WHERE target_type = 'org' AND active = TRUE AND target_org_id = $1::uuid
		`, *targetOrgID)
	}

	reason := strings.TrimSpace(req.Reason)
	if len(reason) > 240 {
		reason = reason[:240]
	}

	var adj PlanAdjustment
	err := s.pool.QueryRow(ctx, `
		INSERT INTO billing_plan_adjustments (
			target_type, target_account_id, target_email, target_org_id,
			plan_code, billing_cycle, seats, discount_type, discount_percent, fixed_price_cents,
			currency, reason, active, expires_at, created_by
		) VALUES (
			$1, $2::uuid, NULLIF($3, ''), $4::uuid,
			$5, $6, $7, $8, $9, $10,
			$11, $12, TRUE, $13, $14::uuid
		)
		RETURNING id::text, target_type, target_account_id::text, COALESCE(target_email, ''), target_org_id::text,
		          plan_code, billing_cycle, seats, discount_type, discount_percent::float8,
		          fixed_price_cents, currency, reason, active, effective_from, expires_at, created_at
	`, targetType, targetAccID, targetEmail, targetOrgID,
		planCode, cycle, seats, discType, discPct, req.FixedPriceCents,
		currency, reason, req.ExpiresAt, actorID,
	).Scan(
		&adj.ID, &adj.TargetType, &adj.TargetAccountID, &adj.TargetEmail, &adj.TargetOrgID,
		&adj.PlanCode, &adj.BillingCycle, &adj.Seats, &adj.DiscountType, &adj.DiscountPercent,
		&adj.FixedPriceCents, &adj.Currency, &adj.Reason, &adj.Active, &adj.EffectiveFrom,
		&adj.ExpiresAt, &adj.CreatedAt,
	)
	if err != nil {
		return PlanAdjustment{}, nil, fmt.Errorf("create plan adjustment: %w", err)
	}
	adj.TargetName = targetName
	enrichAdjustment(&adj)

	shouldBill := true
	if req.GenerateBill != nil {
		shouldBill = *req.GenerateBill
	}
	var inv *InvoiceRecord
	if shouldBill {
		generated, billErr := s.GenerateBillForAdjustment(ctx, adj.ID)
		if billErr == nil {
			inv = &generated
		}
	}
	return adj, inv, nil
}

// ListAdjustments returns all plan adjustments (active first).
func (s *AdjustmentStore) ListAdjustments(ctx context.Context) ([]PlanAdjustment, error) {
	rows, err := s.pool.Query(ctx, `
		SELECT a.id::text, a.target_type, a.target_account_id::text, COALESCE(a.target_email, ''), a.target_org_id::text,
		       COALESCE(o.name, acc.display_name, a.target_email, ''),
		       a.plan_code, a.billing_cycle, a.seats, a.discount_type, a.discount_percent::float8,
		       a.fixed_price_cents, a.currency, a.reason, a.active, a.effective_from, a.expires_at, a.created_at
		FROM billing_plan_adjustments a
		LEFT JOIN organizations o ON o.id = a.target_org_id
		LEFT JOIN accounts acc ON acc.id = a.target_account_id
		ORDER BY a.active DESC, a.created_at DESC
		LIMIT 200
	`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := make([]PlanAdjustment, 0)
	for rows.Next() {
		var adj PlanAdjustment
		if err := rows.Scan(
			&adj.ID, &adj.TargetType, &adj.TargetAccountID, &adj.TargetEmail, &adj.TargetOrgID,
			&adj.TargetName, &adj.PlanCode, &adj.BillingCycle, &adj.Seats, &adj.DiscountType,
			&adj.DiscountPercent, &adj.FixedPriceCents, &adj.Currency, &adj.Reason,
			&adj.Active, &adj.EffectiveFrom, &adj.ExpiresAt, &adj.CreatedAt,
		); err != nil {
			return nil, err
		}
		enrichAdjustment(&adj)
		out = append(out, adj)
	}
	return out, rows.Err()
}

// RevokeAdjustment deactivates a plan adjustment.
func (s *AdjustmentStore) RevokeAdjustment(ctx context.Context, adjustmentID string) error {
	tag, err := s.pool.Exec(ctx, `UPDATE billing_plan_adjustments SET active = FALSE, updated_at = now() WHERE id = $1::uuid`, adjustmentID)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return pgx.ErrNoRows
	}
	return nil
}

// GenerateBillForAdjustment creates a new itemized billing_invoices row with full discount breakdown.
func (s *AdjustmentStore) GenerateBillForAdjustment(ctx context.Context, adjustmentID string) (InvoiceRecord, error) {
	var adj PlanAdjustment
	err := s.pool.QueryRow(ctx, `
		SELECT a.id::text, a.target_type, a.target_account_id::text, COALESCE(a.target_email, ''), a.target_org_id::text,
		       COALESCE(o.name, acc.display_name, a.target_email, ''),
		       a.plan_code, a.billing_cycle, a.seats, a.discount_type, a.discount_percent::float8,
		       a.fixed_price_cents, a.currency, a.reason, a.active, a.effective_from, a.expires_at, a.created_at
		FROM billing_plan_adjustments a
		LEFT JOIN organizations o ON o.id = a.target_org_id
		LEFT JOIN accounts acc ON acc.id = a.target_account_id
		WHERE a.id = $1::uuid
	`, adjustmentID).Scan(
		&adj.ID, &adj.TargetType, &adj.TargetAccountID, &adj.TargetEmail, &adj.TargetOrgID,
		&adj.TargetName, &adj.PlanCode, &adj.BillingCycle, &adj.Seats, &adj.DiscountType,
		&adj.DiscountPercent, &adj.FixedPriceCents, &adj.Currency, &adj.Reason,
		&adj.Active, &adj.EffectiveFrom, &adj.ExpiresAt, &adj.CreatedAt,
	)
	if err != nil {
		return InvoiceRecord{}, err
	}
	enrichAdjustment(&adj)

	_, _, planName, _, ok := normalizePlanCodeAndCycle(adj.PlanCode, adj.BillingCycle)
	if !ok {
		planName = adj.PlanCode
	}

	billedEmail := adj.TargetEmail
	billedName := adj.TargetName
	if adj.TargetType == "org" && adj.TargetOrgID != nil {
		var ownerEmail string
		if oErr := s.pool.QueryRow(ctx, `
			SELECT acc.email
			FROM org_members om
			JOIN accounts acc ON acc.id = om.account_id
			WHERE om.organization_id = $1::uuid AND om.role = 'owner'
			ORDER BY om.joined_at ASC
			LIMIT 1
		`, *adj.TargetOrgID).Scan(&ownerEmail); oErr == nil {
			billedEmail = ownerEmail
		}
	}

	now := time.Now().UTC()
	periodEnd := subscriptionPeriodEnd(now, adj.BillingCycle)
	status := "open"
	paymentMethod := "ADJUSTED_INVOICE"
	var paidAt *time.Time
	if adj.FinalTotalCents == 0 {
		status = "paid"
		paymentMethod = "ADJUSTMENT_COMP"
		paidAt = &now
	}

	var seqNum int64
	if err := s.pool.QueryRow(ctx, `SELECT nextval('billing_invoice_number_seq')`).Scan(&seqNum); err != nil {
		return InvoiceRecord{}, err
	}
	invNum := fmt.Sprintf("TB-%04d-%06d", now.Year(), seqNum)
	discLabel := formatDiscountLabel(adj.DiscountType, adj.DiscountPercent, adj.Reason)
	notes := fmt.Sprintf("Plan adjustment bill for %s (%s). %s.", planName, adj.BillingCycle, discLabel)

	var inv InvoiceRecord
	err = s.pool.QueryRow(ctx, `
		INSERT INTO billing_invoices (
			invoice_number, target_type, account_id, org_id, billed_to_email, billed_to_name,
			plan_code, plan_name, billing_cycle, seats, currency,
			subtotal_cents, discount_cents, total_cents, discount_type, discount_percent, discount_label,
			adjustment_id, payment_method, status, period_start, period_end, issued_at, paid_at, notes
		) VALUES (
			$1, $2, $3::uuid, $4::uuid, $5, $6,
			$7, $8, $9, $10, $11,
			$12, $13, $14, $15, $16, $17,
			$18::uuid, $19, $20, $21, $22, $21, $23, $24
		)
		RETURNING id::text, invoice_number, target_type, account_id::text, org_id::text, billed_to_email, billed_to_name,
		          plan_code, plan_name, billing_cycle, seats, currency,
		          subtotal_cents, discount_cents, total_cents, discount_type, discount_percent::float8, discount_label,
		          adjustment_id::text, subscription_id::text, payment_method, status, period_start, period_end, issued_at, paid_at, notes
	`, invNum, adj.TargetType, adj.TargetAccountID, adj.TargetOrgID, billedEmail, billedName,
		adj.PlanCode, planName, adj.BillingCycle, adj.Seats, adj.Currency,
		adj.SubtotalCents, adj.DiscountCents, adj.FinalTotalCents, adj.DiscountType, adj.DiscountPercent, discLabel,
		adj.ID, paymentMethod, status, now, periodEnd, paidAt, notes,
	).Scan(
		&inv.ID, &inv.InvoiceNumber, &inv.TargetType, &inv.AccountID, &inv.OrgID, &inv.BilledToEmail, &inv.BilledToName,
		&inv.PlanCode, &inv.PlanName, &inv.BillingCycle, &inv.Seats, &inv.Currency,
		&inv.SubtotalCents, &inv.DiscountCents, &inv.TotalCents, &inv.DiscountType, &inv.DiscountPercent, &inv.DiscountLabel,
		&inv.AdjustmentID, &inv.SubscriptionID, &inv.PaymentMethod, &inv.Status, &inv.PeriodStart, &inv.PeriodEnd, &inv.IssuedAt, &inv.PaidAt, &inv.Notes,
	)
	return inv, err
}

// CreatePaymentInvoice issues an itemized invoice when a Swipe payment completes.
func (s *AdjustmentStore) CreatePaymentInvoice(
	ctx context.Context,
	accountID, subscriptionID, planCode, cycle string,
	seats int,
	currency string,
	paidAmount float64,
	payMethod string,
	periodStart, periodEnd time.Time,
) error {
	if s == nil || s.pool == nil {
		return nil
	}
	var exists bool
	if err := s.pool.QueryRow(ctx, `SELECT EXISTS(SELECT 1 FROM billing_invoices WHERE subscription_id = $1::uuid)`, subscriptionID).Scan(&exists); err == nil && exists {
		return nil
	}
	var email, name string
	_ = s.pool.QueryRow(ctx, `SELECT email, display_name FROM accounts WHERE id = $1::uuid`, accountID).Scan(&email, &name)

	_, _, planName, _, ok := normalizePlanCodeAndCycle(planCode, cycle)
	if !ok {
		planName = planCode
	}
	listSub, _, _, _ := ComputeAdjustmentAmounts(planCode, seats, currency, "none", 0, nil)
	total := int64(math.Round(paidAmount * 100))
	disc := int64(0)
	discType := "none"
	discPct := 0.0
	discLabel := ""
	var adjID *string
	if adj, _ := s.ResolveEffectiveAdjustment(ctx, accountID); adj != nil && listSub > total {
		disc = listSub - total
		discType = adj.DiscountType
		discPct = adj.DiscountPercent
		discLabel = formatDiscountLabel(adj.DiscountType, adj.DiscountPercent, adj.Reason)
		adjID = &adj.ID
	} else if listSub < total {
		listSub = total
	}
	now := time.Now().UTC()
	var seqNum int64
	if err := s.pool.QueryRow(ctx, `SELECT nextval('billing_invoice_number_seq')`).Scan(&seqNum); err != nil {
		return err
	}
	invNum := fmt.Sprintf("TB-%04d-%06d", now.Year(), seqNum)
	_, err := s.pool.Exec(ctx, `
		INSERT INTO billing_invoices (
			invoice_number, target_type, account_id, billed_to_email, billed_to_name,
			plan_code, plan_name, billing_cycle, seats, currency,
			subtotal_cents, discount_cents, total_cents, discount_type, discount_percent, discount_label,
			adjustment_id, subscription_id, payment_method, status, period_start, period_end, issued_at, paid_at
		) VALUES (
			$1, 'account', $2::uuid, $3, $4,
			$5, $6, $7, $8, $9,
			$10, $11, $12, $13, $14, $15,
			$16::uuid, $17::uuid, $18, 'paid', $19, $20, $21, $21
		)
	`, invNum, accountID, email, name,
		planCode, planName, cycle, seats, currency,
		listSub, disc, total, discType, discPct, discLabel,
		adjID, subscriptionID, "SWIPE_"+strings.ToUpper(payMethod), periodStart, periodEnd, now)
	return err
}

// ListInvoicesForAccount returns itemized bills for the account, its email, and its organizations.
func (s *AdjustmentStore) ListInvoicesForAccount(ctx context.Context, accountID string, limit int) ([]InvoiceRecord, error) {
	if s == nil || s.pool == nil || strings.TrimSpace(accountID) == "" {
		return []InvoiceRecord{}, nil
	}
	if limit <= 0 || limit > 200 {
		limit = 50
	}
	var email string
	_ = s.pool.QueryRow(ctx, `SELECT email FROM accounts WHERE id = $1::uuid`, accountID).Scan(&email)
	rows, err := s.pool.Query(ctx, `
		SELECT id::text, invoice_number, target_type, account_id::text, org_id::text, billed_to_email, billed_to_name,
		       plan_code, plan_name, billing_cycle, seats, currency,
		       subtotal_cents, discount_cents, total_cents, discount_type, discount_percent::float8, discount_label,
		       adjustment_id::text, subscription_id::text, payment_method, status, period_start, period_end, issued_at, paid_at, notes
		FROM billing_invoices
		WHERE account_id = $1::uuid
		   OR (target_type = 'account' AND LOWER(billed_to_email) = LOWER($2))
		   OR (target_type = 'org' AND org_id IN (SELECT organization_id FROM org_members WHERE account_id = $1::uuid))
		ORDER BY issued_at DESC
		LIMIT $3
	`, accountID, email, limit)
	if err != nil {
		if strings.Contains(err.Error(), "billing_invoices") && strings.Contains(err.Error(), "does not exist") {
			return []InvoiceRecord{}, nil
		}
		return nil, err
	}
	defer rows.Close()
	return scanInvoicesTB(rows)
}

// ListAllInvoices returns all generated bills across all accounts and organizations (superadmin only).
func (s *AdjustmentStore) ListAllInvoices(ctx context.Context, limit int) ([]InvoiceRecord, error) {
	if limit <= 0 || limit > 500 {
		limit = 200
	}
	rows, err := s.pool.Query(ctx, `
		SELECT id::text, invoice_number, target_type, account_id::text, org_id::text, billed_to_email, billed_to_name,
		       plan_code, plan_name, billing_cycle, seats, currency,
		       subtotal_cents, discount_cents, total_cents, discount_type, discount_percent::float8, discount_label,
		       adjustment_id::text, subscription_id::text, payment_method, status, period_start, period_end, issued_at, paid_at, notes
		FROM billing_invoices
		ORDER BY issued_at DESC
		LIMIT $1
	`, limit)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	return scanInvoicesTB(rows)
}

// VoidInvoice marks a bill as void.
func (s *AdjustmentStore) VoidInvoice(ctx context.Context, invoiceID string) error {
	tag, err := s.pool.Exec(ctx, `UPDATE billing_invoices SET status = 'void' WHERE id = $1::uuid`, invoiceID)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return pgx.ErrNoRows
	}
	return nil
}

func scanInvoicesTB(rows pgx.Rows) ([]InvoiceRecord, error) {
	out := make([]InvoiceRecord, 0)
	for rows.Next() {
		var inv InvoiceRecord
		if err := rows.Scan(
			&inv.ID, &inv.InvoiceNumber, &inv.TargetType, &inv.AccountID, &inv.OrgID, &inv.BilledToEmail, &inv.BilledToName,
			&inv.PlanCode, &inv.PlanName, &inv.BillingCycle, &inv.Seats, &inv.Currency,
			&inv.SubtotalCents, &inv.DiscountCents, &inv.TotalCents, &inv.DiscountType, &inv.DiscountPercent, &inv.DiscountLabel,
			&inv.AdjustmentID, &inv.SubscriptionID, &inv.PaymentMethod, &inv.Status, &inv.PeriodStart, &inv.PeriodEnd, &inv.IssuedAt, &inv.PaidAt, &inv.Notes,
		); err != nil {
			return nil, err
		}
		out = append(out, inv)
	}
	return out, rows.Err()
}
