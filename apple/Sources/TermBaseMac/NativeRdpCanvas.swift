#if os(macOS)
import AppKit
import CoreGraphics
import SwiftUI
import TermBaseKit

/// Native AppKit / CoreGraphics zero-copy RGBA32 RDP desktop renderer forwarding
/// pointer, wheel, XT scancode + Unicode keyboard, clipboard, and dynamic resize events.
final class NativeRdpNSView: NSView {
    private let session: NativeRDPSession
    private var pollTask: Task<Void, Never>?
    private var lastGen: UInt64 = .max
    private var cachedImage: CGImage?
    private var remoteWidth: CGFloat = 1280
    private var remoteHeight: CGFloat = 800
    private var statusMessage: String = "Connecting RDP (TLS + NLA)…"
    private var connected = false
    private var lastPasteboardChangeCount: Int = NSPasteboard.general.changeCount
    private var lastResizeSent: CGSize = .zero

    var onStatusUpdate: ((Bool, String?, String?) -> Void)?

    init(session: NativeRDPSession) {
        self.session = session
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = NSColor(white: 0x1E / 255.0, alpha: 1.0).cgColor
        startPolling()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    override var acceptsFirstResponder: Bool { true }
    override var isFlipped: Bool { true }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        if newWindow == nil {
            pollTask?.cancel()
            pollTask = nil
        }
        super.viewWillMove(toWindow: newWindow)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        window?.acceptsMouseMovedEvents = true
        if window != nil && pollTask == nil {
            startPolling()
        }
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        if connected && newSize.width >= 320 && newSize.height >= 200 {
            let rounded = CGSize(width: floor(newSize.width), height: floor(newSize.height))
            if abs(rounded.width - lastResizeSent.width) >= 16 || abs(rounded.height - lastResizeSent.height) >= 16 {
                lastResizeSent = rounded
                session.resize(width: UInt16(min(7680, rounded.width)), height: UInt16(min(4320, rounded.height)))
            }
        }
    }

    private func desktopPoint(for event: NSEvent) -> (UInt16, UInt16) {
        let pt = convert(event.locationInWindow, from: nil)
        let rect = fittedDrawRect()
        let nx = max(0, min(1, (pt.x - rect.minX) / max(1, rect.width)))
        let ny = max(0, min(1, (pt.y - rect.minY) / max(1, rect.height)))
        let rx = UInt16(min(65535, max(0, Int(nx * remoteWidth))))
        let ry = UInt16(min(65535, max(0, Int(ny * remoteHeight))))
        return (rx, ry)
    }

    private func fittedDrawRect() -> CGRect {
        let aspect = remoteWidth / max(1, remoteHeight)
        var w = bounds.width
        var h = w / max(0.1, aspect)
        if h > bounds.height {
            h = bounds.height
            w = h * aspect
        }
        let x = (bounds.width - w) / 2.0
        let y = (bounds.height - h) / 2.0
        return CGRect(x: x, y: y, width: max(1, w), height: max(1, h))
    }

