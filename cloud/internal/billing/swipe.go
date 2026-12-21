package billing

import (
	"bytes"
	"context"
	"crypto/hmac"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"sync"
	"time"
)

const (
	// DefaultSwipeAPIBaseURL is the production Swipe Merchants API base URL.
	DefaultSwipeAPIBaseURL = "https://api.swipe.mv"
	// DefaultSwipeTokenURL is the production Swipe OAuth2 client_credentials token endpoint.
	DefaultSwipeTokenURL    = "https://api.swipe.mv/oauth2/token" //nolint:gosec // public OAuth2 token URL, not a credential
	webhookTimestampSkewSec = 300
	maxSwipeBodyBytes       = 256 * 1024
)

// Sentinel billing errors.
var (
	ErrGatewayNotConfigured    = errors.New("swipe payment gateway credentials are not configured")
	ErrWebhookNotConfigured    = errors.New("swipe webhook secret is not configured")
	ErrInvalidWebhookSignature = errors.New("invalid swipe webhook signature")
	ErrWebhookTimestampExpired = errors.New("swipe webhook timestamp outside replay window")
)

// SwipeConfig holds validated runtime configuration for the Swipe Merchants API.
type SwipeConfig struct {
	APIBaseURL       string
	TokenURL         string
	ClientID         string
	ClientSecret     string
	WebhookSecret    string
	MVRPerUSD        float64
	AmountMinorUnits bool
}

// Enabled reports whether Swipe OAuth2 credentials are configured.
func (c SwipeConfig) Enabled() bool {
	return strings.TrimSpace(c.ClientID) != "" && strings.TrimSpace(c.ClientSecret) != ""
}

// WebhookEnabled reports whether a Swipe webhook secret is configured.
func (c SwipeConfig) WebhookEnabled() bool {
	return strings.TrimSpace(c.WebhookSecret) != ""
}

// SwipeCreatePaymentRequest matches POST /api/v1/payments in Swipe OpenAPI 3.0.3.
type SwipeCreatePaymentRequest struct {
	Amount       float64 `json:"amount"`
	Currency     string  `json:"currency"`
	Type         string  `json:"type"`
	Description  string  `json:"description,omitempty"`
	RecipientVPA string  `json:"recipient_vpa,omitempty"`
}

// SwipePaymentResponse matches PaymentResponse in Swipe OpenAPI 3.0.3.
type SwipePaymentResponse struct {
	ID         string  `json:"id"`
	Amount     float64 `json:"amount"`
	Currency   string  `json:"currency"`
	Status     string  `json:"status"`
	Reference  string  `json:"reference,omitempty"`
	ShortCode  string  `json:"short_code,omitempty"`
	QRData     string  `json:"qr_data,omitempty"`
	PaymentURL string  `json:"payment_url,omitempty"`
	CreatedAt  string  `json:"created_at,omitempty"`
}

// SwipeTransactionItem matches TransactionItem in Swipe OpenAPI 3.0.3.
type SwipeTransactionItem struct {
	ID        string  `json:"id"`
	Reference string  `json:"reference,omitempty"`
	Amount    float64 `json:"amount"`
	Currency  string  `json:"currency"`
	Status    string  `json:"status"`
}

// SwipeWebhookEvent matches WebhookEvent in Swipe OpenAPI 3.0.3.
type SwipeWebhookEvent struct {
	EventType string           `json:"eventType"`
	Data      SwipeWebhookData `json:"data"`
}

