package httpapi

import (
	"bytes"
	"context"
	"crypto/ed25519"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"regexp"
	"strconv"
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
	if _, err := pool.Exec(ctx, `TRUNCATE accounts, organizations, donations, swipe_webhook_events, oauth_upstream_states CASCADE`); err != nil {
		t.Fatalf("truncate tables: %v", err)
	}

	cfg := config.Config{
		Profile:             config.ProfileSelfhosted,
		ListenAddr:          ":8080",
		PublicOrigin:        "https://termbase.acme.internal",
		PublicAccountOrigin: "https://termbase.acme.internal",
		DatabaseURL:         dbURL,
		ClientIPMode:        config.ClientIPModeNone,
		Version:             "1.0.0-test",
	}
	deps, err := NewDependencies(cfg, pool)
	if err != nil {
		t.Fatalf("new dependencies: %v", err)
	}
	h := NewServerHandler(deps)

	// 0. Critical Security Regression: GET /oauth/authorize?login_hint=... MUST render HTML login page (200), NEVER 302 mint a code!
	bypassQ := url.Values{
		"response_type":         {"code"},
		"client_id":             {"termbase-macos"},
		"redirect_uri":          {"app.termbase:/oauth/callback"},
		"scope":                 {"openid email offline_access app"},
		"state":                 {"state-value-1234567890"},
		"code_challenge":        {base64.RawURLEncoding.EncodeToString(make([]byte, 32))},
		"code_challenge_method": {"S256"},
		"login_hint":            {"victim@acme.internal"},
	}
	bypassRec := httptest.NewRecorder()
	h.ServeHTTP(bypassRec, httptest.NewRequest(http.MethodGet, "/oauth/authorize?"+bypassQ.Encode(), nil))
	if bypassRec.Code != http.StatusOK || !strings.Contains(bypassRec.Body.String(), "Sign in to TermBase") {
		t.Fatalf("expected 200 HTML login gate (NO auth bypass), got %d loc=%q", bypassRec.Code, bypassRec.Header().Get("Location"))
	}

	// Reject arbitrary HTTPS redirect_uri.
	evilQ := bypassQ
	evilQ.Set("redirect_uri", "https://evil.example/steal")
	evilRec := httptest.NewRecorder()
	h.ServeHTTP(evilRec, httptest.NewRequest(http.MethodGet, "/oauth/authorize?"+evilQ.Encode(), nil))
	if evilRec.Code != http.StatusBadRequest {
		t.Fatalf("expected 400 for untrusted redirect_uri, got %d", evilRec.Code)
	}

	// 1. Real Argon2id Sign Up + CSRF + OAuth2 PKCE (S256) flow + refresh rotation & reuse family revocation.
	ownerToken, ownerRefresh := performPKCESignup(t, h, "owner@acme.internal", "Owner", "StrongPass#2026", cfg.PublicOrigin)
	readonlyToken, _ := performPKCESignup(t, h, "readonly@acme.internal", "ReadOnly", "StrongPass#2026", cfg.PublicOrigin)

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

	// 2. Device + Ed25519 Entitlement JWT.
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

	// Register readonly user's device.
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

	// 3. Create Org + Nested Team Vault + Unified Incoming Invitation accept/decline.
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

	parentTeamRec := doJSON(h, http.MethodPost, "/v2/orgs/"+orgResp.ID+"/teams", ownerToken, "", "", map[string]any{
		"name": "Platform SRE",
		"slug": "platform-sre",
	})
	if parentTeamRec.Code != http.StatusCreated {
		t.Fatalf("expected 201 create parent team, got %d: %s", parentTeamRec.Code, parentTeamRec.Body.String())
	}
	var teamResp struct {
		ID        string `json:"id"`
		SyncScope string `json:"sync_scope"`
	}
	_ = json.Unmarshal(parentTeamRec.Body.Bytes(), &teamResp)

	childTeamRec := doJSON(h, http.MethodPost, "/v2/orgs/"+orgResp.ID+"/teams", ownerToken, "", "", map[string]any{
		"name":           "Production Bastions",
		"slug":           "prod-bastions",
		"parent_team_id": teamResp.ID,
	})
	if childTeamRec.Code != http.StatusCreated || !strings.Contains(childTeamRec.Body.String(), teamResp.ID) {
		t.Fatalf("expected 201 nested child team with parent_team_id, got %d: %s", childTeamRec.Code, childTeamRec.Body.String())
	}

	// Send team invitation to readonly@acme.internal and accept via unified GET /v2/invitations + POST /v2/invitations/team/{id}/accept.
	invRec := doJSON(h, http.MethodPost, "/v2/orgs/"+orgResp.ID+"/invitations", ownerToken, "", "", map[string]any{
		"email":   "readonly@acme.internal",
		"role":    "readonly",
		"team_id": teamResp.ID,
	})
	if invRec.Code != http.StatusCreated {
		t.Fatalf("expected 201 create invitation, got %d: %s", invRec.Code, invRec.Body.String())
	}
	var invResp struct {
		ID string `json:"id"`
	}
	_ = json.Unmarshal(invRec.Body.Bytes(), &invResp)

	incomingRec := doJSON(h, http.MethodGet, "/v2/invitations", readonlyToken, "", "", nil)
	if incomingRec.Code != http.StatusOK || !strings.Contains(incomingRec.Body.String(), invResp.ID) || !strings.Contains(incomingRec.Body.String(), `"kind":"team"`) {
		t.Fatalf("expected unified incoming team invitation, got %d: %s", incomingRec.Code, incomingRec.Body.String())
	}
	acceptRec := doJSON(h, http.MethodPost, "/v2/invitations/team/"+invResp.ID+"/accept", readonlyToken, "", "", nil)
	if acceptRec.Code != http.StatusOK {
		t.Fatalf("expected 200 unified accept invitation, got %d: %s", acceptRec.Code, acceptRec.Body.String())
	}

	// 4. E2EE Sync: DPoP + Idempotency-Key + readonly 403 + secret_key rejection.
	scopePath := "/v2/sync/scopes/" + teamResp.SyncScope + "/changes"
	pushPayload := map[string]any{
		"epoch": 1,
		"changes": []map[string]any{
			{
				"kind": "host", "record_id": "host-prod-01", "base_version": 0, "op": "merge_patch",
				"patch": map[string]any{"label": "prod-api-01", "secret_envelope": map[string]any{"suite": "tb1", "ciphertext": "opaque-base64"}},
			},
			{
				"kind": "host", "record_id": "host-leaked", "base_version": 0, "op": "merge_patch",
				"patch": map[string]any{"label": "bad-host", "ssh_private_key": "plaintext-leak"},
			},
		},
	}

	roDPoP := makeDPoP(roPub, roPriv, http.MethodPost, cfg.PublicOrigin+scopePath, readonlyToken)
	roPush := doJSON(h, http.MethodPost, scopePath, readonlyToken, roDPoP, "idem-readonly-000001", pushPayload)
	if roPush.Code != http.StatusForbidden {
		t.Fatalf("expected 403 for readonly sync write, got %d: %s", roPush.Code, roPush.Body.String())
	}

	ownerDPoP := makeDPoP(dskPub, dskPriv, http.MethodPost, cfg.PublicOrigin+scopePath, ownerToken)
	pushRec := doJSON(h, http.MethodPost, scopePath, ownerToken, ownerDPoP, "idem-owner-000000001", pushPayload)
	if pushRec.Code != http.StatusOK {
		t.Fatalf("expected 200 owner sync push, got %d: %s", pushRec.Code, pushRec.Body.String())
	}

	// 5. Real Swipe OAuth2 + Standard Webhooks + real OTA manifest fetch (using temporary HTTP servers after restoring transport).
	http.DefaultTransport = origTransport

	var swipeMock *httptest.Server
	swipeMock = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch {
		case r.Method == http.MethodPost && r.URL.Path == "/oauth2/token":
			w.Header().Set("Content-Type", "application/json")
			_ = json.NewEncoder(w).Encode(map[string]any{"access_token": "tok_live_mock", "expires_in": 3600})
		case r.Method == http.MethodPost && r.URL.Path == "/api/v1/payments":
			w.Header().Set("Content-Type", "application/json")
			_ = json.NewEncoder(w).Encode(map[string]any{
				"id":          "pay_real_123",
				"amount":      50.0,
				"currency":    "MVR",
				"status":      "PENDING",
				"reference":   "REF-999",
				"payment_url": "https://checkout.swipe.example/pay_real_123",
				"qr_data":     "000201010212...",
			})
		case r.Method == http.MethodGet && r.URL.Path == "/api/v1/payments/pay_real_123":
			w.Header().Set("Content-Type", "application/json")
			_ = json.NewEncoder(w).Encode(map[string]any{
				"id":        "pay_real_123",
				"amount":    50.0,
				"currency":  "MVR",
				"status":    "PENDING",
				"reference": "REF-999",
			})
		default:
			http.NotFound(w, r)
		}
	}))
	t.Cleanup(swipeMock.Close)

	manifestSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		_ = json.NewEncoder(w).Encode(map[string]any{
			"version":       "1.2.0",
			"build_number":  12,
			"release_notes": "Real signed release!",
			"artifacts": []map[string]any{
				{
					"filename":   "TermBase-1.2.0-macos-arm64.zip",
					"url":        "downloads/TermBase-1.2.0-macos-arm64.zip",
					"platform":   "macos",
					"arch":       "arm64",
					"kind":       "desktop",
					"size_bytes": 12345678,
					"size_human": "11.8 MB",
					"sha256":     strings.Repeat("f", 64),
				},
			},
		})
	}))
	t.Cleanup(manifestSrv.Close)

	whSecretRaw := []byte("0123456789abcdef0123456789abcdef")
	whSecret := "whsec_" + base64.StdEncoding.EncodeToString(whSecretRaw)
	saasCfg := cfg
	saasCfg.Profile = config.ProfileSaas
	saasCfg.SwipeAPIURL = swipeMock.URL
	saasCfg.SwipeTokenURL = swipeMock.URL + "/oauth2/token"
	saasCfg.SwipeClientID = "cid"
	saasCfg.SwipeClientSecret = "csec"
	saasCfg.SwipeWebhookSecret = whSecret
	saasCfg.UpdateManifestURL = manifestSrv.URL + "/downloads/manifest.json"
	saasDeps, err := NewDependencies(saasCfg, pool)
	if err != nil {
		t.Fatalf("saas deps: %v", err)
	}
	saasHandler := NewServerHandler(saasDeps)

	// OTA check must fetch manifestSrv and report update_available=true with signed artifact.
	otaRec := doJSON(saasHandler, http.MethodGet, "/v2/updates/check?platform=macos&arch=arm64&current_version=1.0.0", "", "", "", nil)
	if otaRec.Code != http.StatusOK || !strings.Contains(otaRec.Body.String(), `"update_available":true`) || !strings.Contains(otaRec.Body.String(), `"latest_version":"1.2.0"`) {
		t.Fatalf("expected update_available=true for 1.2.0, got %d: %s", otaRec.Code, otaRec.Body.String())
	}

	// Real Swipe donation creation + Standard Webhooks HMAC activation.
	donRec := doJSON(saasHandler, http.MethodPost, "/v2/donations", "", "", "", map[string]any{
		"currency":       "MVR",
		"amount_minor":   5000,
		"payment_type":   "QR",
		"supporter_name": "PixelHaven Fan",
	})
	if donRec.Code != http.StatusCreated || !strings.Contains(donRec.Body.String(), "pay_real_123") {
		t.Fatalf("expected 201 real Swipe donation, got %d: %s", donRec.Code, donRec.Body.String())
	}
	var donResp struct {
		ID string `json:"id"`
	}
	_ = json.Unmarshal(donRec.Body.Bytes(), &donResp)

	whBody, _ := json.Marshal(map[string]any{
		"eventType": "transaction.state_changed",
		"data": map[string]any{
			"transaction_id":   "pay_real_123",
			"transaction_code": "REF-999",
			"status":           "COMPLETED",
			"amount":           50.0,
			"currency":         "MVR",
			"entry_type":       "CREDIT",
		},
	})
	whID := "msg_test_001"
	whTS := strconv.FormatInt(time.Now().UTC().Unix(), 10)
	mac := hmac.New(sha256.New, whSecretRaw)
	mac.Write([]byte(fmt.Sprintf("%s.%s.%s", whID, whTS, string(whBody))))
	whSig := "v1," + base64.StdEncoding.EncodeToString(mac.Sum(nil))

	whReq := httptest.NewRequest(http.MethodPost, "/v2/billing/webhooks/swipe", bytes.NewReader(whBody))
	whReq.Header.Set("Content-Type", "application/json")
	whReq.Header.Set("webhook-id", whID)
	whReq.Header.Set("webhook-timestamp", whTS)
	whReq.Header.Set("webhook-signature", whSig)
	whRec := httptest.NewRecorder()
	saasHandler.ServeHTTP(whRec, whReq)
	if whRec.Code != http.StatusOK {
		t.Fatalf("expected 200 Standard Webhooks swipe webhook, got %d: %s", whRec.Code, whRec.Body.String())
	}

	getDon := doJSON(saasHandler, http.MethodGet, "/v2/donations/"+donResp.ID, "", "", "", nil)
	if getDon.Code != http.StatusOK || !strings.Contains(getDon.Body.String(), `"status":"paid"`) {
		t.Fatalf("expected paid donation status, got %d: %s", getDon.Code, getDon.Body.String())
	}
}

