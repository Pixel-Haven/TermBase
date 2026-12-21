// Package identity manages accounts, Argon2id password credentials, upstream OIDC identities,
// personal vault scope provisioning, and self-hosted owner bootstrap.
package identity

import (
	"context"
	"errors"
	"fmt"
	"net/mail"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/Pixel-Haven/TermBase/cloud/internal/config"
	tbcrypto "github.com/Pixel-Haven/TermBase/cloud/internal/crypto"
)

// Sentinel errors returned by identity operations.
var (
	ErrNotFound           = errors.New("account not found")
	ErrAccountExists      = errors.New("an account with that email already exists")
	ErrAccountLocked      = errors.New("account is locked")
	ErrInvalidCredentials = errors.New("invalid email or password")
	ErrInvalidInput       = errors.New("invalid identity input")
	ErrEmailUnverified    = errors.New("verified email is required before linking an existing account")
)

// dummyArgon2Hash is verified when an account is absent to equalize Argon2id timing.
const dummyArgon2Hash = "$argon2id$v=19$m=32768,t=2,p=2$AAAAAAAAAAAAAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"

// Account represents a TermBase user account backed by PostgreSQL 18 uuidv7() primary keys.
type Account struct {
	ID            string     `json:"account_id"`
	Email         string     `json:"email"`
	DisplayName   string     `json:"display_name"`
	EmailVerified bool       `json:"email_verified"`
	IsServerAdmin bool       `json:"is_server_admin"`
	LockedAt      *time.Time `json:"-"`
	CreatedAt     time.Time  `json:"-"`
}

// Store manages user accounts, password credentials, and OIDC identity bindings.
type Store struct {
	pool *pgxpool.Pool
	cfg  config.Config
}

// NewStore creates an identity Store backed by pool.
func NewStore(pool *pgxpool.Pool) *Store {
	return &Store{pool: pool}
}

// NewStoreWithConfig creates an identity Store backed by pool and server access configuration.
func NewStoreWithConfig(pool *pgxpool.Pool, cfg config.Config) *Store {
	return &Store{pool: pool, cfg: cfg}
}

func normalizeAndValidateEmail(raw string) (string, error) {
	trimmed := strings.ToLower(strings.TrimSpace(raw))
	if trimmed == "" || len(trimmed) > 254 {
		return "", fmt.Errorf("%w: valid email is required", ErrInvalidInput)
	}
	parsed, err := mail.ParseAddress(trimmed)
	if err != nil || parsed.Name != "" || !strings.EqualFold(parsed.Address, trimmed) {
		return "", fmt.Errorf("%w: valid email is required", ErrInvalidInput)
	}
	at := strings.LastIndexByte(trimmed, '@')
	if at <= 0 || at >= len(trimmed)-1 || !strings.Contains(trimmed[at+1:], ".") {
		return "", fmt.Errorf("%w: valid email domain is required", ErrInvalidInput)
	}
	return trimmed, nil
}