// SwipeWebhookData matches WebhookData in Swipe OpenAPI 3.0.3.
type SwipeWebhookData struct {
	ClientID        string  `json:"client_id,omitempty"`
	TransactionID   string  `json:"transaction_id"`
	TransactionCode string  `json:"transaction_code"`
	WalletID        string  `json:"wallet_id,omitempty"`
	Type            string  `json:"type,omitempty"`
	Status          string  `json:"status"`
	Amount          float64 `json:"amount"`
	NetAmount       float64 `json:"net_amount"`
	FeeAmount       float64 `json:"fee_amount"`
	GrossAmount     float64 `json:"gross_amount"`
	Currency        string  `json:"currency"`
	EntryType       string  `json:"entry_type,omitempty"`
	SenderVPA       string  `json:"sender_vpa,omitempty"`
	RecipientVPA    string  `json:"recipient_vpa,omitempty"`
}

type swipeProblem struct {
	Type   string `json:"type"`
	Detail string `json:"detail"`
}

// SwipeClient is a thread-safe OAuth2 client for the Swipe Merchants API.
type SwipeClient struct {
	cfg        SwipeConfig
	httpClient *http.Client
	nowFn      func() time.Time

	tokenMu     sync.Mutex
	accessToken string
	tokenExpiry time.Time
}

// NewSwipeClient builds a Swipe Merchants API client.
func NewSwipeClient(cfg SwipeConfig) *SwipeClient {
	if strings.TrimSpace(cfg.APIBaseURL) == "" {
		cfg.APIBaseURL = DefaultSwipeAPIBaseURL
	}
	if strings.TrimSpace(cfg.TokenURL) == "" {
		cfg.TokenURL = strings.TrimRight(cfg.APIBaseURL, "/") + "/oauth2/token"
	}
	if cfg.MVRPerUSD <= 0 {
		cfg.MVRPerUSD = 15.42
	}
	cfg.APIBaseURL = strings.TrimRight(strings.TrimSpace(cfg.APIBaseURL), "/")
	cfg.TokenURL = strings.TrimSpace(cfg.TokenURL)
	return &SwipeClient{
		cfg:        cfg,
		httpClient: &http.Client{Timeout: 25 * time.Second},
		nowFn:      func() time.Time { return time.Now().UTC() },
	}
}

// Config returns non-secret client configuration.
func (c *SwipeClient) Config() SwipeConfig { return c.cfg }

func (c *SwipeClient) getAccessToken(ctx context.Context, forceRefresh bool) (string, error) {
	if !c.cfg.Enabled() {
		return "", ErrGatewayNotConfigured
	}
	now := c.nowFn()
	c.tokenMu.Lock()
	if !forceRefresh && c.accessToken != "" && now.Add(60*time.Second).Before(c.tokenExpiry) {
		tok := c.accessToken
		c.tokenMu.Unlock()
		return tok, nil
	}
	c.tokenMu.Unlock()

	form := url.Values{}
	form.Set("grant_type", "client_credentials")
	form.Set("client_id", c.cfg.ClientID)
	form.Set("client_secret", c.cfg.ClientSecret)
	form.Set("scope", "payments:link payments:qr payments:contact transactions:status transactions:history")

	req, err := http.NewRequestWithContext(ctx, http.MethodPost, c.cfg.TokenURL, strings.NewReader(form.Encode()))
	if err != nil {
		return "", fmt.Errorf("build swipe oauth request: %w", err)
	}
	req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	req.Header.Set("Accept", "application/json")
	req.Header.Set("User-Agent", "termbase-cloud/1.0")

	resp, err := c.httpClient.Do(req)
	if err != nil {
		return "", fmt.Errorf("swipe oauth token request failed: %w", err)
	}
	defer func() { _ = resp.Body.Close() }()

	body, err := io.ReadAll(io.LimitReader(resp.Body, maxSwipeBodyBytes))
	if err != nil {
		return "", fmt.Errorf("read swipe oauth response: %w", err)
	}
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return "", fmt.Errorf("swipe oauth failed (HTTP %d): %s", resp.StatusCode, parseSwipeError(body))
	}

	var tokResp struct {
		AccessToken string `json:"access_token"`
		ExpiresIn   int64  `json:"expires_in"`
	}
	if err := json.Unmarshal(body, &tokResp); err != nil {
		return "", fmt.Errorf("decode swipe oauth token: %w", err)
	}
	tokResp.AccessToken = strings.TrimSpace(tokResp.AccessToken)
	if tokResp.AccessToken == "" {
		return "", errors.New("swipe oauth returned empty access_token")
	}
	ttl := time.Duration(tokResp.ExpiresIn) * time.Second
	if ttl <= 0 {
		ttl = 5 * time.Minute
	}

	c.tokenMu.Lock()
	c.accessToken = tokResp.AccessToken
	c.tokenExpiry = now.Add(ttl)
	c.tokenMu.Unlock()
	return tokResp.AccessToken, nil
}

