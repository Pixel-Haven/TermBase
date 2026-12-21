package problem

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"
)

func TestWriteSetsRFC9457ContentTypeAndRetryAfter(t *testing.T) {
	t.Parallel()

	retry := 30
	rec := httptest.NewRecorder()
	Write(rec, Details{
		Status:            http.StatusTooManyRequests,
		Detail:            "daily AI quota exceeded",
		Instance:          "/v2/ai/free-complete",
		Code:              "rate_limited",
		RetryAfterSeconds: &retry,
	})

	if rec.Code != http.StatusTooManyRequests {
		t.Fatalf("expected 429, got %d", rec.Code)
	}
	if got := rec.Header().Get("Content-Type"); got != ContentType {
		t.Fatalf("expected Content-Type %q, got %q", ContentType, got)
	}
	if got := rec.Header().Get("Retry-After"); got != "30" {
		t.Fatalf("expected Retry-After 30, got %q", got)
	}

	var decoded Details
	if err := json.Unmarshal(rec.Body.Bytes(), &decoded); err != nil {
		t.Fatalf("failed to decode JSON: %v", err)
	}
	if decoded.Code != "rate_limited" || decoded.Type != "https://termbase.app/problems/rate_limited" {
		t.Fatalf("unexpected decoded problem: %+v", decoded)
	}
}
