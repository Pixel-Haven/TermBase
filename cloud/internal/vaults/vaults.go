// Package vaults manages Personal, Organization, and isolated Team Vault scopes and sync policies.
package vaults

// Policy holds organization-wide E2EE vault sync toggles.
type Policy struct {
	KeySync        bool `json:"key_sync"`
	HookSync       bool `json:"hook_sync"`
	SessionLogSync bool `json:"session_log_sync"`
}

// ScopeType classifies a vault synchronization scope.
type ScopeType string

const (
	// ScopePersonal is a user's private personal vault.
	ScopePersonal ScopeType = "personal"
	// ScopeOrg is an organization-wide shared vault.
	ScopeOrg ScopeType = "org"
	// ScopeTeam is an isolated Team Vault with its own per-vault E2EE key.
	ScopeTeam ScopeType = "team"
)
