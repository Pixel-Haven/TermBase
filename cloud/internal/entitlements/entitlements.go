// Package entitlements issues and verifies Ed25519-signed termbase-entitlement+jwt tokens,
// OAuth2 access JWTs, RFC 9449 DPoP Ed25519 proofs, and serves RFC 7517 / RFC 7638 JWKS.
package entitlements

import (
	"crypto/ed25519"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"strings"
	"time"
)

const (
	// TokenType is the JWT typ header for TermBase entitlement tokens.
	TokenType = "termbase-entitlement+jwt"
	// AccessTokenType is the JWT typ header for OAuth2 Bearer access tokens.
	AccessTokenType = "at+jwt"
	// Audience is the required JWT aud claim for TermBase native clients.
	Audience = "termbase-app"
	// MaxOnlineTTL is the maximum standard online entitlement lifetime (14 days).
	MaxOnlineTTL = 14 * 24 * time.Hour
	// MaxOfflineGraceTTL is the maximum offline grace entitlement lifetime (366 days).
	MaxOfflineGraceTTL = 366 * 24 * time.Hour
)

// JWK represents an Ed25519 public key in RFC 7517 format.
type JWK struct {
	Kty string `json:"kty"`
	Crv string `json:"crv"`
	X   string `json:"x"`
	Kid string `json:"kid"`
	Use string `json:"use"`
	Alg string `json:"alg"`
}

// JWKSResponse is the canonical payload served at GET /v2/entitlement-keys.
type JWKSResponse struct {
	Keys []JWK `json:"keys"`
}

// Signer manages an Ed25519 signing keypair and its RFC 7638 JWK thumbprint kid.
type Signer struct {
	priv   ed25519.PrivateKey
	pub    ed25519.PublicKey
	kid    string
	issuer string
}

// NewSigner initializes a Signer from an optional base64url/base64 32-byte seed,
// or generates a fresh CSPRNG Ed25519 keypair if seedB64 is empty.
func NewSigner(issuer, seedB64 string) (*Signer, error) {
	var priv ed25519.PrivateKey
	if strings.TrimSpace(seedB64) != "" {
		seed, err := decodeBase64Flexible(seedB64)
		if err != nil {
			return nil, fmt.Errorf("decode signing seed: %w", err)
		}
		if len(seed) != ed25519.SeedSize {
			return nil, fmt.Errorf("signing seed must be %d bytes, got %d", ed25519.SeedSize, len(seed))
		}
		priv = ed25519.NewKeyFromSeed(seed)
	} else {
		_, k, err := ed25519.GenerateKey(rand.Reader)
		if err != nil {
			return nil, fmt.Errorf("generate ed25519 signing key: %w", err)
		}
		priv = k
	}
	pub, ok := priv.Public().(ed25519.PublicKey)
	if !ok {
		return nil, errors.New("unexpected non-ed25519 public key")
	}
	return &Signer{
		priv:   priv,
		pub:    pub,
		kid:    RFC7638Thumbprint(pub),
		issuer: strings.TrimRight(issuer, "/"),
	}, nil
}

// RFC7638Thumbprint computes the canonical SHA-256 JWK thumbprint for an Ed25519 public key.
func RFC7638Thumbprint(pub ed25519.PublicKey) string {
	x := base64.RawURLEncoding.EncodeToString(pub)
	canonical := fmt.Sprintf(`{"crv":"Ed25519","kty":"OKP","x":%q}`, x)
	sum := sha256.Sum256([]byte(canonical))
	return base64.RawURLEncoding.EncodeToString(sum[:])
}

// Kid returns the RFC 7638 thumbprint identifier of the active signing key.
func (s *Signer) Kid() string { return s.kid }

// Issuer returns the issuer URI bound into issued JWTs.
func (s *Signer) Issuer() string { return s.issuer }

// PublicKey returns the raw Ed25519 public key.
func (s *Signer) PublicKey() ed25519.PublicKey { return s.pub }

// Seed returns a fresh copy of the 32-byte Ed25519 signing seed for HKDF subkey derivation.
func (s *Signer) Seed() []byte {
	seed := s.priv.Seed()
	out := make([]byte, len(seed))
	copy(out, seed)
	return out
}

// JWKS returns the RFC 7517 Ed25519 JWKS document.
func (s *Signer) JWKS() JWKSResponse {
	return JWKSResponse{
		Keys: []JWK{
			{
				Kty: "OKP",
				Crv: "Ed25519",
				X:   base64.RawURLEncoding.EncodeToString(s.pub),
				Kid: s.kid,
				Use: "sig",
				Alg: "EdDSA",
			},
		},
	}
}

// SignBytes signs raw bytes with the active Ed25519 private key.
func (s *Signer) SignBytes(msg []byte) []byte {
	return ed25519.Sign(s.priv, msg)
}

