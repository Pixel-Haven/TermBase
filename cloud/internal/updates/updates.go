// Package updates serves Ed25519-signed OTA application update checks (termbase-update-v1).
// In PROFILE=saas it fetches UPDATE_MANIFEST_URL (default https://termbase.app/downloads/manifest.json).
// In PROFILE=selfhosted, zero outbound network requests are performed unless explicitly configured.
package updates

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/Pixel-Haven/TermBase/cloud/internal/config"
	"github.com/Pixel-Haven/TermBase/cloud/internal/entitlements"
)

// SignatureDomain is the immutable Ed25519 domain separation prefix for OTA manifests.
const SignatureDomain = "termbase-update-v1"

const (
	manifestCacheTTL = 60 * time.Second
	maxManifestBytes = 1 << 20 // 1 MiB
)

// Artifact describes a signed platform binary release.
type Artifact struct {
	Filename    string `json:"filename"`
	DownloadURL string `json:"download_url"`
	SizeBytes   int64  `json:"size_bytes"`
	SizeHuman   string `json:"size_human,omitempty"`
	SHA256      string `json:"sha256"`
	Platform    string `json:"platform,omitempty"`
	Arch        string `json:"arch,omitempty"`
}

// CheckResponse matches core/openapi/v2.openapi.json OtaUpdateCheckResponse.
type CheckResponse struct {
	UpdateAvailable bool      `json:"update_available"`
	UpdatesDisabled bool      `json:"updates_disabled,omitempty"`
	Message         string    `json:"message,omitempty"`
	LatestVersion   string    `json:"latest_version"`
	BuildNumber     int64     `json:"build_number"`
	ReleaseNotes    string    `json:"release_notes"`
	Artifact        *Artifact `json:"artifact"`
	SignatureDomain string    `json:"signature_domain"`
	SignatureB64    string    `json:"signature_b64"`
	SigningKid      string    `json:"signing_kid"`
}

// manifestEntry supports array-style manifest.json (QryBase release format).
type manifestEntry struct {
	Filename    string `json:"filename"`
	URL         string `json:"url"`
	DownloadURL string `json:"download_url"`
	Platform    string `json:"platform"`
	Arch        string `json:"arch"`
	Kind        string `json:"kind"`
	SizeBytes   int64  `json:"size_bytes"`
	SizeHuman   string `json:"size_human"`
	SHA256      string `json:"sha256"`
}

type parsedManifest struct {
	LatestVersion string
	BuildNumber   int64
	ReleaseNotes  string
	MapArtifacts  map[string]Artifact
	ListArtifacts []manifestEntry
}

// Service evaluates OTA update checks and signs canonical responses with Ed25519.
type Service struct {
	cfg        config.Config
	signer     *entitlements.Signer
	httpClient *http.Client

	mu            sync.Mutex
	cached        *parsedManifest
	cachedBaseURL string
	cachedAt      time.Time
}

// NewService constructs an OTA update Service.
func NewService(cfg config.Config, signer *entitlements.Signer) *Service {
	return &Service{
		cfg:        cfg,
		signer:     signer,
		httpClient: &http.Client{Timeout: 8 * time.Second},
	}
}

// Check evaluates update availability for (platform, arch, currentVersion, currentBuild).
// Strictly makes ZERO external HTTP calls when PROFILE=selfhosted and no feed is configured.
func (s *Service) Check(ctx context.Context, platform, arch, currentVersion string, currentBuild int64) (CheckResponse, error) {
	return s.CheckWithFormat(ctx, platform, arch, "", currentVersion, currentBuild)
}

