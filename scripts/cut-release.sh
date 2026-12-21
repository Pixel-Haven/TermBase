#!/usr/bin/env bash
# One-command release helper for TermBase maintainers.
# Usage: ./scripts/cut-release.sh [auto|patch|minor|major|X.Y.Z] [--build-number N] [--push]
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${ROOT_DIR}"

BUMP_ARG="${1:-auto}"
shift || true

BUILD_NUMBER=""
DO_PUSH="0"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --build-number)
      BUILD_NUMBER="$2"
      shift 2
      ;;
    --push)
      DO_PUSH="1"
      shift
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 2
      ;;
  esac
done

if [[ -n "$(git status --porcelain)" ]]; then
  echo "ERROR: working tree is not clean. Commit or stash changes before cutting a release." >&2
  exit 1
fi

if [[ "${BUMP_ARG}" =~ ^v?[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  NEXT_VERSION="${BUMP_ARG#v}"
else
  NEXT_VERSION="$(python3 scripts/release-notes.py --bump "${BUMP_ARG}" --print-next-version)"
fi
NEXT_TAG="v${NEXT_VERSION}"

if git rev-parse "${NEXT_TAG}" >/dev/null 2>&1; then
  echo "ERROR: tag ${NEXT_TAG} already exists." >&2
  exit 1
fi

if [[ -z "${BUILD_NUMBER}" ]]; then
  CURRENT_BUILD="$(python3 -c 'import json, pathlib; p = pathlib.Path("web/downloads/manifest.json"); print(json.loads(p.read_text()).get("build_number", 0) if p.exists() else 0)')"
  BUILD_NUMBER="$((CURRENT_BUILD + 1))"
fi

echo "=== Cutting TermBase ${NEXT_TAG} (build ${BUILD_NUMBER}) ==="

python3 - "${NEXT_VERSION}" <<'PY'
import pathlib, re, sys
version = sys.argv[1]
for rel, pat, repl in [
    ("Cargo.toml", r'(?m)^(\[workspace\.package\]\nversion\s*=\s*")\d+\.\d+\.\d+(")', rf'\g<1>{version}\g<2>'),
    ("linux/Cargo.toml", r'(?m)^(version\s*=\s*")\d+\.\d+\.\d+(")', rf'\g<1>{version}\g<2>'),
    ("apple/Sources/TermBaseKit/AppState.swift", r'(public nonisolated static let appVersion = ")\d+\.\d+\.\d+(")', rf'\g<1>{version}\g<2>'),
    ("windows/TermBase.WinUI/MainWindow.xaml.cs", r'(private const string AppVersion = ")\d+\.\d+\.\d+(")', rf'\g<1>{version}\g<2>'),
]:
    p = pathlib.Path(rel)
    if p.exists():
        p.write_text(re.sub(pat, repl, p.read_text(encoding="utf-8"), count=1), encoding="utf-8")
PY

if command -v cargo >/dev/null 2>&1; then
  cargo metadata --format-version 1 >/dev/null
  (cd linux && cargo metadata --format-version 1 >/dev/null)
fi

NOTES_TMP="$(mktemp "${TMPDIR:-/tmp}/termbase-notes-XXXXXX.md")"
trap 'rm -f "${NOTES_TMP}"' EXIT

python3 scripts/release-notes.py \
  --version "${NEXT_VERSION}" \
  --update-changelog CHANGELOG.md \
  --no-header \
  --output "${NOTES_TMP}"

git add Cargo.toml Cargo.lock linux/Cargo.toml linux/Cargo.lock \
  apple/Sources/TermBaseKit/AppState.swift \
  windows/TermBase.WinUI/MainWindow.xaml.cs \
  CHANGELOG.md
git commit -m "chore(release): ${NEXT_TAG}"
git tag -a "${NEXT_TAG}" -F "${NOTES_TMP}"

echo "Created commit and annotated tag ${NEXT_TAG}:"
cat "${NOTES_TMP}"

if [[ "${DO_PUSH}" == "1" ]]; then
  git push origin main "${NEXT_TAG}"
  echo "GitHub Actions 'Release — Build & Publish Artifacts' will now build & publish ${NEXT_TAG}."
else
  echo "Dry local release ready. Push with: git push origin main ${NEXT_TAG}"
fi
