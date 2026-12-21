package httpapi

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestCanonicalOpenAPIV2Contract(t *testing.T) {
	t.Parallel()

	specPath := filepath.Join("..", "..", "..", "core", "openapi", "v2.openapi.json")
	raw, err := os.ReadFile(specPath)
	if err != nil {
		t.Fatalf("failed to read canonical OpenAPI spec at %s: %v", specPath, err)
	}

	var doc map[string]any
	if err := json.Unmarshal(raw, &doc); err != nil {
		t.Fatalf("canonical OpenAPI spec is not valid JSON: %v", err)
	}

	if got, _ := doc["openapi"].(string); got != "3.1.0" {
		t.Fatalf("expected openapi 3.1.0, got %q", got)
	}

	paths, ok := doc["paths"].(map[string]any)
	if !ok {
		t.Fatal("OpenAPI spec missing paths object")
	}

	requiredPaths := []string{
		"/healthz",
		"/readyz",
		"/.well-known/oauth-protected-resource",
		"/.well-known/openid-configuration",
		"/oauth/authorize",
		"/oauth/token",
		"/oauth/revoke",
		"/v2/me",
		"/v2/devices",
		"/v2/devices/{device_id}/entitlement",
		"/v2/entitlement-keys",
		"/v2/orgs",
		"/v2/orgs/{org_id}/teams",
		"/v2/orgs/{org_id}/audit-events",
		"/v2/sync/scopes",
		"/v2/sync/scopes/{scope}/changes",
		"/v2/sync/scopes/{scope}/stopped",
		"/v2/sync/key-device",
		"/v2/updates/check",
		"/v2/pricing",
		"/v2/billing/checkout",
		"/v2/billing/webhooks/swipe",
		"/v2/donations",
		"/v2/ai/free-complete",
	}
	for _, p := range requiredPaths {
		if _, exists := paths[p]; !exists {
			t.Errorf("canonical OpenAPI spec missing required path %q", p)
		}
	}

	// Ensure every internal $ref resolves and operationIds are unique.
	seenOpIDs := make(map[string]struct{})
	for pathKey, itemAny := range paths {
		item, ok := itemAny.(map[string]any)
		if !ok {
			t.Fatalf("path %q is not an object", pathKey)
		}
		for _, method := range []string{"get", "post", "put", "patch", "delete"} {
			opAny, exists := item[method]
			if !exists {
				continue
			}
			op, ok := opAny.(map[string]any)
			if !ok {
				t.Fatalf("operation %s %s is not an object", method, pathKey)
			}
			opID, _ := op["operationId"].(string)
			if opID == "" {
				t.Errorf("missing operationId for %s %s", method, pathKey)
				continue
			}
			if _, dup := seenOpIDs[opID]; dup {
				t.Errorf("duplicate operationId %q", opID)
			}
			seenOpIDs[opID] = struct{}{}
		}
	}

	var refs []string
	collectJSONRefs(doc, &refs)
	if len(refs) == 0 {
		t.Fatal("expected $ref references in OpenAPI document")
	}
	for _, ref := range refs {
		if !resolveJSONPointer(doc, ref) {
			t.Errorf("dangling OpenAPI $ref pointer: %s", ref)
		}
	}
}

func collectJSONRefs(node any, out *[]string) {
	switch v := node.(type) {
	case map[string]any:
		if ref, ok := v["$ref"].(string); ok {
			*out = append(*out, ref)
		}
		for _, child := range v {
			collectJSONRefs(child, out)
		}
	case []any:
		for _, child := range v {
			collectJSONRefs(child, out)
		}
	}
}

func resolveJSONPointer(root map[string]any, ref string) bool {
	if !strings.HasPrefix(ref, "#/") {
		return false
	}
	var current any = root
	for part := range strings.SplitSeq(strings.TrimPrefix(ref, "#/"), "/") {
		unescaped := strings.ReplaceAll(strings.ReplaceAll(part, "~1", "/"), "~0", "~")
		obj, ok := current.(map[string]any)
		if !ok {
			return false
		}
		next, exists := obj[unescaped]
		if !exists {
			return false
		}
		current = next
	}
	return true
}
