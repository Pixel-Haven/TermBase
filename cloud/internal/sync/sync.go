// Package sync implements the Zero-Knowledge E2EE Sync Engine (/v2/sync/*) with OCC,
// RFC 7396 merge patches, 24h Idempotency-Key replay, DPoP enforcement, RBAC enforcement,
// and server-side plaintext secret-key rejection.
package sync

import (
	"context"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"maps"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/Pixel-Haven/TermBase/cloud/internal/orgs"
	"github.com/Pixel-Haven/TermBase/cloud/internal/vaults"
)

const (
	// MaxBatchItems is the maximum records accepted per POST /v2/sync/scopes/{scope}/changes call.
	MaxBatchItems = 500
	// MaxRecordBytes is the maximum byte ceiling per single synced record (256 KiB).
	MaxRecordBytes = 256 * 1024
	// MaxRequestBytes is the maximum HTTP body ceiling per sync push request (4 MiB).
	MaxRequestBytes = 4 * 1024 * 1024
	// DefaultPollInterval is the recommended background sync poll cadence.
	DefaultPollInterval = 60 * time.Second
	// IdempotencyTTL is the server-side retention duration for Idempotency-Key records.
	IdempotencyTTL = 24 * time.Hour
)

// SecretEnvelopeField is the only field allowed to carry encrypted credential payloads.
const SecretEnvelopeField = "secret_envelope"

// Domain errors mapped to canonical HTTP & RFC 9457 status codes.
var (
	ErrForbiddenScope      = errors.New("not authorized for sync scope")
	ErrReadonlyScope       = errors.New("readonly role cannot mutate vault")
	ErrCursorExpired       = errors.New("cursor_expired")
	ErrIdempotencyConflict = errors.New("idempotency key reused with different request payload")
	ErrEpochMismatch       = errors.New("sync epoch mismatch")
)

var allowedKinds = []string{
	"host",
	"group",
	"keychain_item",
	"tunnel_rule",
	"snippet",
	"workspace",
	"known_host",
	"vault_key_wrap",
	"key_ring_entry",
	"device_approval",
	"recovery_blob",
	"session_log_meta",
}

var forbiddenPlaintextKeyFragments = []string{
	"password",
	"private_key",
	"passphrase",
	"secret",
	"token",
	"pem",
}

// ContainsForbiddenPlaintextSecretKey inspects a JSON patch map recursively (excluding
// opaque encrypted secret_envelope objects) for plaintext credential-like key names.
func ContainsForbiddenPlaintextSecretKey(fields map[string]any) (string, bool) {
	for k, v := range fields {
		lower := strings.ToLower(k)
		if lower == SecretEnvelopeField {
			continue
		}
		for _, frag := range forbiddenPlaintextKeyFragments {
			if strings.Contains(lower, frag) {
				return k, true
			}
		}
		if nested, ok := v.(map[string]any); ok {
			if badKey, found := ContainsForbiddenPlaintextSecretKey(nested); found {
				return k + "." + badKey, true
			}
		}
	}
	return "", false
}

// Limits describes the protocol payload ceilings returned by GET /v2/sync/scopes.
type Limits struct {
	MaxBatchItems         int `json:"max_batch_items"`
	MaxRecordBytes        int `json:"max_record_bytes"`
	MaxRequestBytes       int `json:"max_request_bytes"`
	PollIntervalSeconds   int `json:"poll_interval_seconds"`
	IdempotencyTTLSeconds int `json:"idempotency_ttl_seconds"`
}

// DefaultLimits returns canonical protocol limits matching core/openapi/v2.openapi.json.
func DefaultLimits() Limits {
	return Limits{
		MaxBatchItems:         MaxBatchItems,
		MaxRecordBytes:        MaxRecordBytes,
		MaxRequestBytes:       MaxRequestBytes,
		PollIntervalSeconds:   int(DefaultPollInterval.Seconds()),
		IdempotencyTTLSeconds: int(IdempotencyTTL.Seconds()),
	}
}

// ScopeDescriptor represents an authorized vault sync scope in GET /v2/sync/scopes.
type ScopeDescriptor struct {
	Scope                    string        `json:"scope"`
	DisplayName              string        `json:"display_name,omitempty"`
	OrganizationID           string        `json:"organization_id,omitempty"`
	OrganizationName         string        `json:"organization_name,omitempty"`
	TeamID                   string        `json:"team_id,omitempty"`
	TeamName                 string        `json:"team_name,omitempty"`
	Slug                     string        `json:"slug,omitempty"`
	Role                     orgs.Role     `json:"role"`
	Epoch                    int64         `json:"epoch"`
	Horizon                  int64         `json:"horizon"`
	Policy                   vaults.Policy `json:"policy"`
	Stopped                  bool          `json:"stopped"`
	VaultKeyRotationRequired bool          `json:"vault_key_rotation_required"`
}

