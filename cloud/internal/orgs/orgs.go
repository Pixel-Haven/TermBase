// Package orgs manages Organizations, nested Team Vaults, 4-tier RBAC membership,
// invitations, and automatic Vault Key rotation flagging on member removal or demotion.
package orgs

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/Pixel-Haven/TermBase/cloud/internal/vaults"
)

// Role defines the canonical 4-tier RBAC hierarchy shared by Organizations and Team Vaults.
type Role string

const (
	// RoleOwner has full control including organization deletion and billing ownership.
	RoleOwner Role = "owner"
	// RoleAdmin can manage members, settings, and E2EE Vault Key rotation.
	RoleAdmin Role = "admin"
	// RoleMember can read, create, and edit vault items.
	RoleMember Role = "member"
	// RoleReadonly can decrypt and connect only; sync writes are rejected with HTTP 403.
	RoleReadonly Role = "readonly"
)

// Domain errors for HTTP status mapping.
var (
	ErrNotFound  = errors.New("resource not found")
	ErrForbidden = errors.New("insufficient RBAC role")
	ErrConflict  = errors.New("resource conflict")
)

// IsValidRole checks whether r is one of the 4 canonical RBAC roles.
func IsValidRole(r Role) bool {
	switch r {
	case RoleOwner, RoleAdmin, RoleMember, RoleReadonly:
		return true
	default:
		return false
	}
}

// CanWriteVault reports whether role is permitted to push mutations to an E2EE sync scope.
func (r Role) CanWriteVault() bool {
	return r == RoleOwner || r == RoleAdmin || r == RoleMember
}

// CanManageMembers reports whether role can manage members, teams, invitations, and Vault Key rotation.
func (r Role) CanManageMembers() bool {
	return r == RoleOwner || r == RoleAdmin
}

// Organization represents an org and caller's effective RBAC role.
type Organization struct {
	ID         string        `json:"id"`
	Name       string        `json:"name"`
	Slug       string        `json:"slug"`
	CallerRole Role          `json:"caller_role"`
	SeatLimit  int           `json:"seat_limit"`
	Policy     vaults.Policy `json:"policy"`
	CreatedAt  string        `json:"created_at"`
}

// Member represents a member of an Organization.
type Member struct {
	ID             string `json:"id"`
	OrganizationID string `json:"organization_id"`
	AccountID      string `json:"account_id"`
	Email          string `json:"email"`
	DisplayName    string `json:"display_name"`
	Role           Role   `json:"role"`
	HasSeat        bool   `json:"has_seat"`
	JoinedAt       string `json:"joined_at"`
}

// Team represents an isolated Team Vault inside an Organization.
type Team struct {
	ID             string `json:"id"`
	OrganizationID string `json:"organization_id"`
	Name           string `json:"name"`
	Slug           string `json:"slug"`
	SyncScope      string `json:"sync_scope"`
	CallerRole     *Role  `json:"caller_role"`
	CreatedAt      string `json:"created_at"`
}

// TeamMember represents a member of a Team Vault.
type TeamMember struct {
	ID          string `json:"id"`
	TeamID      string `json:"team_id"`
	AccountID   string `json:"account_id"`
	Email       string `json:"email"`
	DisplayName string `json:"display_name"`
	Role        Role   `json:"role"`
	JoinedAt    string `json:"joined_at"`
}

// Invitation represents a pending org or team invitation.
type Invitation struct {
	ID             string  `json:"id"`
	OrganizationID string  `json:"organization_id"`
	TeamID         *string `json:"team_id"`
	Email          string  `json:"email"`
	Role           Role    `json:"role"`
	Token          string  `json:"token,omitempty"`
	ExpiresAt      string  `json:"expires_at"`
	AcceptedAt     *string `json:"accepted_at"`
	CreatedAt      string  `json:"created_at"`
}

// Store manages Organizations, Teams, RBAC memberships, and Invitations in PostgreSQL 18.
type Store struct {
	pool *pgxpool.Pool
}

// NewStore returns an orgs Store.
func NewStore(pool *pgxpool.Pool) *Store {
	return &Store{pool: pool}
}

