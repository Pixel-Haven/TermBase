package identity

import (
	"context"
	"errors"
	"slices"
	"testing"

	"github.com/Pixel-Haven/TermBase/cloud/internal/config"
)

func TestSuperadminAndDomainRestrictions_SaasVsSelfhosted(t *testing.T) {
	ctx := context.Background()

	// 1. Hosted SaaS defaults: pixelhaven.mv is superadmin domain
	saasCfg, err := config.Load(func(k string) (string, bool) {
		m := map[string]string{
			"PROFILE":      "saas",
			"DATABASE_URL": "postgres://u:p@localhost:5432/db",
		}
		v, ok := m[k]
		return v, ok
	})
	if err != nil {
		t.Fatalf("load saas config: %v", err)
	}
	if !slices.Contains(saasCfg.SuperadminDomains, "pixelhaven.mv") {
		t.Fatalf("expected pixelhaven.mv in saas SuperadminDomains, got %v", saasCfg.SuperadminDomains)
	}
	saasStore := NewStoreWithConfig(nil, saasCfg)
	if !saasStore.IsSuperadmin(ctx, Account{Email: "hello@pixelhaven.mv"}) {
		t.Fatalf("expected hello@pixelhaven.mv to be superadmin on PROFILE=saas")
	}
	if saasStore.IsSuperadmin(ctx, Account{Email: "someone@example.com"}) {
		t.Fatalf("expected someone@example.com NOT to be superadmin on PROFILE=saas")
	}

	// 2. Self-hosted defaults: pixelhaven.mv is NOT superadmin; custom admin + allowed domains enforced
	selfCfg, err := config.Load(func(k string) (string, bool) {
		m := map[string]string{
			"PROFILE":                "selfhosted",
			"DATABASE_URL":           "postgres://u:p@localhost:5432/db",
			"PUBLIC_ORIGIN":          "https://termbase.acme.internal",
			"SUPERADMIN_DOMAINS":     "admin.acme.internal",
			"ALLOWED_SIGNUP_DOMAINS": "acme.internal",
		}
		v, ok := m[k]
		return v, ok
	})
	if err != nil {
		t.Fatalf("load selfhosted config: %v", err)
	}
	if slices.Contains(selfCfg.SuperadminDomains, "pixelhaven.mv") {
		t.Fatalf("pixelhaven.mv MUST NOT be superadmin domain on PROFILE=selfhosted")
	}
	selfStore := NewStoreWithConfig(nil, selfCfg)
	if selfStore.IsSuperadmin(ctx, Account{Email: "hello@pixelhaven.mv"}) {
		t.Fatalf("hello@pixelhaven.mv MUST NOT be superadmin on PROFILE=selfhosted")
	}
	if !selfStore.IsSuperadmin(ctx, Account{Email: "ops@admin.acme.internal"}) {
		t.Fatalf("expected SUPERADMIN_DOMAINS ops@admin.acme.internal to be superadmin")
	}
	if !selfStore.IsSuperadmin(ctx, Account{Email: "owner@local.test", IsServerAdmin: true}) {
		t.Fatalf("expected bootstrapped IsServerAdmin account to be superadmin")
	}

	if err := selfStore.CheckEmailDomainAllowed(ctx, "dev@acme.internal"); err != nil {
		t.Fatalf("expected allowed domain acme.internal to pass, got %v", err)
	}
	if err := selfStore.CheckEmailDomainAllowed(ctx, "ops@admin.acme.internal"); err != nil {
		t.Fatalf("expected superadmin domain to bypass allowed domain restriction, got %v", err)
	}
	if err := selfStore.CheckEmailDomainAllowed(ctx, "outside@gmail.com"); !errors.Is(err, ErrDomainNotAllowed) {
		t.Fatalf("expected ErrDomainNotAllowed for outside@gmail.com, got %v", err)
	}
}
