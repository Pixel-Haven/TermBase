// Package problem renders RFC 9457 Problem Details HTTP responses for termbase-cloud.
package problem

import (
	"encoding/json"
	"net/http"
	"strconv"
)

// ContentType is the canonical RFC 9457 media type.
const ContentType = "application/problem+json"

// Details conforms to RFC 9457 Problem Details and core/openapi/v2.openapi.json.
type Details struct {
	Type              string `json:"type"`
	Title             string `json:"title"`
	Status            int    `json:"status"`
	Detail            string `json:"detail"`
	Instance          string `json:"instance,omitempty"`
	Code              string `json:"code"`
	RetryAfterSeconds *int   `json:"retry_after_seconds,omitempty"`
}

// Write serializes an RFC 9457 Problem Details payload to w.
func Write(w http.ResponseWriter, p Details) {
	if p.Type == "" {
		p.Type = "https://termbase.app/problems/" + p.Code
	}
	if p.Title == "" {
		p.Title = http.StatusText(p.Status)
	}
	if p.RetryAfterSeconds != nil && *p.RetryAfterSeconds > 0 {
		w.Header().Set("Retry-After", strconv.Itoa(*p.RetryAfterSeconds))
	}
	w.Header().Set("Content-Type", ContentType)
	w.WriteHeader(p.Status)
	_ = json.NewEncoder(w).Encode(p)
}

// NotFound writes a canonical 404 RFC 9457 Problem Details response.
func NotFound(w http.ResponseWriter, r *http.Request, detail string) {
	Write(w, Details{
		Status:   http.StatusNotFound,
		Detail:   detail,
		Instance: r.URL.Path,
		Code:     "not_found",
	})
}

// ServiceUnavailable writes a canonical 503 RFC 9457 Problem Details response.
func ServiceUnavailable(w http.ResponseWriter, r *http.Request, code, detail string) {
	Write(w, Details{
		Status:   http.StatusServiceUnavailable,
		Detail:   detail,
		Instance: r.URL.Path,
		Code:     code,
	})
}
