package identity

import (
	"context"
	"errors"
	"fmt"
	"net"
	"net/url"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"
)

// LinkedServer represents a secondary/self-hosted TermBase server saved to the user's primary account.
// It stores only bookmark metadata (origin, label, personal-vault preference) — never credentials or tokens.
type LinkedServer struct {
	ID                   string `json:"id"`
	Origin               string `json:"origin"`
	Label                string `json:"label"`
	IncludePersonalVault bool   `json:"include_personal_vault"`
	CreatedAt            string `json:"created_at"`
	UpdatedAt            string `json:"updated_at"`
}

// NormalizeServerOrigin validates and canonicalizes a self-hosted TermBase server URL into
// `scheme://host[:port]` (no path/query/fragment/credentials) and returns a default display label.
// HTTPS is always allowed; plain HTTP is permitted for loopback and RFC1918/private LAN hosts.
func NormalizeServerOrigin(raw string) (origin string, defaultLabel string, err error) {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" || len(trimmed) > 512 {
		return "", "", fmt.Errorf("%w: server URL is required", ErrInvalidInput)
	}
	if !strings.Contains(trimmed, "://") {
		trimmed = "https://" + trimmed
	}
	u, parseErr := url.Parse(trimmed)
	if parseErr != nil {
		return "", "", fmt.Errorf("%w: invalid server URL: %v", ErrInvalidInput, parseErr)
	}
	scheme := strings.ToLower(u.Scheme)
	if scheme != "https" && scheme != "http" {
		return "", "", fmt.Errorf("%w: server URL must use https:// (or http:// for private LAN/loopback)", ErrInvalidInput)
	}
	if u.User != nil {
		return "", "", fmt.Errorf("%w: server URL must not contain embedded credentials", ErrInvalidInput)
	}
	host := strings.ToLower(strings.TrimSpace(u.Hostname()))
	if host == "" {
		return "", "", fmt.Errorf("%w: server URL must include a hostname", ErrInvalidInput)
	}
	if scheme == "http" && !isPrivateOrLocalHost(host) {
		return "", "", fmt.Errorf("%w: public servers must use https://", ErrInvalidInput)
	}
	port := u.Port()
	if (scheme == "https" && port == "443") || (scheme == "http" && port == "80") {
		port = ""
	}
	hostPort := host
	if strings.Contains(host, ":") {
		hostPort = "[" + host + "]"
	}
	if port != "" {
		hostPort = hostPort + ":" + port
	}
	canonical := scheme + "://" + hostPort
	return canonical, host, nil
}

func isPrivateOrLocalHost(host string) bool {
	if host == "localhost" || strings.HasSuffix(host, ".localhost") ||
		strings.HasSuffix(host, ".local") || strings.HasSuffix(host, ".internal") ||
		strings.HasSuffix(host, ".lan") || strings.HasSuffix(host, ".home.arpa") {
		return true
	}
	ip := net.ParseIP(host)
	if ip == nil {
		return false
	}
	return ip.IsLoopback() || ip.IsPrivate() || ip.IsLinkLocalUnicast()
}

