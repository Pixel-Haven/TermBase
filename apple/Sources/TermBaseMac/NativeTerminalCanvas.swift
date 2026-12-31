#if os(macOS)
import AppKit
import CTermBaseFFI
import SwiftUI
import TermBaseKit

/// Unified terminal I/O backend driving either a real Unix PTY (`tb-pty`)
/// or a live interactive SSHv2 shell (`tb-ssh`) — zero WebViews.
final class LiveTerminalBackend: @unchecked Sendable {
    let buffer: NativeTerminalBuffer
    let pty: NativeLocalPTY?
    let ssh: NativeSSHSession?
    let isRemote: Bool

    init(host: SavedHost, password: String?, keyPem: String?, cols: UInt16, rows: UInt16) {
        self.buffer = NativeTerminalBuffer(cols: cols, rows: rows)!
        if host.protocolKind == .localPty {
            self.pty = NativeLocalPTY(cols: cols, rows: rows)
            self.ssh = nil
            self.isRemote = false
        } else if host.protocolKind == .ssh {
            self.pty = nil
            self.ssh = NativeSSHSession(
                host: host.address,
                port: host.port == 0 ? 22 : host.port,
                username: host.username.isEmpty ? NSUserName() : host.username,
                password: password,
                keyPem: keyPem,
                cols: cols,
                rows: rows
            )
            self.isRemote = true
            buffer.feed("\u{001B}[38;2;142;142;142mConnecting SSHv2 to \(host.username.isEmpty ? NSUserName() : host.username)@\(host.address):\(host.port == 0 ? 22 : host.port)…\r\n\u{001B}[0m")
        } else {
            self.pty = nil
            self.ssh = nil
            self.isRemote = true
            buffer.feed("\u{001B}[38;2;217;119;6mProtocol \(host.protocolKind.rawValue) session configured for \(host.address).\r\nUse `termbase` CLI for external SSM/kubectl/Mosh/Serial attach.\r\n\u{001B}[0m")
        }
    }

    func readChunk() -> Data {
        if let pty { return pty.readNonBlocking(maxBytes: 16_384) }
        if let ssh { return ssh.readNonBlocking(maxBytes: 16_384) }
        return Data()
    }

    func write(_ bytes: Data) {
        if let pty { pty.write(bytes) }
        else if let ssh { ssh.write(bytes) }
    }

    func write(_ utf8: String) {
        write(Data(utf8.utf8))
    }

    func resize(cols: UInt16, rows: UInt16) {
        buffer.resize(cols: cols, rows: rows)
        pty?.resize(cols: cols, rows: rows)
        ssh?.resize(cols: cols, rows: rows)
    }

    var isLocalPtyClosed: Bool {
        pty?.isClosed ?? false
    }

    var remoteStatus: (closed: Bool, fingerprint: String?, error: String?)? {
        ssh?.status()
    }
}

/// Native CoreText/AppKit zero-copy ANSI-256 / 24-bit Truecolor terminal renderer
/// with auto-focus, cursor block, drag selection, `⌘C`/`⌘V`, arrow/control keys,
/// dynamic resize, and automatic session-exit notification.
final class NativeTerminalNSView: NSView {
    private let backend: LiveTerminalBackend
    private var themeMode: TermBaseThemeMode
    private var pollTask: Task<Void, Never>?
    private var lastCols: UInt16 = 0
    private var lastRows: UInt16 = 0
    private var selStart: (row: Int, col: Int)?
    private var selEnd: (row: Int, col: Int)?
    private var reportedClosed = false
    private let monoFont = NSFont.monospacedSystemFont(ofSize: 13.0, weight: .regular)
    private let monoBold = NSFont.monospacedSystemFont(ofSize: 13.0, weight: .bold)
    private let charWidth: CGFloat
    private let lineHeight: CGFloat = 18.5
    private let padX: CGFloat = 12.0
    private let padY: CGFloat = 10.0

    var onFingerprint: ((String) -> Void)?
    var onDimensionsChanged: ((UInt16, UInt16) -> Void)?
    /// Fired once when the underlying PTY or SSH session closes.
    /// `error` is `nil` for clean exit (`exit` / `Ctrl+D` / remote EOF) so the host tab auto-closes.
    var onSessionClosed: ((String?) -> Void)?

