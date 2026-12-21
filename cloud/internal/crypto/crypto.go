// Package crypto provides Argon2id password hashing, constant-time PKCE S256 verification,
// SHA-256 helpers, CSPRNG tokens, and in-place buffer zeroization.
package crypto

import (
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/base64"
	"encoding/hex"
	"fmt"
	"strconv"
	"strings"

	"golang.org/x/crypto/argon2"
)

// ZeroBytes overwrites sensitive byte buffers in place.
func ZeroBytes(b []byte) {
	for i := range b {
		b[i] = 0
	}
}

// SHA256Hex returns lowercase hex SHA-256 of data.
func SHA256Hex(data []byte) string {
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:])
}

// SHA256Base64URL returns unpadded base64url SHA-256 of data.
func SHA256Base64URL(data []byte) string {
	sum := sha256.Sum256(data)
	return base64.RawURLEncoding.EncodeToString(sum[:])
}

// RandomTokenBase64URL returns numBytes cryptographically random bytes encoded as unpadded base64url.
func RandomTokenBase64URL(numBytes int) (string, error) {
	buf := make([]byte, numBytes)
	defer ZeroBytes(buf)
	if _, err := rand.Read(buf); err != nil {
		return "", fmt.Errorf("generate random token: %w", err)
	}
	return base64.RawURLEncoding.EncodeToString(buf), nil
}

// VerifyPKCES256 verifies RFC 7636 verifier charset/length and BASE64URL(SHA256(verifier)) == challenge.
func VerifyPKCES256(verifier, challenge string) bool {
	if len(verifier) < 43 || len(verifier) > 128 || len(challenge) < 43 || len(challenge) > 128 {
		return false
	}
	for i := range len(verifier) {
		c := verifier[i]
		ok := (c >= 'A' && c <= 'Z') ||
			(c >= 'a' && c <= 'z') ||
			(c >= '0' && c <= '9') ||
			c == '-' || c == '.' || c == '_' || c == '~'
		if !ok {
			return false
		}
	}
	computed := SHA256Base64URL([]byte(verifier))
	return subtle.ConstantTimeCompare([]byte(computed), []byte(challenge)) == 1
}

// HashPassword hashes a plaintext password with Argon2id (m=32MiB, t=2, p=2, 16B salt, 32B key).
func HashPassword(password string) (string, error) {
	salt := make([]byte, 16)
	if _, err := rand.Read(salt); err != nil {
		return "", fmt.Errorf("generate password salt: %w", err)
	}
	const (
		timeCost  uint32 = 2
		memoryKiB uint32 = 32 * 1024
		threads   uint8  = 2
		keyLen    uint32 = 32
	)
	derived := argon2.IDKey([]byte(password), salt, timeCost, memoryKiB, threads, keyLen)
	defer ZeroBytes(derived)
	return fmt.Sprintf(
		"$argon2id$v=%d$m=%d,t=%d,p=%d$%s$%s",
		argon2.Version,
		memoryKiB,
		timeCost,
		threads,
		base64.RawStdEncoding.EncodeToString(salt),
		base64.RawStdEncoding.EncodeToString(derived),
	), nil
}

// VerifyPassword verifies plaintext password against a strict Argon2id v=19 PHC hash string.
func VerifyPassword(password, encoded string) bool {
	parts := strings.Split(encoded, "$")
	if len(parts) != 6 || parts[0] != "" || parts[1] != "argon2id" || parts[2] != "v=19" {
		return false
	}
	kv := strings.Split(parts[3], ",")
	if len(kv) != 3 || !strings.HasPrefix(kv[0], "m=") || !strings.HasPrefix(kv[1], "t=") || !strings.HasPrefix(kv[2], "p=") {
		return false
	}
	m64, err1 := strconv.ParseUint(kv[0][2:], 10, 32)
	t64, err2 := strconv.ParseUint(kv[1][2:], 10, 32)
	p64, err3 := strconv.ParseUint(kv[2][2:], 10, 8)
	if err1 != nil || err2 != nil || err3 != nil {
		return false
	}
	memoryKiB := uint32(m64)
	timeCost := uint32(t64)
	threads := uint8(p64)
	if threads < 1 || threads > 16 || timeCost < 1 || timeCost > 32 || memoryKiB < 1024 || memoryKiB > 512*1024 {
		return false
	}
	salt, err := base64.RawStdEncoding.Strict().DecodeString(parts[4])
	if err != nil || len(salt) < 8 || len(salt) > 64 {
		return false
	}
	expected, err := base64.RawStdEncoding.Strict().DecodeString(parts[5])
	if err != nil || len(expected) == 0 || len(expected) > 128 {
		return false
	}
	keyLen := uint32(len(expected)) // #nosec G115 -- bounded to <= 128 above
	derived := argon2.IDKey([]byte(password), salt, timeCost, memoryKiB, threads, keyLen)
	defer ZeroBytes(derived)
	return subtle.ConstantTimeCompare(derived, expected) == 1
}
