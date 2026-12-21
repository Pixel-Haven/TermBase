// Package devices manages installed TermBase device registrations, Suite v1 DSK/DEK
// public keys, remote device revocation, and DPoP key lookup.
package devices

import (
	"context"
	"crypto/ed25519"
	"encoding/base64"
	"errors"
	"fmt"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"
)

// ErrNotFound is returned when a device does not exist or belongs to another account.
var ErrNotFound = errors.New("device not found")

// Device represents an installed TermBase client bound to a Suite v1 key_device_id.
type Device struct {
	ID              string  `json:"id"`
	AccountID       string  `json:"-"`
	MachineIDHash   string  `json:"-"`
	Platform        string  `json:"platform"`
	Name            string  `json:"name"`
	AppVersion      string  `json:"app_version"`
	OSVersion       string  `json:"os_version"`
	KeyDeviceID     string  `json:"key_device_id"`
	DSKPublicKeyB64 string  `json:"dsk_public_key_b64"`
	DEKPublicKeyB64 string  `json:"dek_public_key_b64"`
	Approved        bool    `json:"approved"`
	RevokedAt       *string `json:"revoked_at"`
	CreatedAt       string  `json:"created_at"`
	LastSeenAt      string  `json:"last_seen_at"`
}

// RegisterInput is the payload for POST /v2/devices.
type RegisterInput struct {
	MachineIDHash   string `json:"machine_id_hash"`
	InstallID       string `json:"install_id"`
	Platform        string `json:"platform"`
	Name            string `json:"name"`
	AppVersion      string `json:"app_version"`
	OSVersion       string `json:"os_version"`
	KeyDeviceID     string `json:"key_device_id"`
	DSKPublicKeyB64 string `json:"dsk_public_key_b64"`
	DEKPublicKeyB64 string `json:"dek_public_key_b64"`
}

// UpdateInput is the payload for PATCH /v2/devices/{device_id}.
type UpdateInput struct {
	Name       *string `json:"name"`
	AppVersion *string `json:"app_version"`
	OSVersion  *string `json:"os_version"`
}

// Store persists registered client devices in PostgreSQL 18.
type Store struct {
	pool *pgxpool.Pool
}

// NewStore returns a devices Store.
func NewStore(pool *pgxpool.Pool) *Store {
	return &Store{pool: pool}
}

// Register creates or updates a device installation for accountID.
func (s *Store) Register(ctx context.Context, accountID string, in RegisterInput) (Device, error) {
	if len(strings.TrimSpace(in.MachineIDHash)) < 32 {
		return Device{}, errors.New("machine_id_hash must be at least 32 characters")
	}
	if strings.TrimSpace(in.Name) == "" {
		return Device{}, errors.New("device name is required")
	}
	dskBytes, err := decodeRawKey(in.DSKPublicKeyB64)
	if err != nil || len(dskBytes) != ed25519.PublicKeySize {
		return Device{}, errors.New("dsk_public_key_b64 must decode to a 32-byte Ed25519 public key")
	}
	dekBytes, err := decodeRawKey(in.DEKPublicKeyB64)
	if err != nil || len(dekBytes) != 32 {
		return Device{}, errors.New("dek_public_key_b64 must decode to a 32-byte X25519 public key")
	}

	normDSK := base64.RawURLEncoding.EncodeToString(dskBytes)
	normDEK := base64.RawURLEncoding.EncodeToString(dekBytes)

	row := s.pool.QueryRow(ctx, `
		INSERT INTO devices (
			account_id, machine_id_hash, install_id, platform, name, app_version, os_version,
			key_device_id, dsk_public_key_b64, dek_public_key_b64
		)
		VALUES ($1::uuid, $2, $3::uuid, $4, $5, $6, $7, $8::uuid, $9, $10)
		ON CONFLICT (account_id, install_id) DO UPDATE SET
			machine_id_hash = EXCLUDED.machine_id_hash,
			platform = EXCLUDED.platform,
			name = EXCLUDED.name,
			app_version = EXCLUDED.app_version,
			os_version = EXCLUDED.os_version,
			key_device_id = EXCLUDED.key_device_id,
			dsk_public_key_b64 = EXCLUDED.dsk_public_key_b64,
			dek_public_key_b64 = EXCLUDED.dek_public_key_b64,
			revoked_at = NULL,
			last_seen_at = now()
		RETURNING id::text, account_id::text, machine_id_hash, platform, name, app_version, os_version,
		          key_device_id::text, dsk_public_key_b64, dek_public_key_b64, approved, revoked_at, created_at, last_seen_at
	`, accountID, in.MachineIDHash, in.InstallID, in.Platform, in.Name, in.AppVersion, in.OSVersion, in.KeyDeviceID, normDSK, normDEK)
	return scanDevice(row)
}

