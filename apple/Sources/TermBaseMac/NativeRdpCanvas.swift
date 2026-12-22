#if os(macOS)
import AppKit
import CoreGraphics
import SwiftUI
import TermBaseKit

/// Native AppKit / CoreGraphics zero-copy RGBA32 RDP desktop renderer forwarding
/// pointer hover/drag/clicks, scroll wheel, full XT Set 1 scancodes + modifiers + Unicode,
/// bidirectional clipboard, and debounced dynamic desktop resize events.
final class NativeRdpNSView: NSView {
    private let session: NativeRDPSession
    private var pollTask: Task<Void, Never>?
    private var resizeDebounceTask: Task<Void, Never>?
    private var rdpTrackingArea: NSTrackingArea?
    private var lastGen: UInt64 = .max
    private var cachedImage: CGImage?
    private var remoteWidth: CGFloat = 1280
    private var remoteHeight: CGFloat = 800
    private var connected = false
    private var closed = false
    private var lastPasteboardChangeCount: Int = NSPasteboard.general.changeCount
    private var lastResizeSent: CGSize = .zero
    private var pressedModifiers: Set<UInt16> = []

    var onStatusUpdate: ((Bool, Bool, String?, String?) -> Void)?

    init(session: NativeRDPSession) {
        self.session = session
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = NSColor(white: 0x16 / 255.0, alpha: 1.0).cgColor
        startPolling()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    override var acceptsFirstResponder: Bool { true }
    override var isFlipped: Bool { true }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let existing = rdpTrackingArea {
            removeTrackingArea(existing)
        }
        let area = NSTrackingArea(
            rect: .zero,
            options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        rdpTrackingArea = area
    }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        if newWindow == nil {
            releaseHeldModifiers()
            resizeDebounceTask?.cancel()
            resizeDebounceTask = nil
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
        if connected {
            window?.makeFirstResponder(self)
            scheduleDynamicResize(immediate: true)
        }
    }

    override func resignFirstResponder() -> Bool {
        releaseHeldModifiers()
        return super.resignFirstResponder()
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        if connected {
            scheduleDynamicResize(immediate: false)
        }
    }

    private func scheduleDynamicResize(immediate: Bool) {
        let size = bounds.size
        guard connected, !closed, size.width >= 320, size.height >= 200 else { return }
        let evenW = max(320, Int(floor(size.width)) & ~1)
        let clampedH = max(200, Int(floor(size.height)))
        let target = CGSize(width: CGFloat(min(7680, evenW)), height: CGFloat(min(4320, clampedH)))
        if abs(target.width - lastResizeSent.width) < 12 && abs(target.height - lastResizeSent.height) < 12 {
            return
        }
        resizeDebounceTask?.cancel()
        if immediate {
            lastResizeSent = target
            session.resize(width: UInt16(target.width), height: UInt16(target.height))
            return
        }
        resizeDebounceTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(160))
            guard !Task.isCancelled, let self, self.connected, !self.closed else { return }
            self.lastResizeSent = target
            self.session.resize(width: UInt16(target.width), height: UInt16(target.height))
        }
    }

    private func desktopPoint(for event: NSEvent) -> (UInt16, UInt16) {
        let pt = convert(event.locationInWindow, from: nil)
        let rect = fittedDrawRect()
        let nx = max(0, min(1, (pt.x - rect.minX) / max(1, rect.width)))
        let ny = max(0, min(1, (pt.y - rect.minY) / max(1, rect.height)))
        let maxX = max(0, Int(remoteWidth) - 1)
        let maxY = max(0, Int(remoteHeight) - 1)
        let rx = UInt16(min(maxX, max(0, Int((nx * remoteWidth).rounded()))))
        let ry = UInt16(min(maxY, max(0, Int((ny * remoteHeight).rounded()))))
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

    // MARK: - Pointer Events

    override func mouseMoved(with event: NSEvent) {
        guard connected, !closed else { return }
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 0, x: x, y: y)
    }

    override func mouseDragged(with event: NSEvent) {
        guard connected, !closed else { return }
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 0, x: x, y: y)
    }

    override func rightMouseDragged(with event: NSEvent) {
        guard connected, !closed else { return }
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 0, x: x, y: y)
    }

    override func otherMouseDragged(with event: NSEvent) {
        guard connected, !closed else { return }
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 0, x: x, y: y)
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        guard connected, !closed else { return }
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 1, x: x, y: y, button: 0)
    }

    override func mouseUp(with event: NSEvent) {
        guard connected, !closed else { return }
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 2, x: x, y: y, button: 0)
    }

    override func rightMouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        guard connected, !closed else { return }
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 1, x: x, y: y, button: 2)
    }

    override func rightMouseUp(with event: NSEvent) {
        guard connected, !closed else { return }
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 2, x: x, y: y, button: 2)
    }

    override func otherMouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        guard connected, !closed else { return }
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 1, x: x, y: y, button: 1)
    }

    override func otherMouseUp(with event: NSEvent) {
        guard connected, !closed else { return }
        let (x, y) = desktopPoint(for: event)
        session.sendMouse(kind: 2, x: x, y: y, button: 1)
    }

    override func scrollWheel(with event: NSEvent) {
        guard connected, !closed else { return }
        let (x, y) = desktopPoint(for: event)
        let dy = event.scrollingDeltaY
        if abs(dy) > 0.1 {
            let scaled: Int
            if event.hasPreciseScrollingDeltas {
                let raw = Int((dy * 3.0).rounded())
                scaled = raw == 0 ? (dy > 0 ? 12 : -12) : max(-120, min(120, raw))
            } else {
                scaled = max(-240, min(240, Int((dy * 120.0).rounded())))
            }
            session.sendMouse(kind: 3, x: x, y: y, wheelDelta: Int16(clamping: scaled))
        }
        let dx = event.scrollingDeltaX
        if abs(dx) > 0.1 {
            let scaled: Int
            if event.hasPreciseScrollingDeltas {
                let raw = Int((dx * 3.0).rounded())
                scaled = raw == 0 ? (dx > 0 ? 12 : -12) : max(-120, min(120, raw))
            } else {
                scaled = max(-240, min(240, Int((dx * 120.0).rounded())))
            }
            session.sendMouse(kind: 4, x: x, y: y, wheelDelta: Int16(clamping: scaled))
        }
    }

    // MARK: - Keyboard & Modifier Events

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard connected, !closed, window?.firstResponder === self else {
            return super.performKeyEquivalent(with: event)
        }
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        // Preserve essential native macOS TermBase shortcuts when Command is held.
        if flags.contains(.command),
           let key = event.charactersIgnoringModifiers?.lowercased(),
           ["q", "w", "t", "k", ",", "h", "m"].contains(key)
        {
            return super.performKeyEquivalent(with: event)
        }
        // Forward Control/Option shortcuts and Tab/Escape directly to the remote Windows host.
        if flags.contains(.control) || flags.contains(.option) || event.keyCode == 48 || event.keyCode == 53 {
            keyDown(with: event)
            return true
        }
        return super.performKeyEquivalent(with: event)
    }

    override func flagsChanged(with event: NSEvent) {
        guard connected, !closed else { return }
        let code = event.keyCode
        guard let (sc, ext, flag) = Self.modifierInfo(for: code) else { return }
        let isDown = event.modifierFlags.contains(flag)
        if isDown {
            if pressedModifiers.insert(code).inserted {
                session.sendKey(scancode: sc, extended: ext, pressed: true)
            }
        } else if pressedModifiers.remove(code) != nil {
            session.sendKey(scancode: sc, extended: ext, pressed: false)
        }
    }

    private func releaseHeldModifiers() {
        guard !pressedModifiers.isEmpty else { return }
        let held = pressedModifiers
        pressedModifiers.removeAll()
        for code in held {
            if let (sc, ext, _) = Self.modifierInfo(for: code) {
                session.sendKey(scancode: sc, extended: ext, pressed: false)
            }
        }
    }

    override func keyDown(with event: NSEvent) {
        guard connected, !closed else { return }
        if (event.modifierFlags.contains(.command) || event.modifierFlags.contains(.control)),
           event.charactersIgnoringModifiers?.lowercased() == "v",
           let text = NSPasteboard.general.string(forType: .string), !text.isEmpty
        {
            session.setClipboard(text: text)
        }
        forwardKey(event: event, pressed: true)
    }

    override func keyUp(with event: NSEvent) {
        guard connected, !closed else { return }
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

    private static func modifierInfo(for macKeyCode: UInt16) -> (UInt8, Bool, NSEvent.ModifierFlags)? {
        switch macKeyCode {
        case 56: return (0x2A, false, .shift)    // Left Shift
        case 60: return (0x36, false, .shift)    // Right Shift
        case 59: return (0x1D, false, .control)  // Left Control
        case 62: return (0x1D, true, .control)   // Right Control
        case 58: return (0x38, false, .option)   // Left Alt/Option
        case 61: return (0x38, true, .option)    // Right Alt/Option
        case 55: return (0x5B, true, .command)   // Left Command -> Left Win
        case 54: return (0x5C, true, .command)   // Right Command -> Right Win
        case 57: return (0x3A, false, .capsLock) // Caps Lock
        default: return nil
        }
    }

    /// Complete ANSI/ISO macOS virtual keyCode -> IBM XT Set 1 scancode mapping.
    private static func xtScancode(for macKeyCode: UInt16) -> (UInt8, Bool)? {
        switch macKeyCode {
        // Letters
        case 0:  return (0x1E, false) // A
        case 11: return (0x30, false) // B
        case 8:  return (0x2E, false) // C
        case 2:  return (0x20, false) // D
        case 14: return (0x12, false) // E
        case 3:  return (0x21, false) // F
        case 5:  return (0x22, false) // G
        case 4:  return (0x23, false) // H
        case 34: return (0x17, false) // I
        case 38: return (0x24, false) // J
        case 40: return (0x25, false) // K
        case 37: return (0x26, false) // L
        case 46: return (0x32, false) // M
        case 45: return (0x31, false) // N
        case 31: return (0x18, false) // O
        case 35: return (0x19, false) // P
        case 12: return (0x10, false) // Q
        case 15: return (0x13, false) // R
        case 1:  return (0x1F, false) // S
        case 17: return (0x14, false) // T
        case 32: return (0x16, false) // U
        case 9:  return (0x2F, false) // V
        case 13: return (0x11, false) // W
        case 7:  return (0x2D, false) // X
        case 16: return (0x15, false) // Y
        case 6:  return (0x2C, false) // Z
        // Number row
        case 18: return (0x02, false) // 1
        case 19: return (0x03, false) // 2
        case 20: return (0x04, false) // 3
        case 21: return (0x05, false) // 4
        case 23: return (0x06, false) // 5
        case 22: return (0x07, false) // 6
        case 26: return (0x08, false) // 7
        case 28: return (0x09, false) // 8
        case 25: return (0x0A, false) // 9
        case 29: return (0x0B, false) // 0
        // Punctuation & symbols
        case 50: return (0x29, false) // ` ~
        case 27: return (0x0C, false) // - _
        case 24: return (0x0D, false) // = +
        case 33: return (0x1A, false) // [ {
        case 30: return (0x1B, false) // ] }
        case 42: return (0x2B, false) // \ |
        case 41: return (0x27, false) // ; :
        case 39: return (0x28, false) // ' "
        case 43: return (0x33, false) // , <
        case 47: return (0x34, false) // . >
        case 44: return (0x35, false) // / ?
        case 10: return (0x56, false) // ISO section / backslash
        // Control & editing
        case 36: return (0x1C, false) // Return
        case 48: return (0x0F, false) // Tab
        case 49: return (0x39, false) // Space
        case 51: return (0x0E, false) // Backspace
        case 53: return (0x01, false) // Escape
        case 114: return (0x52, true) // Insert / Help
        case 117: return (0x53, true) // Forward Delete
        case 115: return (0x47, true) // Home
        case 119: return (0x4F, true) // End
        case 116: return (0x49, true) // Page Up
        case 121: return (0x51, true) // Page Down
        // Arrows
        case 123: return (0x4B, true) // Left
        case 124: return (0x4D, true) // Right
        case 125: return (0x50, true) // Down
        case 126: return (0x48, true) // Up
        // Function keys
        case 122: return (0x3B, false) // F1
        case 120: return (0x3C, false) // F2
        case 99:  return (0x3D, false) // F3
        case 118: return (0x3E, false) // F4
        case 96:  return (0x3F, false) // F5
        case 97:  return (0x40, false) // F6
        case 98:  return (0x41, false) // F7
        case 100: return (0x42, false) // F8
        case 101: return (0x43, false) // F9
        case 109: return (0x44, false) // F10
        case 103: return (0x57, false) // F11
        case 111: return (0x58, false) // F12
        // Numpad
        case 82: return (0x52, false) // KP 0
        case 83: return (0x4F, false) // KP 1
        case 84: return (0x50, false) // KP 2
        case 85: return (0x51, false) // KP 3
        case 86: return (0x4B, false) // KP 4
        case 87: return (0x4C, false) // KP 5
        case 88: return (0x4D, false) // KP 6
        case 89: return (0x47, false) // KP 7
        case 91: return (0x48, false) // KP 8
        case 92: return (0x49, false) // KP 9
        case 65: return (0x53, false) // KP .
        case 67: return (0x37, false) // KP *
        case 69: return (0x4E, false) // KP +
        case 78: return (0x4A, false) // KP -
        case 75: return (0x35, true)  // KP /
        case 76: return (0x1C, true)  // KP Enter
        case 71: return (0x45, false) // NumLock / Clear
        // Modifiers (also handled via flagsChanged)
        case 56: return (0x2A, false)
        case 60: return (0x36, false)
        case 59: return (0x1D, false)
        case 62: return (0x1D, true)
        case 58: return (0x38, false)
        case 61: return (0x38, true)
        case 55: return (0x5B, true)
        case 54: return (0x5C, true)
        case 57: return (0x3A, false)
        default: return nil
        }
    }

    // MARK: - Rendering & Polling

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        ctx.setFillColor(NSColor(white: 0x16 / 255.0, alpha: 1.0).cgColor)
        ctx.fill(bounds)

        if let img = cachedImage, connected, !closed {
            let dest = fittedDrawRect()
            ctx.saveGState()
            // CoreGraphics images are bottom-up relative to flipped NSView coordinates.
            ctx.translateBy(x: 0, y: dest.minY + dest.maxY)
            ctx.scaleBy(x: 1, y: -1)
            ctx.interpolationQuality = .high
            ctx.draw(img, in: dest)
            ctx.restoreGState()
        }
    }

    private func startPolling() {
        pollTask = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                let st = self.session.status()
                let wasConnected = self.connected
                let nowConnected = st.connected && !st.closed
                self.connected = nowConnected
                self.closed = st.closed
                if st.width > 0 && st.height > 0 {
                    self.remoteWidth = CGFloat(st.width)
                    self.remoteHeight = CGFloat(st.height)
                }

                if nowConnected && !wasConnected {
                    self.window?.makeFirstResponder(self)
                    self.scheduleDynamicResize(immediate: true)
                } else if !nowConnected && wasConnected {
                    self.releaseHeldModifiers()
                    self.cachedImage = nil
                    self.needsDisplay = true
                }

                self.onStatusUpdate?(nowConnected, st.closed, st.fingerprint, st.error)

                if nowConnected {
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
                        if let text = NSPasteboard.general.string(forType: .string), !text.isEmpty {
                            self.session.setClipboard(text: text)
                        }
                    }
                } else {
                    self.needsDisplay = true
                    if st.closed {
                        return
                    }
                }
                try? await Task.sleep(for: .milliseconds(16))
            }
        }
    }
}

struct NativeRdpCanvas: NSViewRepresentable {
    let session: NativeRDPSession
    var onStatusUpdate: ((Bool, Bool, String?, String?) -> Void)?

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
