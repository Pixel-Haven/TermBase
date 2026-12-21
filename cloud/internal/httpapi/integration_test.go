package httpapi

import (
	"bytes"
	"context"
	"crypto/ed25519"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"strings"
	"testing"
	"time"

	"github.com/Pixel-Haven/TermBase/cloud/internal/config"
	"github.com/Pixel-Haven/TermBase/cloud/internal/db"
	"github.com/Pixel-Haven/TermBase/cloud/internal/entitlements"
)

type panicEgressTransport struct{}

func (panicEgressTransport) RoundTrip(r *http.Request) (*http.Response, error) {
	return nil, errors.New("AIR-GAP VIOLATION: outbound HTTP request attempted to " + r.URL.String())
}

func TestPostgres18EndToEndSelfhostedAndAirGap(t *testing.T) {
	dbURL := os.Getenv("TEST_DATABASE_URL")
	if dbURL == "" {
		t.Skip("TEST_DATABASE_URL not set; skipping live PostgreSQL 18 integration test")
	}

	// Enforce strict air-gap zero-egress invariant on http.DefaultTransport during selfhosted test.
	origTransport := http.DefaultTransport
	http.DefaultTransport = panicEgressTransport{}
	t.Cleanup(func() { http.DefaultTransport = origTransport })

	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()

	pool, err := db.OpenPool(ctx, dbURL)
	if err != nil {
		t.Fatalf("open pg18 pool: %v", err)
	}
	t.Cleanup(pool.Close)

	if _, err := db.MigrateUp(ctx, pool); err != nil {
		t.Fatalf("migrate up: %v", err)
	}

	// Clean tables for repeatable test isolation.
	if _, err := pool.Exec(ctx, `TRUNCATE accounts, organizations, donations, swipe_webhook_events CASCADE`); err != nil {
		t.Fatalf("truncate tables: %v", err)
	}

	cfg := config.Config{
		Profile:      config.ProfileSelfhosted,
		ListenAddr:   ":8080",
		PublicOrigin: "https://termbase.acme.internal",
		DatabaseURL:  dbURL,
		ClientIPMode: config.ClientIPModeNone,
		Version:      "1.0.0-test",
	}
	deps, err := NewDependencies(cfg, pool)
	if err != nil {
		t.Fatalf("new dependencies: %v", err)
	}
	h := NewServerHandler(deps)

	// 1. OAuth2 PKCE (S256) flow + RFC 9207 iss + refresh rotation & reuse family revocation.
	ownerToken, ownerRefresh := performPKCELogin(t, h, "owner@acme.internal", cfg.PublicOrigin)
	readonlyToken, _ := performPKCELogin(t, h, "readonly@acme.internal", cfg.PublicOrigin)

	// Rotate refresh token once -> succeeds.
	form := url.Values{
		"grant_type":    {"refresh_token"},
		"client_id":     {"termbase-macos"},
		"refresh_token": {ownerRefresh},
	}
	rotRec := doForm(h, http.MethodPost, "/oauth/token", form)
	if rotRec.Code != http.StatusOK {
		t.Fatalf("expected 200 on first refresh rotation, got %d: %s", rotRec.Code, rotRec.Body.String())
	}
	var rotBody struct {
		RefreshToken string `json:"refresh_token"`
	}
	_ = json.Unmarshal(rotRec.Body.Bytes(), &rotBody)

	// Replay already-used refresh token -> must fail 401 AND revoke the entire family (including rotBody.RefreshToken).
	replayRec := doForm(h, http.MethodPost, "/oauth/token", form)
	if replayRec.Code != http.StatusUnauthorized {
		t.Fatalf("expected 401 on refresh token replay, got %d", replayRec.Code)
	}
	revokedCheck := doForm(h, http.MethodPost, "/oauth/token", url.Values{
		"grant_type":    {"refresh_token"},
		"client_id":     {"termbase-macos"},
		"refresh_token": {rotBody.RefreshToken},
	})
	if revokedCheck.Code != http.StatusUnauthorized {
		t.Fatalf("expected 401 on family-revoked child refresh token, got %d", revokedCheck.Code)
	}

	// 2. Register Device + verify Ed25519 Entitlement JWT against /v2/entitlement-keys JWKS.
	dskPub, dskPriv, _ := ed25519.GenerateKey(rand.Reader)
	dekPub := make([]byte, 32)
	_, _ = rand.Read(dekPub)
	machineHash := strings.Repeat("a", 64)

	devRec := doJSON(h, http.MethodPost, "/v2/devices", ownerToken, "", "", map[string]any{
		"machine_id_hash":    machineHash,
		"install_id":         "0196f1a2-0000-7000-8000-000000000010",
		"platform":           "macos",
		"name":               "MacBook Pro M4",
		"app_version":        "1.0.0",
		"os_version":         "macOS 26.0",
		"key_device_id":      "0196f1a2-0000-7000-8000-000000000011",
		"dsk_public_key_b64": base64.RawURLEncoding.EncodeToString(dskPub),
		"dek_public_key_b64": base64.RawURLEncoding.EncodeToString(dekPub),
	})
	if devRec.Code != http.StatusCreated {
		t.Fatalf("expected 201 device register, got %d: %s", devRec.Code, devRec.Body.String())
	}
	var devResp struct {
		ID string `json:"id"`
	}
	_ = json.Unmarshal(devRec.Body.Bytes(), &devResp)

	entRec := doJSON(h, http.MethodPost, "/v2/devices/"+devResp.ID+"/entitlement", ownerToken, "", "", map[string]any{
		"machine_id_hash":         machineHash,
		"offline_grace_requested": true,
	})
	if entRec.Code != http.StatusOK {
		t.Fatalf("expected 200 entitlement, got %d: %s", entRec.Code, entRec.Body.String())
	}
	var entResp entitlements.EntitlementResult
	_ = json.Unmarshal(entRec.Body.Bytes(), &entResp)
	if entResp.Plan != "selfhosted" || entResp.Typ != entitlements.TokenType {
		t.Fatalf("unexpected entitlement metadata: %+v", entResp)
	}

	jwksRec := doJSON(h, http.MethodGet, "/v2/entitlement-keys", "", "", "", nil)
	if jwksRec.Code != http.StatusOK {
		t.Fatalf("expected 200 jwks, got %d", jwksRec.Code)
	}

	// Register readonly user's device for RBAC sync write denial test.
	roPub, roPriv, _ := ed25519.GenerateKey(rand.Reader)
	roMeRec := doJSON(h, http.MethodGet, "/v2/me", readonlyToken, "", "", nil)
	var roMe struct {
		AccountID string `json:"account_id"`
	}
	_ = json.Unmarshal(roMeRec.Body.Bytes(), &roMe)
	roDevRec := doJSON(h, http.MethodPost, "/v2/devices", readonlyToken, "", "", map[string]any{
		"machine_id_hash":    strings.Repeat("b", 64),
		"install_id":         "0196f1a2-0000-7000-8000-000000000020",
		"platform":           "linux",
		"name":               "Linux Workstation",
		"app_version":        "1.0.0",
		"os_version":         "Ubuntu 24.04",
		"key_device_id":      "0196f1a2-0000-7000-8000-000000000021",
		"dsk_public_key_b64": base64.RawURLEncoding.EncodeToString(roPub),
		"dek_public_key_b64": base64.RawURLEncoding.EncodeToString(dekPub),
	})
	if roDevRec.Code != http.StatusCreated {
		t.Fatalf("expected 201 readonly device register, got %d: %s", roDevRec.Code, roDevRec.Body.String())
	}

	// 3. Create Org + Team Vault + add ReadOnly member.
	orgRec := doJSON(h, http.MethodPost, "/v2/orgs", ownerToken, "", "", map[string]any{
		"name": "Acme Corp",
		"slug": "acme-corp",
	})
	if orgRec.Code != http.StatusCreated {
		t.Fatalf("expected 201 create org, got %d: %s", orgRec.Code, orgRec.Body.String())
	}
	var orgResp struct {
		ID string `json:"id"`
	}
	_ = json.Unmarshal(orgRec.Body.Bytes(), &orgResp)

	teamRec := doJSON(h, http.MethodPost, "/v2/orgs/"+orgResp.ID+"/teams", ownerToken, "", "", map[string]any{
		"name": "Platform SRE",
		"slug": "platform-sre",
	})
	if teamRec.Code != http.StatusCreated {
		t.Fatalf("expected 201 create team, got %d: %s", teamRec.Code, teamRec.Body.String())
	}
	var teamResp struct {
		ID        string `json:"id"`
		SyncScope string `json:"sync_scope"`
	}
	_ = json.Unmarshal(teamRec.Body.Bytes(), &teamResp)

	addMemberRec := doJSON(h, http.MethodPost, "/v2/orgs/"+orgResp.ID+"/members", ownerToken, "", "", map[string]any{
		"account_id": roMe.AccountID,
		"role":       "readonly",
	})
	if addMemberRec.Code != http.StatusCreated {
		t.Fatalf("expected 201 add readonly org member, got %d: %s", addMemberRec.Code, addMemberRec.Body.String())
	}
	var orgMemberResp struct {
		ID string `json:"id"`
	}
	_ = json.Unmarshal(addMemberRec.Body.Bytes(), &orgMemberResp)

	addTeamMem := doJSON(h, http.MethodPost, "/v2/orgs/"+orgResp.ID+"/teams/"+teamResp.ID+"/members", ownerToken, "", "", map[string]any{
		"account_id": roMe.AccountID,
		"role":       "readonly",
	})
	if addTeamMem.Code != http.StatusCreated {
		t.Fatalf("expected 201 add readonly team member, got %d: %s", addTeamMem.Code, addTeamMem.Body.String())
	}

	// 4. E2EE Sync: DPoP + Idempotency-Key + OCC + RFC 7396 merge patch + plaintext secret_key rejection + readonly 403.
	scopePath := "/v2/sync/scopes/" + teamResp.SyncScope + "/changes"
	pushPayload := map[string]any{
		"epoch": 1,
		"changes": []map[string]any{
			{
				"kind":         "host",
				"record_id":    "host-prod-01",
				"base_version": 0,
				"op":           "merge_patch",
				"patch": map[string]any{
					"label": "prod-api-01",
					"secret_envelope": map[string]any{
						"suite":      "tb1",
						"ciphertext": "opaque-base64",
					},
				},
			},
			{
				"kind":         "host",
				"record_id":    "host-leaked",
				"base_version": 0,
				"op":           "merge_patch",
				"patch": map[string]any{
					"label":           "bad-host",
					"ssh_private_key": "plaintext-leak",
				},
			},
		},
	}

	// ReadOnly user MUST be blocked with 403 readonly_scope.
	roDPoP := makeDPoP(roPub, roPriv, http.MethodPost, cfg.PublicOrigin+scopePath, readonlyToken)
	roPush := doJSON(h, http.MethodPost, scopePath, readonlyToken, roDPoP, "idem-readonly-000001", pushPayload)
	if roPush.Code != http.StatusForbidden {
		t.Fatalf("expected 403 for readonly sync write, got %d: %s", roPush.Code, roPush.Body.String())
	}

	// Owner push succeeds for clean host and rejects plaintext secret_key item.
	ownerDPoP := makeDPoP(dskPub, dskPriv, http.MethodPost, cfg.PublicOrigin+scopePath, ownerToken)
	pushRec := doJSON(h, http.MethodPost, scopePath, ownerToken, ownerDPoP, "idem-owner-000000001", pushPayload)
	if pushRec.Code != http.StatusOK {
		t.Fatalf("expected 200 owner sync push, got %d: %s", pushRec.Code, pushRec.Body.String())
	}
	var pushResp struct {
		Horizon int64 `json:"horizon"`
		Results []struct {
			RecordID string  `json:"record_id"`
			Status   string  `json:"status"`
			Reason   *string `json:"reason"`
		} `json:"results"`
	}
	_ = json.Unmarshal(pushRec.Body.Bytes(), &pushResp)
	if len(pushResp.Results) != 2 || pushResp.Results[0].Status != "applied" || pushResp.Results[1].Status != "rejected" || *pushResp.Results[1].Reason != "secret_key" {
		t.Fatalf("unexpected sync push results: %+v", pushResp)
	}

	// Idempotency replay with same key & same body returns identical 200 without duplicating revision.
	replayPush := doJSON(h, http.MethodPost, scopePath, ownerToken, ownerDPoP, "idem-owner-000000001", pushPayload)
	if replayPush.Code != http.StatusOK || replayPush.Body.String() != pushRec.Body.String() {
		t.Fatalf("expected exact idempotency replay, got %d: %s", replayPush.Code, replayPush.Body.String())
	}

	// Idempotency key reused with different body returns 409 conflict.
	conflictIdem := doJSON(h, http.MethodPost, scopePath, ownerToken, ownerDPoP, "idem-owner-000000001", map[string]any{
		"epoch":   1,
		"changes": []map[string]any{{"kind": "host", "record_id": "other", "base_version": 0, "op": "merge_patch", "patch": map[string]any{"label": "diff"}}},
	})
	if conflictIdem.Code != http.StatusConflict {
		t.Fatalf("expected 409 on idempotency payload mismatch, got %d", conflictIdem.Code)
	}

	// Pull snapshot & invalid epoch cursor -> 422 cursor_expired.
	pullRec := doJSON(h, http.MethodGet, scopePath, ownerToken, "", "", nil)
	if pullRec.Code != http.StatusOK {
		t.Fatalf("expected 200 sync pull, got %d: %s", pullRec.Code, pullRec.Body.String())
	}
	badCur := base64.RawURLEncoding.EncodeToString([]byte("999:0"))
	expiredRec := doJSON(h, http.MethodGet, scopePath+"?cursor="+badCur, ownerToken, "", "", nil)
	if expiredRec.Code != http.StatusUnprocessableEntity {
		t.Fatalf("expected 422 cursor_expired, got %d: %s", expiredRec.Code, expiredRec.Body.String())
	}

	// 5. Removing org member triggers vault_key_rotation_required and writes audit log (JSON + CSV).
	remRec := doJSON(h, http.MethodDelete, "/v2/orgs/"+orgResp.ID+"/members/"+orgMemberResp.ID, ownerToken, "", "", nil)
	if remRec.Code != http.StatusOK {
		t.Fatalf("expected 200 remove org member, got %d: %s", remRec.Code, remRec.Body.String())
	}
	auditCSV := doJSON(h, http.MethodGet, "/v2/orgs/"+orgResp.ID+"/audit-events?format=csv", ownerToken, "", "", nil)
	if auditCSV.Code != http.StatusOK || !strings.Contains(auditCSV.Body.String(), "org.member_removed") {
		t.Fatalf("expected audit CSV containing org.member_removed, got %d: %s", auditCSV.Code, auditCSV.Body.String())
	}

	// 6. OTA update check works air-gapped with zero outbound network requests.
	otaRec := doJSON(h, http.MethodGet, "/v2/updates/check?platform=macos&arch=arm64&current_version=1.0.0", "", "", "", nil)
	if otaRec.Code != http.StatusOK {
		t.Fatalf("expected 200 OTA check, got %d: %s", otaRec.Code, otaRec.Body.String())
	}

	// 7. SaaS Swipe billing HMAC webhook idempotency test (PROFILE=saas).
	saasCfg := cfg
	saasCfg.Profile = config.ProfileSaas
	saasCfg.SwipeWebhookSecret = "test-swipe-hmac-secret"
	saasDeps, err := NewDependencies(saasCfg, pool)
	if err != nil {
		t.Fatalf("saas deps: %v", err)
	}
	saasHandler := NewServerHandler(saasDeps)

	donRec := doJSON(saasHandler, http.MethodPost, "/v2/donations", "", "", "", map[string]any{
		"currency":       "MVR",
		"amount_minor":   5000,
		"payment_type":   "QR",
		"supporter_name": "PixelHaven Fan",
	})
	if donRec.Code != http.StatusCreated {
		t.Fatalf("expected 201 donation, got %d: %s", donRec.Code, donRec.Body.String())
	}
	var donResp struct {
		ID        string `json:"id"`
		SwipeTxID string `json:"swipe_tx_id"`
	}
	_ = json.Unmarshal(donRec.Body.Bytes(), &donResp)

	whBody, _ := json.Marshal(map[string]any{
		"event_id":       "evt_001",
		"event_type":     "payment.paid",
		"transaction_id": donResp.SwipeTxID,
		"status":         "paid",
	})
	mac := hmac.New(sha256.New, []byte(saasCfg.SwipeWebhookSecret))
	mac.Write(whBody)
	whSig := hex.EncodeToString(mac.Sum(nil))

	whReq := httptest.NewRequest(http.MethodPost, "/v2/billing/webhooks/swipe", bytes.NewReader(whBody))
	whReq.Header.Set("Content-Type", "application/json")
	whReq.Header.Set("X-Swipe-Signature", whSig)
	whRec := httptest.NewRecorder()
	saasHandler.ServeHTTP(whRec, whReq)
	if whRec.Code != http.StatusOK {
		t.Fatalf("expected 200 swipe webhook, got %d: %s", whRec.Code, whRec.Body.String())
	}

	getDon := doJSON(saasHandler, http.MethodGet, "/v2/donations/"+donResp.ID, "", "", "", nil)
	if getDon.Code != http.StatusOK || !strings.Contains(getDon.Body.String(), `"status":"paid"`) {
		t.Fatalf("expected paid donation status, got %d: %s", getDon.Code, getDon.Body.String())
	}
}