// ScopesResponse is returned by GET /v2/sync/scopes.
type ScopesResponse struct {
	Scopes []ScopeDescriptor `json:"scopes"`
	Limits Limits            `json:"limits"`
}

// Record represents a synced E2EE record or tombstone.
type Record struct {
	Kind          string         `json:"kind"`
	RecordID      string         `json:"record_id"`
	Version       int64          `json:"version"`
	Revision      int64          `json:"revision"`
	Deleted       bool           `json:"deleted"`
	Fields        map[string]any `json:"fields"`
	UpdatedBy     *string        `json:"updated_by"`
	UpdatedDevice *string        `json:"updated_device"`
	UpdatedAt     string         `json:"updated_at"`
}

// ChangesPageResponse is returned by GET /v2/sync/scopes/{scope}/changes.
type ChangesPageResponse struct {
	Scope   string   `json:"scope"`
	Epoch   int64    `json:"epoch"`
	Horizon int64    `json:"horizon"`
	Cursor  *string  `json:"cursor"`
	HasMore bool     `json:"has_more"`
	Records []Record `json:"records"`
}

// PushChange describes a single record mutation inside POST /v2/sync/scopes/{scope}/changes.
type PushChange struct {
	Kind        string         `json:"kind"`
	RecordID    string         `json:"record_id"`
	BaseVersion int64          `json:"base_version"`
	Op          string         `json:"op"`
	Patch       map[string]any `json:"patch"`
}

// PushRequest is the JSON request body for POST /v2/sync/scopes/{scope}/changes.
type PushRequest struct {
	Epoch   int64        `json:"epoch"`
	Changes []PushChange `json:"changes"`
}

// PushItemResult reports per-item outcome (applied | conflict | rejected).
type PushItemResult struct {
	Kind     string  `json:"kind"`
	RecordID string  `json:"record_id"`
	Status   string  `json:"status"`
	Version  *int64  `json:"version,omitempty"`
	Revision *int64  `json:"revision,omitempty"`
	Reason   *string `json:"reason,omitempty"`
	Current  *Record `json:"current,omitempty"`
}

// PushResponse is returned by POST /v2/sync/scopes/{scope}/changes.
type PushResponse struct {
	Scope   string           `json:"scope"`
	Epoch   int64            `json:"epoch"`
	Horizon int64            `json:"horizon"`
	Results []PushItemResult `json:"results"`
}

// StoppedResponse is returned by PUT /v2/sync/scopes/{scope}/stopped.
type StoppedResponse struct {
	Scope     string `json:"scope"`
	Stopped   bool   `json:"stopped"`
	Reason    string `json:"reason"`
	StoppedAt string `json:"stopped_at"`
}

type resolvedScope struct {
	ScopeDBID     string
	WireScope     string
	ScopeType     string
	Role          orgs.Role
	Epoch         int64
	EpochRevision int64
	HeadRevision  int64
	Policy        vaults.Policy
}

// Engine executes PostgreSQL 18 backed E2EE vault sync operations.
type Engine struct {
	pool *pgxpool.Pool
}

// NewEngine constructs a sync Engine.
func NewEngine(pool *pgxpool.Pool) *Engine {
	return &Engine{pool: pool}
}

