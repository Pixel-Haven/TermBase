// Package audit records and exports structured compliance audit events across auth,
// vault access, RBAC membership mutations, key rotations, and device revocations.
package audit

import (
	"bytes"
	"context"
	"encoding/csv"
	"encoding/json"
	"fmt"
	"time"

	"github.com/jackc/pgx/v5/pgxpool"
)

// Event represents an immutable compliance audit log entry.
type Event struct {
	ID             string         `json:"id"`
	OrganizationID *string        `json:"organization_id"`
	ActorAccountID *string        `json:"actor_account_id"`
	ActorDeviceID  *string        `json:"actor_device_id"`
	Action         string         `json:"action"`
	TargetType     string         `json:"target_type"`
	TargetID       *string        `json:"target_id"`
	Metadata       map[string]any `json:"metadata"`
	IPAddr         *string        `json:"ip_addr"`
	CreatedAt      string         `json:"created_at"`
}

// Entry is the input struct for writing a new audit event.
type Entry struct {
	OrganizationID *string
	ActorAccountID *string
	ActorDeviceID  *string
	Action         string
	TargetType     string
	TargetID       *string
	Metadata       map[string]any
	IPAddr         *string
}

// QueryFilter controls filtering and pagination for audit queries.
type QueryFilter struct {
	OrganizationID string
	Action         string
	ActorAccountID string
	TargetType     string
	Since          *time.Time
	Until          *time.Time
	Limit          int
}

// Store persists and queries compliance audit events in PostgreSQL 18.
type Store struct {
	pool *pgxpool.Pool
}

// NewStore returns an audit Store backed by pool.
func NewStore(pool *pgxpool.Pool) *Store {
	return &Store{pool: pool}
}

// Record inserts a structured audit event into PostgreSQL 18.
func (s *Store) Record(ctx context.Context, e Entry) error {
	if s == nil || s.pool == nil {
		return nil
	}
	meta := e.Metadata
	if meta == nil {
		meta = map[string]any{}
	}
	metaJSON, err := json.Marshal(meta)
	if err != nil {
		return err
	}
	_, err = s.pool.Exec(ctx, `
		INSERT INTO audit_events (organization_id, actor_account_id, actor_device_id, action, target_type, target_id, metadata, ip_addr)
		VALUES ($1, $2, $3, $4, $5, $6, $7::jsonb, $8)
	`, e.OrganizationID, e.ActorAccountID, e.ActorDeviceID, e.Action, e.TargetType, e.TargetID, string(metaJSON), e.IPAddr)
	return err
}

// List returns compliance audit events matching filter ordered newest-first.
func (s *Store) List(ctx context.Context, f QueryFilter) ([]Event, error) {
	limit := f.Limit
	if limit <= 0 || limit > 500 {
		limit = 100
	}
	rows, err := s.pool.Query(ctx, `
		SELECT id::text, organization_id::text, actor_account_id::text, actor_device_id::text,
		       action, target_type, target_id, metadata, ip_addr, created_at
		FROM audit_events
		WHERE organization_id = $1::uuid
		  AND ($2 = '' OR action = $2)
		  AND ($3 = '' OR actor_account_id::text = $3)
		  AND ($4 = '' OR target_type = $4)
		  AND ($5::timestamptz IS NULL OR created_at >= $5)
		  AND ($6::timestamptz IS NULL OR created_at <= $6)
		ORDER BY created_at DESC, id DESC
		LIMIT $7
	`, f.OrganizationID, f.Action, f.ActorAccountID, f.TargetType, f.Since, f.Until, limit)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	events := make([]Event, 0)
	for rows.Next() {
		var ev Event
		var metaBytes []byte
		var createdAt time.Time
		if err := rows.Scan(
			&ev.ID, &ev.OrganizationID, &ev.ActorAccountID, &ev.ActorDeviceID,
			&ev.Action, &ev.TargetType, &ev.TargetID, &metaBytes, &ev.IPAddr, &createdAt,
		); err != nil {
			return nil, err
		}
		ev.CreatedAt = createdAt.UTC().Format(time.RFC3339)
		if len(metaBytes) > 0 {
			_ = json.Unmarshal(metaBytes, &ev.Metadata)
		}
		if ev.Metadata == nil {
			ev.Metadata = map[string]any{}
		}
		events = append(events, ev)
	}
	return events, rows.Err()
}

// FormatCSV renders audit events as RFC 4180 CSV for compliance export.
func FormatCSV(events []Event) ([]byte, error) {
	var buf bytes.Buffer
	w := csv.NewWriter(&buf)
	if err := w.Write([]string{"id", "created_at", "organization_id", "actor_account_id", "actor_device_id", "action", "target_type", "target_id", "ip_addr", "metadata"}); err != nil {
		return nil, err
	}
	deref := func(p *string) string {
		if p == nil {
			return ""
		}
		return *p
	}
	for _, ev := range events {
		metaJSON, _ := json.Marshal(ev.Metadata)
		if err := w.Write([]string{
			ev.ID, ev.CreatedAt, deref(ev.OrganizationID), deref(ev.ActorAccountID),
			deref(ev.ActorDeviceID), ev.Action, ev.TargetType, deref(ev.TargetID),
			deref(ev.IPAddr), string(metaJSON),
		}); err != nil {
			return nil, fmt.Errorf("write audit csv row: %w", err)
		}
	}
	w.Flush()
	return buf.Bytes(), w.Error()
}
