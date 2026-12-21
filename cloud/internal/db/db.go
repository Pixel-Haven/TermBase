// Package db provides PostgreSQL 18 connection and forward-only uuidv7() migration seams.
package db

import "context"

// MinimumPostgresMajorVersion is the minimum PostgreSQL major version required for native uuidv7().
const MinimumPostgresMajorVersion = 18

// Pinger abstracts database readiness checks.
type Pinger interface {
	Ping(ctx context.Context) error
}
