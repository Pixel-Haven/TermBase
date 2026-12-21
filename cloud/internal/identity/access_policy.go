package identity

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"
)

// ErrDomainNotAllowed is returned when ALLOWED_SIGNUP_DOMAINS / server access settings reject an email domain.
var ErrDomainNotAllowed = errors.New("sign-in is restricted to approved email domains on this server")

// ErrEmailConfigRequired is returned when an operator tries to enable magic link logins without outbound email configured.
var ErrEmailConfigRequired = errors.New("outbound email must be configured before enabling magic link logins")

// AccessSettings represents env-configured baseline rules and DB-editable superadmin/domain/login rules.
type AccessSettings struct {
	Profile                  string     `json:"profile"`
	EnvSuperadminEmails      []string   `json:"env_superadmin_emails"`
	EnvSuperadminDomains     []string   `json:"env_superadmin_domains"`
	EnvAllowedDomains        []string   `json:"env_allowed_domains"`
	SuperadminEmails         []string   `json:"superadmin_emails"`
	SuperadminDomains        []string   `json:"superadmin_domains"`
	AllowedDomains           []string   `json:"allowed_domains"`
	EffectiveSuperadminEmail []string   `json:"effective_superadmin_emails"`
	EffectiveSuperadminDom   []string   `json:"effective_superadmin_domains"`
	EffectiveAllowedDomains  []string   `json:"effective_allowed_domains"`
	EnvEmailLoginMode        string     `json:"env_email_login_mode"`
	EmailLoginMode           string     `json:"email_login_mode"`
	EffectiveEmailLoginMode  string     `json:"effective_email_login_mode"`
	MailEnabled              bool       `json:"mail_enabled"`
	MailDriver               string     `json:"mail_driver"`
	MailFromAddress          string     `json:"mail_from_address"`
	UpdatedAt                *time.Time `json:"updated_at,omitempty"`
}

// AccountDirectoryItem is a minimal account summary returned to superadmins.
type AccountDirectoryItem struct {
	AccountID     string    `json:"account_id"`
	Email         string    `json:"email"`
	DisplayName   string    `json:"display_name"`
	IsServerAdmin bool      `json:"is_server_admin"`
	IsSuperadmin  bool      `json:"is_superadmin"`
	CreatedAt     time.Time `json:"created_at"`
}

func emailDomain(email string) string {
	norm := strings.ToLower(strings.TrimSpace(email))
	at := strings.LastIndexByte(norm, '@')
	if at <= 0 || at >= len(norm)-1 {
		return ""
	}
	return norm[at+1:]
}

func nonNilSlice(in []string) []string {
	if in == nil {
		return []string{}
	}
	return in
}

func mergeUniqueStrings(a, b []string) []string {
	seen := make(map[string]struct{}, len(a)+len(b))
	out := make([]string, 0, len(a)+len(b))
	for _, list := range [][]string{a, b} {
		for _, item := range list {
			v := strings.ToLower(strings.TrimSpace(item))
			if v == "" {
				continue
			}
			if _, ok := seen[v]; ok {
				continue
			}
			seen[v] = struct{}{}
			out = append(out, v)
		}
	}
	return out
}

func normalizeDomainList(in []string) ([]string, error) {
	seen := make(map[string]struct{}, len(in))
	out := make([]string, 0, len(in))
	for _, raw := range in {
		d := strings.ToLower(strings.TrimSpace(raw))
		d = strings.TrimPrefix(d, "@")
		if d == "" {
			continue
		}
		if strings.ContainsAny(d, " \t\r\n/@") || !strings.Contains(d, ".") || strings.HasPrefix(d, ".") || strings.HasSuffix(d, ".") || len(d) > 253 {
			return nil, fmt.Errorf("%w: invalid domain %q", ErrInvalidInput, raw)
		}
		if _, ok := seen[d]; ok {
			continue
		}
		seen[d] = struct{}{}
		out = append(out, d)
	}
	return out, nil
}

func normalizeEmailList(in []string) ([]string, error) {
	seen := make(map[string]struct{}, len(in))
	out := make([]string, 0, len(in))
	for _, raw := range in {
		trimmed := strings.TrimSpace(raw)
		if trimmed == "" {
			continue
		}
		norm, err := normalizeAndValidateEmail(trimmed)
		if err != nil {
			return nil, fmt.Errorf("%w: invalid email %q", ErrInvalidInput, raw)
		}
		if _, ok := seen[norm]; ok {
			continue
		}
		seen[norm] = struct{}{}
		out = append(out, norm)
	}
	return out, nil
}

