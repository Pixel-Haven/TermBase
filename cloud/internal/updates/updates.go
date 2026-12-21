// Package updates serves Ed25519-signed OTA application update checks (termbase-update-v1).
// In PROFILE=selfhosted, zero outbound network requests are performed unless explicitly configured.
package updates

// SignatureDomain is the immutable Ed25519 domain separation prefix for OTA manifests.
const SignatureDomain = "termbase-update-v1"