// AccessClaims holds the verified claims of an OAuth2 Bearer access token.
type AccessClaims struct {
	Iss      string `json:"iss"`
	Sub      string `json:"sub"`
	Aud      string `json:"aud"`
	Email    string `json:"email"`
	Scope    string `json:"scope"`
	ClientID string `json:"client_id"`
	AuthTime int64  `json:"auth_time"`
	Iat      int64  `json:"iat"`
	Exp      int64  `json:"exp"`
}

// IssueAccessToken signs an OAuth2 access JWT (1-hour TTL).
func (s *Signer) IssueAccessToken(accountID, email, scope, clientID string, authTime, now time.Time) (string, int, error) {
	ttl := time.Hour
	claims := AccessClaims{
		Iss:      s.issuer,
		Sub:      accountID,
		Aud:      Audience,
		Email:    email,
		Scope:    scope,
		ClientID: clientID,
		AuthTime: authTime.UTC().Unix(),
		Iat:      now.UTC().Unix(),
		Exp:      now.UTC().Add(ttl).Unix(),
	}
	tok, err := s.signJWT(AccessTokenType, claims)
	if err != nil {
		return "", 0, err
	}
	return tok, int(ttl.Seconds()), nil
}

// VerifyAccessToken validates the Ed25519 signature, typ, iss, aud, and expiration of a Bearer JWT.
func (s *Signer) VerifyAccessToken(token string, now time.Time) (AccessClaims, error) {
	var claims AccessClaims
	if err := s.verifyJWT(token, AccessTokenType, &claims); err != nil {
		return AccessClaims{}, err
	}
	if claims.Iss != s.issuer {
		return AccessClaims{}, errors.New("access token issuer mismatch")
	}
	if claims.Aud != Audience {
		return AccessClaims{}, errors.New("access token audience mismatch")
	}
	if now.UTC().Unix() >= claims.Exp {
		return AccessClaims{}, errors.New("access token expired")
	}
	if claims.Sub == "" {
		return AccessClaims{}, errors.New("access token missing subject")
	}
	return claims, nil
}

// EntitlementClaims holds the payload of a signed termbase-entitlement+jwt.
type EntitlementClaims struct {
	Iss      string   `json:"iss"`
	Sub      string   `json:"sub"`
	Aud      string   `json:"aud"`
	Mid      string   `json:"mid"`
	DeviceID string   `json:"device_id"`
	Plan     string   `json:"plan"`
	Features []string `json:"features"`
	Iat      int64    `json:"iat"`
	Exp      int64    `json:"exp"`
}

// EntitlementResult returns both the compact JWS and parsed metadata for API serialization.
type EntitlementResult struct {
	Token     string   `json:"token"`
	Typ       string   `json:"typ"`
	Kid       string   `json:"kid"`
	Issuer    string   `json:"issuer"`
	Audience  string   `json:"audience"`
	IssuedAt  string   `json:"issued_at"`
	ExpiresAt string   `json:"expires_at"`
	Plan      string   `json:"plan"`
	Features  []string `json:"features"`
}

// IssueEntitlement mints a short-lived (<=14d) or offline-grace (<=366d) Ed25519 entitlement JWT.
func (s *Signer) IssueEntitlement(accountID, deviceID, machineIDHash, plan string, features []string, offlineGrace bool, now time.Time) (EntitlementResult, error) {
	ttl := MaxOnlineTTL
	if offlineGrace {
		ttl = MaxOfflineGraceTTL
	}
	iat := now.UTC().Truncate(time.Second)
	exp := iat.Add(ttl)
	claims := EntitlementClaims{
		Iss:      s.issuer,
		Sub:      accountID,
		Aud:      Audience,
		Mid:      machineIDHash,
		DeviceID: deviceID,
		Plan:     plan,
		Features: features,
		Iat:      iat.Unix(),
		Exp:      exp.Unix(),
	}
	token, err := s.signJWT(TokenType, claims)
	if err != nil {
		return EntitlementResult{}, err
	}
	return EntitlementResult{
		Token:     token,
		Typ:       TokenType,
		Kid:       s.kid,
		Issuer:    s.issuer,
		Audience:  Audience,
		IssuedAt:  iat.Format(time.RFC3339),
		ExpiresAt: exp.Format(time.RFC3339),
		Plan:      plan,
		Features:  features,
	}, nil
}

