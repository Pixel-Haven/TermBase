// Package ai provides the optional rate-limited Cloudflare Workers AI daily free relay
// for the Inline AI Shell Composer (zero prompt persistence or logging; disabled by default
// in PROFILE=selfhosted).
package ai

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"sync"
	"time"

	"github.com/Pixel-Haven/TermBase/cloud/internal/config"
)

// DefaultModel is the default Cloudflare Workers AI instruct model used when enabled.
const DefaultModel = "@cf/qwen/qwen2.5-coder-32b-instruct"

// ErrQuotaExceeded is returned when an account exhausts its daily free completions.
var ErrQuotaExceeded = errors.New("daily free AI quota exceeded")

// CompleteRequest is the request payload for POST /v2/ai/free-complete.
type CompleteRequest struct {
	Prompt      string  `json:"prompt"`
	TargetOS    string  `json:"target_os"`
	Shell       string  `json:"shell"`
	ContextHint *string `json:"context_hint"`
}

// CompleteResponse is the response payload for POST /v2/ai/free-complete.
type CompleteResponse struct {
	Command        string `json:"command"`
	Explanation    string `json:"explanation"`
	RiskHint       string `json:"risk_hint"`
	Model          string `json:"model"`
	QuotaRemaining int    `json:"quota_remaining"`
	QuotaLimit     int    `json:"quota_limit"`
	QuotaResetsAt  string `json:"quota_resets_at"`
}

type quotaBucket struct {
	day   string
	count int
}

// Relay forwards stateless completions to Cloudflare Workers AI with zero prompt logging or persistence.
type Relay struct {
	cfg        config.Config
	httpClient *http.Client
	mu         sync.Mutex
	quotas     map[string]quotaBucket
}

// NewRelay creates a Cloudflare Workers AI Relay.
func NewRelay(cfg config.Config, client *http.Client) *Relay {
	if client == nil {
		client = &http.Client{Timeout: 20 * time.Second}
	}
	return &Relay{
		cfg:        cfg,
		httpClient: client,
		quotas:     make(map[string]quotaBucket),
	}
}

// Complete evaluates quota and calls Cloudflare Workers AI without storing or logging prompts.
func (r *Relay) Complete(ctx context.Context, accountID string, req CompleteRequest) (CompleteResponse, int, error) {
	if len(req.Prompt) == 0 || len(req.Prompt) > 2000 {
		return CompleteResponse{}, 0, errors.New("prompt must be 1..2000 characters")
	}

	now := time.Now().UTC()
	dayKey := now.Format("2006-01-02")
	nextReset := time.Date(now.Year(), now.Month(), now.Day()+1, 0, 0, 0, 0, time.UTC)
	retryAfter := max(int(time.Until(nextReset).Seconds()), 1)

	limit := r.cfg.CFAIDailyLimit
	if limit <= 0 {
		limit = 20
	}

	r.mu.Lock()
	b := r.quotas[accountID]
	if b.day != dayKey {
		b = quotaBucket{day: dayKey, count: 0}
	}
	if b.count >= limit {
		r.mu.Unlock()
		return CompleteResponse{}, retryAfter, ErrQuotaExceeded
	}
	b.count++
	remaining := limit - b.count
	r.quotas[accountID] = b
	r.mu.Unlock()

	model := r.cfg.CFAIModel
	if model == "" {
		model = DefaultModel
	}
	endpoint := fmt.Sprintf("https://api.cloudflare.com/client/v4/accounts/%s/ai/run/%s", r.cfg.CFAIAccountID, model)
	bodyBytes, err := json.Marshal(map[string]any{
		"messages": []map[string]string{
			{"role": "system", "content": `Return strict JSON {"command":"...","explanation":"...","risk_hint":"read_only|mutating|destructive"} for a single shell command.`},
			{"role": "user", "content": req.Prompt},
		},
	})
	if err != nil {
		return CompleteResponse{}, 0, err
	}

	httpReq, err := http.NewRequestWithContext(ctx, http.MethodPost, endpoint, bytes.NewReader(bodyBytes))
	if err != nil {
		return CompleteResponse{}, 0, err
	}
	httpReq.Header.Set("Authorization", "Bearer "+r.cfg.CFAIApiToken)
	httpReq.Header.Set("Content-Type", "application/json")

	resp, err := r.httpClient.Do(httpReq)
	if err != nil {
		return CompleteResponse{}, 0, fmt.Errorf("cloudflare workers ai upstream error: %w", err)
	}
	defer func() { _ = resp.Body.Close() }()
	rawResp, err := io.ReadAll(io.LimitReader(resp.Body, 128*1024))
	if err != nil || resp.StatusCode >= 400 {
		return CompleteResponse{}, 0, fmt.Errorf("cloudflare workers ai returned HTTP %d", resp.StatusCode)
	}

	var cfResp struct {
		Result struct {
			Response string `json:"response"`
		} `json:"result"`
	}
	_ = json.Unmarshal(rawResp, &cfResp)

	var parsed struct {
		Command     string `json:"command"`
		Explanation string `json:"explanation"`
		RiskHint    string `json:"risk_hint"`
	}
	if err := json.Unmarshal([]byte(cfResp.Result.Response), &parsed); err != nil || parsed.Command == "" {
		parsed.Command = cfResp.Result.Response
		parsed.Explanation = "Generated shell command suggestion."
		parsed.RiskHint = "mutating"
	}

	return CompleteResponse{
		Command:        parsed.Command,
		Explanation:    parsed.Explanation,
		RiskHint:       parsed.RiskHint,
		Model:          model,
		QuotaRemaining: remaining,
		QuotaLimit:     limit,
		QuotaResetsAt:  nextReset.Format(time.RFC3339),
	}, 0, nil
}