// ListScopes returns all vault scopes accessible to accountID plus a deterministic ETag.
func (e *Engine) ListScopes(ctx context.Context, accountID string) (ScopesResponse, string, error) {
	scopes := make([]ScopeDescriptor, 0)

	// 1. Personal scope
	var personalEpoch, personalHorizon int64
	var personalRot bool
	err := e.pool.QueryRow(ctx, `
		SELECT epoch, head_revision, vault_key_rotation_required
		FROM sync_scopes
		WHERE scope_type = 'personal' AND owner_id = $1::uuid
	`, accountID).Scan(&personalEpoch, &personalHorizon, &personalRot)
	if err == nil {
		scopes = append(scopes, ScopeDescriptor{
			Scope:                    "personal",
			DisplayName:              "Personal Vault",
			Role:                     orgs.RoleOwner,
			Epoch:                    personalEpoch,
			Horizon:                  personalHorizon,
			Policy:                   vaults.Policy{KeySync: true, HookSync: true, SessionLogSync: true},
			Stopped:                  false,
			VaultKeyRotationRequired: personalRot,
		})
	}

	// 2. Organization scopes
	orgRows, err := e.pool.Query(ctx, `
		SELECT s.owner_id::text, o.name, o.slug, m.role, s.epoch, s.head_revision, o.policy_json, s.vault_key_rotation_required,
		       EXISTS(SELECT 1 FROM sync_stopped_states st WHERE st.scope_id = s.id)
		FROM sync_scopes s
		JOIN organizations o ON o.id = s.owner_id
		JOIN org_members m ON m.organization_id = o.id
		WHERE s.scope_type = 'org' AND m.account_id = $1::uuid
		ORDER BY o.created_at ASC
	`, accountID)
	if err != nil {
		return ScopesResponse{}, "", err
	}
	for orgRows.Next() {
		var ownerID, orgName, orgSlug, roleStr string
		var epoch, horizon int64
		var polBytes []byte
		var rot, stopped bool
		if err := orgRows.Scan(&ownerID, &orgName, &orgSlug, &roleStr, &epoch, &horizon, &polBytes, &rot, &stopped); err != nil {
			orgRows.Close()
			return ScopesResponse{}, "", err
		}
		var pol vaults.Policy
		_ = json.Unmarshal(polBytes, &pol)
		scopes = append(scopes, ScopeDescriptor{
			Scope:                    "org:" + ownerID,
			DisplayName:              orgName,
			OrganizationID:           ownerID,
			OrganizationName:         orgName,
			Slug:                     orgSlug,
			Role:                     orgs.Role(roleStr),
			Epoch:                    epoch,
			Horizon:                  horizon,
			Policy:                   pol,
			Stopped:                  stopped,
			VaultKeyRotationRequired: rot,
		})
	}
	orgRows.Close()

	// 3. Team scopes
	teamRows, err := e.pool.Query(ctx, `
		SELECT s.owner_id::text, t.name, t.slug, o.id::text, o.name, tm.role, s.epoch, s.head_revision, o.policy_json, s.vault_key_rotation_required,
		       EXISTS(SELECT 1 FROM sync_stopped_states st WHERE st.scope_id = s.id)
		FROM sync_scopes s
		JOIN teams t ON t.id = s.owner_id
		JOIN organizations o ON o.id = t.organization_id
		JOIN team_members tm ON tm.team_id = t.id
		WHERE s.scope_type = 'team' AND tm.account_id = $1::uuid
		ORDER BY t.created_at ASC
	`, accountID)
	if err != nil {
		return ScopesResponse{}, "", err
	}
	for teamRows.Next() {
		var ownerID, teamName, teamSlug, orgID, orgName, roleStr string
		var epoch, horizon int64
		var polBytes []byte
		var rot, stopped bool
		if err := teamRows.Scan(&ownerID, &teamName, &teamSlug, &orgID, &orgName, &roleStr, &epoch, &horizon, &polBytes, &rot, &stopped); err != nil {
			teamRows.Close()
			return ScopesResponse{}, "", err
		}
		var pol vaults.Policy
		_ = json.Unmarshal(polBytes, &pol)
		scopes = append(scopes, ScopeDescriptor{
			Scope:                    "team:" + ownerID,
			DisplayName:              orgName + " / " + teamName,
			OrganizationID:           orgID,
			OrganizationName:         orgName,
			TeamID:                   ownerID,
			TeamName:                 teamName,
			Slug:                     teamSlug,
			Role:                     orgs.Role(roleStr),
			Epoch:                    epoch,
			Horizon:                  horizon,
			Policy:                   pol,
			Stopped:                  stopped,
			VaultKeyRotationRequired: rot,
		})
	}
	teamRows.Close()

	resp := ScopesResponse{
		Scopes: scopes,
		Limits: DefaultLimits(),
	}
	raw, _ := json.Marshal(resp)
	sum := sha256.Sum256(raw)
	etag := `"` + hex.EncodeToString(sum[:16]) + `"`
	return resp, etag, nil
}

// ScopeRecipient represents an active registered device authorized to receive a Vault Key wrap
// for a given Personal, Organization, or Team sync scope (public keys only — zero secrets).
type ScopeRecipient struct {
	AccountID       string `json:"account_id"`
	DeviceID        string `json:"device_id"`
	KeyDeviceID     string `json:"key_device_id"`
	Platform        string `json:"platform"`
	Name            string `json:"name"`
	DSKPublicKeyB64 string `json:"dsk_public_key_b64"`
	DEKPublicKeyB64 string `json:"dek_public_key_b64"`
}

