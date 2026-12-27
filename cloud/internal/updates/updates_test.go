package updates

import (
	"context"
	"crypto/ed25519"
	"encoding/base64"
	"fmt"
	"os"
	"path/filepath"
	"testing"

	"github.com/Pixel-Haven/TermBase/cloud/internal/config"
	"github.com/Pixel-Haven/TermBase/cloud/internal/entitlements"
)

func TestCheckDetectsNewerBuildAndSignsCanonicalPayload(t *testing.T) {
	t.Parallel()
	dir := t.TempDir()
	manifestPath := filepath.Join(dir, "manifest.json")
	manifestJSON := `{
  "version": "0.1.0",
  "latest_version": "0.1.0",
  "build_number": 5,
  "release_notes": "Build 5 with OTA updater.",
  "artifacts": [
    {
      "filename": "TermBase-0.1.0-macos-arm64.zip",
      "url": "downloads/TermBase-0.1.0-macos-arm64.zip",
      "platform": "macos",
      "arch": "arm64",
      "kind": "desktop",
      "size_bytes": 9500000,
      "size_human": "9.1 MB",
      "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
    }
  ]
}`
	if err := os.WriteFile(manifestPath, []byte(manifestJSON), 0o600); err != nil {
		t.Fatalf("write manifest: %v", err)
	}

	seed := make([]byte, ed25519.SeedSize)
	for i := range seed {
		seed[i] = byte(i + 7)
	}
	signer, err := entitlements.NewSigner("https://api.termbase.app", base64.StdEncoding.EncodeToString(seed))
	if err != nil {
		t.Fatalf("new signer: %v", err)
	}
	svc := NewService(config.Config{
		Profile:            config.ProfileSaas,
		PublicOrigin:       "https://api.termbase.app",
		UpdateManifestFile: manifestPath,
		UpdateManifestURL:  "https://termbase.app/downloads/manifest.json",
	}, signer)

	// Same version, older build -> update available!
	res, err := svc.Check(context.Background(), "macos", "arm64", "0.1.0", 2)
	if err != nil {
		t.Fatalf("check failed: %v", err)
	}
	if !res.UpdateAvailable || res.Artifact == nil {
		t.Fatalf("expected update_available=true with artifact for build 2 -> 5, got %+v", res)
	}
	if res.Artifact.DownloadURL != "https://termbase.app/downloads/TermBase-0.1.0-macos-arm64.zip" {
		t.Fatalf("unexpected download_url: %s", res.Artifact.DownloadURL)
	}
	sigBytes, err := base64.StdEncoding.DecodeString(res.SignatureB64)
	if err != nil {
		t.Fatalf("decode signature: %v", err)
	}
	payload := fmt.Sprintf("%s|macos|arm64|0.1.0|5|%s|%s", SignatureDomain, res.Artifact.SHA256, res.Artifact.DownloadURL)
	if !ed25519.Verify(signer.PublicKey(), []byte(payload), sigBytes) {
		t.Fatalf("ed25519 signature verification failed for payload %q", payload)
	}

	// Same version, equal build -> up to date!
	upToDate, err := svc.Check(context.Background(), "macos", "arm64", "0.1.0", 5)
	if err != nil {
		t.Fatalf("up-to-date check failed: %v", err)
	}
	if upToDate.UpdateAvailable {
		t.Fatalf("expected update_available=false for build 5 == 5")
	}
}

func TestSelectArtifactPrefersNativeInstallers(t *testing.T) {
	t.Parallel()
	m := &parsedManifest{
		LatestVersion: "0.1.0",
		BuildNumber:   13,
		ListArtifacts: []manifestEntry{
			{Filename: "TermBase-0.1.0-windows-x86_64.zip", URL: "downloads/TermBase-0.1.0-windows-x86_64.zip", Platform: "windows", Arch: "x64", Kind: "desktop"},
			{Filename: "TermBase-0.1.0-windows-x86_64-setup.exe", URL: "downloads/TermBase-0.1.0-windows-x86_64-setup.exe", Platform: "windows", Arch: "x64", Kind: "desktop"},
			{Filename: "termbase-cli-0.1.0-windows-x86_64.zip", URL: "downloads/termbase-cli-0.1.0-windows-x86_64.zip", Platform: "windows", Arch: "x64", Kind: "cli"},
			{Filename: "TermBase-0.1.0-linux-amd64.tar.gz", URL: "downloads/TermBase-0.1.0-linux-amd64.tar.gz", Platform: "linux", Arch: "amd64", Kind: "desktop"},
			{Filename: "TermBase-0.1.0-linux-amd64.deb", URL: "downloads/TermBase-0.1.0-linux-amd64.deb", Platform: "linux", Arch: "amd64", Kind: "desktop"},
			{Filename: "TermBase-0.1.0-linux-amd64.rpm", URL: "downloads/TermBase-0.1.0-linux-amd64.rpm", Platform: "linux", Arch: "amd64", Kind: "desktop"},
			{Filename: "TermBase-0.1.0-linux-amd64.AppImage", URL: "downloads/TermBase-0.1.0-linux-amd64.AppImage", Platform: "linux", Arch: "amd64", Kind: "desktop"},
		},
	}

	winArt := selectArtifact(m, "https://termbase.app/downloads/manifest.json", "windows", "x64", "")
	if winArt == nil || winArt.Filename != "TermBase-0.1.0-windows-x86_64-setup.exe" {
		t.Fatalf("expected Windows -setup.exe, got %+v", winArt)
	}

	winZip := selectArtifact(m, "https://termbase.app/downloads/manifest.json", "windows", "x64", "zip")
	if winZip == nil || winZip.Filename != "TermBase-0.1.0-windows-x86_64.zip" {
		t.Fatalf("expected Windows .zip when format=zip, got %+v", winZip)
	}

	linArt := selectArtifact(m, "https://termbase.app/downloads/manifest.json", "linux", "x64", "")
	if linArt == nil || linArt.Filename != "TermBase-0.1.0-linux-amd64.AppImage" {
		t.Fatalf("expected Linux .AppImage, got %+v", linArt)
	}

	linDeb := selectArtifact(m, "https://termbase.app/downloads/manifest.json", "linux", "x64", "deb")
	if linDeb == nil || linDeb.Filename != "TermBase-0.1.0-linux-amd64.deb" {
		t.Fatalf("expected Linux .deb when format=deb, got %+v", linDeb)
	}

	linRpm := selectArtifact(m, "https://termbase.app/downloads/manifest.json", "linux", "x64", "rpm")
	if linRpm == nil || linRpm.Filename != "TermBase-0.1.0-linux-amd64.rpm" {
		t.Fatalf("expected Linux .rpm when format=rpm, got %+v", linRpm)
	}

	linTar := selectArtifact(m, "https://termbase.app/downloads/manifest.json", "linux", "x64", "tar.gz")
	if linTar == nil || linTar.Filename != "TermBase-0.1.0-linux-amd64.tar.gz" {
		t.Fatalf("expected Linux .tar.gz when format=tar.gz, got %+v", linTar)
	}
}