// RegisterWithPassword creates a new account protected by Argon2id and provisions its personal sync scope atomically.
func (s *Store) RegisterWithPassword(ctx context.Context, email, displayName, password string) (Account, error) {
	normEmail, err := normalizeAndValidateEmail(email)
	if err != nil {
		return Account{}, err
	}
	if err := s.CheckEmailDomainAllowed(ctx, normEmail); err != nil {
		return Account{}, err
	}
	if len(password) < 10 || len(password) > 128 {
		return Account{}, fmt.Errorf("%w: password must be between 10 and 128 characters", ErrInvalidInput)
	}
	cleanName := strings.TrimSpace(displayName)
	if strings.ContainsRune(cleanName, 0) || len(cleanName) > 120 {
		return Account{}, fmt.Errorf("%w: display name must be <= 120 characters", ErrInvalidInput)
	}
	if cleanName == "" {
		cleanName = strings.SplitN(normEmail, "@", 2)[0]
	}

	pwHash, err := tbcrypto.HashPassword(password)
	if err != nil {
		return Account{}, fmt.Errorf("hash password: %w", err)
	}

	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return Account{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var existingID string
	err = tx.QueryRow(ctx, `SELECT id::text FROM accounts WHERE email = $1 FOR UPDATE`, normEmail).Scan(&existingID)
	if err == nil {
		return Account{}, ErrAccountExists
	}
	if !errors.Is(err, pgx.ErrNoRows) {
		return Account{}, fmt.Errorf("check existing account: %w", err)
	}

	var acc Account
	var verifiedAt *time.Time
	err = tx.QueryRow(ctx, `
		INSERT INTO accounts (email, display_name, email_verified_at)
		VALUES ($1, $2, now())
		RETURNING id::text, email, display_name, email_verified_at, is_server_admin, locked_at, created_at
	`, normEmail, cleanName).Scan(&acc.ID, &acc.Email, &acc.DisplayName, &verifiedAt, &acc.IsServerAdmin, &acc.LockedAt, &acc.CreatedAt)
	if err != nil {
		return Account{}, fmt.Errorf("insert account: %w", err)
	}
	acc.EmailVerified = verifiedAt != nil

	if _, err := tx.Exec(ctx, `
		INSERT INTO account_passwords (account_id, password_hash)
		VALUES ($1::uuid, $2)
	`, acc.ID, pwHash); err != nil {
		return Account{}, fmt.Errorf("store password credential: %w", err)
	}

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

// AuthenticateWithPassword verifies an email + Argon2id password with timing equalization.
func (s *Store) AuthenticateWithPassword(ctx context.Context, email, password string) (Account, error) {
	normEmail, err := normalizeAndValidateEmail(email)
	if err != nil || password == "" || len(password) > 128 {
		_ = tbcrypto.VerifyPassword(password, dummyArgon2Hash)
		return Account{}, ErrInvalidCredentials
	}

	var (
		acc        Account
		verifiedAt *time.Time
		pwHash     string
	)
	err = s.pool.QueryRow(ctx, `
		SELECT a.id::text, a.email, a.display_name, a.email_verified_at, a.is_server_admin, a.locked_at, a.created_at, p.password_hash
		FROM accounts a
		JOIN account_passwords p ON p.account_id = a.id
		WHERE a.email = $1
	`, normEmail).Scan(&acc.ID, &acc.Email, &acc.DisplayName, &verifiedAt, &acc.IsServerAdmin, &acc.LockedAt, &acc.CreatedAt, &pwHash)
	if errors.Is(err, pgx.ErrNoRows) {
		_ = tbcrypto.VerifyPassword(password, dummyArgon2Hash)
		return Account{}, ErrInvalidCredentials
	}
	if err != nil {
		return Account{}, fmt.Errorf("lookup password credential: %w", err)
	}
	if !tbcrypto.VerifyPassword(password, pwHash) {
		return Account{}, ErrInvalidCredentials
	}
	if acc.LockedAt != nil {
		return Account{}, ErrAccountLocked
	}
	if err := s.CheckEmailDomainAllowed(ctx, normEmail); err != nil {
		return Account{}, err
	}
	acc.EmailVerified = verifiedAt != nil
	return acc, nil
}

// SetPassword sets or rotates an Argon2id password credential for accountID (used by bootstrap CLI).
func (s *Store) SetPassword(ctx context.Context, accountID, password string) error {
	if len(password) < 10 || len(password) > 128 {
		return fmt.Errorf("%w: password must be between 10 and 128 characters", ErrInvalidInput)
	}
	pwHash, err := tbcrypto.HashPassword(password)
	if err != nil {
		return err
	}
	_, err = s.pool.Exec(ctx, `
		INSERT INTO account_passwords (account_id, password_hash, updated_at)
		VALUES ($1::uuid, $2, now())
		ON CONFLICT (account_id) DO UPDATE SET password_hash = EXCLUDED.password_hash, updated_at = now()
	`, accountID, pwHash)
	return err
}

// UpsertFromIdentity creates or updates an account bound to an upstream OIDC identity (e.g., Google Sign-In).
// Refuses to link an existing email unless both incoming and existing account emails are verified
// to prevent pre-account takeover attacks.
func (s *Store) UpsertFromIdentity(
	ctx context.Context,
	email, displayName, provider, issuer, subject string,
	emailVerified bool,
) (Account, error) {
	normEmail, err := normalizeAndValidateEmail(email)
	if err != nil {
		return Account{}, err
	}
	if provider != "bootstrap" {
		if err := s.CheckEmailDomainAllowed(ctx, normEmail); err != nil {
			return Account{}, err
		}
	}
	explicitName := strings.TrimSpace(displayName)
	if strings.ContainsRune(explicitName, 0) || len(explicitName) > 120 {
		return Account{}, fmt.Errorf("%w: display_name must be <= 120 characters", ErrInvalidInput)
	}
	fallbackName := explicitName
	if fallbackName == "" {
		fallbackName = strings.SplitN(normEmail, "@", 2)[0]
	}

	for range 2 {
		acc, retry, err := s.upsertFromIdentityTx(ctx, normEmail, explicitName, fallbackName, provider, issuer, subject, emailVerified)
		if err != nil {
			return Account{}, err
		}
		if !retry {
			return acc, nil
		}
	}
	return Account{}, fmt.Errorf("concurrent identity conflict for %s", normEmail)
}

func (s *Store) upsertFromIdentityTx(
	ctx context.Context,
	email, explicitName, fallbackName, provider, issuer, subject string,
	emailVerified bool,
) (Account, bool, error) {
	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return Account{}, false, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var verifiedAt *time.Time
	if emailVerified {
		now := time.Now().UTC()
		verifiedAt = &now
	}

	var boundAccountID string
	foundByIdentity := false
	if issuer != "" && subject != "" {
		err = tx.QueryRow(ctx, `
			SELECT account_id::text
			FROM account_identities
			WHERE issuer = $1 AND subject = $2
		`, issuer, subject).Scan(&boundAccountID)
		if err == nil {
			foundByIdentity = true
		} else if !errors.Is(err, pgx.ErrNoRows) {
			return Account{}, false, fmt.Errorf("lookup account identity: %w", err)
		}
	}

	var (
		acc       Account
		accVerify *time.Time
	)
	if foundByIdentity {
		err = tx.QueryRow(ctx, `
			UPDATE accounts
			SET display_name      = CASE WHEN $2 <> '' THEN $2 ELSE display_name END,
			    email_verified_at = CASE WHEN email = $4 THEN COALESCE(email_verified_at, $3) ELSE email_verified_at END,
			    updated_at        = now()
			WHERE id = $1::uuid
			RETURNING id::text, email, display_name, email_verified_at, is_server_admin, locked_at, created_at
		`, boundAccountID, explicitName, verifiedAt, email).Scan(
			&acc.ID, &acc.Email, &acc.DisplayName, &accVerify, &acc.IsServerAdmin, &acc.LockedAt, &acc.CreatedAt,
		)
		if err != nil {
			return Account{}, false, fmt.Errorf("update bound account: %w", err)
		}
	} else {
		var existingID string
		var existingVerifiedAt *time.Time
		err = tx.QueryRow(ctx, `
			SELECT id::text, email_verified_at
			FROM accounts
			WHERE email = $1
			FOR NO KEY UPDATE
		`, email).Scan(&existingID, &existingVerifiedAt)
		if errors.Is(err, pgx.ErrNoRows) {
			err = tx.QueryRow(ctx, `
				INSERT INTO accounts (email, display_name, email_verified_at)
				VALUES ($1, $2, $3)
				ON CONFLICT (email) DO NOTHING
				RETURNING id::text, email, display_name, email_verified_at, is_server_admin, locked_at, created_at
			`, email, fallbackName, verifiedAt).Scan(
				&acc.ID, &acc.Email, &acc.DisplayName, &accVerify, &acc.IsServerAdmin, &acc.LockedAt, &acc.CreatedAt,
			)
			if errors.Is(err, pgx.ErrNoRows) {
				return Account{}, true, nil
			}
			if err != nil {
				return Account{}, false, fmt.Errorf("insert account: %w", err)
			}
		} else if err != nil {
			return Account{}, false, fmt.Errorf("lookup account by email: %w", err)
		}

		if acc.ID == "" {
			if issuer != "" && subject != "" && (!emailVerified || existingVerifiedAt == nil) {
				return Account{}, false, ErrEmailUnverified
			}
			err = tx.QueryRow(ctx, `
				UPDATE accounts
				SET display_name      = CASE WHEN $2 <> '' THEN $2 ELSE display_name END,
				    email_verified_at = COALESCE(email_verified_at, $3),
				    updated_at        = now()
				WHERE id = $1::uuid
				RETURNING id::text, email, display_name, email_verified_at, is_server_admin, locked_at, created_at
			`, existingID, explicitName, verifiedAt).Scan(
				&acc.ID, &acc.Email, &acc.DisplayName, &accVerify, &acc.IsServerAdmin, &acc.LockedAt, &acc.CreatedAt,
			)
			if err != nil {
				return Account{}, false, fmt.Errorf("update existing account: %w", err)
			}
		}
	}

	if acc.LockedAt != nil {
		return Account{}, false, ErrAccountLocked
	}
	acc.EmailVerified = accVerify != nil

	if issuer != "" && subject != "" {
		var linkedID string
		err = tx.QueryRow(ctx, `
			INSERT INTO account_identities (account_id, provider, issuer, subject, last_revalidated_at)
			VALUES ($1::uuid, $2, $3, $4, now())
			ON CONFLICT (issuer, subject) DO UPDATE SET last_revalidated_at = now()
			RETURNING account_id::text
		`, acc.ID, provider, issuer, subject).Scan(&linkedID)
		if err != nil {
			return Account{}, false, fmt.Errorf("upsert account identity: %w", err)
		}
		if linkedID != acc.ID {
			return Account{}, true, nil
		}
	}

	if _, err := tx.Exec(ctx, `
		INSERT INTO sync_scopes (scope_type, owner_id)
		VALUES ('personal', $1::uuid)
		ON CONFLICT (scope_type, owner_id) DO NOTHING
	`, acc.ID); err != nil {
		return Account{}, false, fmt.Errorf("ensure personal sync scope: %w", err)
	}

	if err := tx.Commit(ctx); err != nil {
		return Account{}, false, err
	}
	return acc, false, nil
}

// EnsureAccount finds an existing account by email or creates a verified account with personal scope.
// Internal/CLI bootstrap use only — never expose unauthenticated over HTTP.
func (s *Store) EnsureAccount(ctx context.Context, email, displayName string) (Account, error) {
	return s.UpsertFromIdentity(ctx, email, displayName, "bootstrap", "", "", true)
}

// GetByID fetches an unlocked account by UUID.
func (s *Store) GetByID(ctx context.Context, id string) (Account, error) {
	var acc Account
	var verifiedAt *time.Time
	err := s.pool.QueryRow(ctx, `
		SELECT id::text, email, display_name, email_verified_at, is_server_admin, locked_at, created_at
		FROM accounts
		WHERE id = $1::uuid AND locked_at IS NULL
	`, id).Scan(&acc.ID, &acc.Email, &acc.DisplayName, &verifiedAt, &acc.IsServerAdmin, &acc.LockedAt, &acc.CreatedAt)
	if errors.Is(err, pgx.ErrNoRows) {
		return Account{}, ErrNotFound
	}
	if err != nil {
		return Account{}, err
	}
	acc.EmailVerified = verifiedAt != nil
	return acc, nil
}

// BootstrapOwner claims or provisions the initial owner account and default Organization
// for air-gapped PROFILE=selfhosted installations (`termbase-cloud bootstrap`).
func (s *Store) BootstrapOwner(ctx context.Context, email, displayName, password, orgName, orgSlug string) (Account, string, error) {
	acc, err := s.EnsureAccount(ctx, email, displayName)
	if err != nil {
		return Account{}, "", err
	}
	if strings.TrimSpace(password) != "" {
		if err := s.SetPassword(ctx, acc.ID, password); err != nil {
			return Account{}, "", err
		}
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

	if _, err := tx.Exec(ctx, `
		UPDATE accounts SET is_server_admin = TRUE, updated_at = now() WHERE id = $1::uuid
	`, acc.ID); err != nil {
		return Account{}, "", fmt.Errorf("mark bootstrap superadmin: %w", err)
	}
	acc.IsServerAdmin = true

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
