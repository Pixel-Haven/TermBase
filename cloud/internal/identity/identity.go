// Package identity manages accounts, personal vault scope provisioning, and self-hosted owner bootstrap.
package identity

import (
	"context"
	"errors"
	"fmt"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"
)

// Account represents a TermBase user account backed by PostgreSQL 18 uuidv7() primary keys.
type Account struct {
	ID            string    `json:"account_id"`
	Email         string    `json:"email"`
	DisplayName   string    `json:"display_name"`
	EmailVerified bool      `json:"email_verified"`
	CreatedAt     time.Time `json:"-"`
}

// Store manages user accounts and identity bindings.
type Store struct {
	pool *pgxpool.Pool
}

// NewStore creates an identity Store backed by pool.
func NewStore(pool *pgxpool.Pool) *Store {
	return &Store{pool: pool}
}

// EnsureAccount finds an existing account by email or creates a new verified account
// along with its personal E2EE sync scope atomically.
func (s *Store) EnsureAccount(ctx context.Context, email, displayName string) (Account, error) {
	email = strings.ToLower(strings.TrimSpace(email))
	displayName = strings.TrimSpace(displayName)
	if email == "" || !strings.Contains(email, "@") {
		return Account{}, errors.New("valid email is required")
	}
	if displayName == "" {
		displayName = strings.Split(email, "@")[0]
	}

	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return Account{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var acc Account
	var verifiedAt *time.Time
	err = tx.QueryRow(ctx, `
		INSERT INTO accounts (email, display_name, email_verified_at)
		VALUES ($1, $2, now())
		ON CONFLICT (email) DO UPDATE SET display_name = EXCLUDED.display_name
		RETURNING id::text, email, display_name, email_verified_at, created_at
	`, email, displayName).Scan(&acc.ID, &acc.Email, &acc.DisplayName, &verifiedAt, &acc.CreatedAt)
	if err != nil {
		return Account{}, fmt.Errorf("upsert account: %w", err)
	}
	acc.EmailVerified = verifiedAt != nil

	if _, err := tx.Exec(ctx, `
		INSERT INTO sync_scopes (scope_type, owner_id)
		VALUES ('personal', $1::uuid)
		ON CONFLICT (scope_type, owner_id) DO NOTHING
	`, acc.ID); err != nil {
		return Account{}, fmt.Errorf("ensure personal sync scope: %w", err)
	}

	if err := tx.Commit(ctx); err != nil {
		return Account{}, err
	}
	return acc, nil
}

// GetByID fetches an account by UUID.
func (s *Store) GetByID(ctx context.Context, id string) (Account, error) {
	var acc Account
	var verifiedAt *time.Time
	err := s.pool.QueryRow(ctx, `
		SELECT id::text, email, display_name, email_verified_at, created_at
		FROM accounts
		WHERE id = $1::uuid AND locked_at IS NULL
	`, id).Scan(&acc.ID, &acc.Email, &acc.DisplayName, &verifiedAt, &acc.CreatedAt)
	if errors.Is(err, pgx.ErrNoRows) {
		return Account{}, errors.New("account not found")
	}
	if err != nil {
		return Account{}, err
	}
	acc.EmailVerified = verifiedAt != nil
	return acc, nil
}

// BootstrapOwner claims or provisions the initial owner account and default Organization
// for air-gapped PROFILE=selfhosted installations (`termbase-cloud bootstrap`).
func (s *Store) BootstrapOwner(ctx context.Context, email, displayName, orgName, orgSlug string) (Account, string, error) {
	acc, err := s.EnsureAccount(ctx, email, displayName)
	if err != nil {
		return Account{}, "", err
	}
	if strings.TrimSpace(orgName) == "" {
		orgName = "Default Organization"
	}
	if strings.TrimSpace(orgSlug) == "" {
		orgSlug = "default-org"
	}

	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return Account{}, "", err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var orgID string
	err = tx.QueryRow(ctx, `
		INSERT INTO organizations (name, slug, seat_limit)
		VALUES ($1, $2, 1000)
		ON CONFLICT (slug) DO UPDATE SET name = EXCLUDED.name
		RETURNING id::text
	`, orgName, strings.ToLower(strings.TrimSpace(orgSlug))).Scan(&orgID)
	if err != nil {
		return Account{}, "", fmt.Errorf("bootstrap org: %w", err)
	}

	if _, err := tx.Exec(ctx, `
		INSERT INTO org_members (organization_id, account_id, role, has_seat)
		VALUES ($1::uuid, $2::uuid, 'owner', TRUE)
		ON CONFLICT (organization_id, account_id) DO UPDATE SET role = 'owner'
	`, orgID, acc.ID); err != nil {
		return Account{}, "", fmt.Errorf("bootstrap org owner: %w", err)
	}

	if _, err := tx.Exec(ctx, `
		INSERT INTO sync_scopes (scope_type, owner_id)
		VALUES ('org', $1::uuid)
		ON CONFLICT (scope_type, owner_id) DO NOTHING
	`, orgID); err != nil {
		return Account{}, "", fmt.Errorf("bootstrap org sync scope: %w", err)
	}

	if err := tx.Commit(ctx); err != nil {
		return Account{}, "", err
	}
	return acc, orgID, nil
}
