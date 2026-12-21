package googleauth

import (
	"context"
	"crypto"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"math/big"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/Pixel-Haven/TermBase/cloud/internal/config"
)

func TestGoogleOIDCVerifyIDToken(t *testing.T) {
	t.Parallel()

	priv, err := rsa.GenerateKey(rand.Reader, 2048)
	if err != nil {
		t.Fatalf("generate rsa key: %v", err)
	}
	const kid = "test-kid-1"
	const clientID = "termbase-test-client.apps.googleusercontent.com"

	jwksSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		w.Header().Set("Cache-Control", "public, max-age=300")
		_ = json.NewEncoder(w).Encode(map[string]any{
			"keys": []map[string]any{
				{
					"kty": "RSA",
					"use": "sig",
					"alg": "RS256",
					"kid": kid,
					"n":   base64.RawURLEncoding.EncodeToString(priv.N.Bytes()),
					"e":   base64.RawURLEncoding.EncodeToString(big.NewInt(int64(priv.E)).Bytes()),
				},
			},
		})
	}))
	t.Cleanup(jwksSrv.Close)

	client := New(config.Config{
		PublicOrigin:            "https://api.termbase.app",
		GoogleOAuthClientID:     clientID,
		GoogleOAuthClientSecret: "secret",
		GoogleOAuthJWKSURL:      jwksSrv.URL,
	})
	if client == nil {
		t.Fatal("expected non-nil googleauth client")
	}

	now := time.Now().UTC()
	sign := func(claims map[string]any) string {
		hdr, _ := json.Marshal(map[string]string{"alg": "RS256", "kid": kid, "typ": "JWT"})
		pay, _ := json.Marshal(claims)
		input := base64.RawURLEncoding.EncodeToString(hdr) + "." + base64.RawURLEncoding.EncodeToString(pay)
		sum := sha256.Sum256([]byte(input))
		sig, err := rsa.SignPKCS1v15(rand.Reader, priv, crypto.SHA256, sum[:])
		if err != nil {
			t.Fatalf("sign rs256: %v", err)
		}
		return input + "." + base64.RawURLEncoding.EncodeToString(sig)
	}

	goodTok := sign(map[string]any{
		"iss":            CanonicalIssuer,
		"sub":            "google-sub-123",
		"aud":            clientID,
		"nonce":          "expected-nonce",
		"email":          "dev@termbase.app",
		"email_verified": true,
		"name":           "TermBase Dev",
		"iat":            now.Unix(),
		"exp":            now.Add(10 * time.Minute).Unix(),
	})

	claims, err := client.VerifyIDToken(context.Background(), goodTok, "expected-nonce", now)
	if err != nil {
		t.Fatalf("expected valid ID token, got err: %v", err)
	}
	if claims.Email != "dev@termbase.app" || claims.Sub != "google-sub-123" || !claims.EmailVerified {
		t.Fatalf("unexpected claims: %+v", claims)
	}

	// Nonce mismatch must fail.
	if _, err := client.VerifyIDToken(context.Background(), goodTok, "wrong-nonce", now); err == nil {
		t.Fatal("expected nonce mismatch error")
	}

	// Unverified email must return ErrUnverifiedMail.
	unverified := sign(map[string]any{
		"iss":            CanonicalIssuer,
		"sub":            "google-sub-123",
		"aud":            clientID,
		"nonce":          "expected-nonce",
		"email":          "dev@termbase.app",
		"email_verified": false,
		"iat":            now.Unix(),
		"exp":            now.Add(10 * time.Minute).Unix(),
	})
	if _, err := client.VerifyIDToken(context.Background(), unverified, "expected-nonce", now); !errors.Is(err, ErrUnverifiedMail) {
		t.Fatalf("expected ErrUnverifiedMail, got %v", err)
	}

	// Wrong audience must fail.
	wrongAud := sign(map[string]any{
		"iss":            CanonicalIssuer,
		"sub":            "google-sub-123",
		"aud":            "other-client",
		"nonce":          "expected-nonce",
		"email":          "dev@termbase.app",
		"email_verified": true,
		"iat":            now.Unix(),
		"exp":            now.Add(10 * time.Minute).Unix(),
	})
	if _, err := client.VerifyIDToken(context.Background(), wrongAud, "expected-nonce", now); err == nil {
		t.Fatal("expected audience mismatch error")
	}
}