// List returns all registered devices belonging to accountID.
func (s *Store) List(ctx context.Context, accountID string) ([]Device, error) {
	rows, err := s.pool.Query(ctx, `
		SELECT id::text, account_id::text, machine_id_hash, platform, name, app_version, os_version,
		       key_device_id::text, dsk_public_key_b64, dek_public_key_b64, approved, revoked_at, created_at, last_seen_at
		FROM devices
		WHERE account_id = $1::uuid
		ORDER BY created_at DESC
	`, accountID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	list := make([]Device, 0)
	for rows.Next() {
		d, err := scanDevice(rows)
		if err != nil {
			return nil, err
		}
		list = append(list, d)
	}
	return list, rows.Err()
}

// Get fetches a single non-revoked device belonging to accountID.
func (s *Store) Get(ctx context.Context, accountID, deviceID string) (Device, error) {
	row := s.pool.QueryRow(ctx, `
		SELECT id::text, account_id::text, machine_id_hash, platform, name, app_version, os_version,
		       key_device_id::text, dsk_public_key_b64, dek_public_key_b64, approved, revoked_at, created_at, last_seen_at
		FROM devices
		WHERE id = $1::uuid AND account_id = $2::uuid
	`, deviceID, accountID)
	d, err := scanDevice(row)
	if errors.Is(err, pgx.ErrNoRows) {
		return Device{}, ErrNotFound
	}
	return d, err
}

// Update modifies device display name, app_version, or os_version.
func (s *Store) Update(ctx context.Context, accountID, deviceID string, in UpdateInput) (Device, error) {
	row := s.pool.QueryRow(ctx, `
		UPDATE devices
		SET name = COALESCE($3, name),
		    app_version = COALESCE($4, app_version),
		    os_version = COALESCE($5, os_version),
		    last_seen_at = now()
		WHERE id = $1::uuid AND account_id = $2::uuid AND revoked_at IS NULL
		RETURNING id::text, account_id::text, machine_id_hash, platform, name, app_version, os_version,
		          key_device_id::text, dsk_public_key_b64, dek_public_key_b64, approved, revoked_at, created_at, last_seen_at
	`, deviceID, accountID, in.Name, in.AppVersion, in.OSVersion)
	d, err := scanDevice(row)
	if errors.Is(err, pgx.ErrNoRows) {
		return Device{}, ErrNotFound
	}
	return d, err
}

// Revoke marks a device as revoked.
func (s *Store) Revoke(ctx context.Context, accountID, deviceID string) error {
	tag, err := s.pool.Exec(ctx, `
		UPDATE devices SET revoked_at = now()
		WHERE id = $1::uuid AND account_id = $2::uuid AND revoked_at IS NULL
	`, deviceID, accountID)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return ErrNotFound
	}
	return nil
}

// FindActiveByDSK resolves a verified DPoP Ed25519 public key to the caller's active registered device.
func (s *Store) FindActiveByDSK(ctx context.Context, accountID string, dsk ed25519.PublicKey) (Device, error) {
	norm := base64.RawURLEncoding.EncodeToString(dsk)
	row := s.pool.QueryRow(ctx, `
		SELECT id::text, account_id::text, machine_id_hash, platform, name, app_version, os_version,
		       key_device_id::text, dsk_public_key_b64, dek_public_key_b64, approved, revoked_at, created_at, last_seen_at
		FROM devices
		WHERE account_id = $1::uuid AND dsk_public_key_b64 = $2 AND revoked_at IS NULL
	`, accountID, norm)
	d, err := scanDevice(row)
	if errors.Is(err, pgx.ErrNoRows) {
		return Device{}, ErrNotFound
	}
	return d, err
}

// RevokeByKeyDeviceID revokes the current key device during Sign Out (DELETE /v2/sync/key-device).
func (s *Store) RevokeByKeyDeviceID(ctx context.Context, accountID, keyDeviceID string) error {
	_, err := s.pool.Exec(ctx, `
		UPDATE devices SET revoked_at = now()
		WHERE account_id = $1::uuid AND key_device_id = $2::uuid AND revoked_at IS NULL
	`, accountID, keyDeviceID)
	return err
}

func scanDevice(row pgx.Row) (Device, error) {
	var d Device
	var revokedAt *time.Time
	var createdAt, lastSeenAt time.Time
	err := row.Scan(
		&d.ID, &d.AccountID, &d.MachineIDHash, &d.Platform, &d.Name, &d.AppVersion, &d.OSVersion,
		&d.KeyDeviceID, &d.DSKPublicKeyB64, &d.DEKPublicKeyB64, &d.Approved, &revokedAt, &createdAt, &lastSeenAt,
	)
	if err != nil {
		return Device{}, err
	}
	d.CreatedAt = createdAt.UTC().Format(time.RFC3339)
	d.LastSeenAt = lastSeenAt.UTC().Format(time.RFC3339)
	if revokedAt != nil {
		s := revokedAt.UTC().Format(time.RFC3339)
		d.RevokedAt = &s
	}
	return d, nil
}

func decodeRawKey(raw string) ([]byte, error) {
	if b, err := base64.RawURLEncoding.DecodeString(raw); err == nil {
		return b, nil
	}
	if b, err := base64.StdEncoding.DecodeString(raw); err == nil {
		return b, nil
	}
	return nil, fmt.Errorf("invalid base64 key encoding")
}
