package httpapi

import (
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"

	"github.com/Pixel-Haven/TermBase/cloud/internal/billing"
	"github.com/Pixel-Haven/TermBase/cloud/internal/entitlements"
	"github.com/Pixel-Haven/TermBase/cloud/internal/identity"
	"github.com/Pixel-Haven/TermBase/cloud/internal/problem"
)

func requireSuperadmin(
	d *Dependencies,
	authenticate func(r *http.Request) (entitlements.AccessClaims, string, error),
	w http.ResponseWriter,
	r *http.Request,
) (identity.Account, bool) {
	if d.Pool == nil {
		problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
		return identity.Account{}, false
	}
	claims, _, err := authenticate(r)
	if err != nil {
		problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
		return identity.Account{}, false
	}
	acc, err := d.Accounts.GetByID(r.Context(), claims.Sub)
	if err != nil {
		problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: "account unavailable", Instance: r.URL.Path})
		return identity.Account{}, false
	}
	if !d.Accounts.IsSuperadmin(r.Context(), acc) {
		problem.Write(w, problem.Details{Status: http.StatusForbidden, Code: "superadmin_required", Detail: "superadmin privileges required", Instance: r.URL.Path})
		return identity.Account{}, false
	}
	return acc, true
}

func registerAdminAndInvoiceRoutes(
	mux *http.ServeMux,
	d *Dependencies,
	authenticate func(r *http.Request) (entitlements.AccessClaims, string, error),
) {
	// User's own generated bills / invoices (available on both SaaS and Self-Hosted)
	mux.HandleFunc("GET /v2/billing/invoices", func(w http.ResponseWriter, r *http.Request) {
		if d.Pool == nil {
			problem.ServiceUnavailable(w, r, "database_unavailable", "database not configured")
			return
		}
		claims, _, err := authenticate(r)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		invoices, err := d.Adjustments.ListInvoicesForAccount(r.Context(), claims.Sub, 100)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to list invoices", Instance: r.URL.Path})
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusOK, map[string]any{"invoices": invoices})
	})

	// Superadmin Access & Domain Restriction Governance
	mux.HandleFunc("GET /v2/admin/access", func(w http.ResponseWriter, r *http.Request) {
		if _, ok := requireSuperadmin(d, authenticate, w, r); !ok {
			return
		}
		settings, err := d.Accounts.GetAccessSettings(r.Context())
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to load access settings", Instance: r.URL.Path})
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusOK, settings)
	})

	mux.HandleFunc("PUT /v2/admin/access", func(w http.ResponseWriter, r *http.Request) {
		acc, ok := requireSuperadmin(d, authenticate, w, r)
		if !ok {
			return
		}
		var req struct {
			SuperadminEmails  []string `json:"superadmin_emails"`
			SuperadminDomains []string `json:"superadmin_domains"`
			AllowedDomains    []string `json:"allowed_domains"`
			EmailLoginMode    *string  `json:"email_login_mode"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 32*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid access settings JSON", Instance: r.URL.Path})
			return
		}
		updated, err := d.Accounts.UpdateAccessSettings(r.Context(), acc.ID, req.SuperadminEmails, req.SuperadminDomains, req.AllowedDomains, req.EmailLoginMode)
		if err != nil {
			if errors.Is(err, identity.ErrEmailConfigRequired) {
				problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "email_config_required", Detail: err.Error(), Instance: r.URL.Path})
				return
			}
			if errors.Is(err, identity.ErrInvalidInput) {
				problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: err.Error(), Instance: r.URL.Path})
				return
			}
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to save access settings", Instance: r.URL.Path})
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusOK, updated)
	})

	// Superadmin Accounts & Organizations Directory
	mux.HandleFunc("GET /v2/admin/accounts", func(w http.ResponseWriter, r *http.Request) {
		if _, ok := requireSuperadmin(d, authenticate, w, r); !ok {
			return
		}
		accounts, err := d.Accounts.ListAccounts(r.Context(), 200)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to list accounts", Instance: r.URL.Path})
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusOK, map[string]any{"accounts": accounts})
	})

	mux.HandleFunc("GET /v2/admin/orgs", func(w http.ResponseWriter, r *http.Request) {
		if _, ok := requireSuperadmin(d, authenticate, w, r); !ok {
			return
		}
		rows, err := d.Pool.Query(r.Context(), `
			SELECT o.id::text, o.name, o.slug,
			       (SELECT COUNT(*) FROM org_members om WHERE om.organization_id = o.id) AS member_count,
			       o.created_at
			FROM organizations o
			ORDER BY o.created_at DESC
			LIMIT 200
		`)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to list organizations", Instance: r.URL.Path})
			return
		}
		defer rows.Close()
		type orgItem struct {
			OrganizationID string    `json:"organization_id"`
			Name           string    `json:"name"`
			Slug           string    `json:"slug"`
			MemberCount    int       `json:"member_count"`
			CreatedAt      time.Time `json:"created_at"`
		}
		out := make([]orgItem, 0)
		for rows.Next() {
			var it orgItem
			if err := rows.Scan(&it.OrganizationID, &it.Name, &it.Slug, &it.MemberCount, &it.CreatedAt); err != nil {
				problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to scan organizations", Instance: r.URL.Path})
				return
			}
			out = append(out, it)
		}
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusOK, map[string]any{"organizations": out})
	})

	// Superadmin Plan Adjustments
	mux.HandleFunc("GET /v2/admin/plan-adjustments", func(w http.ResponseWriter, r *http.Request) {
		if _, ok := requireSuperadmin(d, authenticate, w, r); !ok {
			return
		}
		list, err := d.Adjustments.ListAdjustments(r.Context())
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to list plan adjustments", Instance: r.URL.Path})
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusOK, map[string]any{"adjustments": list})
	})

	mux.HandleFunc("POST /v2/admin/plan-adjustments", func(w http.ResponseWriter, r *http.Request) {
		acc, ok := requireSuperadmin(d, authenticate, w, r)
		if !ok {
			return
		}
		var req billing.CreatePlanAdjustmentRequest
		if err := json.NewDecoder(io.LimitReader(r.Body, 32*1024)).Decode(&req); err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid plan adjustment JSON", Instance: r.URL.Path})
			return
		}
		actorID := acc.ID
		adj, inv, err := d.Adjustments.CreateAdjustment(r.Context(), &actorID, req)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusCreated, map[string]any{
			"adjustment": adj,
			"invoice":    inv,
		})
	})

	mux.HandleFunc("DELETE /v2/admin/plan-adjustments/{adjustmentId}", func(w http.ResponseWriter, r *http.Request) {
		if _, ok := requireSuperadmin(d, authenticate, w, r); !ok {
			return
		}
		adjID := strings.TrimSpace(r.PathValue("adjustmentId"))
		if err := d.Adjustments.RevokeAdjustment(r.Context(), adjID); err != nil {
			if errors.Is(err, pgx.ErrNoRows) {
				problem.NotFound(w, r, "plan adjustment not found")
				return
			}
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		w.WriteHeader(http.StatusNoContent)
	})

	mux.HandleFunc("POST /v2/admin/plan-adjustments/{adjustmentId}/generate-bill", func(w http.ResponseWriter, r *http.Request) {
		if _, ok := requireSuperadmin(d, authenticate, w, r); !ok {
			return
		}
		adjID := strings.TrimSpace(r.PathValue("adjustmentId"))
		inv, err := d.Adjustments.GenerateBillForAdjustment(r.Context(), adjID)
		if err != nil {
			if errors.Is(err, pgx.ErrNoRows) {
				problem.NotFound(w, r, "plan adjustment not found")
				return
			}
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusCreated, map[string]any{"invoice": inv})
	})

	// Superadmin Generated Bills / Invoices
	mux.HandleFunc("GET /v2/admin/invoices", func(w http.ResponseWriter, r *http.Request) {
		if _, ok := requireSuperadmin(d, authenticate, w, r); !ok {
			return
		}
		invoices, err := d.Adjustments.ListAllInvoices(r.Context(), 200)
		if err != nil {
			problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to list invoices", Instance: r.URL.Path})
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusOK, map[string]any{"invoices": invoices})
	})

	mux.HandleFunc("POST /v2/admin/invoices/{invoiceId}/void", func(w http.ResponseWriter, r *http.Request) {
		if _, ok := requireSuperadmin(d, authenticate, w, r); !ok {
			return
		}
		invID := strings.TrimSpace(r.PathValue("invoiceId"))
		if err := d.Adjustments.VoidInvoice(r.Context(), invID); err != nil {
			if errors.Is(err, pgx.ErrNoRows) {
				problem.NotFound(w, r, "invoice not found")
				return
			}
			problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_input", Detail: err.Error(), Instance: r.URL.Path})
			return
		}
		w.WriteHeader(http.StatusNoContent)
	})
}
