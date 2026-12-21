-- TermBase Cloud initial schema (PostgreSQL 18+, native uuidv7() primary keys).

CREATE TABLE IF NOT EXISTS accounts (
    id UUID PRIMARY KEY DEFAULT uuidv7(),
    email TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL,
    email_verified_at TIMESTAMPTZ,
    locked_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS account_identities (
    id UUID PRIMARY KEY DEFAULT uuidv7(),
    account_id UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    provider TEXT NOT NULL,
    issuer TEXT NOT NULL,
    subject TEXT NOT NULL,
    encrypted_idp_refresh BYTEA,
    last_revalidated_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (issuer, subject)
);

CREATE TABLE IF NOT EXISTS devices (
    id UUID PRIMARY KEY DEFAULT uuidv7(),
    account_id UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    machine_id_hash TEXT NOT NULL,
    install_id UUID NOT NULL,
    platform TEXT NOT NULL CHECK (platform IN ('macos', 'linux', 'windows', 'ios')),
    name TEXT NOT NULL,
    app_version TEXT NOT NULL,
    os_version TEXT NOT NULL,
    key_device_id UUID NOT NULL,
    dsk_public_key_b64 TEXT NOT NULL,
    dek_public_key_b64 TEXT NOT NULL,
    approved BOOLEAN NOT NULL DEFAULT TRUE,
    revoked_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (account_id, install_id),
    UNIQUE (key_device_id)
);

CREATE INDEX IF NOT EXISTS idx_devices_account ON devices (account_id);

CREATE TABLE IF NOT EXISTS organizations (
    id UUID PRIMARY KEY DEFAULT uuidv7(),
    name TEXT NOT NULL,
    slug TEXT NOT NULL UNIQUE,
    seat_limit INTEGER NOT NULL DEFAULT 5 CHECK (seat_limit >= 1),
    policy_json JSONB NOT NULL DEFAULT '{"key_sync":true,"hook_sync":false,"session_log_sync":false}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS org_members (
    id UUID PRIMARY KEY DEFAULT uuidv7(),
    organization_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    account_id UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'member', 'readonly')),
    has_seat BOOLEAN NOT NULL DEFAULT TRUE,
    invited_by UUID REFERENCES accounts(id) ON DELETE SET NULL,
    joined_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (organization_id, account_id)
);

CREATE INDEX IF NOT EXISTS idx_org_members_account ON org_members (account_id);

CREATE TABLE IF NOT EXISTS teams (
    id UUID PRIMARY KEY DEFAULT uuidv7(),
    organization_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    slug TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (organization_id, slug)
);

CREATE TABLE IF NOT EXISTS team_members (
    id UUID PRIMARY KEY DEFAULT uuidv7(),
    team_id UUID NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    account_id UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'member', 'readonly')),
    added_by UUID REFERENCES accounts(id) ON DELETE SET NULL,
    joined_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (team_id, account_id)
);

CREATE INDEX IF NOT EXISTS idx_team_members_account ON team_members (account_id);

CREATE TABLE IF NOT EXISTS invitations (
    id UUID PRIMARY KEY DEFAULT uuidv7(),
    organization_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    team_id UUID REFERENCES teams(id) ON DELETE CASCADE,
    email TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'member', 'readonly')),
    token_hash TEXT NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    accepted_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS sync_scopes (
    id UUID PRIMARY KEY DEFAULT uuidv7(),
    scope_type TEXT NOT NULL CHECK (scope_type IN ('personal', 'org', 'team')),
    owner_id UUID NOT NULL,
    epoch BIGINT NOT NULL DEFAULT 1 CHECK (epoch >= 1),
    epoch_revision BIGINT NOT NULL DEFAULT 0 CHECK (epoch_revision >= 0),
    head_revision BIGINT NOT NULL DEFAULT 0 CHECK (head_revision >= 0),
    vault_key_rotation_required BOOLEAN NOT NULL DEFAULT FALSE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (scope_type, owner_id)
);