// VerifyDPoPProof verifies an RFC 9449 Ed25519 DPoP proof bound to method, URI, access token hash,
// and returns the verified raw Ed25519 public key bytes (32 bytes) to match against the registered device DSK.
func VerifyDPoPProof(dpopHeader, expectedMethod, expectedHTU, accessToken string, now time.Time) (ed25519.PublicKey, error) {
	parts := strings.Split(dpopHeader, ".")
	if len(parts) != 3 {
		return nil, errors.New("malformed DPoP JWS")
	}
	headerBytes, err := base64.RawURLEncoding.DecodeString(parts[0])
	if err != nil {
		return nil, errors.New("invalid DPoP header encoding")
	}
	var hdr struct {
		Typ string `json:"typ"`
		Alg string `json:"alg"`
		Jwk struct {
			Kty string `json:"kty"`
			Crv string `json:"crv"`
			X   string `json:"x"`
		} `json:"jwk"`
	}
	if err := json.Unmarshal(headerBytes, &hdr); err != nil {
		return nil, errors.New("invalid DPoP header JSON")
	}
	if hdr.Typ != "dpop+jwt" || hdr.Alg != "EdDSA" || hdr.Jwk.Kty != "OKP" || hdr.Jwk.Crv != "Ed25519" {
		return nil, errors.New("DPoP header must specify typ=dpop+jwt alg=EdDSA Ed25519 jwk")
	}
	pubBytes, err := base64.RawURLEncoding.DecodeString(hdr.Jwk.X)
	if err != nil || len(pubBytes) != ed25519.PublicKeySize {
		return nil, errors.New("invalid DPoP Ed25519 public key")
	}
	sig, err := base64.RawURLEncoding.DecodeString(parts[2])
	if err != nil || len(sig) != ed25519.SignatureSize {
		return nil, errors.New("invalid DPoP signature encoding")
	}
	signingInput := parts[0] + "." + parts[1]
	pub := ed25519.PublicKey(pubBytes)
	if !ed25519.Verify(pub, []byte(signingInput), sig) {
		return nil, errors.New("DPoP signature verification failed")
	}

	payloadBytes, err := base64.RawURLEncoding.DecodeString(parts[1])
	if err != nil {
		return nil, errors.New("invalid DPoP payload encoding")
	}
	var claims struct {
		HTM string `json:"htm"`
		HTU string `json:"htu"`
		JTI string `json:"jti"`
		IAT int64  `json:"iat"`
		ATH string `json:"ath"`
	}
	if err := json.Unmarshal(payloadBytes, &claims); err != nil {
		return nil, errors.New("invalid DPoP payload JSON")
	}
	if !strings.EqualFold(claims.HTM, expectedMethod) {
		return nil, fmt.Errorf("DPoP htm mismatch: got %q want %q", claims.HTM, expectedMethod)
	}
	if claims.HTU != expectedHTU {
		return nil, fmt.Errorf("DPoP htu mismatch: got %q want %q", claims.HTU, expectedHTU)
	}
	if claims.JTI == "" {
		return nil, errors.New("DPoP missing jti")
	}
	skew := now.UTC().Unix() - claims.IAT
	if skew < -300 || skew > 300 {
		return nil, errors.New("DPoP iat outside 5-minute freshness window")
	}
	if accessToken != "" {
		sum := sha256.Sum256([]byte(accessToken))
		wantATH := base64.RawURLEncoding.EncodeToString(sum[:])
		if claims.ATH != wantATH {
			return nil, errors.New("DPoP ath access token binding mismatch")
		}
	}
	return pub, nil
}

func (s *Signer) signJWT(typ string, claims any) (string, error) {
	header := map[string]string{
		"alg": "EdDSA",
		"typ": typ,
		"kid": s.kid,
	}
	hJSON, err := json.Marshal(header)
	if err != nil {
		return "", err
	}
	pJSON, err := json.Marshal(claims)
	if err != nil {
		return "", err
	}
	signingInput := base64.RawURLEncoding.EncodeToString(hJSON) + "." + base64.RawURLEncoding.EncodeToString(pJSON)
	sig := ed25519.Sign(s.priv, []byte(signingInput))
	return signingInput + "." + base64.RawURLEncoding.EncodeToString(sig), nil
}

func (s *Signer) verifyJWT(token, expectedTyp string, out any) error {
	parts := strings.Split(token, ".")
	if len(parts) != 3 {
		return errors.New("malformed JWT")
	}
	hBytes, err := base64.RawURLEncoding.DecodeString(parts[0])
	if err != nil {
		return errors.New("invalid JWT header")
	}
	var hdr struct {
		Alg string `json:"alg"`
		Typ string `json:"typ"`
		Kid string `json:"kid"`
	}
	if err := json.Unmarshal(hBytes, &hdr); err != nil {
		return errors.New("invalid JWT header JSON")
	}
	if hdr.Alg != "EdDSA" || hdr.Typ != expectedTyp {
		return fmt.Errorf("unexpected JWT alg=%q typ=%q", hdr.Alg, hdr.Typ)
	}
	sig, err := base64.RawURLEncoding.DecodeString(parts[2])
	if err != nil || len(sig) != ed25519.SignatureSize {
		return errors.New("invalid JWT signature")
	}
	if !ed25519.Verify(s.pub, []byte(parts[0]+"."+parts[1]), sig) {
		return errors.New("invalid JWT signature")
	}
	pBytes, err := base64.RawURLEncoding.DecodeString(parts[1])
	if err != nil {
		return errors.New("invalid JWT payload")
	}
	return json.Unmarshal(pBytes, out)
}

func decodeBase64Flexible(raw string) ([]byte, error) {
	if b, err := base64.RawURLEncoding.DecodeString(raw); err == nil {
		return b, nil
	}
	return base64.StdEncoding.DecodeString(raw)
}
