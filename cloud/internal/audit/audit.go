// Package audit records and exports structured compliance audit events across auth,
// vault access, RBAC membership mutations, key rotations, and device revocations.
package audit

import "time"

// Event represents an immutable compliance audit log entry.
type Event struct {
	ID             string
	OrganizationID string
	ActorAccountID string
	ActorDeviceID  string
	Action         string
	TargetType     string
	TargetID       string
	CreatedAt      time.Time
}
