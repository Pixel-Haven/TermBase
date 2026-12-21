package passkey

import (
	"bytes"
	"crypto/ed25519"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"testing"
)

func cborUint(major byte, n uint64) []byte {
	switch {
	case n < 24:
		return []byte{(major << 5) | byte(n)}
	case n <= 0xff:
		return []byte{(major << 5) | 24, byte(n)}
	default:
		var b [3]byte
		b[0] = (major << 5) | 25
		binary.BigEndian.PutUint16(b[1:], uint16(n))
		return b[:]
	}
}

func cborInt(v int64) []byte {
	if v >= 0 {
		return cborUint(0, uint64(v))
	}
	return cborUint(1, uint64(-1-v))
}

func cborBytes(b []byte) []byte { return append(cborUint(2, uint64(len(b))), b...) }
func cborText(s string) []byte  { return append(cborUint(3, uint64(len(s))), []byte(s)...) }

func TestEdDSARegistrationAndAssertionRoundTrip(t *testing.T) {
	pub, priv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatalf("GenerateKey: %v", err)
	}

	// COSE OKP Ed25519: {1: 1, 3: -8, -1: 6, -2: pub}
	var cose bytes.Buffer
	cose.Write(cborUint(5, 4))
	cose.Write(cborInt(1))
	cose.Write(cborInt(1))
	cose.Write(cborInt(3))
	cose.Write(cborInt(COSEAlgEdDSA))
	cose.Write(cborInt(-1))
	cose.Write(cborInt(6))
	cose.Write(cborInt(-2))
	cose.Write(cborBytes(pub))

	rpID := "termbase.app"
	rpHash := sha256.Sum256([]byte(rpID))
	credID := []byte("tb-passkey-cred-123456")

	var authData bytes.Buffer
	authData.Write(rpHash[:])
	authData.WriteByte(flagUP | flagUV | flagAT)
	_ = binary.Write(&authData, binary.BigEndian, uint32(1))
	authData.Write(make([]byte, 16))
	_ = binary.Write(&authData, binary.BigEndian, uint16(len(credID)))
	authData.Write(credID)
	authData.Write(cose.Bytes())

	var attObj bytes.Buffer
	attObj.Write(cborUint(5, 2))
	attObj.Write(cborText("fmt"))
	attObj.Write(cborText("none"))
	attObj.Write(cborText("authData"))
	attObj.Write(cborBytes(authData.Bytes()))

	allowed := []string{"https://account.termbase.app", "https://api.termbase.app"}
	regCD, _ := json.Marshal(map[string]any{
		"type":      "webauthn.create",
		"challenge": "chal-reg-1",
		"origin":    "https://account.termbase.app",
	})
	parsed, err := VerifyRegistrationResponse(
		rpID, allowed, "chal-reg-1",
		base64.RawURLEncoding.EncodeToString(regCD),
		base64.RawURLEncoding.EncodeToString(attObj.Bytes()),
	)
	if err != nil {
		t.Fatalf("VerifyRegistrationResponse: %v", err)
	}
	if parsed.Algorithm != COSEAlgEdDSA || !parsed.UserVerified {
		t.Fatalf("unexpected attestation: alg=%d uv=%v", parsed.Algorithm, parsed.UserVerified)
	}

	authCD, _ := json.Marshal(map[string]any{
		"type":      "webauthn.get",
		"challenge": "chal-auth-2",
		"origin":    "https://api.termbase.app",
	})
	var aData bytes.Buffer
	aData.Write(rpHash[:])
	aData.WriteByte(flagUP | flagUV)
	_ = binary.Write(&aData, binary.BigEndian, uint32(5))

	cdHash := sha256.Sum256(authCD)
	signed := append(append([]byte{}, aData.Bytes()...), cdHash[:]...)
	sig := ed25519.Sign(priv, signed)

	cnt, uv, err := VerifyAssertionResponse(
		rpID, allowed, "chal-auth-2",
		parsed.PublicKeySPKI, parsed.Algorithm,
		base64.RawURLEncoding.EncodeToString(authCD),
		base64.RawURLEncoding.EncodeToString(aData.Bytes()),
		base64.RawURLEncoding.EncodeToString(sig),
	)
	if err != nil || cnt != 5 || !uv {
		t.Fatalf("VerifyAssertionResponse failed: err=%v cnt=%d uv=%v", err, cnt, uv)
	}
}
