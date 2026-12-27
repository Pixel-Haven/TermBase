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

# Generate Linux PNG icons (256x256 and 512x512)
cp "${ICONSET}/icon_256x256.png" "${OUT_DIR}/TermBase-256.png"
cp "${ICONSET}/icon_512x512.png" "${OUT_DIR}/TermBase-512.png"

# Generate multi-resolution Windows .ico (16, 24, 32, 48, 64, 128 as true 32-bit BGRA BMP DIBs + 256 as PNG)
# Standard Windows Shell / Explorer / Inno Setup / LoadImageW require uncompressed 32-bit DIBs for < 256px!
ICO_DIR="${TMP_DIR}/ico-pngs"
mkdir -p "${ICO_DIR}"
for px in 16 24 32 48 64 128 256; do
  "${RENDER_BIN}" "${SVG_SRC}" "${ICO_DIR}/${px}.png" "${px}"
done

ICO_GEN_SRC="${TMP_DIR}/make_ico.swift"
ICO_GEN_BIN="${TMP_DIR}/make_ico"
cat > "${ICO_GEN_SRC}" <<'SWIFT'
import AppKit
import Foundation

guard CommandLine.arguments.count == 3 else {
    fputs("usage: make_ico <png_dir> <out.ico>\n", stderr)
    exit(2)
}
let pngDir = URL(fileURLWithPath: CommandLine.arguments[1])
let outURL = URL(fileURLWithPath: CommandLine.arguments[2])
let sizes = [16, 24, 32, 48, 64, 128, 256]

func appendLE16(_ d: inout Data, _ v: UInt16) {
    var x = v.littleEndian
    d.append(Data(bytes: &x, count: 2))
}
func appendLE32(_ d: inout Data, _ v: UInt32) {
    var x = v.littleEndian
    d.append(Data(bytes: &x, count: 4))
}

func makeDib32(from pngURL: URL, size: Int) -> Data {
    guard let img = NSImage(contentsOf: pngURL),
          let rep = NSBitmapImageRep(
            bitmapDataPlanes: nil,
            pixelsWide: size,
            pixelsHigh: size,
            bitsPerSample: 8,
            samplesPerPixel: 4,
            hasAlpha: true,
            isPlanar: false,
            colorSpaceName: .deviceRGB,
            bytesPerRow: size * 4,
            bitsPerPixel: 32
          ) else {
        fputs("error: failed to decode \(pngURL.path)\n", stderr)
        exit(1)
    }
    rep.size = NSSize(width: size, height: size)
    NSGraphicsContext.saveGraphicsState()
    if let ctx = NSGraphicsContext(bitmapImageRep: rep) {
        NSGraphicsContext.current = ctx
        ctx.imageInterpolation = .high
        NSColor.clear.set()
        NSRect(x: 0, y: 0, width: size, height: size).fill()
        img.draw(in: NSRect(x: 0, y: 0, width: size, height: size), from: .zero, operation: .sourceOver, fraction: 1.0)
    }
    NSGraphicsContext.restoreGraphicsState()

    // BITMAPINFOHEADER (40 bytes) + bottom-up BGRA XOR mask + bottom-up 1bpp AND mask
    let xorSize = size * size * 4
    let andStride = ((size + 31) / 32) * 4
    let andSize = andStride * size

    var dib = Data(capacity: 40 + xorSize + andSize)
    appendLE32(&dib, 40)                      // biSize
    appendLE32(&dib, UInt32(size))            // biWidth
    appendLE32(&dib, UInt32(size * 2))        // biHeight (XOR + AND)
    appendLE16(&dib, 1)                       // biPlanes
    appendLE16(&dib, 32)                      // biBitCount
    appendLE32(&dib, 0)                       // biCompression (BI_RGB)
    appendLE32(&dib, UInt32(xorSize + andSize)) // biSizeImage
    appendLE32(&dib, 0)                       // biXPelsPerMeter
    appendLE32(&dib, 0)                       // biYPelsPerMeter
    appendLE32(&dib, 0)                       // biClrUsed
    appendLE32(&dib, 0)                       // biClrImportant

    // Bottom-up unpremultiplied BGRA pixels
    let ptr = rep.bitmapData!
    let bpr = rep.bytesPerRow
    var andMask = Data(count: andSize)

    for row in (0..<size).reversed() {
        let andRow = (size - 1 - row) * andStride
        for col in 0..<size {
            let off = row * bpr + col * 4
            let pr = ptr[off]
            let pg = ptr[off + 1]
            let pb = ptr[off + 2]
            let a = ptr[off + 3]
            // Unpremultiply RGB for clean Windows alpha blending
            let r: UInt8 = a > 0 ? UInt8(min(255, (Int(pr) * 255) / Int(a))) : 0
            let g: UInt8 = a > 0 ? UInt8(min(255, (Int(pg) * 255) / Int(a))) : 0
            let b: UInt8 = a > 0 ? UInt8(min(255, (Int(pb) * 255) / Int(a))) : 0
            dib.append(b)
            dib.append(g)
            dib.append(r)
            dib.append(a)
            if a == 0 {
                andMask[andRow + (col / 8)] |= UInt8(0x80 >> (col % 8))
            }
        }
    }
    dib.append(andMask)
    return dib
}

var frames: [(Int, Data)] = []
for sz in sizes {
    let url = pngDir.appendingPathComponent("\(sz).png")
    if sz >= 256 {
        frames.append((sz, try! Data(contentsOf: url)))
    } else {
        frames.append((sz, makeDib32(from: url, size: sz)))
    }
}

var ico = Data()
appendLE16(&ico, 0)
appendLE16(&ico, 1)
appendLE16(&ico, UInt16(frames.count))

var offset = UInt32(6 + 16 * frames.count)
for (sz, payload) in frames {
    let dim: UInt8 = sz >= 256 ? 0 : UInt8(sz)
    ico.append(dim)
    ico.append(dim)
    ico.append(0)
    ico.append(0)
    appendLE16(&ico, 1)
    appendLE16(&ico, 32)
    appendLE32(&ico, UInt32(payload.count))
    appendLE32(&ico, offset)
    offset += UInt32(payload.count)
}
for (_, payload) in frames {
    ico.append(payload)
}
try! ico.write(to: outURL)
SWIFT

swiftc -O -framework AppKit "${ICO_GEN_SRC}" -o "${ICO_GEN_BIN}"
"${ICO_GEN_BIN}" "${ICO_DIR}" "${OUT_DIR}/TermBase.ico"
echo "Generated ${OUT_DIR}/TermBase.ico ($(wc -c < "${OUT_DIR}/TermBase.ico") bytes)"
echo "Generated ${OUT_DIR}/TermBase-256.png and ${OUT_DIR}/TermBase-512.png"