// ListLinkedServers returns all self-hosted/secondary servers saved to accountID in creation order.
func (s *Store) ListLinkedServers(ctx context.Context, accountID string) ([]LinkedServer, error) {
	if s == nil || s.pool == nil {
		return []LinkedServer{}, nil
	}
	rows, err := s.pool.Query(ctx, `
		SELECT id::text, origin, label, include_personal_vault, created_at, updated_at
		FROM account_linked_servers
		WHERE account_id = $1::uuid
		ORDER BY created_at ASC
	`, accountID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	out := make([]LinkedServer, 0)
	for rows.Next() {
		var ls LinkedServer
		var createdAt, updatedAt time.Time
		if err := rows.Scan(&ls.ID, &ls.Origin, &ls.Label, &ls.IncludePersonalVault, &createdAt, &updatedAt); err != nil {
			return nil, err
		}
		ls.CreatedAt = createdAt.UTC().Format(time.RFC3339)
		ls.UpdatedAt = updatedAt.UTC().Format(time.RFC3339)
		out = append(out, ls)
	}
	return out, rows.Err()
}

// UpsertLinkedServer saves (or updates by normalized origin) a linked self-hosted server on accountID.
func (s *Store) UpsertLinkedServer(ctx context.Context, accountID, rawOrigin, rawLabel string, includePersonalVault bool) (LinkedServer, error) {
	origin, defaultLabel, err := NormalizeServerOrigin(rawOrigin)
	if err != nil {
		return LinkedServer{}, err
	}
	label := strings.TrimSpace(rawLabel)
	if label == "" {
		label = defaultLabel
	}
	if len(label) > 120 || strings.ContainsRune(label, 0) {
		return LinkedServer{}, fmt.Errorf("%w: server label must be <= 120 characters", ErrInvalidInput)
	}

	var ls LinkedServer
	var createdAt, updatedAt time.Time
	err = s.pool.QueryRow(ctx, `
		INSERT INTO account_linked_servers (account_id, origin, label, include_personal_vault)
		VALUES ($1::uuid, $2, $3, $4)
		ON CONFLICT (account_id, origin) DO UPDATE
		SET label = EXCLUDED.label,
		    include_personal_vault = EXCLUDED.include_personal_vault,
		    updated_at = now()
		RETURNING id::text, origin, label, include_personal_vault, created_at, updated_at
	`, accountID, origin, label, includePersonalVault).Scan(
		&ls.ID, &ls.Origin, &ls.Label, &ls.IncludePersonalVault, &createdAt, &updatedAt,
	)
	if err != nil {
		return LinkedServer{}, err
	}
	ls.CreatedAt = createdAt.UTC().Format(time.RFC3339)
	ls.UpdatedAt = updatedAt.UTC().Format(time.RFC3339)
	return ls, nil
}

// UpdateLinkedServer updates label and/or personal vault preference for an existing linked server.
func (s *Store) UpdateLinkedServer(ctx context.Context, accountID, serverID string, label *string, includePersonalVault *bool) (LinkedServer, error) {
	var cur LinkedServer
	var createdAt, updatedAt time.Time
	err := s.pool.QueryRow(ctx, `
		SELECT id::text, origin, label, include_personal_vault, created_at, updated_at
		FROM account_linked_servers
		WHERE id = $1::uuid AND account_id = $2::uuid
	`, serverID, accountID).Scan(&cur.ID, &cur.Origin, &cur.Label, &cur.IncludePersonalVault, &createdAt, &updatedAt)
	if errors.Is(err, pgx.ErrNoRows) {
		return LinkedServer{}, ErrNotFound
	}
	if err != nil {
		return LinkedServer{}, err
	}
	if label != nil {
		clean := strings.TrimSpace(*label)
		if clean == "" || len(clean) > 120 || strings.ContainsRune(clean, 0) {
			return LinkedServer{}, fmt.Errorf("%w: server label must be 1..120 characters", ErrInvalidInput)
		}
		cur.Label = clean
	}
	if includePersonalVault != nil {
		cur.IncludePersonalVault = *includePersonalVault
	}
	err = s.pool.QueryRow(ctx, `
		UPDATE account_linked_servers
		SET label = $1, include_personal_vault = $2, updated_at = now()
		WHERE id = $3::uuid AND account_id = $4::uuid
		RETURNING updated_at
	`, cur.Label, cur.IncludePersonalVault, serverID, accountID).Scan(&updatedAt)
	if err != nil {
		return LinkedServer{}, err
	}
	cur.CreatedAt = createdAt.UTC().Format(time.RFC3339)
	cur.UpdatedAt = updatedAt.UTC().Format(time.RFC3339)
	return cur, nil
}

// DeleteLinkedServer removes a linked self-hosted server from accountID.
func (s *Store) DeleteLinkedServer(ctx context.Context, accountID, serverID string) error {
	tag, err := s.pool.Exec(ctx, `
		DELETE FROM account_linked_servers
		WHERE id = $1::uuid AND account_id = $2::uuid
	`, serverID, accountID)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return ErrNotFound
	}
	return nil
}
