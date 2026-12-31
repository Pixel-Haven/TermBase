package identity

import "testing"

func TestNormalizeServerOrigin(t *testing.T) {
	t.Parallel()

	cases := []struct {
		in      string
		want    string
		wantLbl string
		wantErr bool
	}{
		{"https://ssh.corp.mv/", "https://ssh.corp.mv", "ssh.corp.mv", false},
		{"https://SSH.CORP.MV:443/v2/me", "https://ssh.corp.mv", "ssh.corp.mv", false},
		{"ssh.dhivehiinsurance.net", "https://ssh.dhivehiinsurance.net", "ssh.dhivehiinsurance.net", false},
		{"https://vault.internal:8443", "https://vault.internal:8443", "vault.internal", false},
		{"http://10.20.0.5:8080/", "http://10.20.0.5:8080", "10.20.0.5", false},
		{"http://localhost:8080", "http://localhost:8080", "localhost", false},
		{"http://termbase.internal", "http://termbase.internal", "termbase.internal", false},
		{"http://public.example.com", "", "", true},
		{"https://user:pass@ssh.corp.mv", "", "", true},
		{"javascript:alert(1)", "", "", true},
		{"", "", "", true},
	}

	for _, tc := range cases {
		got, lbl, err := NormalizeServerOrigin(tc.in)
		if tc.wantErr {
			if err == nil {
				t.Errorf("NormalizeServerOrigin(%q) = (%q, %q, nil), want error", tc.in, got, lbl)
			}
			continue
		}
		if err != nil {
			t.Errorf("NormalizeServerOrigin(%q) unexpected error: %v", tc.in, err)
			continue
		}
		if got != tc.want || lbl != tc.wantLbl {
			t.Errorf("NormalizeServerOrigin(%q) = (%q, %q), want (%q, %q)", tc.in, got, lbl, tc.want, tc.wantLbl)
		}
	}
}
