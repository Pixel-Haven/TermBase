// Package sync implements the Zero-Knowledge E2EE Sync Engine (/v2/sync/*) with OCC,
// RFC 7396 merge patches, 24h Idempotency-Key replay, DPoP enforcement, and server-side
// plaintext secret-key rejection.
package sync

import (
	"strings"
	"time"
)

const (
	// MaxBatchItems is the maximum records accepted per POST /v2/sync/scopes/{scope}/changes call.
	MaxBatchItems = 500
	// MaxRecordBytes is the maximum byte ceiling per single synced record (256 KiB).
	MaxRecordBytes = 256 * 1024
	// MaxRequestBytes is the maximum HTTP body ceiling per sync push request (4 MiB).
	MaxRequestBytes = 4 * 1024 * 1024
	// DefaultPollInterval is the recommended background sync poll cadence.
	DefaultPollInterval = 60 * time.Second
	// IdempotencyTTL is the server-side retention duration for Idempotency-Key records.
	IdempotencyTTL = 24 * time.Hour
)

// SecretEnvelopeField is the only field allowed to carry encrypted credential payloads.
const SecretEnvelopeField = "secret_envelope"

var forbiddenPlaintextKeyFragments = []string{
	"password",
	"private_key",
	"passphrase",
	"secret",
	"token",
	"pem",
}

// ContainsForbiddenPlaintextSecretKey inspects a JSON patch map recursively (excluding
// opaque encrypted secret_envelope objects) for plaintext credential-like key names.
func ContainsForbiddenPlaintextSecretKey(fields map[string]any) (string, bool) {
	for k, v := range fields {
		lower := strings.ToLower(k)
		if lower == SecretEnvelopeField {
			continue
		}
		for _, frag := range forbiddenPlaintextKeyFragments {
			if strings.Contains(lower, frag) {
				return k, true
			}
		}
		if nested, ok := v.(map[string]any); ok {
			if badKey, found := ContainsForbiddenPlaintextSecretKey(nested); found {
				return k + "." + badKey, true
			}
		}
	}
	return "", false
}
