#!/usr/bin/env bash
# TermBase Brand Icon Generator (macOS .icns from brand/icons/termbase-app-icon.svg)
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SVG_SRC="${ROOT_DIR}/brand/icons/termbase-app-icon.svg"
OUT_DIR="${ROOT_DIR}/brand/icons/generated"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_DIR}"' EXIT

mkdir -p "${OUT_DIR}"

RENDER_SRC="${TMP_DIR}/svg2png.swift"
RENDER_BIN="${TMP_DIR}/svg2png"
cat > "${RENDER_SRC}" <<'SWIFT'
import AppKit
import Foundation
import WebKit

guard CommandLine.arguments.count == 4,
      let size = Int(CommandLine.arguments[3]),
      size > 0 else {
    fputs("usage: svg2png <input.svg> <output.png> <size>\n", stderr)
    exit(2)
}

let inputURL = URL(fileURLWithPath: CommandLine.arguments[1])
let outputURL = URL(fileURLWithPath: CommandLine.arguments[2])

guard let svgData = try? Data(contentsOf: inputURL) else {
    fputs("error: failed to read \(inputURL.path)\n", stderr)
    exit(1)
}
let b64 = svgData.base64EncodedString()
let html = """
<!doctype html>
<html>
<head>
<meta charset="utf-8">
<style>
  html, body { margin: 0; padding: 0; width: \(size)px; height: \(size)px; background: transparent; overflow: hidden; }
  img { display: block; width: \(size)px; height: \(size)px; }
</style>
</head>
<body><img src="data:image/svg+xml;base64,\(b64)"></body>
</html>
"""

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)

final class Renderer: NSObject, WKNavigationDelegate {
    let webView: WKWebView
    let size: Int
    let outputURL: URL

    init(size: Int, outputURL: URL) {
        self.size = size
        self.outputURL = outputURL
        let cfg = WKWebViewConfiguration()
        self.webView = WKWebView(frame: CGRect(x: 0, y: 0, width: size, height: size), configuration: cfg)
        super.init()
        self.webView.setValue(false, forKey: "drawsBackground")
        self.webView.navigationDelegate = self
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        let snapCfg = WKSnapshotConfiguration()
        snapCfg.rect = CGRect(x: 0, y: 0, width: size, height: size)
        snapCfg.snapshotWidth = NSNumber(value: size)
        webView.takeSnapshot(with: snapCfg) { image, error in
            if let error = error {
                fputs("error: WKWebView snapshot failed: \(error.localizedDescription)\n", stderr)
                exit(1)
            }
            guard let image = image,
                  let rep = NSBitmapImageRep(
                    bitmapDataPlanes: nil,
                    pixelsWide: self.size,
                    pixelsHigh: self.size,
                    bitsPerSample: 8,
                    samplesPerPixel: 4,
                    hasAlpha: true,
                    isPlanar: false,
                    colorSpaceName: .deviceRGB,
                    bytesPerRow: 0,
                    bitsPerPixel: 0
                  ) else {
                fputs("error: failed to allocate RGBA bitmap\n", stderr)
                exit(1)
            }
            rep.size = NSSize(width: self.size, height: self.size)
            NSGraphicsContext.saveGraphicsState()
            if let ctx = NSGraphicsContext(bitmapImageRep: rep) {
                NSGraphicsContext.current = ctx
                ctx.imageInterpolation = .high
                NSColor.clear.set()
                NSRect(x: 0, y: 0, width: self.size, height: self.size).fill()
                image.draw(
                    in: NSRect(x: 0, y: 0, width: self.size, height: self.size),
                    from: NSRect(origin: .zero, size: image.size),
                    operation: .sourceOver,
                    fraction: 1.0
                )
            }
            NSGraphicsContext.restoreGraphicsState()
            guard let pngData = rep.representation(using: .png, properties: [:]) else {
                fputs("error: failed to encode PNG\n", stderr)
                exit(1)
            }
            do {
                try pngData.write(to: self.outputURL)
                exit(0)
            } catch {
                fputs("error: failed to write PNG: \(error)\n", stderr)
                exit(1)
            }
        }
    }
}

let renderer = Renderer(size: size, outputURL: outputURL)
renderer.webView.loadHTMLString(html, baseURL: nil)
RunLoop.main.run()
SWIFT

swiftc -O -framework AppKit -framework WebKit "${RENDER_SRC}" -o "${RENDER_BIN}"

ICONSET="${TMP_DIR}/TermBase.iconset"
mkdir -p "${ICONSET}"

# Render crisp 1024x1024 master and derive exact macOS iconset dimensions
MASTER_1024="${TMP_DIR}/icon_1024.png"
"${RENDER_BIN}" "${SVG_SRC}" "${MASTER_1024}" 1024

for spec in \
  "icon_16x16.png:16" \
  "icon_16x16@2x.png:32" \
  "icon_32x32.png:32" \
  "icon_32x32@2x.png:64" \
  "icon_128x128.png:128" \
  "icon_128x128@2x.png:256" \
  "icon_256x256.png:256" \
  "icon_256x256@2x.png:512" \
  "icon_512x512.png:512" \
  "icon_512x512@2x.png:1024"; do
  name="${spec%%:*}"
  px="${spec##*:}"
  if [[ "${px}" == "1024" ]]; then
    cp "${MASTER_1024}" "${ICONSET}/${name}"
  else
    "${RENDER_BIN}" "${SVG_SRC}" "${ICONSET}/${name}" "${px}"
  fi
done

iconutil -c icns "${ICONSET}" -o "${OUT_DIR}/TermBase.icns"
echo "Generated ${OUT_DIR}/TermBase.icns ($(wc -c < "${OUT_DIR}/TermBase.icns") bytes)"
