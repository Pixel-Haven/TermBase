// Package migrations embeds forward-only PostgreSQL 18 SQL migrations.
package migrations

import "embed"

// FS holds all ordered *.sql migration files.
//
//go:embed *.sql
var FS embed.FS