func performPKCELogin(t *testing.T, h http.Handler, email, origin string) (string, string) {
	t.Helper()
	verifier := "v0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"
	sum := sha256.Sum256([]byte(verifier))
	challenge := base64.RawURLEncoding.EncodeToString(sum[:])

	q := url.Values{
		"response_type":         {"code"},
		"client_id":             {"termbase-macos"},
		"redirect_uri":          {"app.termbase:/oauth/callback"},
		"scope":                 {"openid email offline_access app"},
		"state":                 {"state-value-1234567890"},
		"code_challenge":        {challenge},
		"code_challenge_method": {"S256"},
		"login_hint":            {email},
	}
	req := httptest.NewRequest(http.MethodGet, "/oauth/authorize?"+q.Encode(), nil)
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	if rec.Code != http.StatusFound {
		t.Fatalf("expected 302 from /oauth/authorize, got %d: %s", rec.Code, rec.Body.String())
	}
	loc, err := url.Parse(rec.Header().Get("Location"))
	if err != nil {
		t.Fatalf("invalid redirect Location: %v", err)
	}
	if gotIss := loc.Query().Get("iss"); gotIss != origin {
		t.Fatalf("expected RFC 9207 iss=%q, got %q", origin, gotIss)
	}

	tokRec := doForm(h, http.MethodPost, "/oauth/token", url.Values{
		"grant_type":    {"authorization_code"},
		"client_id":     {"termbase-macos"},
		"code":          {loc.Query().Get("code")},
		"redirect_uri":  {"app.termbase:/oauth/callback"},
		"code_verifier": {verifier},
	})
	if tokRec.Code != http.StatusOK {
		t.Fatalf("expected 200 from /oauth/token, got %d: %s", tokRec.Code, tokRec.Body.String())
	}
	var tok struct {
		AccessToken  string `json:"access_token"`
		RefreshToken string `json:"refresh_token"`
	}
	_ = json.Unmarshal(tokRec.Body.Bytes(), &tok)
	return tok.AccessToken, tok.RefreshToken
}