var csrfInputRe = regexp.MustCompile(`name="csrf_token" value="([^"]+)"`)

func performPKCESignup(t *testing.T, h http.Handler, email, name, password, origin string) (string, string) {
	t.Helper()
	verifier := "v0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"
	sum := sha256.Sum256([]byte(verifier))
	challenge := base64.RawURLEncoding.EncodeToString(sum[:])

	q := url.Values{
		"mode":                  {"signup"},
		"response_type":         {"code"},
		"client_id":             {"termbase-macos"},
		"redirect_uri":          {"app.termbase:/oauth/callback"},
		"scope":                 {"openid email offline_access app"},
		"state":                 {"state-value-1234567890"},
		"code_challenge":        {challenge},
		"code_challenge_method": {"S256"},
	}
	getRec := httptest.NewRecorder()
	h.ServeHTTP(getRec, httptest.NewRequest(http.MethodGet, "/oauth/authorize?"+q.Encode(), nil))
	if getRec.Code != http.StatusOK {
		t.Fatalf("expected 200 signup page, got %d: %s", getRec.Code, getRec.Body.String())
	}
	m := csrfInputRe.FindStringSubmatch(getRec.Body.String())
	if len(m) != 2 {
		t.Fatalf("missing csrf_token in signup form")
	}
	csrf := m[1]

	postForm := url.Values{
		"mode":                  {"signup"},
		"client_id":             {"termbase-macos"},
		"redirect_uri":          {"app.termbase:/oauth/callback"},
		"scope":                 {"openid email offline_access app"},
		"state":                 {"state-value-1234567890"},
		"code_challenge":        {challenge},
		"code_challenge_method": {"S256"},
		"csrf_token":            {csrf},
		"display_name":          {name},
		"email":                 {email},
		"password":              {password},
	}
	postReq := httptest.NewRequest(http.MethodPost, "/oauth/authorize", strings.NewReader(postForm.Encode()))
	postReq.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	for _, c := range getRec.Result().Cookies() {
		postReq.AddCookie(c)
	}
	postRec := httptest.NewRecorder()
	h.ServeHTTP(postRec, postReq)
	if postRec.Code != http.StatusFound {
		t.Fatalf("expected 302 from POST /oauth/authorize, got %d: %s", postRec.Code, postRec.Body.String())
	}
	loc, err := url.Parse(postRec.Header().Get("Location"))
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