// CheckWithFormat evaluates update availability with an optional preferred artifact format
// (e.g. "appimage", "deb", "rpm", "tar.gz", "setup.exe", "zip", "dmg").
// Strictly makes ZERO external HTTP calls when PROFILE=selfhosted and no feed is configured.
func (s *Service) CheckWithFormat(ctx context.Context, platform, arch, preferredFormat, currentVersion string, currentBuild int64) (CheckResponse, error) {
	plat := normalizePlatform(platform)
	normArch := normalizeArch(arch)
	if plat != "macos" && plat != "linux" && plat != "windows" && plat != "ios" {
		return CheckResponse{}, fmt.Errorf("unsupported platform %q", platform)
	}
	if normArch != "arm64" && normArch != "x64" {
		return CheckResponse{}, fmt.Errorf("unsupported arch %q", arch)
	}

	// Air-gapped self-hosted default: zero outbound HTTP requests.
	if s.cfg.UpdateManifestFile == "" && s.cfg.UpdateManifestURL == "" {
		payload := fmt.Sprintf("%s|%s|%s|%s|%d", SignatureDomain, plat, normArch, currentVersion, 1)
		sig := s.signer.SignBytes([]byte(payload))
		return CheckResponse{
			UpdateAvailable: false,
			UpdatesDisabled: true,
			Message:         "No update feed configured on this self-hosted server.",
			LatestVersion:   currentVersion,
			BuildNumber:     1,
			ReleaseNotes:    "Automatic update checks are disabled on this air-gapped server.",
			Artifact:        nil,
			SignatureDomain: SignatureDomain,
			SignatureB64:    base64.StdEncoding.EncodeToString(sig),
			SigningKid:      s.signer.Kid(),
		}, nil
	}

	m, baseURL, err := s.loadManifest(ctx)
	if err != nil {
		return CheckResponse{}, err
	}
	buildNum := m.BuildNumber
	if buildNum <= 0 {
		buildNum = 1
	}

	art := selectArtifact(m, baseURL, plat, normArch, preferredFormat)
	cmp := compareSemver(m.LatestVersion, currentVersion)
	available := art != nil && (cmp > 0 || (cmp == 0 && currentBuild > 0 && buildNum > currentBuild))
	if !available {
		art = nil
	}

	notes := strings.TrimSpace(m.ReleaseNotes)
	if notes == "" {
		if available {
			notes = fmt.Sprintf("TermBase %s is available.", m.LatestVersion)
		} else {
			notes = "You are running the latest version of TermBase."
		}
	}

	canonicalPayload := fmt.Sprintf("%s|%s|%s|%s|%d", SignatureDomain, plat, normArch, m.LatestVersion, buildNum)
	if art != nil {
		canonicalPayload += "|" + strings.ToLower(art.SHA256) + "|" + art.DownloadURL
	}
	sig := s.signer.SignBytes([]byte(canonicalPayload))

	return CheckResponse{
		UpdateAvailable: available,
		LatestVersion:   m.LatestVersion,
		BuildNumber:     buildNum,
		ReleaseNotes:    notes,
		Artifact:        art,
		SignatureDomain: SignatureDomain,
		SignatureB64:    base64.StdEncoding.EncodeToString(sig),
		SigningKid:      s.signer.Kid(),
	}, nil
}

func (s *Service) loadManifest(ctx context.Context) (*parsedManifest, string, error) {
	if s.cfg.UpdateManifestFile != "" {
		raw, err := os.ReadFile(s.cfg.UpdateManifestFile)
		if err != nil {
			return nil, "", fmt.Errorf("read local update manifest: %w", err)
		}
		m, err := decodeManifest(raw)
		if err != nil {
			return nil, "", fmt.Errorf("parse local update manifest: %w", err)
		}
		base := s.cfg.UpdateManifestURL
		if base == "" {
			base = s.cfg.MarketingOrigin() + "/downloads/manifest.json"
		}
		return m, base, nil
	}

	s.mu.Lock()
	if s.cached != nil && time.Since(s.cachedAt) < manifestCacheTTL {
		m := *s.cached
		base := s.cachedBaseURL
		s.mu.Unlock()
		return &m, base, nil
	}
	s.mu.Unlock()

	req, err := http.NewRequestWithContext(ctx, http.MethodGet, s.cfg.UpdateManifestURL, nil)
	if err != nil {
		return nil, "", fmt.Errorf("build manifest request: %w", err)
	}
	req.Header.Set("Accept", "application/json")
	req.Header.Set("User-Agent", "termbase-cloud-updater/1.0")

	resp, err := s.httpClient.Do(req)
	if err != nil {
		return nil, "", fmt.Errorf("fetch update manifest: %w", err)
	}
	defer func() { _ = resp.Body.Close() }()
	if resp.StatusCode != http.StatusOK {
		return nil, "", fmt.Errorf("update manifest returned HTTP %d", resp.StatusCode)
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, maxManifestBytes+1))
	if err != nil {
		return nil, "", fmt.Errorf("read update manifest: %w", err)
	}
	if len(body) > maxManifestBytes {
		return nil, "", errors.New("update manifest exceeded 1 MiB safety limit")
	}
	m, err := decodeManifest(body)
	if err != nil {
		return nil, "", err
	}

	s.mu.Lock()
	s.cached = m
	s.cachedBaseURL = s.cfg.UpdateManifestURL
	s.cachedAt = time.Now()
	s.mu.Unlock()
	return m, s.cfg.UpdateManifestURL, nil
}