    override func mouseMoved(with event: NSEvent) {
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 0, x: x, y: y)
    }

    override func mouseDragged(with event: NSEvent) {
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 0, x: x, y: y)
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 1, x: x, y: y, button: 0)
    }

    override func mouseUp(with event: NSEvent) {
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 2, x: x, y: y, button: 0)
    }

    override func rightMouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 1, x: x, y: y, button: 2)
    }

    override func rightMouseUp(with event: NSEvent) {
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 2, x: x, y: y, button: 2)
    }

    override func otherMouseDown(with event: NSEvent) {
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 1, x: x, y: y, button: 1)
    }

    override func otherMouseUp(with event: NSEvent) {
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 2, x: x, y: y, button: 1)
    }

    override func scrollWheel(with event: NSEvent) {
        let (x, y) = desktopPoint(for: event)
        if abs(event.scrollingDeltaY) > 0.1 {
            let delta = Int16(clamping: Int(event.scrollingDeltaY * 12))
            session.sendMouse(kind: 3, x: x, y: y, wheelDelta: delta)
        }
        if abs(event.scrollingDeltaX) > 0.1 {
            let delta = Int16(clamping: Int(event.scrollingDeltaX * 12))
            session.sendMouse(kind: 4, x: x, y: y, wheelDelta: delta)
        }
    }

    override func keyDown(with event: NSEvent) {
        if event.modifierFlags.contains(.command), event.charactersIgnoringModifiers == "v",
           let text = NSPasteboard.general.string(forType: .string), !text.isEmpty
        {
            session.setClipboard(text: text)
        }
        forwardKey(event: event, pressed: true)
    }

    override func keyUp(with event: NSEvent) {
        forwardKey(event: event, pressed: false)
    }

    private func forwardKey(event: NSEvent, pressed: Bool) {
        if let (sc, ext) = Self.xtScancode(for: event.keyCode) {
            session.sendKey(scancode: sc, extended: ext, pressed: pressed)
            return
        }
        if let chars = event.characters {
            for unit in chars.utf16 {
                session.sendUnicode(codeUnit: unit, pressed: pressed)
            }
        }
    }

    private static func xtScancode(for macKeyCode: UInt16) -> (UInt8, Bool)? {
        switch macKeyCode {
        case 36: return (0x1C, false) // Return
        case 48: return (0x0F, false) // Tab
        case 49: return (0x39, false) // Space
        case 51: return (0x0E, false) // Backspace
        case 53: return (0x01, false) // Escape
        case 123: return (0x4B, true) // Left
        case 124: return (0x4D, true) // Right
        case 125: return (0x50, true) // Down
        case 126: return (0x48, true) // Up
        case 117: return (0x53, true) // Forward Delete
        case 115: return (0x47, true) // Home
        case 119: return (0x4F, true) // End
        case 116: return (0x49, true) // Page Up
        case 121: return (0x51, true) // Page Down
        case 59: return (0x1D, false) // Control
        case 56: return (0x2A, false) // Left Shift
        case 58: return (0x38, false) // Left Alt/Option
        case 55: return (0x5B, true)  // Command -> Win
        default: return nil
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        ctx.setFillColor(NSColor(white: 0x16 / 255.0, alpha: 1.0).cgColor)
        ctx.fill(bounds)

        if let img = cachedImage, connected {
            let dest = fittedDrawRect()
            ctx.saveGState()
            // CoreGraphics images are bottom-up relative to flipped NSView coordinates.
            ctx.translateBy(x: 0, y: dest.minY + dest.maxY)
            ctx.scaleBy(x: 1, y: -1)
            ctx.interpolationQuality = .high
            ctx.draw(img, in: dest)
            ctx.restoreGState()
        } else {
            let attrs: [NSAttributedString.Key: Any] = [
                .font: NSFont.monospacedSystemFont(ofSize: 13, weight: .medium),
                .foregroundColor: NSColor(white: 0.72, alpha: 1.0),
            ]
            let s = statusMessage as NSString
            let sz = s.size(withAttributes: attrs)
            s.draw(at: NSPoint(x: max(16, (bounds.width - sz.width) / 2), y: max(16, (bounds.height - sz.height) / 2)), withAttributes: attrs)
        }
    }

    private func startPolling() {
        pollTask = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                let st = self.session.status()
                self.connected = st.connected
                if st.width > 0 && st.height > 0 {
                    self.remoteWidth = CGFloat(st.width)
                    self.remoteHeight = CGFloat(st.height)
                }
                if let err = st.error {
                    self.statusMessage = "RDP Error: \(err)"
                } else if st.closed && !st.connected {
                    self.statusMessage = "RDP connection closed."
                } else if !st.connected {
                    self.statusMessage = "Negotiating X.224 / TLS / CredSSP-NLA…"
                }
                self.onStatusUpdate?(st.connected, st.fingerprint, st.error)

                self.session.withZeroCopyFrame { buf, w, h, stride, gen in
                    guard gen != self.lastGen, w > 0, h > 0, let base = buf.baseAddress, buf.count > 0 else { return }
                    self.lastGen = gen
                    let data = Data(bytes: base, count: buf.count)
                    if let provider = CGDataProvider(data: data as CFData) {
                        let space = CGColorSpaceCreateDeviceRGB()
                        let bitmapInfo = CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue)
                        self.cachedImage = CGImage(
                            width: Int(w),
                            height: Int(h),
                            bitsPerComponent: 8,
                            bitsPerPixel: 32,
                            bytesPerRow: Int(stride),
                            space: space,
                            bitmapInfo: bitmapInfo,
                            provider: provider,
                            decode: nil,
                            shouldInterpolate: true,
                            intent: .defaultIntent
                        )
                        self.needsDisplay = true
                    }
                }

                if let remoteText = self.session.takeRemoteClipboard(), !remoteText.isEmpty {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(remoteText, forType: .string)
                    self.lastPasteboardChangeCount = NSPasteboard.general.changeCount
                } else if NSPasteboard.general.changeCount != self.lastPasteboardChangeCount {
                    self.lastPasteboardChangeCount = NSPasteboard.general.changeCount
                    if st.connected, let text = NSPasteboard.general.string(forType: .string), !text.isEmpty {
                        self.session.setClipboard(text: text)
                    }
                }

                if !st.connected {
                    self.needsDisplay = true
                }
                try? await Task.sleep(for: .milliseconds(16))
            }
        }
    }
}

struct NativeRdpCanvas: NSViewRepresentable {
    let session: NativeRDPSession
    var onStatusUpdate: ((Bool, String?, String?) -> Void)?

    func makeNSView(context: Context) -> NativeRdpNSView {
        let view = NativeRdpNSView(session: session)
        view.onStatusUpdate = onStatusUpdate
        return view
    }

    func updateNSView(_ nsView: NativeRdpNSView, context: Context) {
        nsView.onStatusUpdate = onStatusUpdate
    }
}
#endif
