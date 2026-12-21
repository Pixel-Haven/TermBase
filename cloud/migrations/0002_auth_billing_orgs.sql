-- TermBase Cloud migration 0002: Argon2id password credentials, Google OIDC upstream state,
-- nested teams, invitation lifecycle, and real Swipe Merchants API billing/donation columns.

ALTER TABLE accounts
    ADD COLUMN IF NOT EXISTS updated_at TIMESTAMPTZ NOT NULL DEFAULT now();

CREATE TABLE IF NOT EXISTS account_passwords (
    account_id    UUID PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    password_hash TEXT NOT NULL,
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS oauth_upstream_states (
    state_hash           TEXT PRIMARY KEY,
    provider             TEXT NOT NULL,
    browser_binding_hash TEXT NOT NULL,
    client_id            TEXT NOT NULL,
    redirect_uri         TEXT NOT NULL,
    scope                TEXT NOT NULL,
    client_state         TEXT NOT NULL,
    code_challenge       TEXT NOT NULL,
    pkce_verifier        TEXT NOT NULL,
    oidc_nonce           TEXT NOT NULL,
    expires_at           TIMESTAMPTZ NOT NULL,
    consumed_at          TIMESTAMPTZ,
    created_at           TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_oauth_upstream_states_expires_at
    ON oauth_upstream_states (expires_at);

-- Nested teams support within Organizations.
ALTER TABLE teams
    ADD COLUMN IF NOT EXISTS parent_team_id UUID REFERENCES teams(id) ON DELETE CASCADE;

CREATE INDEX IF NOT EXISTS idx_teams_parent_team_id
    ON teams (parent_team_id);

-- Invitation lifecycle (unified incoming invitations + decline/revoke auditability).
ALTER TABLE invitations
    ADD COLUMN IF NOT EXISTS invited_by  UUID REFERENCES accounts(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS declined_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS revoked_at  TIMESTAMPTZ;

CREATE INDEX IF NOT EXISTS idx_invitations_email_pending
    ON invitations (lower(email))
    WHERE accepted_at IS NULL AND declined_at IS NULL AND revoked_at IS NULL;

-- Real Swipe Merchants API OAuth2 payment tracking on subscriptions.
ALTER TABLE subscriptions
    ADD COLUMN IF NOT EXISTS payment_type         TEXT,
    ADD COLUMN IF NOT EXISTS amount_numeric       NUMERIC(12, 2),
    ADD COLUMN IF NOT EXISTS swipe_payment_id     TEXT,
    ADD COLUMN IF NOT EXISTS swipe_reference      TEXT,
    ADD COLUMN IF NOT EXISTS swipe_short_code     TEXT,
    ADD COLUMN IF NOT EXISTS swipe_payment_url    TEXT,
    ADD COLUMN IF NOT EXISTS swipe_qr_data        TEXT,
    ADD COLUMN IF NOT EXISTS recipient_vpa        TEXT,
    ADD COLUMN IF NOT EXISTS sender_vpa           TEXT,
    ADD COLUMN IF NOT EXISTS net_amount           NUMERIC(12, 2),
    ADD COLUMN IF NOT EXISTS fee_amount           NUMERIC(12, 2),
    ADD COLUMN IF NOT EXISTS gross_amount         NUMERIC(12, 2),
    ADD COLUMN IF NOT EXISTS current_period_start TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS completed_at         TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS created_at           TIMESTAMPTZ NOT NULL DEFAULT now();

CREATE INDEX IF NOT EXISTS idx_subscriptions_swipe_payment_id
    ON subscriptions (swipe_payment_id)
    WHERE swipe_payment_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_subscriptions_swipe_reference
    ON subscriptions (swipe_reference)
    WHERE swipe_reference IS NOT NULL;

-- Real Swipe Merchants API OAuth2 payment tracking on donations.
ALTER TABLE donations
    ADD COLUMN IF NOT EXISTS swipe_payment_id TEXT,
    ADD COLUMN IF NOT EXISTS swipe_reference  TEXT,
    ADD COLUMN IF NOT EXISTS swipe_short_code TEXT,
    ADD COLUMN IF NOT EXISTS recipient_vpa    TEXT,
    ADD COLUMN IF NOT EXISTS sender_vpa       TEXT,
    ADD COLUMN IF NOT EXISTS net_amount       NUMERIC(12, 2),
    ADD COLUMN IF NOT EXISTS fee_amount       NUMERIC(12, 2),
    ADD COLUMN IF NOT EXISTS gross_amount     NUMERIC(12, 2),
    ADD COLUMN IF NOT EXISTS completed_at     TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS updated_at       TIMESTAMPTZ NOT NULL DEFAULT now();

CREATE INDEX IF NOT EXISTS idx_donations_swipe_payment_id
    ON donations (swipe_payment_id)
    WHERE swipe_payment_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_donations_swipe_reference
    ON donations (swipe_reference)
    WHERE swipe_reference IS NOT NULL;