    init(backend: LiveTerminalBackend, themeMode: TermBaseThemeMode) {
        self.backend = backend
        self.themeMode = themeMode
        let sample10 = ("MMMMMMMMMM" as NSString).size(withAttributes: [.font: monoFont])
        self.charWidth = max(7.0, sample10.width / 10.0)
        super.init(frame: .zero)
        wantsLayer = true
        applyCanvasBackground()
        startPolling()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    func updateTheme(_ mode: TermBaseThemeMode) {
        guard themeMode != mode else { return }
        themeMode = mode
        applyCanvasBackground()
        needsDisplay = true
    }

    private func applyCanvasBackground() {
        let bg = TermBasePalette.forMode(themeMode).canvas
        layer?.backgroundColor = NSColor(
            red: CGFloat(bg.r) / 255.0,
            green: CGFloat(bg.g) / 255.0,
            blue: CGFloat(bg.b) / 255.0,
            alpha: 1.0
        ).cgColor
    }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        if newWindow == nil {
            pollTask?.cancel()
            pollTask = nil
        }
        super.viewWillMove(toWindow: newWindow)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil && pollTask == nil && !reportedClosed {
            startPolling()
        }
        syncResizeIfNeeded()
        if let win = window {
            DispatchQueue.main.async { [weak self, weak win] in
                guard let self, let win else { return }
                win.makeFirstResponder(self)
            }
        }
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        syncResizeIfNeeded()
    }

    private func syncResizeIfNeeded() {
        let usableW = max(20, bounds.width - padX * 2)
        let usableH = max(20, bounds.height - padY * 2)
        let cols = UInt16(max(20, min(400, Int(usableW / charWidth))))
        let rows = UInt16(max(6, min(160, Int(usableH / lineHeight))))
        if cols != lastCols || rows != lastRows {
            lastCols = cols
            lastRows = rows
            backend.resize(cols: cols, rows: rows)
            onDimensionsChanged?(cols, rows)
            needsDisplay = true
        }
    }

    override var acceptsFirstResponder: Bool { true }
    override var isFlipped: Bool { true }

    override func becomeFirstResponder() -> Bool {
        needsDisplay = true
        return true
    }

    override func resignFirstResponder() -> Bool {
        needsDisplay = true
        return true
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        let pt = convert(event.locationInWindow, from: nil)
        let col = max(0, Int((pt.x - padX) / charWidth))
        let row = max(0, Int((pt.y - padY) / lineHeight))
        selStart = (row, col)
        selEnd = (row, col)
        needsDisplay = true
    }

    override func mouseDragged(with event: NSEvent) {
        let pt = convert(event.locationInWindow, from: nil)
        let col = max(0, Int((pt.x - padX) / charWidth))
        let row = max(0, Int((pt.y - padY) / lineHeight))
        selEnd = (row, col)
        needsDisplay = true
    }

