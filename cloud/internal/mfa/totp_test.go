package mfa

import (
	"bytes"
	"strings"
	"testing"
	"time"
)

func TestRFC6238KnownVectorAndReplayProtection(t *testing.T) {
	secret := []byte("12345678901234567890")
	if got := GenerateTOTPCode(secret, time.Unix(59, 0).UTC()); got != "287082" {
		t.Fatalf("expected 287082, got %s", got)
	}
	t1 := time.Unix(1111111109, 0).UTC()
	if got := GenerateTOTPCode(secret, t1); got != "081804" {
		t.Fatalf("expected 081804, got %s", got)
	}
	step, ok := VerifyTOTPCode(secret, "081 804", t1.Add(30*time.Second), 0)
	if !ok || step != 1111111109/30 {
		t.Fatalf("expected +1 step verification, got ok=%v step=%d", ok, step)
	}
	if _, ok := VerifyTOTPCode(secret, "081804", t1, step); ok {
		t.Fatal("expected replay rejection")
	}
}

func TestSecretEncryptionRoundTripAndAADBinding(t *testing.T) {
	svc, err := New(nil, "TermBase", bytes.Repeat([]byte{0x33}, 32))
	if err != nil {
		t.Fatalf("New: %v", err)
	}
	raw, b32, err := GenerateSecret()
	if err != nil {
		t.Fatalf("GenerateSecret: %v", err)
	}
	uri := BuildOTPAuthURI("TermBase", "ops@example.com", b32)
	if !strings.HasPrefix(uri, "otpauth://totp/TermBase:ops@example.com?") || !strings.Contains(uri, "secret="+b32) {
		t.Fatalf("unexpected otpauth URI: %s", uri)
	}
	ct, err := svc.encryptSecret("acc-a", raw)
	if err != nil {
		t.Fatalf("encryptSecret: %v", err)
	}
	pt, err := svc.decryptSecret("acc-a", ct)
	if err != nil || !bytes.Equal(pt, raw) {
		t.Fatalf("decryptSecret failed: %v", err)
	}
	if _, err := svc.decryptSecret("acc-b", ct); err == nil {
		t.Fatal("expected AAD mismatch to fail")
	}
}
