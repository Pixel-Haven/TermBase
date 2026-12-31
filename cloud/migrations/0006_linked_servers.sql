-- TermBase Cloud — Account-Synced Linked Self-Hosted Servers
-- Forward-only PostgreSQL 18 migration.
-- Stores non-secret server bookmarks (origin, label, personal-vault opt-in) on the user's
-- primary account so every desktop/mobile device automatically discovers which self-hosted
-- TermBase servers to check for orgs, nested teams, and pending invitations.
-- OAuth tokens, refresh tokens, and E2EE keys for linked servers NEVER leave the user's device.

CREATE TABLE IF NOT EXISTS account_linked_servers (
    id                     UUID PRIMARY KEY DEFAULT uuidv7(),
    account_id             UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    origin                 TEXT NOT NULL,
    label                  TEXT NOT NULL,
    include_personal_vault BOOLEAN NOT NULL DEFAULT FALSE,
    created_at             TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at             TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (account_id, origin)
);

CREATE INDEX IF NOT EXISTS idx_account_linked_servers_account
    ON account_linked_servers (account_id, created_at ASC);