// ListScopeRecipients returns all non-revoked registered devices belonging to accounts authorized
// for wireScope (caller must already be authorized for wireScope).
func (e *Engine) ListScopeRecipients(ctx context.Context, accountID, wireScope string) ([]ScopeRecipient, error) {
	rs, err := e.resolveScope(ctx, accountID, wireScope)
	if err != nil {
		return nil, err
	}

	var query string
	var arg string
	switch rs.ScopeType {
	case "personal":
		query = `
			SELECT account_id::text, id::text, key_device_id::text, platform, name, dsk_public_key_b64, dek_public_key_b64
			FROM devices
			WHERE account_id = $1::uuid AND revoked_at IS NULL
			ORDER BY last_seen_at DESC
		`
		arg = accountID
	case "org":
		orgID := strings.TrimPrefix(wireScope, "org:")
		query = `
			SELECT d.account_id::text, d.id::text, d.key_device_id::text, d.platform, d.name, d.dsk_public_key_b64, d.dek_public_key_b64
			FROM devices d
			JOIN org_members m ON m.account_id = d.account_id
			WHERE m.organization_id = $1::uuid AND d.revoked_at IS NULL
			ORDER BY d.last_seen_at DESC
		`
		arg = orgID
	case "team":
		teamID := strings.TrimPrefix(wireScope, "team:")
		query = `
			SELECT DISTINCT d.account_id::text, d.id::text, d.key_device_id::text, d.platform, d.name, d.dsk_public_key_b64, d.dek_public_key_b64
			FROM devices d
			WHERE d.revoked_at IS NULL
			  AND (
				d.account_id IN (SELECT account_id FROM team_members WHERE team_id = $1::uuid)
				OR d.account_id IN (
					SELECT m.account_id FROM org_members m
					JOIN teams t ON t.organization_id = m.organization_id
					WHERE t.id = $1::uuid AND m.role IN ('owner', 'admin')
				)
			  )
			ORDER BY d.account_id::text, d.key_device_id::text
		`
		arg = teamID
	default:
		return nil, ErrForbiddenScope
	}

	rows, err := e.pool.Query(ctx, query, arg)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	out := make([]ScopeRecipient, 0)
	for rows.Next() {
		var r ScopeRecipient
		if err := rows.Scan(&r.AccountID, &r.DeviceID, &r.KeyDeviceID, &r.Platform, &r.Name, &r.DSKPublicKeyB64, &r.DEKPublicKeyB64); err != nil {
			return nil, err
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

// PullChanges returns a consistent paged snapshot (empty cursor) or monotonic revision delta.
func (e *Engine) PullChanges(ctx context.Context, accountID, wireScope, cursor string, limit int) (ChangesPageResponse, error) {
	if limit <= 0 || limit > MaxBatchItems {
		limit = 200
	}
	rs, err := e.resolveScope(ctx, accountID, wireScope)
	if err != nil {
		return ChangesPageResponse{}, err
	}

	var afterRevision int64
	if cursor != "" {
		curEpoch, curRev, err := decodeCursor(cursor)
		if err != nil || curEpoch != rs.Epoch || curRev < rs.EpochRevision || curRev > rs.HeadRevision {
			return ChangesPageResponse{}, ErrCursorExpired
		}
		afterRevision = curRev
	}

	rows, err := e.pool.Query(ctx, `
		SELECT kind, record_id, version, revision, fields, deleted_at, updated_by::text, updated_device::text, updated_at
		FROM sync_records
		WHERE scope_id = $1::uuid AND revision > $2 AND revision <= $3
		ORDER BY revision ASC
		LIMIT $4
	`, rs.ScopeDBID, afterRevision, rs.HeadRevision, limit+1)
	if err != nil {
		return ChangesPageResponse{}, err
	}
	defer rows.Close()

	records := make([]Record, 0)
	for rows.Next() {
		rec, err := scanRecord(rows)
		if err != nil {
			return ChangesPageResponse{}, err
		}
		records = append(records, rec)
	}
	if err := rows.Err(); err != nil {
		return ChangesPageResponse{}, err
	}

	hasMore := len(records) > limit
	if hasMore {
		records = records[:limit]
	}

	lastRev := afterRevision
	if len(records) > 0 {
		lastRev = records[len(records)-1].Revision
	} else if !hasMore {
		lastRev = rs.HeadRevision
	}
	nextCur := encodeCursor(rs.Epoch, lastRev)

	return ChangesPageResponse{
		Scope:   wireScope,
		Epoch:   rs.Epoch,
		Horizon: rs.HeadRevision,
		Cursor:  &nextCur,
		HasMore: hasMore,
		Records: records,
	}, nil
}

// PushChanges enforces RBAC, Idempotency-Key (24h), OCC, RFC 7396 merge patch, policy, and plaintext secret checks.
func (e *Engine) PushChanges(ctx context.Context, accountID, keyDeviceID, wireScope, idempotencyKey string, rawBody []byte, req PushRequest) (PushResponse, int, error) {
	rs, err := e.resolveScope(ctx, accountID, wireScope)
	if err != nil {
		return PushResponse{}, 0, err
	}
	if !rs.Role.CanWriteVault() {
		return PushResponse{}, 0, ErrReadonlyScope
	}

	sum := sha256.Sum256(rawBody)
	reqHash := hex.EncodeToString(sum[:])

	tx, err := e.pool.Begin(ctx)
	if err != nil {
		return PushResponse{}, 0, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	// Lock sync scope row to guarantee strictly monotonic revisions & serialized OCC.
	var epoch, headRev int64
	if err := tx.QueryRow(ctx, `
		SELECT epoch, head_revision FROM sync_scopes WHERE id = $1::uuid FOR UPDATE
	`, rs.ScopeDBID).Scan(&epoch, &headRev); err != nil {
		return PushResponse{}, 0, err
	}

	// Check 24h Idempotency-Key table first.
	var cachedHash string
	var cachedStatus int
	var cachedBody []byte
	var expiresAt time.Time
	err = tx.QueryRow(ctx, `
		SELECT request_sha256, status_code, response_body, expires_at
		FROM idempotency_keys
		WHERE account_id = $1::uuid AND scope_id = $2::uuid AND key = $3
	`, accountID, rs.ScopeDBID, idempotencyKey).Scan(&cachedHash, &cachedStatus, &cachedBody, &expiresAt)
	if err == nil && time.Now().UTC().Before(expiresAt) {
		if cachedHash != reqHash {
			return PushResponse{}, 0, ErrIdempotencyConflict
		}
		var replayed PushResponse
		if err := json.Unmarshal(cachedBody, &replayed); err != nil {
			return PushResponse{}, 0, err
		}
		return replayed, cachedStatus, nil
	}

	if req.Epoch != epoch {
		return PushResponse{}, 0, ErrEpochMismatch
	}

	results := make([]PushItemResult, 0, len(req.Changes))
	for _, ch := range req.Changes {
		res, nextHead, err := e.applySingleChange(ctx, tx, rs, accountID, keyDeviceID, headRev, ch)
		if err != nil {
			return PushResponse{}, 0, err
		}
		headRev = nextHead
		results = append(results, res)
	}

	if _, err := tx.Exec(ctx, `
		UPDATE sync_scopes SET head_revision = $2, updated_at = now() WHERE id = $1::uuid
	`, rs.ScopeDBID, headRev); err != nil {
		return PushResponse{}, 0, err
	}

	resp := PushResponse{
		Scope:   wireScope,
		Epoch:   epoch,
		Horizon: headRev,
		Results: results,
	}
	respBytes, err := json.Marshal(resp)
	if err != nil {
		return PushResponse{}, 0, err
	}

	if _, err := tx.Exec(ctx, `
		INSERT INTO idempotency_keys (account_id, scope_id, key, request_sha256, status_code, response_body, expires_at)
		VALUES ($1::uuid, $2::uuid, $3, $4, 200, $5::jsonb, $6)
		ON CONFLICT (account_id, scope_id, key) DO UPDATE SET
			request_sha256 = EXCLUDED.request_sha256,
			status_code = EXCLUDED.status_code,
			response_body = EXCLUDED.response_body,
			expires_at = EXCLUDED.expires_at
	`, accountID, rs.ScopeDBID, idempotencyKey, reqHash, string(respBytes), time.Now().UTC().Add(IdempotencyTTL)); err != nil {
		return PushResponse{}, 0, err
	}

	if err := tx.Commit(ctx); err != nil {
		return PushResponse{}, 0, err
	}
	return resp, 200, nil
}

// SetStopped records a device key-verification stop state on a scope.
func (e *Engine) SetStopped(ctx context.Context, accountID, keyDeviceID, wireScope, reason string) (StoppedResponse, error) {
	rs, err := e.resolveScope(ctx, accountID, wireScope)
	if err != nil {
		return StoppedResponse{}, err
	}
	now := time.Now().UTC()
	_, err = e.pool.Exec(ctx, `
		INSERT INTO sync_stopped_states (scope_id, key_device_id, reason, stopped_at)
		VALUES ($1::uuid, $2::uuid, $3, $4)
		ON CONFLICT (scope_id, key_device_id) DO UPDATE SET reason = EXCLUDED.reason, stopped_at = EXCLUDED.stopped_at
	`, rs.ScopeDBID, keyDeviceID, reason, now)
	if err != nil {
		return StoppedResponse{}, err
	}
	return StoppedResponse{
		Scope:     wireScope,
		Stopped:   true,
		Reason:    reason,
		StoppedAt: now.Format(time.RFC3339),
	}, nil
}

// ClearStopped removes a device stop state on a scope.
func (e *Engine) ClearStopped(ctx context.Context, accountID, keyDeviceID, wireScope string) error {
	rs, err := e.resolveScope(ctx, accountID, wireScope)
	if err != nil {
		return err
	}
	_, err = e.pool.Exec(ctx, `
		DELETE FROM sync_stopped_states WHERE scope_id = $1::uuid AND key_device_id = $2::uuid
	`, rs.ScopeDBID, keyDeviceID)
	return err
}

func (e *Engine) applySingleChange(ctx context.Context, tx pgx.Tx, rs resolvedScope, accountID, keyDeviceID string, headRev int64, ch PushChange) (PushItemResult, int64, error) {
	reject := func(reason string) (PushItemResult, int64, error) {
		r := reason
		return PushItemResult{
			Kind:     ch.Kind,
			RecordID: ch.RecordID,
			Status:   "rejected",
			Reason:   &r,
		}, headRev, nil
	}

	if !slices.Contains(allowedKinds, ch.Kind) {
		return reject("bad_kind")
	}
	if ch.RecordID == "" || len(ch.RecordID) > 128 {
		return reject("invalid_patch")
	}
	if ch.Op != "merge_patch" && ch.Op != "delete" {
		return reject("invalid_patch")
	}
	if ch.Op == "merge_patch" && ch.Patch == nil {
		return reject("invalid_patch")
	}

	// Enforce vault policies on org/team scopes.
	if rs.ScopeType != "personal" {
		if ch.Kind == "keychain_item" && !rs.Policy.KeySync {
			return reject("policy")
		}
		if ch.Kind == "session_log_meta" && !rs.Policy.SessionLogSync {
			return reject("policy")
		}
		if ch.Op == "merge_patch" && !rs.Policy.HookSync {
			if _, hasPre := ch.Patch["pre_connect_hook"]; hasPre {
				return reject("policy")
			}
			if _, hasPost := ch.Patch["post_disconnect_hook"]; hasPost {
				return reject("policy")
			}
		}
	}

	// Defense-in-depth: reject plaintext credential-like field names outside secret_envelope.
	if ch.Op == "merge_patch" {
		if _, leaked := ContainsForbiddenPlaintextSecretKey(ch.Patch); leaked {
			return reject("secret_key")
		}
	}

	// Load existing record (if any).
	var existingVersion, existingRevision int64
	var existingFieldsBytes []byte
	var existingDeletedAt *time.Time
	var existingUpdatedBy, existingUpdatedDevice *string
	var existingUpdatedAt time.Time
	exists := true
	err := tx.QueryRow(ctx, `
		SELECT version, revision, fields, deleted_at, updated_by::text, updated_device::text, updated_at
		FROM sync_records
		WHERE scope_id = $1::uuid AND kind = $2 AND record_id = $3
		FOR UPDATE
	`, rs.ScopeDBID, ch.Kind, ch.RecordID).Scan(
		&existingVersion, &existingRevision, &existingFieldsBytes, &existingDeletedAt,
		&existingUpdatedBy, &existingUpdatedDevice, &existingUpdatedAt,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		exists = false
	} else if err != nil {
		return PushItemResult{}, headRev, err
	}

	currentVersion := int64(0)
	if exists {
		currentVersion = existingVersion
	}

	// OCC check: base_version must match current server version.
	if ch.BaseVersion != currentVersion {
		var curRec *Record
		if exists {
			var curFields map[string]any
			if len(existingFieldsBytes) > 0 {
				_ = json.Unmarshal(existingFieldsBytes, &curFields)
			}
			curRec = &Record{
				Kind:          ch.Kind,
				RecordID:      ch.RecordID,
				Version:       existingVersion,
				Revision:      existingRevision,
				Deleted:       existingDeletedAt != nil,
				Fields:        curFields,
				UpdatedBy:     existingUpdatedBy,
				UpdatedDevice: existingUpdatedDevice,
				UpdatedAt:     existingUpdatedAt.UTC().Format(time.RFC3339),
			}
		}
		return PushItemResult{
			Kind:     ch.Kind,
			RecordID: ch.RecordID,
			Status:   "conflict",
			Current:  curRec,
		}, headRev, nil
	}

	nextVersion := currentVersion + 1
	nextRev := headRev + 1
	now := time.Now().UTC()

	if ch.Op == "delete" {
		if _, err := tx.Exec(ctx, `
			INSERT INTO sync_records (scope_id, kind, record_id, version, revision, fields, deleted_at, updated_by, updated_device, updated_at)
			VALUES ($1::uuid, $2, $3, $4, $5, NULL, $6, $7::uuid, $8::uuid, $6)
			ON CONFLICT (scope_id, kind, record_id) DO UPDATE SET
				version = EXCLUDED.version,
				revision = EXCLUDED.revision,
				fields = NULL,
				deleted_at = EXCLUDED.deleted_at,
				updated_by = EXCLUDED.updated_by,
				updated_device = EXCLUDED.updated_device,
				updated_at = EXCLUDED.updated_at
		`, rs.ScopeDBID, ch.Kind, ch.RecordID, nextVersion, nextRev, now, accountID, keyDeviceID); err != nil {
			return PushItemResult{}, headRev, err
		}
		return PushItemResult{
			Kind:     ch.Kind,
			RecordID: ch.RecordID,
			Status:   "applied",
			Version:  &nextVersion,
			Revision: &nextRev,
		}, nextRev, nil
	}

	// RFC 7396 JSON Merge Patch against existing fields.
	var baseFields map[string]any
	if exists && existingDeletedAt == nil && len(existingFieldsBytes) > 0 {
		_ = json.Unmarshal(existingFieldsBytes, &baseFields)
	}
	merged := applyRFC7396MergePatch(baseFields, ch.Patch)
	mergedBytes, err := json.Marshal(merged)
	if err != nil {
		return reject("invalid_patch")
	}
	if len(mergedBytes) > MaxRecordBytes {
		return reject("too_large")
	}

	if _, err := tx.Exec(ctx, `
		INSERT INTO sync_records (scope_id, kind, record_id, version, revision, fields, deleted_at, updated_by, updated_device, updated_at)
		VALUES ($1::uuid, $2, $3, $4, $5, $6::jsonb, NULL, $7::uuid, $8::uuid, $9)
		ON CONFLICT (scope_id, kind, record_id) DO UPDATE SET
			version = EXCLUDED.version,
			revision = EXCLUDED.revision,
			fields = EXCLUDED.fields,
			deleted_at = NULL,
			updated_by = EXCLUDED.updated_by,
			updated_device = EXCLUDED.updated_device,
			updated_at = EXCLUDED.updated_at
	`, rs.ScopeDBID, ch.Kind, ch.RecordID, nextVersion, nextRev, string(mergedBytes), accountID, keyDeviceID, now); err != nil {
		return PushItemResult{}, headRev, err
	}

	return PushItemResult{
		Kind:     ch.Kind,
		RecordID: ch.RecordID,
		Status:   "applied",
		Version:  &nextVersion,
		Revision: &nextRev,
	}, nextRev, nil
}

func (e *Engine) resolveScope(ctx context.Context, accountID, wireScope string) (resolvedScope, error) {
	if wireScope == "personal" {
		var rs resolvedScope
		err := e.pool.QueryRow(ctx, `
			SELECT id::text, epoch, epoch_revision, head_revision
			FROM sync_scopes
			WHERE scope_type = 'personal' AND owner_id = $1::uuid
		`, accountID).Scan(&rs.ScopeDBID, &rs.Epoch, &rs.EpochRevision, &rs.HeadRevision)
		if errors.Is(err, pgx.ErrNoRows) {
			return resolvedScope{}, ErrForbiddenScope
		}
		if err != nil {
			return resolvedScope{}, err
		}
		rs.WireScope = "personal"
		rs.ScopeType = "personal"
		rs.Role = orgs.RoleOwner
		rs.Policy = vaults.Policy{KeySync: true, HookSync: true, SessionLogSync: true}
		return rs, nil
	}

	if orgID, ok := strings.CutPrefix(wireScope, "org:"); ok {
		var rs resolvedScope
		var roleStr string
		var polBytes []byte
		err := e.pool.QueryRow(ctx, `
			SELECT s.id::text, m.role, s.epoch, s.epoch_revision, s.head_revision, o.policy_json
			FROM sync_scopes s
			JOIN organizations o ON o.id = s.owner_id
			JOIN org_members m ON m.organization_id = o.id
			WHERE s.scope_type = 'org' AND s.owner_id = $1::uuid AND m.account_id = $2::uuid
		`, orgID, accountID).Scan(&rs.ScopeDBID, &roleStr, &rs.Epoch, &rs.EpochRevision, &rs.HeadRevision, &polBytes)
		if errors.Is(err, pgx.ErrNoRows) {
			return resolvedScope{}, ErrForbiddenScope
		}
		if err != nil {
			return resolvedScope{}, err
		}
		rs.WireScope = wireScope
		rs.ScopeType = "org"
		rs.Role = orgs.Role(roleStr)
		_ = json.Unmarshal(polBytes, &rs.Policy)
		return rs, nil
	}

	if teamID, ok := strings.CutPrefix(wireScope, "team:"); ok {
		var rs resolvedScope
		var roleStr string
		var polBytes []byte
		err := e.pool.QueryRow(ctx, `
			SELECT s.id::text, tm.role, s.epoch, s.epoch_revision, s.head_revision, o.policy_json
			FROM sync_scopes s
			JOIN teams t ON t.id = s.owner_id
			JOIN organizations o ON o.id = t.organization_id
			JOIN team_members tm ON tm.team_id = t.id
			WHERE s.scope_type = 'team' AND s.owner_id = $1::uuid AND tm.account_id = $2::uuid
		`, teamID, accountID).Scan(&rs.ScopeDBID, &roleStr, &rs.Epoch, &rs.EpochRevision, &rs.HeadRevision, &polBytes)
		if errors.Is(err, pgx.ErrNoRows) {
			return resolvedScope{}, ErrForbiddenScope
		}
		if err != nil {
			return resolvedScope{}, err
		}
		rs.WireScope = wireScope
		rs.ScopeType = "team"
		rs.Role = orgs.Role(roleStr)
		_ = json.Unmarshal(polBytes, &rs.Policy)
		return rs, nil
	}

	return resolvedScope{}, ErrForbiddenScope
}

// applyRFC7396MergePatch implements RFC 7396 JSON Merge Patch for map objects.
func applyRFC7396MergePatch(target, patch map[string]any) map[string]any {
	out := make(map[string]any, len(target)+len(patch))
	maps.Copy(out, target)
	for k, v := range patch {
		if v == nil {
			delete(out, k)
			continue
		}
		if patchObj, ok := v.(map[string]any); ok {
			if targetObj, ok := out[k].(map[string]any); ok {
				out[k] = applyRFC7396MergePatch(targetObj, patchObj)
				continue
			}
			out[k] = applyRFC7396MergePatch(nil, patchObj)
			continue
		}
		out[k] = v
	}
	return out
}

func encodeCursor(epoch, rev int64) string {
	raw := fmt.Sprintf("%d:%d", epoch, rev)
	return base64.RawURLEncoding.EncodeToString([]byte(raw))
}

func decodeCursor(cur string) (int64, int64, error) {
	b, err := base64.RawURLEncoding.DecodeString(cur)
	if err != nil {
		return 0, 0, err
	}
	parts := strings.Split(string(b), ":")
	if len(parts) != 2 {
		return 0, 0, errors.New("malformed cursor")
	}
	epoch, err := strconv.ParseInt(parts[0], 10, 64)
	if err != nil {
		return 0, 0, err
	}
	rev, err := strconv.ParseInt(parts[1], 10, 64)
	if err != nil {
		return 0, 0, err
	}
	return epoch, rev, nil
}

func scanRecord(rows pgx.Rows) (Record, error) {
	var r Record
	var fieldsBytes []byte
	var deletedAt *time.Time
	var updatedAt time.Time
	if err := rows.Scan(
		&r.Kind, &r.RecordID, &r.Version, &r.Revision, &fieldsBytes,
		&deletedAt, &r.UpdatedBy, &r.UpdatedDevice, &updatedAt,
	); err != nil {
		return Record{}, err
	}
	r.Deleted = deletedAt != nil
	r.UpdatedAt = updatedAt.UTC().Format(time.RFC3339)
	if len(fieldsBytes) > 0 && !r.Deleted {
		_ = json.Unmarshal(fieldsBytes, &r.Fields)
	}
	return r, nil
}