func decodeManifest(raw []byte) (*parsedManifest, error) {
	var envelope struct {
		Version       string          `json:"version"`
		LatestVersion string          `json:"latest_version"`
		BuildNumber   int64           `json:"build_number"`
		ReleaseNotes  string          `json:"release_notes"`
		Artifacts     json.RawMessage `json:"artifacts"`
	}
	if err := json.Unmarshal(raw, &envelope); err != nil {
		return nil, fmt.Errorf("decode manifest JSON: %w", err)
	}
	latest := strings.TrimSpace(envelope.LatestVersion)
	if latest == "" {
		latest = strings.TrimSpace(envelope.Version)
	}
	if latest == "" {
		return nil, errors.New("update manifest missing version field")
	}
	m := &parsedManifest{
		LatestVersion: latest,
		BuildNumber:   envelope.BuildNumber,
		ReleaseNotes:  envelope.ReleaseNotes,
	}
	trimmed := strings.TrimSpace(string(envelope.Artifacts))
	if strings.HasPrefix(trimmed, "[") {
		var list []manifestEntry
		if err := json.Unmarshal(envelope.Artifacts, &list); err != nil {
			return nil, fmt.Errorf("decode manifest artifacts array: %w", err)
		}
		m.ListArtifacts = list
	} else if strings.HasPrefix(trimmed, "{") {
		var mp map[string]Artifact
		if err := json.Unmarshal(envelope.Artifacts, &mp); err != nil {
			return nil, fmt.Errorf("decode manifest artifacts map: %w", err)
		}
		m.MapArtifacts = mp
	}
	return m, nil
}

func selectArtifact(m *parsedManifest, baseURL, plat, arch, preferredFormat string) *Artifact {
	if m.MapArtifacts != nil {
		keys := []string{plat + "-" + arch}
		if arch == "x64" {
			keys = append(keys, plat+"-amd64", plat+"-x86_64")
		}
		for _, k := range keys {
			if a, ok := m.MapArtifacts[k]; ok {
				copyArt := a
				copyArt.DownloadURL = resolveArtifactURL(baseURL, copyArt.DownloadURL)
				copyArt.SHA256 = strings.ToLower(strings.TrimSpace(copyArt.SHA256))
				copyArt.Platform = plat
				copyArt.Arch = arch
				return &copyArt
			}
		}
		return nil
	}

	normFmt := strings.TrimPrefix(strings.ToLower(strings.TrimSpace(preferredFormat)), ".")
	var best *manifestEntry
	bestRank := 999
	for i := range m.ListArtifacts {
		e := &m.ListArtifacts[i]
		if normalizePlatform(e.Platform) != plat || normalizeArch(e.Arch) != arch {
			continue
		}
		if e.Kind != "" && e.Kind != "desktop" {
			continue
		}
		lower := strings.ToLower(e.Filename)
		if normFmt != "" && matchesArtifactFormat(lower, normFmt) {
			best = e
			break
		}
		rank := 50
		switch plat {
		case "macos":
			if strings.HasSuffix(lower, ".zip") {
				rank = 1
			} else if strings.HasSuffix(lower, ".dmg") {
				rank = 2
			}
		case "windows":
			if strings.HasSuffix(lower, "-setup.exe") || strings.HasSuffix(lower, ".exe") {
				rank = 1
			} else if strings.HasSuffix(lower, ".zip") {
				rank = 2
			}
		case "linux":
			if strings.HasSuffix(lower, ".appimage") {
				rank = 1
			} else if strings.HasSuffix(lower, ".deb") {
				rank = 2
			} else if strings.HasSuffix(lower, ".rpm") {
				rank = 3
			} else if strings.HasSuffix(lower, ".tar.gz") {
				rank = 4
			}
		}
		if rank < bestRank {
			bestRank = rank
			best = e
		}
	}
	if best != nil {
		return entryToArtifact(baseURL, best, plat, arch)
	}
	return nil
}