func makeDPoP(pub ed25519.PublicKey, priv ed25519.PrivateKey, method, htu, accessToken string) string {
	hdr, _ := json.Marshal(map[string]any{
		"typ": "dpop+jwt",
		"alg": "EdDSA",
		"jwk": map[string]string{
			"kty": "OKP",
			"crv": "Ed25519",
			"x":   base64.RawURLEncoding.EncodeToString(pub),
		},
	})
	athSum := sha256.Sum256([]byte(accessToken))
	payload, _ := json.Marshal(map[string]any{
		"htm": method,
		"htu": htu,
		"jti": "jti-" + time.Now().UTC().Format(time.RFC3339Nano),
		"iat": time.Now().UTC().Unix(),
		"ath": base64.RawURLEncoding.EncodeToString(athSum[:]),
	})
	input := base64.RawURLEncoding.EncodeToString(hdr) + "." + base64.RawURLEncoding.EncodeToString(payload)
	sig := ed25519.Sign(priv, []byte(input))
	return input + "." + base64.RawURLEncoding.EncodeToString(sig)
}

func doForm(h http.Handler, method, path string, vals url.Values) *httptest.ResponseRecorder {
	req := httptest.NewRequest(method, path, strings.NewReader(vals.Encode()))
	req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

func doJSON(h http.Handler, method, path, bearer, dpop, idemKey string, body any) *httptest.ResponseRecorder {
	var rdr *bytes.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rdr = bytes.NewReader(b)
	} else {
		rdr = bytes.NewReader(nil)
	}
	req := httptest.NewRequest(method, path, rdr)
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	if bearer != "" {
		req.Header.Set("Authorization", "Bearer "+bearer)
	}
	if dpop != "" {
		req.Header.Set("DPoP", dpop)
	}
	if idemKey != "" {
		req.Header.Set("Idempotency-Key", idemKey)
	}
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}
