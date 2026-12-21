// Package orgs manages Organizations, 4-tier RBAC membership, seat limits, and invitations.
package orgs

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

// CanWriteVault reports whether role is permitted to push mutations to an E2EE sync scope.
func (r Role) CanWriteVault() bool {
	return r == RoleOwner || r == RoleAdmin || r == RoleMember
}