func matchesArtifactFormat(lowerFilename, normFmt string) bool {
	switch normFmt {
	case "setup.exe", "exe", "installer":
		return strings.HasSuffix(lowerFilename, "-setup.exe") || strings.HasSuffix(lowerFilename, ".exe")
	case "zip":
		return strings.HasSuffix(lowerFilename, ".zip")
	case "dmg":
		return strings.HasSuffix(lowerFilename, ".dmg")
	case "appimage":
		return strings.HasSuffix(lowerFilename, ".appimage")
	case "deb":
		return strings.HasSuffix(lowerFilename, ".deb")
	case "rpm":
		return strings.HasSuffix(lowerFilename, ".rpm")
	case "tar.gz", "tgz", "tarball":
		return strings.HasSuffix(lowerFilename, ".tar.gz")
	default:
		return false
	}
}

func entryToArtifact(baseURL string, e *manifestEntry, plat, arch string) *Artifact {
	rawURL := e.DownloadURL
	if rawURL == "" {
		rawURL = e.URL
	}
	return &Artifact{
		Filename:    e.Filename,
		DownloadURL: resolveArtifactURL(baseURL, rawURL),
		SizeBytes:   e.SizeBytes,
		SizeHuman:   e.SizeHuman,
		SHA256:      strings.ToLower(strings.TrimSpace(e.SHA256)),
		Platform:    plat,
		Arch:        arch,
	}
}

func resolveArtifactURL(manifestURL, rawArtifactURL string) string {
	trimmed := strings.TrimSpace(rawArtifactURL)
	if strings.HasPrefix(trimmed, "https://") || strings.HasPrefix(trimmed, "http://") {
		return trimmed
	}
	base, err := url.Parse(manifestURL)
	if err != nil {
		return trimmed
	}
	if strings.HasPrefix(trimmed, "downloads/") {
		return (&url.URL{Scheme: base.Scheme, Host: base.Host, Path: "/" + trimmed}).String()
	}
	rel, err := url.Parse(trimmed)
	if err != nil {
		return trimmed
	}
	return base.ResolveReference(rel).String()
}

func normalizePlatform(raw string) string {
	switch strings.ToLower(strings.TrimSpace(raw)) {
	case "darwin", "mac", "macos", "osx":
		return "macos"
	case "linux":
		return "linux"
	case "win", "win32", "windows":
		return "windows"
	case "ios", "ipados":
		return "ios"
	default:
		return strings.ToLower(strings.TrimSpace(raw))
	}
}

func normalizeArch(raw string) string {
	switch strings.ToLower(strings.TrimSpace(raw)) {
	case "arm64", "aarch64":
		return "arm64"
	case "amd64", "x86_64", "x64":
		return "x64"
	default:
		return strings.ToLower(strings.TrimSpace(raw))
	}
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
	if idx := strings.IndexAny(v, "-+"); idx >= 0 {
		v = v[:idx]
	}
	parts := strings.Split(v, ".")
	var out [3]int
	for i := 0; i < 3 && i < len(parts); i++ {
		if n, err := strconv.Atoi(parts[i]); err == nil && n >= 0 {
			out[i] = n
		}
	}
	return out
}
