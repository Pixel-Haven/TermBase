package httpapi

import (
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/Pixel-Haven/TermBase/cloud/internal/config"
	"github.com/Pixel-Haven/TermBase/cloud/internal/oauth"
	"github.com/Pixel-Haven/TermBase/cloud/internal/problem"
)

func TestHealthAndReadinessEndpoints(t *testing.T) {
	t.Parallel()

	cfg := config.Config{
		Profile:      config.ProfileSelfhosted,
		ListenAddr:   ":8080",
		PublicOrigin: "https://termbase.acme.internal",
		Version:      "1.0.0-test",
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

func TestSelfhostedUnmountsBillingAndDisablesGoogleByDefault(t *testing.T) {
	t.Parallel()

	selfhosted := NewHandler(config.Config{
		Profile:      config.ProfileSelfhosted,
		ListenAddr:   ":8080",
		PublicOrigin: "https://termbase.acme.internal",
		Version:      "1.0.0-test",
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

	// Auth providers endpoint must advertise google:false when unset.
	provReq := httptest.NewRequest(http.MethodGet, "/v2/auth/providers", nil)
	provRec := httptest.NewRecorder()
	selfhosted.ServeHTTP(provRec, provReq)
	if provRec.Code != http.StatusOK {
		t.Fatalf("expected 200 from /v2/auth/providers, got %d", provRec.Code)
	}
	var prov struct {
		Password bool `json:"password"`
		Google   bool `json:"google"`
	}
	if err := json.Unmarshal(provRec.Body.Bytes(), &prov); err != nil {
		t.Fatalf("decode providers: %v", err)
	}
	if !prov.Password || prov.Google {
		t.Fatalf("unexpected selfhosted providers: %+v", prov)
	}

	saas := NewHandler(config.Config{
		Profile:      config.ProfileSaas,
		ListenAddr:   ":8080",
		PublicOrigin: "https://api.termbase.app",
		Version:      "1.0.0-test",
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
	if ready, _ := catalog["checkout_ready"].(bool); ready {
		t.Fatal("expected checkout_ready=false when Swipe OAuth credentials are unset")
	}
}

func TestStrictOAuthRedirectAllowlist(t *testing.T) {
	t.Parallel()

	allowed := []string{"https://account.termbase.app", "https://termbase.app"}
	cases := []struct {
		uri  string
		want bool
	}{
		{"app.termbase:/oauth/callback", true},
		{"app.termbase://oauth/callback", true},
		{"app.termbase://evil/callback", false},
		{"http://127.0.0.1:43123/cb", true},
		{"http://localhost:8787/portal.html", true},
		{"http://[::1]:9000/cb", true},
		{"http://evil.example/cb", false},
		{"https://account.termbase.app/portal.html", true},
		{"https://termbase.app/portal", true},
		{"https://evil.example/steal", false},
		{"https://account.termbase.app.evil.example/cb", false},
		{"javascript:alert(1)", false},
	}
	for _, tc := range cases {
		if got := oauth.IsValidRedirectURI(tc.uri, allowed...); got != tc.want {
			t.Errorf("IsValidRedirectURI(%q) = %v, want %v", tc.uri, got, tc.want)
		}
	}
}