func (c *SwipeClient) doAuthJSON(ctx context.Context, method, path string, reqBody, out any) error {
	for attempt := range 2 {
		tok, err := c.getAccessToken(ctx, attempt == 1)
		if err != nil {
			return err
		}
		var reader io.Reader
		if reqBody != nil {
			raw, err := json.Marshal(reqBody)
			if err != nil {
				return fmt.Errorf("marshal swipe request: %w", err)
			}
			reader = bytes.NewReader(raw)
		}
		req, err := http.NewRequestWithContext(ctx, method, c.cfg.APIBaseURL+path, reader)
		if err != nil {
			return fmt.Errorf("build swipe request: %w", err)
		}
		req.Header.Set("Authorization", "Bearer "+tok)
		req.Header.Set("Accept", "application/json")
		req.Header.Set("User-Agent", "termbase-cloud/1.0")
		if reqBody != nil {
			req.Header.Set("Content-Type", "application/json")
		}
		resp, err := c.httpClient.Do(req)
		if err != nil {
			return fmt.Errorf("swipe api request failed: %w", err)
		}
		rawResp, readErr := io.ReadAll(io.LimitReader(resp.Body, maxSwipeBodyBytes))
		_ = resp.Body.Close()
		if readErr != nil {
			return fmt.Errorf("read swipe api response: %w", readErr)
		}
		if resp.StatusCode == http.StatusUnauthorized && attempt == 0 {
			continue
		}
		if resp.StatusCode < 200 || resp.StatusCode >= 300 {
			return fmt.Errorf("swipe api %s %s failed (HTTP %d): %s", method, path, resp.StatusCode, parseSwipeError(rawResp))
		}
		if out != nil {
			if err := json.Unmarshal(rawResp, out); err != nil {
				return fmt.Errorf("decode swipe api response: %w", err)
			}
		}
		return nil
	}
	return errors.New("swipe api authentication failed after retry")
}

// CreatePayment calls POST /api/v1/payments.
func (c *SwipeClient) CreatePayment(ctx context.Context, req SwipeCreatePaymentRequest) (SwipePaymentResponse, error) {
	wire := req
	if c.cfg.AmountMinorUnits {
		wire.Amount = math.Round(req.Amount * 100)
	} else {
		wire.Amount = math.Round(req.Amount*100) / 100
	}
	var res SwipePaymentResponse
	if err := c.doAuthJSON(ctx, http.MethodPost, "/api/v1/payments", wire, &res); err != nil {
		return SwipePaymentResponse{}, err
	}
	if c.cfg.AmountMinorUnits && res.Amount > 0 {
		res.Amount = math.Round(res.Amount) / 100
	}
	return res, nil
}

// GetPaymentStatus calls GET /api/v1/payments/{paymentId}.
func (c *SwipeClient) GetPaymentStatus(ctx context.Context, paymentID string) (SwipePaymentResponse, error) {
	var res SwipePaymentResponse
	if err := c.doAuthJSON(ctx, http.MethodGet, "/api/v1/payments/"+url.PathEscape(paymentID), nil, &res); err != nil {
		return SwipePaymentResponse{}, err
	}
	if c.cfg.AmountMinorUnits && res.Amount > 0 {
		res.Amount = math.Round(res.Amount) / 100
	}
	return res, nil
}