// ListForAccount returns all organizations the account belongs to.
func (s *Store) ListForAccount(ctx context.Context, accountID string) ([]Organization, error) {
	rows, err := s.pool.Query(ctx, `
		SELECT o.id::text, o.name, o.slug, m.role, o.seat_limit, o.policy_json, o.created_at
		FROM organizations o
		JOIN org_members m ON m.organization_id = o.id
		WHERE m.account_id = $1::uuid
		ORDER BY o.created_at ASC
	`, accountID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	out := make([]Organization, 0)
	for rows.Next() {
		org, err := scanOrg(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, org)
	}
	return out, rows.Err()
}

// Create creates an Organization, assigns caller as owner, and creates its org:<id> sync scope.
func (s *Store) Create(ctx context.Context, ownerAccountID, name, slug string, policy *vaults.Policy) (Organization, error) {
	name = strings.TrimSpace(name)
	slug = strings.ToLower(strings.TrimSpace(slug))
	if name == "" || len(slug) < 3 {
		return Organization{}, errors.New("organization name and valid slug are required")
	}
	pol := vaults.Policy{KeySync: true, HookSync: false, SessionLogSync: false}
	if policy != nil {
		pol = *policy
	}
	polBytes, err := json.Marshal(pol)
	if err != nil {
		return Organization{}, err
	}

	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return Organization{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var org Organization
	var createdAt time.Time
	err = tx.QueryRow(ctx, `
		INSERT INTO organizations (name, slug, policy_json)
		VALUES ($1, $2, $3::jsonb)
		RETURNING id::text, name, slug, seat_limit, created_at
	`, name, slug, string(polBytes)).Scan(&org.ID, &org.Name, &org.Slug, &org.SeatLimit, &createdAt)
	if err != nil {
		if strings.Contains(err.Error(), "duplicate key") {
			return Organization{}, ErrConflict
		}
		return Organization{}, err
	}
	org.CallerRole = RoleOwner
	org.Policy = pol
	org.CreatedAt = createdAt.UTC().Format(time.RFC3339)

	if _, err := tx.Exec(ctx, `
		INSERT INTO org_members (organization_id, account_id, role, has_seat)
		VALUES ($1::uuid, $2::uuid, 'owner', TRUE)
	`, org.ID, ownerAccountID); err != nil {
		return Organization{}, err
	}
	if _, err := tx.Exec(ctx, `
		INSERT INTO sync_scopes (scope_type, owner_id)
		VALUES ('org', $1::uuid)
	`, org.ID); err != nil {
		return Organization{}, err
	}
	if err := tx.Commit(ctx); err != nil {
		return Organization{}, err
	}
	return org, nil
}

// Get returns org details if caller is a member.
func (s *Store) Get(ctx context.Context, accountID, orgID string) (Organization, error) {
	row := s.pool.QueryRow(ctx, `
		SELECT o.id::text, o.name, o.slug, m.role, o.seat_limit, o.policy_json, o.created_at
		FROM organizations o
		JOIN org_members m ON m.organization_id = o.id
		WHERE o.id = $1::uuid AND m.account_id = $2::uuid
	`, orgID, accountID)
	org, err := scanOrg(row)
	if errors.Is(err, pgx.ErrNoRows) {
		return Organization{}, ErrNotFound
	}
	return org, err
}

// Update modifies org name or vault sync policy (owner or admin only).
func (s *Store) Update(ctx context.Context, accountID, orgID string, name *string, policy *vaults.Policy) (Organization, error) {
	org, err := s.Get(ctx, accountID, orgID)
	if err != nil {
		return Organization{}, err
	}
	if !org.CallerRole.CanManageMembers() {
		return Organization{}, ErrForbidden
	}
	if name != nil && strings.TrimSpace(*name) != "" {
		org.Name = strings.TrimSpace(*name)
	}
	if policy != nil {
		org.Policy = *policy
	}
	polBytes, err := json.Marshal(org.Policy)
	if err != nil {
		return Organization{}, err
	}
	_, err = s.pool.Exec(ctx, `
		UPDATE organizations SET name = $2, policy_json = $3::jsonb
		WHERE id = $1::uuid
	`, orgID, org.Name, string(polBytes))
	return org, err
}

// Delete removes an organization (owner only).
func (s *Store) Delete(ctx context.Context, accountID, orgID string) error {
	org, err := s.Get(ctx, accountID, orgID)
	if err != nil {
		return err
	}
	if org.CallerRole != RoleOwner {
		return ErrForbidden
	}
	_, err = s.pool.Exec(ctx, `DELETE FROM organizations WHERE id = $1::uuid`, orgID)
	return err
}

// ListMembers returns organization members.
func (s *Store) ListMembers(ctx context.Context, callerAccountID, orgID string) ([]Member, error) {
	if _, err := s.Get(ctx, callerAccountID, orgID); err != nil {
		return nil, err
	}
	rows, err := s.pool.Query(ctx, `
		SELECT m.id::text, m.organization_id::text, m.account_id::text, a.email, a.display_name, m.role, m.has_seat, m.joined_at
		FROM org_members m
		JOIN accounts a ON a.id = m.account_id
		WHERE m.organization_id = $1::uuid
		ORDER BY m.joined_at ASC
	`, orgID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	out := make([]Member, 0)
	for rows.Next() {
		m, err := scanMember(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, m)
	}
	return out, rows.Err()
}

// AddMember adds an account to an organization (owner or admin).
func (s *Store) AddMember(ctx context.Context, callerAccountID, orgID, targetAccountID string, role Role, hasSeat bool) (Member, error) {
	org, err := s.Get(ctx, callerAccountID, orgID)
	if err != nil {
		return Member{}, err
	}
	if !org.CallerRole.CanManageMembers() {
		return Member{}, ErrForbidden
	}
	if !IsValidRole(role) {
		return Member{}, fmt.Errorf("invalid role %q", role)
	}
	var memberID string
	err = s.pool.QueryRow(ctx, `
		INSERT INTO org_members (organization_id, account_id, role, has_seat, invited_by)
		VALUES ($1::uuid, $2::uuid, $3, $4, $5::uuid)
		RETURNING id::text
	`, orgID, targetAccountID, string(role), hasSeat, callerAccountID).Scan(&memberID)
	if err != nil {
		if strings.Contains(err.Error(), "duplicate key") {
			return Member{}, ErrConflict
		}
		return Member{}, err
	}
	row := s.pool.QueryRow(ctx, `
		SELECT m.id::text, m.organization_id::text, m.account_id::text, a.email, a.display_name, m.role, m.has_seat, m.joined_at
		FROM org_members m
		JOIN accounts a ON a.id = m.account_id
		WHERE m.id = $1::uuid
	`, memberID)
	return scanMember(row)
}

// UpdateMemberRole updates a member's RBAC role and flags VK rotation if demoted.
func (s *Store) UpdateMemberRole(ctx context.Context, callerAccountID, orgID, memberID string, role *Role, hasSeat *bool) (Member, bool, error) {
	org, err := s.Get(ctx, callerAccountID, orgID)
	if err != nil {
		return Member{}, false, err
	}
	if !org.CallerRole.CanManageMembers() {
		return Member{}, false, ErrForbidden
	}
	if role != nil && !IsValidRole(*role) {
		return Member{}, false, fmt.Errorf("invalid role %q", *role)
	}

	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return Member{}, false, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var prevRole string
	err = tx.QueryRow(ctx, `SELECT role FROM org_members WHERE id = $1::uuid AND organization_id = $2::uuid FOR UPDATE`, memberID, orgID).Scan(&prevRole)
	if errors.Is(err, pgx.ErrNoRows) {
		return Member{}, false, ErrNotFound
	}
	if err != nil {
		return Member{}, false, err
	}

	var roleStr *string
	if role != nil {
		v := string(*role)
		roleStr = &v
	}
	if _, err := tx.Exec(ctx, `
		UPDATE org_members
		SET role = COALESCE($3, role), has_seat = COALESCE($4, has_seat)
		WHERE id = $1::uuid AND organization_id = $2::uuid
	`, memberID, orgID, roleStr, hasSeat); err != nil {
		return Member{}, false, err
	}

	rotationRequired := role != nil && string(*role) != prevRole
	if rotationRequired {
		_, _ = tx.Exec(ctx, `
			UPDATE sync_scopes SET vault_key_rotation_required = TRUE, updated_at = now()
			WHERE scope_type = 'org' AND owner_id = $1::uuid
		`, orgID)
	}

	row := tx.QueryRow(ctx, `
		SELECT m.id::text, m.organization_id::text, m.account_id::text, a.email, a.display_name, m.role, m.has_seat, m.joined_at
		FROM org_members m
		JOIN accounts a ON a.id = m.account_id
		WHERE m.id = $1::uuid
	`, memberID)
	updated, err := scanMember(row)
	if err != nil {
		return Member{}, false, err
	}
	if err := tx.Commit(ctx); err != nil {
		return Member{}, false, err
	}
	return updated, rotationRequired, nil
}

// RemoveMember removes a member from the org and all its Team Vaults, returning affected scopes flagged for VK rotation.
func (s *Store) RemoveMember(ctx context.Context, callerAccountID, orgID, memberID string) ([]string, error) {
	org, err := s.Get(ctx, callerAccountID, orgID)
	if err != nil {
		return nil, err
	}
	if !org.CallerRole.CanManageMembers() {
		return nil, ErrForbidden
	}

	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return nil, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var targetAccountID string
	err = tx.QueryRow(ctx, `
		DELETE FROM org_members
		WHERE id = $1::uuid AND organization_id = $2::uuid
		RETURNING account_id::text
	`, memberID, orgID).Scan(&targetAccountID)
	if errors.Is(err, pgx.ErrNoRows) {
		return nil, ErrNotFound
	}
	if err != nil {
		return nil, err
	}

	affected := []string{"org:" + orgID}
	if _, err := tx.Exec(ctx, `
		UPDATE sync_scopes SET vault_key_rotation_required = TRUE, updated_at = now()
		WHERE scope_type = 'org' AND owner_id = $1::uuid
	`, orgID); err != nil {
		return nil, err
	}

	rows, err := tx.Query(ctx, `
		DELETE FROM team_members tm
		USING teams t
		WHERE tm.team_id = t.id AND t.organization_id = $1::uuid AND tm.account_id = $2::uuid
		RETURNING tm.team_id::text
	`, orgID, targetAccountID)
	if err != nil {
		return nil, err
	}
	var teamIDs []string
	for rows.Next() {
		var tid string
		if err := rows.Scan(&tid); err != nil {
			rows.Close()
			return nil, err
		}
		teamIDs = append(teamIDs, tid)
		affected = append(affected, "team:"+tid)
	}
	rows.Close()

	for _, tid := range teamIDs {
		if _, err := tx.Exec(ctx, `
			UPDATE sync_scopes SET vault_key_rotation_required = TRUE, updated_at = now()
			WHERE scope_type = 'team' AND owner_id = $1::uuid
		`, tid); err != nil {
			return nil, err
		}
	}

	if err := tx.Commit(ctx); err != nil {
		return nil, err
	}
	return affected, nil
}

// CreateTeam creates a Team Vault with an isolated sync scope team:<team_id> and assigns caller as owner.
func (s *Store) CreateTeam(ctx context.Context, callerAccountID, orgID, name, slug string) (Team, error) {
	org, err := s.Get(ctx, callerAccountID, orgID)
	if err != nil {
		return Team{}, err
	}
	if !org.CallerRole.CanManageMembers() {
		return Team{}, ErrForbidden
	}
	name = strings.TrimSpace(name)
	slug = strings.ToLower(strings.TrimSpace(slug))
	if name == "" || len(slug) < 2 {
		return Team{}, errors.New("team name and slug are required")
	}

	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return Team{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var t Team
	var createdAt time.Time
	err = tx.QueryRow(ctx, `
		INSERT INTO teams (organization_id, name, slug)
		VALUES ($1::uuid, $2, $3)
		RETURNING id::text, organization_id::text, name, slug, created_at
	`, orgID, name, slug).Scan(&t.ID, &t.OrganizationID, &t.Name, &t.Slug, &createdAt)
	if err != nil {
		if strings.Contains(err.Error(), "duplicate key") {
			return Team{}, ErrConflict
		}
		return Team{}, err
	}
	t.SyncScope = "team:" + t.ID
	owner := RoleOwner
	t.CallerRole = &owner
	t.CreatedAt = createdAt.UTC().Format(time.RFC3339)

	if _, err := tx.Exec(ctx, `
		INSERT INTO team_members (team_id, account_id, role, added_by)
		VALUES ($1::uuid, $2::uuid, 'owner', $2::uuid)
	`, t.ID, callerAccountID); err != nil {
		return Team{}, err
	}
	if _, err := tx.Exec(ctx, `
		INSERT INTO sync_scopes (scope_type, owner_id)
		VALUES ('team', $1::uuid)
	`, t.ID); err != nil {
		return Team{}, err
	}
	if err := tx.Commit(ctx); err != nil {
		return Team{}, err
	}
	return t, nil
}

// ListTeams lists all Team Vaults inside an Organization.
func (s *Store) ListTeams(ctx context.Context, callerAccountID, orgID string) ([]Team, error) {
	if _, err := s.Get(ctx, callerAccountID, orgID); err != nil {
		return nil, err
	}
	rows, err := s.pool.Query(ctx, `
		SELECT t.id::text, t.organization_id::text, t.name, t.slug, tm.role, t.created_at
		FROM teams t
		LEFT JOIN team_members tm ON tm.team_id = t.id AND tm.account_id = $2::uuid
		WHERE t.organization_id = $1::uuid
		ORDER BY t.created_at ASC
	`, orgID, callerAccountID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	out := make([]Team, 0)
	for rows.Next() {
		var t Team
		var role *string
		var createdAt time.Time
		if err := rows.Scan(&t.ID, &t.OrganizationID, &t.Name, &t.Slug, &role, &createdAt); err != nil {
			return nil, err
		}
		t.SyncScope = "team:" + t.ID
		if role != nil {
			r := Role(*role)
			t.CallerRole = &r
		}
		t.CreatedAt = createdAt.UTC().Format(time.RFC3339)
		out = append(out, t)
	}
	return out, rows.Err()
}

// AddTeamMember grants an org member access to a Team Vault.
func (s *Store) AddTeamMember(ctx context.Context, callerAccountID, orgID, teamID, targetAccountID string, role Role) (TeamMember, error) {
	org, err := s.Get(ctx, callerAccountID, orgID)
	if err != nil {
		return TeamMember{}, err
	}
	if !org.CallerRole.CanManageMembers() {
		return TeamMember{}, ErrForbidden
	}
	if !IsValidRole(role) {
		return TeamMember{}, fmt.Errorf("invalid role %q", role)
	}
	var memberID string
	err = s.pool.QueryRow(ctx, `
		INSERT INTO team_members (team_id, account_id, role, added_by)
		VALUES ($1::uuid, $2::uuid, $3, $4::uuid)
		RETURNING id::text
	`, teamID, targetAccountID, string(role), callerAccountID).Scan(&memberID)
	if err != nil {
		if strings.Contains(err.Error(), "duplicate key") {
			return TeamMember{}, ErrConflict
		}
		return TeamMember{}, err
	}
	var tm TeamMember
	var joinedAt time.Time
	err = s.pool.QueryRow(ctx, `
		SELECT tm.id::text, tm.team_id::text, tm.account_id::text, a.email, a.display_name, tm.role, tm.joined_at
		FROM team_members tm
		JOIN accounts a ON a.id = tm.account_id
		WHERE tm.id = $1::uuid
	`, memberID).Scan(&tm.ID, &tm.TeamID, &tm.AccountID, &tm.Email, &tm.DisplayName, &tm.Role, &joinedAt)
	tm.JoinedAt = joinedAt.UTC().Format(time.RFC3339)
	return tm, err
}

// RemoveTeamMember removes a member from a Team Vault and marks its scope for VK rotation.
func (s *Store) RemoveTeamMember(ctx context.Context, callerAccountID, orgID, teamID, memberID string) ([]string, error) {
	org, err := s.Get(ctx, callerAccountID, orgID)
	if err != nil {
		return nil, err
	}
	if !org.CallerRole.CanManageMembers() {
		return nil, ErrForbidden
	}
	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return nil, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	tag, err := tx.Exec(ctx, `DELETE FROM team_members WHERE id = $1::uuid AND team_id = $2::uuid`, memberID, teamID)
	if err != nil {
		return nil, err
	}
	if tag.RowsAffected() == 0 {
		return nil, ErrNotFound
	}
	if _, err := tx.Exec(ctx, `
		UPDATE sync_scopes SET vault_key_rotation_required = TRUE, updated_at = now()
		WHERE scope_type = 'team' AND owner_id = $1::uuid
	`, teamID); err != nil {
		return nil, err
	}
	if err := tx.Commit(ctx); err != nil {
		return nil, err
	}
	return []string{"team:" + teamID}, nil
}

// CreateInvitation creates a signed token invitation for an org or team vault.
func (s *Store) CreateInvitation(ctx context.Context, callerAccountID, orgID string, teamID *string, email string, role Role) (Invitation, error) {
	org, err := s.Get(ctx, callerAccountID, orgID)
	if err != nil {
		return Invitation{}, err
	}
	if !org.CallerRole.CanManageMembers() {
		return Invitation{}, ErrForbidden
	}
	if !IsValidRole(role) {
		return Invitation{}, fmt.Errorf("invalid role %q", role)
	}
	rawTok := make([]byte, 24)
	if _, err := rand.Read(rawTok); err != nil {
		return Invitation{}, err
	}
	tokenStr := base64.RawURLEncoding.EncodeToString(rawTok)
	sum := sha256.Sum256([]byte(tokenStr))
	tokHash := hex.EncodeToString(sum[:])

	expiresAt := time.Now().UTC().Add(7 * 24 * time.Hour)
	var inv Invitation
	var createdAt time.Time
	err = s.pool.QueryRow(ctx, `
		INSERT INTO invitations (organization_id, team_id, email, role, token_hash, expires_at)
		VALUES ($1::uuid, $2::uuid, $3, $4, $5, $6)
		RETURNING id::text, organization_id::text, team_id::text, email, role, created_at
	`, orgID, teamID, strings.ToLower(strings.TrimSpace(email)), string(role), tokHash, expiresAt).Scan(
		&inv.ID, &inv.OrganizationID, &inv.TeamID, &inv.Email, &inv.Role, &createdAt,
	)
	if err != nil {
		return Invitation{}, err
	}
	inv.Token = tokenStr
	inv.ExpiresAt = expiresAt.Format(time.RFC3339)
	inv.CreatedAt = createdAt.UTC().Format(time.RFC3339)
	return inv, nil
}

// AcceptInvitation validates the invitation token and adds the caller to the org (and optional team).
func (s *Store) AcceptInvitation(ctx context.Context, accountID, invitationID, rawToken string) (string, *string, Role, []string, error) {
	sum := sha256.Sum256([]byte(rawToken))
	tokHash := hex.EncodeToString(sum[:])

	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return "", nil, "", nil, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var orgID, roleStr string
	var teamID *string
	var expiresAt time.Time
	var acceptedAt *time.Time
	err = tx.QueryRow(ctx, `
		SELECT organization_id::text, team_id::text, role, expires_at, accepted_at
		FROM invitations
		WHERE id = $1::uuid AND token_hash = $2
		FOR UPDATE
	`, invitationID, tokHash).Scan(&orgID, &teamID, &roleStr, &expiresAt, &acceptedAt)
	if errors.Is(err, pgx.ErrNoRows) {
		return "", nil, "", nil, ErrNotFound
	}
	if err != nil {
		return "", nil, "", nil, err
	}
	if acceptedAt != nil || time.Now().UTC().After(expiresAt) {
		return "", nil, "", nil, ErrConflict
	}

	if _, err := tx.Exec(ctx, `
		INSERT INTO org_members (organization_id, account_id, role, has_seat)
		VALUES ($1::uuid, $2::uuid, $3, TRUE)
		ON CONFLICT (organization_id, account_id) DO NOTHING
	`, orgID, accountID, roleStr); err != nil {
		return "", nil, "", nil, err
	}
	scopes := []string{"org:" + orgID}
	if teamID != nil {
		if _, err := tx.Exec(ctx, `
			INSERT INTO team_members (team_id, account_id, role)
			VALUES ($1::uuid, $2::uuid, $3)
			ON CONFLICT (team_id, account_id) DO NOTHING
		`, *teamID, accountID, roleStr); err != nil {
			return "", nil, "", nil, err
		}
		scopes = append(scopes, "team:"+*teamID)
	}
	if _, err := tx.Exec(ctx, `UPDATE invitations SET accepted_at = now() WHERE id = $1::uuid`, invitationID); err != nil {
		return "", nil, "", nil, err
	}
	if err := tx.Commit(ctx); err != nil {
		return "", nil, "", nil, err
	}
	return orgID, teamID, Role(roleStr), scopes, nil
}

func scanOrg(row pgx.Row) (Organization, error) {
	var o Organization
	var polBytes []byte
	var createdAt time.Time
	if err := row.Scan(&o.ID, &o.Name, &o.Slug, &o.CallerRole, &o.SeatLimit, &polBytes, &createdAt); err != nil {
		return Organization{}, err
	}
	_ = json.Unmarshal(polBytes, &o.Policy)
	o.CreatedAt = createdAt.UTC().Format(time.RFC3339)
	return o, nil
}

func scanMember(row pgx.Row) (Member, error) {
	var m Member
	var joinedAt time.Time
	if err := row.Scan(&m.ID, &m.OrganizationID, &m.AccountID, &m.Email, &m.DisplayName, &m.Role, &m.HasSeat, &joinedAt); err != nil {
		return Member{}, err
	}
	m.JoinedAt = joinedAt.UTC().Format(time.RFC3339)
	return m, nil
}