CREATE TABLE IF NOT EXISTS sync_records (
    scope_id UUID NOT NULL REFERENCES sync_scopes(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    record_id TEXT NOT NULL,
    version BIGINT NOT NULL CHECK (version >= 1),
    revision BIGINT NOT NULL CHECK (revision >= 1),
    fields JSONB,
    deleted_at TIMESTAMPTZ,
    updated_by UUID REFERENCES accounts(id) ON DELETE SET NULL,
    updated_device UUID,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (scope_id, kind, record_id)
);

CREATE INDEX IF NOT EXISTS idx_sync_records_scope_revision ON sync_records (scope_id, revision);

CREATE TABLE IF NOT EXISTS sync_stopped_states (
    scope_id UUID NOT NULL REFERENCES sync_scopes(id) ON DELETE CASCADE,
    key_device_id UUID NOT NULL,
    reason TEXT NOT NULL,
    stopped_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (scope_id, key_device_id)
);

CREATE TABLE IF NOT EXISTS idempotency_keys (
    account_id UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    scope_id UUID NOT NULL REFERENCES sync_scopes(id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    request_sha256 TEXT NOT NULL,
    status_code INTEGER NOT NULL,
    response_body JSONB NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (account_id, scope_id, key)
);

CREATE INDEX IF NOT EXISTS idx_idempotency_expires ON idempotency_keys (expires_at);

CREATE TABLE IF NOT EXISTS oauth_auth_codes (
    code_hash TEXT PRIMARY KEY,
    account_id UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    client_id TEXT NOT NULL,
    redirect_uri TEXT NOT NULL,
    scope TEXT NOT NULL,
    code_challenge TEXT NOT NULL,
    auth_time TIMESTAMPTZ NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    used_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS oauth_refresh_tokens (
    id UUID PRIMARY KEY DEFAULT uuidv7(),
    token_hash TEXT NOT NULL UNIQUE,
    family_id UUID NOT NULL,
    account_id UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    client_id TEXT NOT NULL,
    scope TEXT NOT NULL,
    auth_time TIMESTAMPTZ NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    used_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_oauth_refresh_family ON oauth_refresh_tokens (family_id);

CREATE TABLE IF NOT EXISTS subscriptions (
    id UUID PRIMARY KEY DEFAULT uuidv7(),
    account_id UUID REFERENCES accounts(id) ON DELETE CASCADE,
    organization_id UUID REFERENCES organizations(id) ON DELETE CASCADE,
    plan_code TEXT NOT NULL,
    billing_cycle TEXT NOT NULL CHECK (billing_cycle IN ('monthly', 'annual')),
    currency TEXT NOT NULL CHECK (currency IN ('USD', 'MVR')),
    seats INTEGER NOT NULL DEFAULT 1 CHECK (seats >= 1),
    status TEXT NOT NULL CHECK (status IN ('pending', 'active', 'past_due', 'canceled', 'expired')),
    swipe_tx_id TEXT UNIQUE,
    current_period_end TIMESTAMPTZ,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS donations (
    id UUID PRIMARY KEY DEFAULT uuidv7(),
    currency TEXT NOT NULL CHECK (currency IN ('USD', 'MVR')),
    amount_minor BIGINT NOT NULL CHECK (amount_minor >= 100),
    payment_type TEXT NOT NULL CHECK (payment_type IN ('LINK', 'QR', 'CONTACT')),
    swipe_tx_id TEXT UNIQUE,
    payment_url TEXT,
    qr_payload TEXT,
    status TEXT NOT NULL CHECK (status IN ('pending', 'paid', 'failed', 'expired')),
    supporter_name TEXT,
    message TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS swipe_webhook_events (
    event_id TEXT PRIMARY KEY,
    event_type TEXT NOT NULL,
    transaction_id TEXT NOT NULL,
    processed_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS audit_events (
    id UUID PRIMARY KEY DEFAULT uuidv7(),
    organization_id UUID REFERENCES organizations(id) ON DELETE CASCADE,
    actor_account_id UUID REFERENCES accounts(id) ON DELETE SET NULL,
    actor_device_id UUID,
    action TEXT NOT NULL,
    target_type TEXT NOT NULL,
    target_id TEXT,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    ip_addr TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_audit_events_org_created ON audit_events (organization_id, created_at DESC, id DESC);
