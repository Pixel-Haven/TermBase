package sync

import "testing"

func TestContainsForbiddenPlaintextSecretKey(t *testing.T) {
	t.Parallel()

	clean := map[string]any{
		"label": "prod-api-01",
		"secret_envelope": map[string]any{
			"suite":      "tb1",
			"ciphertext": "opaque-base64",
		},
	}
	if key, bad := ContainsForbiddenPlaintextSecretKey(clean); bad {
		t.Fatalf("expected clean payload with secret_envelope to pass, flagged %q", key)
	}

	leaked := map[string]any{
		"label": "prod-api-01",
		"auth": map[string]any{
			"ssh_private_key": "-----BEGIN OPENSSH PRIVATE KEY-----",
		},
	}
	if key, bad := ContainsForbiddenPlaintextSecretKey(leaked); !bad || key != "auth.ssh_private_key" {
		t.Fatalf("expected auth.ssh_private_key to be flagged, got bad=%v key=%q", bad, key)
	}
}