// GetTransactionStatus calls GET /api/v1/transactions/{reference}.
func (c *SwipeClient) GetTransactionStatus(ctx context.Context, reference string) (SwipeTransactionItem, error) {
	var res SwipeTransactionItem
	if err := c.doAuthJSON(ctx, http.MethodGet, "/api/v1/transactions/"+url.PathEscape(reference), nil, &res); err != nil {
		return SwipeTransactionItem{}, err
	}
	return res, nil
}

func parseSwipeError(raw []byte) string {
	var p swipeProblem
	if err := json.Unmarshal(raw, &p); err == nil && (p.Detail != "" || p.Type != "") {
		if p.Detail != "" {
			return fmt.Sprintf("%s: %s", p.Type, p.Detail)
		}
		return p.Type
	}
	s := strings.TrimSpace(string(raw))
	if len(s) > 200 {
		s = s[:200]
	}
	if s == "" {
		return "empty error response"
	}
	return s
}

// VerifyStandardWebhookSignature verifies Swipe's Standard Webhooks HMAC-SHA256 signature:
//
//	signed_content = "<webhook-id>.<webhook-timestamp>.<raw_body>"
//	signature      = "v1," + base64(HMAC-SHA256(key, signed_content))
func VerifyStandardWebhookSignature(secret, webhookID, webhookTimestamp, signatureHeader string, rawBody []byte, now time.Time) error {
	secret = strings.TrimSpace(secret)
	if secret == "" {
		return ErrWebhookNotConfigured
	}
	webhookID = strings.TrimSpace(webhookID)
	webhookTimestamp = strings.TrimSpace(webhookTimestamp)
	signatureHeader = strings.TrimSpace(signatureHeader)
	if webhookID == "" || webhookTimestamp == "" || signatureHeader == "" {
		return ErrInvalidWebhookSignature
	}
	tsSec, err := strconv.ParseInt(webhookTimestamp, 10, 64)
	if err != nil {
		return ErrInvalidWebhookSignature
	}
	diff := now.UTC().Unix() - tsSec
	if diff < -webhookTimestampSkewSec || diff > webhookTimestampSkewSec {
		return ErrWebhookTimestampExpired
	}
	keys := deriveWebhookCandidateKeys(secret)
	if len(keys) == 0 {
		return ErrInvalidWebhookSignature
	}

	signed := make([]byte, 0, len(webhookID)+1+len(webhookTimestamp)+1+len(rawBody))
	signed = append(signed, webhookID...)
	signed = append(signed, '.')
	signed = append(signed, webhookTimestamp...)
	signed = append(signed, '.')
	signed = append(signed, rawBody...)

	var expected [][]byte
	for _, k := range keys {
		mac := hmac.New(sha256.New, k)
		_, _ = mac.Write(signed)
		expected = append(expected, mac.Sum(nil))
	}
	for part := range strings.FieldsSeq(signatureHeader) {
		version, b64Sig, ok := strings.Cut(part, ",")
		if !ok || version != "v1" || b64Sig == "" {
			continue
		}
		cand, err := base64.StdEncoding.DecodeString(b64Sig)
		if err != nil {
			continue
		}
		for _, exp := range expected {
			if hmac.Equal(cand, exp) {
				return nil
			}
		}
	}
	return ErrInvalidWebhookSignature
}

func deriveWebhookCandidateKeys(secret string) [][]byte {
	trimmed := strings.TrimPrefix(secret, "whsec_")
	if trimmed == "" {
		return nil
	}
	var keys [][]byte
	if b, err := base64.StdEncoding.DecodeString(trimmed); err == nil && len(b) > 0 {
		keys = append(keys, b)
	}
	raw := []byte(trimmed)
	if len(keys) == 0 || !bytes.Equal(keys[0], raw) {
		keys = append(keys, raw)
	}
	return keys
}
