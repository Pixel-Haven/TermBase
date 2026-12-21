package identity

import (
	"context"
	"crypto/rand"
	"crypto/subtle"
	"errors"
	"fmt"
	"math/big"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"

	tbcrypto "github.com/Pixel-Haven/TermBase/cloud/internal/crypto"
)

// Email OTP purposes stored in `email_otps`.
const (
	OTPPurposeVerifyEmail   = "verify_email"
	OTPPurposeLogin         = "login_otp"
	OTPPurposePasswordReset = "password_reset"

	maxOTPAttempts = 5
)

// Sentinel errors for email OTP verification and throttling.
var (
	ErrOTPInvalid  = errors.New("verification code is invalid, expired, or has too many failed attempts")
	ErrOTPCooldown = errors.New("please wait before requesting another verification code")
)

// RegisterWithPasswordUnverified creates an account with email_verified_at=NULL so the caller
// confirms ownership via a 6-digit email verification OTP before completing OAuth sign-in.
func (s *Store) RegisterWithPasswordUnverified(ctx context.Context, email, displayName, password string) (Account, error) {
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
		VALUES ($1, $2, NULL)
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

// GetByEmail fetches an account by email address.
func (s *Store) GetByEmail(ctx context.Context, email string) (Account, error) {
	normEmail, err := normalizeAndValidateEmail(email)
	if err != nil {
		return Account{}, err
	}
	var acc Account
	var verifiedAt *time.Time
	err = s.pool.QueryRow(ctx, `
		SELECT id::text, email, display_name, email_verified_at, is_server_admin, locked_at, created_at
		FROM accounts
		WHERE email = $1
	`, normEmail).Scan(&acc.ID, &acc.Email, &acc.DisplayName, &verifiedAt, &acc.IsServerAdmin, &acc.LockedAt, &acc.CreatedAt)
	if errors.Is(err, pgx.ErrNoRows) {
		return Account{}, ErrNotFound
	}
	if err != nil {
		return Account{}, err
	}
	acc.EmailVerified = verifiedAt != nil
	return acc, nil
}

// CreateEmailOTP generates a 6-digit OTP code, stores its SHA-256 hash, and enforces resend cooldown.
func (s *Store) CreateEmailOTP(
	ctx context.Context,
	accountID *string,
	email, purpose string,
	ttl, cooldown time.Duration,
) (string, int, error) {
	normEmail, err := normalizeAndValidateEmail(email)
	if err != nil {
		return "", 0, err
	}
	switch purpose {
	case OTPPurposeVerifyEmail, OTPPurposeLogin, OTPPurposePasswordReset:
	default:
		return "", 0, fmt.Errorf("%w: invalid OTP purpose", ErrInvalidInput)
	}
	if ttl <= 0 {
		ttl = 15 * time.Minute
	}
	if cooldown <= 0 {
		cooldown = 60 * time.Second
	}

	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return "", 0, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	_, _ = tx.Exec(ctx, `DELETE FROM email_otps WHERE expires_at < now() - INTERVAL '24 hours'`)

	var lastCreated time.Time
	err = tx.QueryRow(ctx, `
		SELECT created_at
		FROM email_otps
		WHERE lower(email) = $1 AND purpose = $2
		ORDER BY created_at DESC
		LIMIT 1
	`, normEmail, purpose).Scan(&lastCreated)
	if err == nil {
		elapsed := time.Since(lastCreated)
		if elapsed < cooldown {
			wait := int((cooldown - elapsed).Seconds()) + 1
			return "", wait, ErrOTPCooldown
		}
	} else if !errors.Is(err, pgx.ErrNoRows) {
		return "", 0, err
	}

	_, _ = tx.Exec(ctx, `
		UPDATE email_otps
		SET consumed_at = now()
		WHERE lower(email) = $1 AND purpose = $2 AND consumed_at IS NULL
	`, normEmail, purpose)

	code, err := randomSixDigitCode()
	if err != nil {
		return "", 0, err
	}
	codeHash := hashOTPCode(purpose, normEmail, code)
	expiresAt := time.Now().UTC().Add(ttl)

	if _, err := tx.Exec(ctx, `
		INSERT INTO email_otps (account_id, email, purpose, code_hash, expires_at)
		VALUES ($1::uuid, $2, $3, $4, $5)
	`, accountID, normEmail, purpose, codeHash, expiresAt); err != nil {
		return "", 0, fmt.Errorf("store email otp: %w", err)
	}
	if err := tx.Commit(ctx); err != nil {
		return "", 0, err
	}
	return code, 0, nil
}

// VerifyEmailOTP validates a 6-digit OTP code and marks the account email verified.
func (s *Store) VerifyEmailOTP(ctx context.Context, email, purpose, rawCode string) (Account, error) {
	normEmail, err := normalizeAndValidateEmail(email)
	if err != nil {
		return Account{}, ErrOTPInvalid
	}
	code := strings.ReplaceAll(strings.TrimSpace(rawCode), " ", "")
	if len(code) != 6 {
		return Account{}, ErrOTPInvalid
	}

	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return Account{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var (
		otpID     string
		storedHsh string
		attempts  int
		expiresAt time.Time
	)
	err = tx.QueryRow(ctx, `
		SELECT id::text, code_hash, attempts, expires_at
		FROM email_otps
		WHERE lower(email) = $1 AND purpose = $2 AND consumed_at IS NULL
		ORDER BY created_at DESC
		LIMIT 1
		FOR UPDATE
	`, normEmail, purpose).Scan(&otpID, &storedHsh, &attempts, &expiresAt)
	if errors.Is(err, pgx.ErrNoRows) {
		return Account{}, ErrOTPInvalid
	}
	if err != nil {
		return Account{}, err
	}
	if time.Now().UTC().After(expiresAt) || attempts >= maxOTPAttempts {
		_, _ = tx.Exec(ctx, `UPDATE email_otps SET consumed_at = now() WHERE id = $1::uuid`, otpID)
		_ = tx.Commit(ctx)
		return Account{}, ErrOTPInvalid
	}

	candHash := hashOTPCode(purpose, normEmail, code)
	if subtle.ConstantTimeCompare([]byte(storedHsh), []byte(candHash)) != 1 {
		nextAttempts := attempts + 1
		if nextAttempts >= maxOTPAttempts {
			_, _ = tx.Exec(ctx, `UPDATE email_otps SET attempts = $2, consumed_at = now() WHERE id = $1::uuid`, otpID, nextAttempts)
		} else {
			_, _ = tx.Exec(ctx, `UPDATE email_otps SET attempts = $2 WHERE id = $1::uuid`, otpID, nextAttempts)
		}
		_ = tx.Commit(ctx)
		return Account{}, ErrOTPInvalid
	}

	if _, err := tx.Exec(ctx, `UPDATE email_otps SET consumed_at = now() WHERE id = $1::uuid`, otpID); err != nil {
		return Account{}, err
	}

	var acc Account
	var verifiedAt *time.Time
	err = tx.QueryRow(ctx, `
		UPDATE accounts
		SET email_verified_at = COALESCE(email_verified_at, now()), updated_at = now()
		WHERE email = $1
		RETURNING id::text, email, display_name, email_verified_at, is_server_admin, locked_at, created_at
	`, normEmail).Scan(&acc.ID, &acc.Email, &acc.DisplayName, &verifiedAt, &acc.IsServerAdmin, &acc.LockedAt, &acc.CreatedAt)
	if errors.Is(err, pgx.ErrNoRows) {
		return Account{}, ErrNotFound
	}
	if err != nil {
		return Account{}, err
	}
	if acc.LockedAt != nil {
		return Account{}, ErrAccountLocked
	}
	if err := s.CheckEmailDomainAllowed(ctx, acc.Email); err != nil {
		return Account{}, err
	}
	acc.EmailVerified = verifiedAt != nil

	if err := tx.Commit(ctx); err != nil {
		return Account{}, err
	}
	return acc, nil
}

// ResetPasswordWithOTP verifies a password_reset OTP and updates the Argon2id password hash.
func (s *Store) ResetPasswordWithOTP(ctx context.Context, email, code, newPassword string) (Account, error) {
	if len(newPassword) < 10 || len(newPassword) > 128 {
		return Account{}, fmt.Errorf("%w: password must be between 10 and 128 characters", ErrInvalidInput)
	}
	acc, err := s.VerifyEmailOTP(ctx, email, OTPPurposePasswordReset, code)
	if err != nil {
		return Account{}, err
	}
	if err := s.SetPassword(ctx, acc.ID, newPassword); err != nil {
		return Account{}, err
	}
	return acc, nil
}

// FindOrCreatePasswordlessAccount resolves an existing account by email or creates a verified passwordless account.
func (s *Store) FindOrCreatePasswordlessAccount(ctx context.Context, email string) (Account, error) {
	normEmail, err := normalizeAndValidateEmail(email)
	if err != nil {
		return Account{}, err
	}
	if err := s.CheckEmailDomainAllowed(ctx, normEmail); err != nil {
		return Account{}, err
	}

	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return Account{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var (
		acc        Account
		verifiedAt *time.Time
	)
	err = tx.QueryRow(ctx, `
		UPDATE accounts
		SET email_verified_at = COALESCE(email_verified_at, now()), updated_at = now()
		WHERE email = $1
		RETURNING id::text, email, display_name, email_verified_at, is_server_admin, locked_at, created_at
	`, normEmail).Scan(&acc.ID, &acc.Email, &acc.DisplayName, &verifiedAt, &acc.IsServerAdmin, &acc.LockedAt, &acc.CreatedAt)
	if errors.Is(err, pgx.ErrNoRows) {
		displayName := strings.SplitN(normEmail, "@", 2)[0]
		err = tx.QueryRow(ctx, `
			INSERT INTO accounts (email, display_name, email_verified_at)
			VALUES ($1, $2, now())
			RETURNING id::text, email, display_name, email_verified_at, is_server_admin, locked_at, created_at
		`, normEmail, displayName).Scan(&acc.ID, &acc.Email, &acc.DisplayName, &verifiedAt, &acc.IsServerAdmin, &acc.LockedAt, &acc.CreatedAt)
		if err != nil {
			return Account{}, fmt.Errorf("insert passwordless account: %w", err)
		}
		if _, err := tx.Exec(ctx, `
			INSERT INTO sync_scopes (scope_type, owner_id)
			VALUES ('personal', $1::uuid)
			ON CONFLICT (scope_type, owner_id) DO NOTHING
		`, acc.ID); err != nil {
			return Account{}, fmt.Errorf("ensure personal sync scope: %w", err)
		}
	} else if err != nil {
		return Account{}, err
	}

	if acc.LockedAt != nil {
		return Account{}, ErrAccountLocked
	}
	acc.EmailVerified = verifiedAt != nil
	if err := tx.Commit(ctx); err != nil {
		return Account{}, err
	}
	return acc, nil
}

func randomSixDigitCode() (string, error) {
	n, err := rand.Int(rand.Reader, big.NewInt(1_000_000))
	if err != nil {
		return "", err
	}
	return fmt.Sprintf("%06d", n.Int64()), nil
}

func hashOTPCode(purpose, normEmail, code string) string {
	return tbcrypto.SHA256Hex([]byte(purpose + "|" + normEmail + "|" + code))
}
