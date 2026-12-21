package httpapi

import (
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/Pixel-Haven/TermBase/cloud/internal/config"
	"github.com/Pixel-Haven/TermBase/cloud/internal/problem"
)

func TestHealthAndReadinessEndpoints(t *testing.T) {
	t.Parallel()

	cfg := config.Config{
		Profile:      config.ProfileSelfhosted,
		ListenAddr:   ":8080",
		PublicOrigin: "https://termbase.acme.internal",
		Version:      "0.1.0-test",
	}

	h := NewHandler(cfg, func(context.Context) error { return nil })

	req := httptest.NewRequest(http.MethodGet, "/healthz", nil)
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200 from /healthz, got %d", rec.Code)
	}

	req = httptest.NewRequest(http.MethodGet, "/readyz", nil)
	rec = httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200 from /readyz, got %d", rec.Code)
	}

	unready := NewHandler(cfg, func(context.Context) error { return errors.New("pg down") })
	req = httptest.NewRequest(http.MethodGet, "/readyz", nil)
	rec = httptest.NewRecorder()
	unready.ServeHTTP(rec, req)
	if rec.Code != http.StatusServiceUnavailable {
		t.Fatalf("expected 503 from unready /readyz, got %d", rec.Code)
	}
	if ct := rec.Header().Get("Content-Type"); ct != problem.ContentType {
		t.Fatalf("expected RFC 9457 Content-Type, got %q", ct)
	}
}

func TestSelfhostedUnmountsBillingAndDonationRoutes(t *testing.T) {
	t.Parallel()

	selfhosted := NewHandler(config.Config{
		Profile:      config.ProfileSelfhosted,
		ListenAddr:   ":8080",
		PublicOrigin: "https://termbase.acme.internal",
		Version:      "0.1.0-test",
	}, nil)

	for _, path := range []string{"/v2/pricing", "/v2/billing/checkout", "/v2/donations"} {
		req := httptest.NewRequest(http.MethodGet, path, nil)
		rec := httptest.NewRecorder()
		selfhosted.ServeHTTP(rec, req)
		if rec.Code != http.StatusNotFound {
			t.Fatalf("expected 404 for %s in PROFILE=selfhosted, got %d", path, rec.Code)
		}
		if ct := rec.Header().Get("Content-Type"); ct != problem.ContentType {
			t.Fatalf("expected RFC 9457 Content-Type on 404, got %q", ct)
		}
	}

	saas := NewHandler(config.Config{
		Profile:      config.ProfileSaas,
		ListenAddr:   ":8080",
		PublicOrigin: "https://api.termbase.app",
		Version:      "0.1.0-test",
	}, nil)
	req := httptest.NewRequest(http.MethodGet, "/v2/pricing", nil)
	rec := httptest.NewRecorder()
	saas.ServeHTTP(rec, req)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200 from /v2/pricing in PROFILE=saas, got %d", rec.Code)
	}

	var catalog map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &catalog); err != nil {
		t.Fatalf("invalid JSON from /v2/pricing: %v", err)
	}
	if _, ok := catalog["plans"]; !ok {
		t.Fatal("expected plans field in /v2/pricing response")
	}
}
