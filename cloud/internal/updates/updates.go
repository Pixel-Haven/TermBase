// Package updates serves Ed25519-signed OTA application update checks (termbase-update-v1).
// In PROFILE=selfhosted, zero outbound network requests are performed unless explicitly configured.
package updates

import (
	"encoding/base64"
	"encoding/json"
	"fmt"
	"os"
	"strconv"
	"strings"

	"github.com/Pixel-Haven/TermBase/cloud/internal/config"
	"github.com/Pixel-Haven/TermBase/cloud/internal/entitlements"
)

// SignatureDomain is the immutable Ed25519 domain separation prefix for OTA manifests.
const SignatureDomain = "termbase-update-v1"

// Artifact describes a signed platform binary release.
type Artifact struct {
	Filename    string `json:"filename"`
	DownloadURL string `json:"download_url"`
	SizeBytes   int64  `json:"size_bytes"`
	SHA256      string `json:"sha256"`
}

// CheckResponse matches core/openapi/v2.openapi.json OtaUpdateCheckResponse.
type CheckResponse struct {
	UpdateAvailable bool      `json:"update_available"`
	LatestVersion   string    `json:"latest_version"`
	BuildNumber     int64     `json:"build_number"`
	ReleaseNotes    string    `json:"release_notes"`
	Artifact        *Artifact `json:"artifact"`
	SignatureDomain string    `json:"signature_domain"`
	SignatureB64    string    `json:"signature_b64"`
	SigningKid      string    `json:"signing_kid"`
}

// ManifestFile represents an operator-supplied local OTA manifest JSON.
type ManifestFile struct {
	LatestVersion string              `json:"latest_version"`
	BuildNumber   int64               `json:"build_number"`
	ReleaseNotes  string              `json:"release_notes"`
	Artifacts     map[string]Artifact `json:"artifacts"`
}

// Service evaluates OTA update checks and signs canonical responses with Ed25519.
type Service struct {
	cfg    config.Config
	signer *entitlements.Signer
}

// NewService constructs an OTA update Service.
func NewService(cfg config.Config, signer *entitlements.Signer) *Service {
	return &Service{cfg: cfg, signer: signer}
}

// Check evaluates update availability for (platform, arch, currentVersion).
// Strictly makes ZERO external HTTP calls when PROFILE=selfhosted.
func (s *Service) Check(platform, arch, currentVersion string) (CheckResponse, error) {
	if platform != "macos" && platform != "linux" && platform != "windows" && platform != "ios" {
		return CheckResponse{}, fmt.Errorf("unsupported platform %q", platform)
	}
	if arch != "arm64" && arch != "x64" {
		return CheckResponse{}, fmt.Errorf("unsupported arch %q", arch)
	}

	latest := currentVersion
	buildNum := int64(1)
	notes := "You are running the latest version of TermBase."
	var art *Artifact

	if s.cfg.UpdateManifestFile != "" {
		raw, err := os.ReadFile(s.cfg.UpdateManifestFile)
		if err != nil {
			return CheckResponse{}, fmt.Errorf("read local update manifest: %w", err)
		}
		var m ManifestFile
		if err := json.Unmarshal(raw, &m); err != nil {
			return CheckResponse{}, fmt.Errorf("parse local update manifest: %w", err)
		}
		latest = m.LatestVersion
		buildNum = m.BuildNumber
		notes = m.ReleaseNotes
		if a, ok := m.Artifacts[platform+"-"+arch]; ok {
			copyArt := a
			art = &copyArt
		}
	}

	available := compareSemver(latest, currentVersion) > 0 && art != nil
	if !available {
		art = nil
	}

	canonicalPayload := fmt.Sprintf("%s|%s|%s|%s|%d", SignatureDomain, platform, arch, latest, buildNum)
	if art != nil {
		canonicalPayload += "|" + art.SHA256 + "|" + art.DownloadURL
	}
	sig := s.signer.SignBytes([]byte(canonicalPayload))

	return CheckResponse{
		UpdateAvailable: available,
		LatestVersion:   latest,
		BuildNumber:     buildNum,
		ReleaseNotes:    notes,
		Artifact:        art,
		SignatureDomain: SignatureDomain,
		SignatureB64:    base64.StdEncoding.EncodeToString(sig),
		SigningKid:      s.signer.Kid(),
	}, nil
}

func compareSemver(a, b string) int {
	pa := parseSemverParts(a)
	pb := parseSemverParts(b)
	for i := range 3 {
		if pa[i] > pb[i] {
			return 1
		}
		if pa[i] < pb[i] {
			return -1
		}
	}
	return 0
}

func parseSemverParts(v string) [3]int {
	v = strings.TrimPrefix(strings.TrimSpace(v), "v")
	if idx := strings.IndexByte(v, '-'); idx >= 0 {
		v = v[:idx]
	}
	parts := strings.Split(v, ".")
	var out [3]int
	for i := 0; i < 3 && i < len(parts); i++ {
		n, err := strconv.Atoi(parts[i])
		if err == nil {
			out[i] = n
		}
	}
	return out
}
