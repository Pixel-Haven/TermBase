package billing

import (
	"strings"
	"testing"
)

func TestComputeAdjustmentAmounts(t *testing.T) {
	// 100% comp Team annual 10 seats ($78/seat/yr = $780 subtotal, $780 discount, $0 net)
	sub, disc, total, pct := ComputeAdjustmentAmounts("team_annual", 10, "USD", "comp", 0, nil)
	if sub != 78000 {
		t.Fatalf("expected 78000 cents subtotal for team_annual 10 seats, got %d", sub)
	}
	if disc != 78000 || total != 0 || pct != 100 {
		t.Fatalf("unexpected comp calculation: sub=%d disc=%d total=%d pct=%v", sub, disc, total, pct)
	}

	// 50% discount on Pro monthly ($5.00 -> $2.50)
	sub, disc, total, pct = ComputeAdjustmentAmounts("pro_monthly", 1, "USD", "percent", 50, nil)
	if sub != 500 || disc != 250 || total != 250 || pct != 50 {
		t.Fatalf("unexpected 50%% discount math: sub=%d disc=%d total=%d pct=%v", sub, disc, total, pct)
	}

	// Fixed custom negotiated rate ($20.00 = 2000 cents) on Team annual 5 seats ($390.00)
	fixed := int64(2000)
	sub, disc, total, pct = ComputeAdjustmentAmounts("team_annual", 5, "USD", "fixed", 0, &fixed)
	if sub != 39000 || total != 2000 || disc != 37000 || pct <= 90 {
		t.Fatalf("unexpected fixed discount math: sub=%d disc=%d total=%d pct=%v", sub, disc, total, pct)
	}

	// Free plan always zero
	sub, disc, total, pct = ComputeAdjustmentAmounts("free", 1, "USD", "comp", 100, nil)
	if sub != 0 || disc != 0 || total != 0 || pct != 0 {
		t.Fatalf("expected free plan 0/0/0/0, got %d/%d/%d/%v", sub, disc, total, pct)
	}
}

func TestFormatDiscountLabel(t *testing.T) {
	lbl := formatDiscountLabel("comp", 100, "Founding Creator — Pixel Haven")
	if !strings.Contains(lbl, "Founding Creator") || !strings.Contains(lbl, "100% Comp") {
		t.Fatalf("unexpected comp label: %q", lbl)
	}
	lblPct := formatDiscountLabel("percent", 25, "Startup Program")
	if !strings.Contains(lblPct, "Startup Program") || !strings.Contains(lblPct, "25% off") {
		t.Fatalf("unexpected percent label: %q", lblPct)
	}
}