func (s *Store) loadDBAccessSettings(ctx context.Context) (saEmails, saDomains, allowedDomains []string, emailLoginMode string, updatedAt *time.Time, err error) {
	if s.pool == nil {
		return []string{}, []string{}, []string{}, "", nil, nil
	}
	var upd time.Time
	err = s.pool.QueryRow(ctx, `
		SELECT superadmin_emails, superadmin_domains, allowed_domains, COALESCE(email_login_mode, ''), updated_at
		FROM server_access_settings
		WHERE id = 1
	`).Scan(&saEmails, &saDomains, &allowedDomains, &emailLoginMode, &upd)
	if errors.Is(err, pgx.ErrNoRows) {
		return []string{}, []string{}, []string{}, "", nil, nil
	}
	if err != nil {
		if strings.Contains(err.Error(), "email_login_mode") && strings.Contains(err.Error(), "does not exist") {
			err = s.pool.QueryRow(ctx, `
				SELECT superadmin_emails, superadmin_domains, allowed_domains, updated_at
				FROM server_access_settings
				WHERE id = 1
			`).Scan(&saEmails, &saDomains, &allowedDomains, &upd)
			if errors.Is(err, pgx.ErrNoRows) {
				return []string{}, []string{}, []string{}, "", nil, nil
			}
			if err != nil {
				return nil, nil, nil, "", nil, err
			}
			return nonNilSlice(saEmails), nonNilSlice(saDomains), nonNilSlice(allowedDomains), "", &upd, nil
		}
		if strings.Contains(err.Error(), "server_access_settings") && strings.Contains(err.Error(), "does not exist") {
			return []string{}, []string{}, []string{}, "", nil, nil
		}
		return nil, nil, nil, "", nil, err
	}
	return nonNilSlice(saEmails), nonNilSlice(saDomains), nonNilSlice(allowedDomains), strings.ToLower(strings.TrimSpace(emailLoginMode)), &upd, nil
}

// GetAccessSettings returns effective and editable superadmin/domain/email-login rules.
func (s *Store) GetAccessSettings(ctx context.Context) (AccessSettings, error) {
	dbEmails, dbDomains, dbAllowed, dbLoginMode, upd, err := s.loadDBAccessSettings(ctx)
	if err != nil {
		return AccessSettings{}, err
	}
	envEmails := nonNilSlice(s.cfg.SuperadminEmails)
	envDomains := nonNilSlice(s.cfg.SuperadminDomains)
	envAllowed := nonNilSlice(s.cfg.AllowedSignupDomains)

	envLoginMode := strings.ToLower(strings.TrimSpace(s.cfg.AuthEmailLoginMode))
	if envLoginMode == "" {
		envLoginMode = "password"
	}
	mailEnabled := s.cfg.MailConfigured()
	effectiveLoginMode := envLoginMode
	if dbLoginMode == "password" || dbLoginMode == "magic_link" || dbLoginMode == "both" {
		effectiveLoginMode = dbLoginMode
	}
	if !mailEnabled && effectiveLoginMode != "password" {
		effectiveLoginMode = "password"
	}
	mailDriver := "disabled"
	if mailEnabled {
		mailDriver = strings.ToLower(strings.TrimSpace(s.cfg.MailDriver))
	}

	return AccessSettings{
		Profile:                  string(s.cfg.Profile),
		EnvSuperadminEmails:      envEmails,
		EnvSuperadminDomains:     envDomains,
		EnvAllowedDomains:        envAllowed,
		SuperadminEmails:         dbEmails,
		SuperadminDomains:        dbDomains,
		AllowedDomains:           dbAllowed,
		EffectiveSuperadminEmail: mergeUniqueStrings(envEmails, dbEmails),
		EffectiveSuperadminDom:   mergeUniqueStrings(envDomains, dbDomains),
		EffectiveAllowedDomains:  mergeUniqueStrings(envAllowed, dbAllowed),
		EnvEmailLoginMode:        envLoginMode,
		EmailLoginMode:           dbLoginMode,
		EffectiveEmailLoginMode:  effectiveLoginMode,
		MailEnabled:              mailEnabled,
		MailDriver:               mailDriver,
		MailFromAddress:          s.cfg.MailFromAddress,
		UpdatedAt:                upd,
	}, nil
}

