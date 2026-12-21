package mailer

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

func TestGmailAPISendAnd401Retry(t *testing.T) {
	var tokenCalls atomic.Int32
	var sendCalls atomic.Int32
	var capturedMIME string

	tokenSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		n := tokenCalls.Add(1)
		_ = r.ParseForm()
		tok := "tok-1"
		if n > 1 {
			tok = "tok-2"
		}
		w.Header().Set("Content-Type", "application/json")
		_ = json.NewEncoder(w).Encode(map[string]any{"access_token": tok, "expires_in": 3600})
	}))
	defer tokenSrv.Close()

	sendSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if sendCalls.Add(1) == 1 {
			w.WriteHeader(http.StatusUnauthorized)
			_, _ = w.Write([]byte(`{"error":{"status":"UNAUTHENTICATED"}}`))
			return
		}
		var req map[string]string
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			t.Fatalf("decode send body: %v", err)
		}
		raw, err := base64.RawURLEncoding.DecodeString(req["raw"])
		if err != nil {
			t.Fatalf("decode raw mime: %v", err)
		}
		capturedMIME = string(raw)
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{"id":"gmail-tb-1"}`))
	}))
	defer sendSrv.Close()

	svc := New(Config{
		Driver:            "gmail-api",
		FromAddress:       "hello@termbase.app",
		FromName:          "TermBase",
		BrandName:         "TermBase",
		PortalURL:         "https://account.termbase.app/",
		GmailClientID:     "cid",
		GmailClientSecret: "csec",
		GmailRefreshToken: "rtok",
		GmailTokenURL:     tokenSrv.URL,
		GmailSendURL:      sendSrv.URL,
	})
	if err := svc.SendLoginOTP(context.Background(), "ops@example.com", "Ops", "192837", 10*time.Minute); err != nil {
		t.Fatalf("SendLoginOTP failed: %v", err)
	}
	if !strings.Contains(capturedMIME, `From: "TermBase" <hello@termbase.app>`) {
		t.Fatalf("expected TermBase alias From header, got:\n%s", capturedMIME)
	}
	if tokenCalls.Load() != 2 || sendCalls.Load() != 2 {
		t.Fatalf("expected 2 token and 2 send calls, got %d / %d", tokenCalls.Load(), sendCalls.Load())
	}
}