    @objc func copy(_ sender: Any?) {
        guard let text = selectedText(), !text.isEmpty else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    @objc func paste(_ sender: Any?) {
        guard let str = NSPasteboard.general.string(forType: .string), !str.isEmpty else { return }
        backend.write(str)
    }

    private func normalizedSelection() -> ((Int, Int), (Int, Int))? {
        guard let a = selStart, let b = selEnd else { return nil }
        if a.row < b.row || (a.row == b.row && a.col <= b.col) {
            return (a, b)
        }
        return (b, a)
    }

    private func selectedText() -> String? {
        guard let (start, end) = normalizedSelection(), start != end else { return nil }
        let lines = backend.buffer.visibleLines()
        var out: [String] = []
        for r in start.0 ... min(end.0, max(0, lines.count - 1)) {
            guard r < lines.count else { continue }
            let line = lines[r]
            let sIdx = (r == start.0) ? min(start.1, line.count) : 0
            let eIdx = (r == end.0) ? min(end.1, line.count) : line.count
            if sIdx <= eIdx {
                let a = line.index(line.startIndex, offsetBy: sIdx)
                let b = line.index(line.startIndex, offsetBy: eIdx)
                out.append(String(line[a ..< b]))
            }
        }
        return out.joined(separator: "\n")
    }

    override func keyDown(with event: NSEvent) {
        let mods = event.modifierFlags
        if mods.contains(.command) {
            if event.charactersIgnoringModifiers == "c" {
                copy(nil)
                return
            }
            if event.charactersIgnoringModifiers == "v" {
                paste(nil)
                return
            }
            super.keyDown(with: event)
            return
        }
        // Special keys mapped to VT100/xterm sequences
        switch event.keyCode {
        case 126: backend.write("\u{001B}[A"); return // Up
        case 125: backend.write("\u{001B}[B"); return // Down
        case 124: backend.write("\u{001B}[C"); return // Right
        case 123: backend.write("\u{001B}[D"); return // Left
        case 53:  backend.write("\u{001B}"); return   // Esc
        case 48:  backend.write("\t"); return         // Tab
        case 51:  backend.write("\u{007F}"); return   // Backspace
        case 117: backend.write("\u{001B}[3~"); return // Forward Delete
        case 115: backend.write("\u{001B}[H"); return  // Home
        case 119: backend.write("\u{001B}[F"); return  // End
        case 36:  backend.write("\r"); return          // Return
        default: break
        }
        if mods.contains(.control), let c = event.charactersIgnoringModifiers?.lowercased().utf8.first, c >= 97 && c <= 122 {
            backend.write(Data([c - 96]))
            return
        }
        if let chars = event.characters, !chars.isEmpty {
            backend.write(chars)
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let pal = TermBasePalette.forMode(themeMode)
        let defaultBg = NSColor(red: CGFloat(pal.canvas.r) / 255.0, green: CGFloat(pal.canvas.g) / 255.0, blue: CGFloat(pal.canvas.b) / 255.0, alpha: 1.0)
        let defaultFg = NSColor(red: CGFloat(pal.text.r) / 255.0, green: CGFloat(pal.text.g) / 255.0, blue: CGFloat(pal.text.b) / 255.0, alpha: 1.0)
        ctx.setFillColor(defaultBg.cgColor)
        ctx.fill(bounds)

        let sel = normalizedSelection()
        let isFocused = (window?.firstResponder === self)

        backend.buffer.withZeroCopyFrame { cells, cols, rows, curCol, curRow, _ in
            let cCount = Int(cols)
            let rCount = Int(rows)
            for r in 0 ..< rCount {
                let y = padY + CGFloat(r) * lineHeight
                if y > bounds.height { break }
                let rowStart = r * cCount

                // Draw cell backgrounds & selection highlight
                for c in 0 ..< cCount {
                    let cell = cells[rowStart + c]
                    let x = padX + CGFloat(c) * charWidth
                    let isSel: Bool = {
                        guard let (s, e) = sel, s != e else { return false }
                        if r < s.0 || r > e.0 { return false }
                        if r == s.0 && c < s.1 { return false }
                        if r == e.0 && c >= e.1 { return false }
                        return true
                    }()
                    let isCursor = (r == Int(curRow) && c == Int(curCol))
                    if isCursor {
                        let cursorRect = CGRect(x: x, y: y + 1, width: isFocused ? charWidth : charWidth, height: lineHeight - 2)
                        if isFocused {
                            ctx.setFillColor(NSColor(red: 0x22 / 255.0, green: 0xC5 / 255.0, blue: 0x5E / 255.0, alpha: 0.85).cgColor)
                            ctx.fill(cursorRect)
                        } else {
                            ctx.setStrokeColor(NSColor(red: 0x22 / 255.0, green: 0xC5 / 255.0, blue: 0x5E / 255.0, alpha: 0.65).cgColor)
                            ctx.setLineWidth(1.0)
                            ctx.stroke(cursorRect.insetBy(dx: 0.5, dy: 0.5))
                        }
                    } else if isSel {
                        ctx.setFillColor(NSColor(white: themeMode == .dark ? 0.35 : 0.78, alpha: 0.65).cgColor)
                        ctx.fill(CGRect(x: x, y: y, width: charWidth, height: lineHeight))
                    } else if ((cell.color_mode >> 4) & 0x0F) != 0 {
                        let bgColor = resolveColor(value: cell.bg_rgb, mode: (cell.color_mode >> 4) & 0x0F, fallback: defaultBg)
                        ctx.setFillColor(bgColor.cgColor)
                        ctx.fill(CGRect(x: x, y: y, width: charWidth + 0.5, height: lineHeight))
                    }
                }

                // Batch contiguous same-style runs for fast CoreText drawing
                var runStart = 0
                while runStart < cCount {
                    let first = cells[rowStart + runStart]
                    let fgMode = first.color_mode & 0x0F
                    let bold = (first.flags & 1) != 0
                    var runText = ""
                    var runEnd = runStart
                    while runEnd < cCount {
                        let cur = cells[rowStart + runEnd]
                        if (cur.color_mode & 0x0F) != fgMode || cur.fg_rgb != first.fg_rgb || ((cur.flags & 1) != 0) != bold {
                            break
                        }
                        if let scalar = UnicodeScalar(cur.codepoint) {
                            runText.append(Character(scalar))
                        } else {
                            runText.append(" ")
                        }
                        runEnd += 1
                    }
                    let trimmed = runText.replacingOccurrences(of: "\\s+$", with: "", options: .regularExpression)
                    if !trimmed.isEmpty {
                        let fgColor = resolveColor(value: first.fg_rgb, mode: fgMode, fallback: defaultFg)
                        let attrs: [NSAttributedString.Key: Any] = [
                            .font: bold ? monoBold : monoFont,
                            .foregroundColor: fgColor,
                        ]
                        (trimmed as NSString).draw(at: NSPoint(x: padX + CGFloat(runStart) * charWidth, y: y), withAttributes: attrs)
                    }
                    runStart = runEnd
                }
            }
        }
    }

    private func resolveColor(value: UInt32, mode: UInt8, fallback: NSColor) -> NSColor {
        if mode == 2 { // TRUECOLOR 0x00RRGGBB
            let r = CGFloat((value >> 16) & 0xFF) / 255.0
            let g = CGFloat((value >> 8) & 0xFF) / 255.0
            let b = CGFloat(value & 0xFF) / 255.0
            return NSColor(red: r, green: g, blue: b, alpha: 1.0)
        }
        if mode == 1 { // INDEXED 256-color xterm palette
            let idx = Int(value & 0xFF)
            let ansi16: [UInt32] = [
                0x1E1E1E, 0xE5484D, 0x22C55E, 0xD97706, 0x3B82F6, 0xA855F7, 0x06B6D4, 0xD4D4D4,
                0x666666, 0xFF6B6E, 0x4ADE80, 0xFBBF24, 0x60A5FA, 0xC084FC, 0x22D3EE, 0xFFFFFF,
            ]
            if idx < 16 {
                let hex = ansi16[idx]
                return NSColor(red: CGFloat((hex >> 16) & 0xFF) / 255.0, green: CGFloat((hex >> 8) & 0xFF) / 255.0, blue: CGFloat(hex & 0xFF) / 255.0, alpha: 1.0)
            }
            if idx < 232 {
                let n = idx - 16
                let r = n / 36
                let g = (n % 36) / 6
                let b = n % 6
                let conv = { (v: Int) -> CGFloat in v == 0 ? 0 : CGFloat(55 + v * 40) / 255.0 }
                return NSColor(red: conv(r), green: conv(g), blue: conv(b), alpha: 1.0)
            }
            let gray = CGFloat(8 + (idx - 232) * 10) / 255.0
            return NSColor(white: gray, alpha: 1.0)
        }
        return fallback
    }

    private func startPolling() {
        pollTask = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                let chunk = self.backend.readChunk()
                if !chunk.isEmpty {
                    self.backend.buffer.feed(chunk)
                    self.needsDisplay = true
                }
                if self.backend.pty != nil && self.backend.isLocalPtyClosed && !self.reportedClosed {
                    // Drain any final bytes before auto-closing the exited shell pane/tab
                    let tail = self.backend.readChunk()
                    if !tail.isEmpty {
                        self.backend.buffer.feed(tail)
                    }
                    self.reportedClosed = true
                    self.pollTask?.cancel()
                    self.pollTask = nil
                    self.onSessionClosed?(nil)
                    return
                }
                if let st = self.backend.remoteStatus {
                    if let fp = st.fingerprint {
                        self.onFingerprint?(fp)
                    }
                    if st.closed && !self.reportedClosed {
                        self.reportedClosed = true
                        self.pollTask?.cancel()
                        self.pollTask = nil
                        if let err = st.error, !err.isEmpty {
                            self.backend.buffer.feed("\r\n\u{001B}[38;2;229;72;77m[SSH closed: \(err)]\u{001B}[0m\r\n")
                            self.needsDisplay = true
                            self.onSessionClosed?(err)
                        } else {
                            // Clean remote exit (`exit` / `logout` / Ctrl+D) — auto-close cleanly
                            self.onSessionClosed?(nil)
                        }
                        return
                    }
                }
                try? await Task.sleep(for: .milliseconds(16))
            }
        }
    }
}

struct NativeTerminalCanvas: NSViewRepresentable {
    let backend: LiveTerminalBackend
    let themeMode: TermBaseThemeMode
    var onFingerprint: ((String) -> Void)?
    var onDimensionsChanged: ((UInt16, UInt16) -> Void)?
    var onSessionClosed: ((String?) -> Void)?

    func makeNSView(context: Context) -> NativeTerminalNSView {
        let view = NativeTerminalNSView(backend: backend, themeMode: themeMode)
        view.onFingerprint = onFingerprint
        view.onDimensionsChanged = onDimensionsChanged
        view.onSessionClosed = onSessionClosed
        return view
    }

    func updateNSView(_ nsView: NativeTerminalNSView, context: Context) {
        nsView.updateTheme(themeMode)
        nsView.onFingerprint = onFingerprint
        nsView.onDimensionsChanged = onDimensionsChanged
        nsView.onSessionClosed = onSessionClosed
        nsView.needsDisplay = true
    }
}
#endif