// UpdateAccessSettings persists runtime superadmin, allowed-domain, and optional email login mode rules.
func (s *Store) UpdateAccessSettings(ctx context.Context, actorID string, saEmails, saDomains, allowedDomains []string, emailLoginMode *string) (AccessSettings, error) {
	normEmails, err := normalizeEmailList(saEmails)
	if err != nil {
		return AccessSettings{}, err
	}
	normSADomains, err := normalizeDomainList(saDomains)
	if err != nil {
		return AccessSettings{}, err
	}
	normAllowed, err := normalizeDomainList(allowedDomains)
	if err != nil {
		return AccessSettings{}, err
	}

	nextMode := ""
	if emailLoginMode != nil {
		nextMode = strings.ToLower(strings.TrimSpace(*emailLoginMode))
		switch nextMode {
		case "", "password":
		case "magic_link", "both":
			if !s.cfg.MailConfigured() {
				return AccessSettings{}, ErrEmailConfigRequired
			}
		default:
			return AccessSettings{}, fmt.Errorf("%w: email_login_mode must be password, magic_link, or both", ErrInvalidInput)
		}
	} else {
		_, _, _, existingMode, _, _ := s.loadDBAccessSettings(ctx)
		nextMode = existingMode
	}

	_, err = s.pool.Exec(ctx, `
		INSERT INTO server_access_settings (id, superadmin_emails, superadmin_domains, allowed_domains, email_login_mode, updated_by, updated_at)
		VALUES (1, $1, $2, $3, $4, $5::uuid, now())
		ON CONFLICT (id) DO UPDATE SET
			superadmin_emails  = EXCLUDED.superadmin_emails,
			superadmin_domains = EXCLUDED.superadmin_domains,
			allowed_domains    = EXCLUDED.allowed_domains,
			email_login_mode   = EXCLUDED.email_login_mode,
			updated_by         = EXCLUDED.updated_by,
			updated_at         = now()
	`, normEmails, normSADomains, normAllowed, nextMode, actorID)
	if err != nil {
		return AccessSettings{}, fmt.Errorf("update server access settings: %w", err)
	}
	return s.GetAccessSettings(ctx)
}

// IsSuperadmin returns true if acc holds superadmin privileges via DB flag, env config, or DB settings.
func (s *Store) IsSuperadmin(ctx context.Context, acc Account) bool {
	if acc.IsServerAdmin {
		return true
	}
	normEmail := strings.ToLower(strings.TrimSpace(acc.Email))
	dom := emailDomain(normEmail)
	if slices.Contains(s.cfg.SuperadminEmails, normEmail) || (dom != "" && slices.Contains(s.cfg.SuperadminDomains, dom)) {
		return true
	}
	dbEmails, dbDomains, _, _, _, err := s.loadDBAccessSettings(ctx)
	if err != nil {
		return false
	}
	return slices.Contains(dbEmails, normEmail) || (dom != "" && slices.Contains(dbDomains, dom))
}

// CheckEmailDomainAllowed enforces optional ALLOWED_SIGNUP_DOMAINS / DB allowed_domains restrictions.
func (s *Store) CheckEmailDomainAllowed(ctx context.Context, email string) error {
	normEmail := strings.ToLower(strings.TrimSpace(email))
	dom := emailDomain(normEmail)
	settings, err := s.GetAccessSettings(ctx)
	if err != nil {
		return err
	}
	if len(settings.EffectiveAllowedDomains) == 0 {
		return nil
	}
	if slices.Contains(settings.EffectiveSuperadminEmail, normEmail) || (dom != "" && slices.Contains(settings.EffectiveSuperadminDom, dom)) {
		return nil
	}
	if s.pool != nil {
		var isAdmin bool
		if qErr := s.pool.QueryRow(ctx, `SELECT is_server_admin FROM accounts WHERE email = $1`, normEmail).Scan(&isAdmin); qErr == nil && isAdmin {
			return nil
		}
	}
	if dom != "" && slices.Contains(settings.EffectiveAllowedDomains, dom) {
		return nil
	}
	return fmt.Errorf("%w (allowed: %s)", ErrDomainNotAllowed, strings.Join(settings.EffectiveAllowedDomains, ", "))
}

// ListAccounts returns recent accounts for the superadmin directory.
func (s *Store) ListAccounts(ctx context.Context, limit int) ([]AccountDirectoryItem, error) {
	if limit <= 0 || limit > 500 {
		limit = 200
	}
	rows, err := s.pool.Query(ctx, `
		SELECT id::text, email, display_name, is_server_admin, created_at
		FROM accounts
		ORDER BY created_at DESC
		LIMIT $1
	`, limit)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := make([]AccountDirectoryItem, 0)
	for rows.Next() {
		var item AccountDirectoryItem
		if err := rows.Scan(&item.AccountID, &item.Email, &item.DisplayName, &item.IsServerAdmin, &item.CreatedAt); err != nil {
			return nil, err
		}
		item.IsSuperadmin = s.IsSuperadmin(ctx, Account{
			ID:            item.AccountID,
			Email:         item.Email,
			IsServerAdmin: item.IsServerAdmin,
		})
		out = append(out, item)
	}
	return out, rows.Err()
}
