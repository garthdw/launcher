import AppKit
import Carbon.HIToolbox
import IconImage
import LauncherFFI
import PanelLayout
import QuartzCore
import ServiceManagement
import SettingsFile

let started = CFAbsoluteTimeGetCurrent()

/// Geometry shared by the list and the detail pane.
enum Metrics {
    static let width: CGFloat = 640
    static let panelRadius: CGFloat = 18
    /// How far rows and the detail's highlight sit inside the panel's edges.
    static let inset: CGFloat = 6
    /// Concentric with the panel: its radius less the inset.
    static let selectionRadius = panelRadius - inset
}

/// The sizes the panel's density sets: its header, which holds the search field or a detail's
/// title, and the results' group headers and rows.
struct PanelMetrics: Equatable {
    let header: CGFloat
    let fieldSize: CGFloat
    let fieldHeight: CGFloat
    /// A group's name above its rows, which it sits close to.
    let groupHeader: CGFloat
    /// A row, whose icon and text are centred in it.
    let row: CGFloat
    /// Square.
    let icon: CGFloat
    let titleSize: CGFloat
    let titleHeight: CGFloat
    let subtitleSize: CGFloat
    let subtitleHeight: CGFloat

    static let comfortable = PanelMetrics(
        header: 56, fieldSize: 20, fieldHeight: 26, groupHeader: 28,
        row: 44, icon: 28, titleSize: 17, titleHeight: 22, subtitleSize: 13, subtitleHeight: 18
    )
    static let compact = PanelMetrics(
        header: 44, fieldSize: 17, fieldHeight: 22, groupHeader: 24,
        row: 32, icon: 20, titleSize: 14, titleHeight: 18, subtitleSize: 12, subtitleHeight: 16
    )

    /// Where something `height` tall goes to be centred in a row.
    func centredInRow(_ height: CGFloat) -> CGFloat {
        (row - height) / 2
    }

    /// Where something `height` tall goes to be centred in the header, from its bottom.
    func centredInHeader(_ height: CGFloat) -> CGFloat {
        (header - height) / 2
    }
}

// Outside the struct, which keeps its memberwise initialiser.
extension PanelMetrics {
    init(_ density: Density) {
        self = switch density {
        case .comfortable: .comfortable
        case .compact: .compact
        }
    }
}

/// Borderless panels refuse key status by default, and the query field needs it.
final class Panel: NSPanel {
    override var canBecomeKey: Bool { true }

    /// The app has no main menu to route shortcuts, so the panel sends them itself: editing, ⌘Q,
    /// ⌘, ⌥⌘, ⌘R, ⌘K and ⌘U.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let modifiers = event.modifierFlags.intersection(.deviceIndependentFlagsMask).subtracting(.capsLock)
        let action: Selector? = switch (modifiers, event.charactersIgnoringModifiers?.lowercased()) {
        case (.command, "c"): #selector(NSText.copy(_:))
        case (.command, "v"): #selector(NSText.paste(_:))
        case (.command, "x"): #selector(NSText.cut(_:))
        case (.command, "a"): #selector(NSText.selectAll(_:))
        case (.command, "q"): #selector(NSApplication.terminate(_:))
        case (.command, ","): #selector(AppDelegate.openSettingsWindow)
        case ([.command, .option], ","): #selector(AppDelegate.openSettingsFile)
        case (.command, "r"): #selector(AppDelegate.reloadSettings)
        case (.command, "k"): #selector(AppDelegate.showActions)
        case (.command, "u"): #selector(AppDelegate.browsePlugins)
        default: nil
        }
        guard let action else { return super.performKeyEquivalent(with: event) }
        return NSApp.sendAction(action, to: nil, from: self)
    }
}

/// A thin hairline whose highlight glides side to side while a plugin is loading.
final class LoadingBar: NSView {
    private let glow = CAGradientLayer()
    var isLoading = false {
        didSet {
            guard isLoading != oldValue else { return }
            isHidden = !isLoading
            if isLoading {
                startAnimating()
            } else {
                glow.removeAllAnimations()
            }
        }
    }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        isHidden = true
        layer?.masksToBounds = true
        glow.startPoint = CGPoint(x: 0, y: 0.5)
        glow.endPoint = CGPoint(x: 1, y: 0.5)
        glow.locations = [0, 0.5, 1]
        layer?.addSublayer(glow)
        updateColours()
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) { fatalError() }

    override func layout() {
        super.layout()
        let glowWidth = bounds.width * 0.45
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        glow.frame = CGRect(x: 0, y: 0, width: glowWidth, height: bounds.height)
        CATransaction.commit()
        if isLoading { startAnimating() }
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        updateColours()
    }

    private func updateColours() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            let accent = NSColor.controlAccentColor
            let edge = accent.withAlphaComponent(0).cgColor
            let centre = accent.withAlphaComponent(0.9).cgColor
            glow.colors = [edge, centre, edge]
        }
    }

    private func startAnimating() {
        guard bounds.width > 0 else { return }
        glow.removeAllAnimations()
        let half = glow.bounds.width / 2
        let slide = CABasicAnimation(keyPath: "position.x")
        slide.fromValue = half * 0.25
        slide.toValue = bounds.width - half * 0.25
        slide.duration = 0.9
        slide.autoreverses = true
        slide.repeatCount = .infinity
        slide.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        glow.add(slide, forKey: "phase")
    }
}

final class Row: NSView {
    var clicked: () -> Void = {}
    var hovered: () -> Void = {}
    /// What scrolling to the row brings into view: the row with room around it, and its group's
    /// header when it's the group's first row.
    var reach = NSRect.zero
    let icon = NSImageView()
    let title = titleLabel("")
    let subtitle = hintLabel("")
    /// The title's colour while the row isn't picked.
    var titleColor = NSColor.labelColor
    var isPicked = false {
        didSet {
            // The labels' own colours are dark in light mode, unreadable on the accent colour.
            let onAccent = isPicked ? NSColor.alternateSelectedControlTextColor : nil
            title.textColor = onAccent ?? titleColor
            subtitle.textColor = onAccent ?? .secondaryLabelColor
            icon.contentTintColor = onAccent ?? .secondaryLabelColor
            layer?.backgroundColor = isPicked ? NSColor.controlAccentColor.cgColor : nil
        }
    }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.cornerRadius = Metrics.selectionRadius
        addSubview(icon)
        addSubview(title)
        addSubview(subtitle)
        // `activeAlways`: the panel never makes the app active, so other tracking modes stay off.
        // `mouseMoved` rather than entered: rows rebuilt under a resting pointer mustn't take the
        // selection from the top result.
        addTrackingArea(NSTrackingArea(
            rect: .zero, options: [.mouseMoved, .activeAlways, .inVisibleRect], owner: self
        ))
    }

    required init?(coder: NSCoder) {
        fatalError("rows are built in code")
    }

    // Hidden rows, as under an open detail, keep their tracking areas and still hear the pointer.
    override func mouseMoved(with _: NSEvent) {
        if !isHiddenOrHasHiddenAncestor { hovered() }
    }

    // Clicks on the title, subtitle or icon belong to the row.
    override func hitTest(_ point: NSPoint) -> NSView? {
        frame.contains(point) ? self : nil
    }

    // AppKit sends `mouseUp` only to the view that took `mouseDown`.
    override func mouseDown(with _: NSEvent) {}

    // Like a button: dragging off the row before letting go cancels the click.
    override func mouseUp(with event: NSEvent) {
        if bounds.contains(convert(event.locationInWindow, from: nil)) { clicked() }
    }
}

/// An item's detail in place of the query field and list: a header, then its sections, scrolling
/// once they pass `maxBodyHeight`.
final class DetailPane: NSView {
    let item: Item
    let sections: [Section]
    let text: DetailText
    let bodyHeight: CGFloat
    private let scroll: NSScrollView

    init(item: Item, sections: [Section], metrics: PanelMetrics) {
        let maxBodyHeight: CGFloat = 420
        self.item = item
        self.sections = sections
        text = DetailText(sections: sections)
        let contentHeight = text.contentHeight
        bodyHeight = min(contentHeight, maxBodyHeight)
        let document = FlippedView(frame: NSRect(x: 0, y: 0, width: Metrics.width, height: contentHeight))
        document.autoresizingMask = [.width]
        text.frame = document.bounds
        text.autoresizingMask = [.width]
        document.addSubview(text.highlight)
        document.addSubview(text)
        scroll = scrollView(holding: document)
        scroll.frame = NSRect(x: 0, y: 0, width: Metrics.width, height: bodyHeight)
        scroll.autoresizingMask = [.width, .height]
        super.init(frame: NSRect(x: 0, y: 0, width: Metrics.width, height: metrics.header + bodyHeight))

        let title = titleLabel(item.title)
        title.lineBreakMode = .byTruncatingTail
        title.frame = NSRect(x: 18, y: bodyHeight + metrics.centredInHeader(22), width: 320, height: 22)
        title.autoresizingMask = [.minYMargin]
        let hint = hintLabel("⌘C copies · ⌘K actions · esc goes back")
        hint.frame = NSRect(x: 342, y: bodyHeight + metrics.centredInHeader(18), width: 280, height: 18)
        hint.autoresizingMask = [.minYMargin]
        addSubview(title)
        addSubview(hint)
        addSubview(scroll)
        text.placeHighlight()
    }

    required init?(coder: NSCoder) {
        fatalError("built in code")
    }

    /// How far down its text is scrolled, or `nil` at the end, where it stays as the text grows.
    var scrolled: CGFloat? {
        let visible = scroll.contentView.bounds
        let end = scroll.documentView?.frame.height ?? 0
        return visible.maxY >= end - 1 ? nil : visible.minY
    }

    func scroll(to offset: CGFloat?) {
        let end = (scroll.documentView?.frame.height ?? 0) - scroll.contentView.bounds.height
        scroll.contentView.scroll(to: NSPoint(x: 0, y: max(0, min(offset ?? end, end))))
        scroll.reflectScrolledClipView(scroll.contentView)
    }
}

/// Top-down, so scrolled content opens at its start, and a scroll view's document grows down.
final class FlippedView: NSView {
    override var isFlipped: Bool { true }
}

/// Its scroller always overlays the content: a legacy one, as with "Show scroll bars: Always" or a
/// mouse plugged in, would cover the right end of rows laid out at the panel's width.
final class OverlayScrollView: NSScrollView {
    override var scrollerStyle: NSScroller.Style {
        get { .overlay }
        set {}
    }
}

/// Scrolls `document` in the panel, its scroller showing only while it scrolls.
@MainActor
func scrollView(holding document: FlippedView) -> NSScrollView {
    // Sized as the document, so a document that tracks the width doesn't grow by the whole
    // panel width when the caller sizes the scroll view.
    let scroll = OverlayScrollView(frame: document.frame)
    scroll.drawsBackground = false
    scroll.hasVerticalScroller = true
    scroll.autohidesScrollers = true
    scroll.documentView = document
    return scroll
}

/// Rounds a visual effect view of any size, and its window's shadow with it, which a layer's corner
/// radius wouldn't: only the corners keep their size when it stretches.
func roundedMask(radius: CGFloat) -> NSImage {
    let side = radius * 2 + 1
    let mask = NSImage(size: NSSize(width: side, height: side), flipped: false) { bounds in
        NSColor.black.setFill()
        NSBezierPath(roundedRect: bounds, xRadius: radius, yRadius: radius).fill()
        return true
    }
    mask.capInsets = NSEdgeInsets(top: radius, left: radius, bottom: radius, right: radius)
    mask.resizingMode = .stretch
    return mask
}

/// Read-only and selectable, so the mouse can copy any part; ↑ and ↓ step through the sections,
/// for ⌘C to copy whole, and the links in each, for ↵ to open.
final class DetailText: NSTextView {
    var back: () -> Void = {}
    var run: () -> Void = {}
    /// Each section's span in the text, then each of its links', with what ⌘C copies when it's
    /// picked: a section's text, or a link's address.
    private var stops: [(range: NSRange, text: String, link: URL?)] = []
    private var picked = 0 {
        didSet {
            // Otherwise ⌘C would copy an earlier mouse selection instead of the stop just picked.
            setSelectedRange(NSRange(location: stops[picked].range.location, length: 0))
            placeHighlight()
            scroll(NSPoint(x: 0, y: scrollOffset(showing: vertical(area(of: picked)), in: vertical(visibleRect))))
        }
    }

    /// The picked section's background: a layer's colour, not drawn by this view. Drawing in the
    /// text view gives it a backing store and Metal state, about 8 MB while the detail shows.
    let highlight: NSView = {
        let highlight = NSView()
        highlight.wantsLayer = true
        // Translucent, unlike the list's solid highlight, so the section's text stays readable.
        highlight.layer?.backgroundColor = NSColor.controlAccentColor.withAlphaComponent(0.25).cgColor
        highlight.layer?.cornerRadius = Metrics.selectionRadius
        return highlight
    }()

    convenience init(sections: [Section]) {
        // TextKit 1, for the glyph rects `placeHighlight` reads.
        self.init(usingTextLayoutManager: false)
        isEditable = false
        drawsBackground = false
        isVerticallyResizable = true
        maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        textContainerInset = NSSize(width: DetailText.inset, height: 12)
        // The container tracks the view's width, which starts at zero: without the panel's width
        // before the first layout, nothing lays out and `contentHeight` is only the inset.
        frame.size.width = Metrics.width
        textContainer?.widthTracksTextView = true
        let heading: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: 11, weight: .semibold),
            .foregroundColor: NSColor.labelColor,
        ]
        let string = NSMutableAttributedString()
        for (index, section) in sections.enumerated() {
            if index > 0 { string.append(NSAttributedString(string: "\n\n", attributes: DetailText.code)) }
            let start = string.length
            string.append(NSAttributedString(string: section.title.uppercased() + "\n", attributes: heading))
            for (index, block) in section.blocks.enumerated() {
                if index > 0 { string.append(NSAttributedString(string: "\n", attributes: [.font: DetailText.body])) }
                let drawn = NSMutableAttributedString(attributedString: DetailText.draw(block))
                // Space below its last paragraph, keeping that paragraph's other settings, so
                // blocks sit apart by less than a line.
                if index < section.blocks.count - 1, drawn.length > 0 {
                    let last = (drawn.string as NSString).paragraphRange(for: NSRange(location: drawn.length - 1, length: 0))
                    let current = drawn.attribute(.paragraphStyle, at: last.location, effectiveRange: nil) as? NSParagraphStyle
                    let style = (current?.mutableCopy() as? NSMutableParagraphStyle) ?? NSMutableParagraphStyle()
                    style.paragraphSpacing = 6
                    drawn.addAttribute(.paragraphStyle, value: style, range: last)
                }
                string.append(drawn)
            }
            let range = NSRange(location: start, length: string.length - start)
            stops.append((range, section.copyText, nil))
            string.enumerateAttribute(.link, in: range) { link, linkRange, _ in
                if let link = link as? URL { stops.append((linkRange, link.absoluteString, link)) }
            }
        }
        textStorage?.setAttributedString(string)
    }

    static let inset: CGFloat = 14
    /// The width the text lays out in: the panel's, less the inset and the line fragment padding
    /// at either side.
    static let textWidth = Metrics.width - (inset + NSTextContainer().lineFragmentPadding) * 2

    static let body = NSFont.systemFont(ofSize: 13)
    // Text in an `NSTextView` isn't vibrant, so secondary label colours vanish where a bright
    // backdrop lightens the panel's blur: the detail's text is all `labelColor`.
    static let plain: [NSAttributedString.Key: Any] = [.font: body, .foregroundColor: NSColor.labelColor]
    static let code: [NSAttributedString.Key: Any] = [
        .font: NSFont.monospacedSystemFont(ofSize: 13, weight: .regular),
        .foregroundColor: NSColor.labelColor,
    ]

    static func draw(_ block: Block) -> NSAttributedString {
        switch block {
        case let .paragraph(spans): draw(spans)
        case let .code(text): NSAttributedString(string: text, attributes: code)
        case let .list(items): drawList(items)
        case let .table(header, rows): drawTable(header: header, rows: rows)
        case let .image(path, description): drawImage(path: path, description: description)
        }
    }

    /// At its pixels' size on this screen, shrunk to fit the text's width and 240 points high, and
    /// decoded only at the size it shows. One that can't be read shows its description.
    static func drawImage(path: String, description: String) -> NSAttributedString {
        let unreadable = {
            log("can't read the image \(path)")
            return NSAttributedString(string: description, attributes: plain)
        }
        let maxSize = NSSize(width: textWidth, height: 240)
        let scale = NSScreen.main?.backingScaleFactor ?? 2
        guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil),
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let pixelWidth = properties[kCGImagePropertyPixelWidth] as? Int, pixelWidth > 0,
              let pixelHeight = properties[kCGImagePropertyPixelHeight] as? Int, pixelHeight > 0
        else { return unreadable() }
        var width = CGFloat(pixelWidth), height = CGFloat(pixelHeight)
        // Orientations 5 to 8 turn it a quarter.
        if properties[kCGImagePropertyOrientation] as? Int ?? 1 >= 5 { swap(&width, &height) }
        let fit = min(1, maxSize.width * scale / width, maxSize.height * scale / height)
        let longest = max(width, height)
        let shownLongest = (longest * fit).rounded(.up)
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: shownLongest,
            // The decoder skips pixels, so a large JPEG or HEIC isn't decoded in full first.
            kCGImageSourceSubsampleFactor: [8, 4, 2].first { longest / CGFloat($0) >= shownLongest } ?? 1,
        ] as CFDictionary)
        else { return unreadable() }
        let attachment = NSTextAttachment()
        attachment.image = NSImage(cgImage: image, size: NSSize(width: width * fit / scale, height: height * fit / scale))
        return NSAttributedString(attachment: attachment)
    }

    /// Each item a paragraph, its marker hanging in the indent of its depth.
    static func drawList(_ items: [ListItem]) -> NSAttributedString {
        let step: CGFloat = 22
        let string = NSMutableAttributedString()
        for (index, item) in items.enumerated() {
            if index > 0 { string.append(NSAttributedString(string: "\n")) }
            let indent = CGFloat(item.depth) * step
            let style = NSMutableParagraphStyle()
            style.firstLineHeadIndent = indent
            style.headIndent = indent + step
            style.tabStops = [NSTextTab(textAlignment: .left, location: indent + step)]
            let line = NSMutableAttributedString(string: item.marker + "\t", attributes: plain)
            line.append(draw(item.spans, inParagraph: true))
            line.addAttribute(.paragraphStyle, value: style, range: NSRange(location: 0, length: line.length))
            string.append(line)
        }
        return string
    }

    /// Columns as wide as their widest cell, as long as the table fits, or else as `columnWidths`
    /// shares the room, so long cells wrap within their column. The header is bold.
    /// Each cell is a paragraph; the last one ends with whatever follows the table.
    static func drawTable(header: [[Span]], rows: [[[Span]]]) -> NSAttributedString {
        let gap: CGFloat = 20
        let cells = ([header] + rows).enumerated().map { index, row in
            row.map { spans in
                draw(
                    index == 0 ? spans.map { var span = $0; span.style.bold = true; return span } : spans,
                    // A line break would end the row.
                    inParagraph: true
                )
            }
        }
        let needed = header.indices.map { column in
            cells.map { $0.indices.contains(column) ? $0[column].size().width.rounded(.up) : 0 }.max() ?? 0
        }
        let widths = columnWidths(needed: needed, available: textWidth - gap * CGFloat(max(needed.count - 1, 0)))
        let table = NSTextTable()
        table.numberOfColumns = widths.count
        table.layoutAlgorithm = .fixedLayoutAlgorithm
        let string = NSMutableAttributedString()
        for (index, row) in cells.enumerated() {
            for (column, (cell, width)) in zip(row, widths).enumerated() {
                let block = NSTextTableBlock(
                    table: table, startingRow: index, rowSpan: 1, startingColumn: column, columnSpan: 1
                )
                block.setContentWidth(width, type: .absoluteValueType)
                if column < widths.count - 1 {
                    block.setWidth(gap, type: .absoluteValueType, for: .padding, edge: .maxX)
                }
                let style = NSMutableParagraphStyle()
                style.textBlocks = [block]
                let paragraph = NSMutableAttributedString(attributedString: cell)
                paragraph.append(NSAttributedString(string: "\n", attributes: [.font: body]))
                paragraph.addAttribute(.paragraphStyle, value: style, range: NSRange(location: 0, length: paragraph.length))
                string.append(paragraph)
            }
        }
        if string.length > 0 { string.deleteCharacters(in: NSRange(location: string.length - 1, length: 1)) }
        return string
    }

    /// In a list item or table cell, line breaks stay within the paragraph that places it.
    static func draw(_ spans: [Span], inParagraph: Bool = false) -> NSAttributedString {
        spans.reduce(into: NSMutableAttributedString()) { string, span in
            var span = span
            if inParagraph { span.text = span.text.replacingOccurrences(of: "\n", with: "\u{2028}") }
            string.append(draw(span))
        }
    }

    static func draw(_ span: Span) -> NSAttributedString {
        var font = span.style.code
            ? NSFont.monospacedSystemFont(ofSize: 12, weight: .regular)
            : body
        var traits: NSFontDescriptor.SymbolicTraits = []
        if span.style.bold { traits.insert(.bold) }
        if span.style.italic { traits.insert(.italic) }
        if !traits.isEmpty {
            font = NSFont(descriptor: font.fontDescriptor.withSymbolicTraits(traits), size: 0) ?? font
        }
        var attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor.labelColor]
        if let link = span.link, let url = URL(string: link) { attributes[.link] = url }
        return NSAttributedString(string: span.text, attributes: attributes)
    }

    var contentHeight: CGFloat {
        guard let layoutManager, let textContainer else { return 0 }
        layoutManager.ensureLayout(for: textContainer)
        return layoutManager.usedRect(for: textContainer).height + textContainerInset.height * 2
    }

    override func doCommand(by selector: Selector) {
        switch selector {
        case #selector(cancelOperation(_:)), #selector(moveLeft(_:)): back()
        case #selector(insertNewline(_:)):
            if stops.indices.contains(picked), let link = stops[picked].link {
                // As a click on it does.
                clicked(onLink: link, at: stops[picked].range.location)
            } else {
                run()
            }
        case #selector(moveDown(_:)) where !stops.isEmpty: pickNext(1)
        case #selector(moveUp(_:)) where !stops.isEmpty: pickNext(-1)
        default: super.doCommand(by: selector)
        }
    }

    /// Picks the next stop, or the one before, wrapping at either end. While that's out of view it
    /// only scrolls towards it, so all of a section taller than the panel can be read.
    private func pickNext(_ direction: Int) {
        let next = picked + direction
        let end = direction > 0 ? bounds.maxY : 0
        let target = stops.indices.contains(next) ? vertical(area(of: next)) : end...end
        let line = DetailText.body.ascender - DetailText.body.descender
        if let offset = scrollOffset(towards: target, direction: direction, in: vertical(visibleRect), line: line) {
            scroll(NSPoint(x: 0, y: offset))
            return
        }
        picked = step(picked, by: direction, count: stops.count)
        if !stops.indices.contains(next) {
            scroll(NSPoint(x: 0, y: direction > 0 ? 0 : bounds.maxY - visibleRect.height))
        }
    }

    private func vertical(_ rect: NSRect) -> ClosedRange<CGFloat> {
        rect.minY...rect.maxY
    }

    /// Copies the mouse's selection, or else the picked section. Plain text either way: rich text
    /// would carry the monospaced font into whatever it's pasted into.
    override func copy(_: Any?) {
        let selected = selectedRange()
        if selected.length > 0 {
            let text = NSMutableString(string: (string as NSString).substring(with: selected))
            // A table's cells are paragraphs: one before the last of its row ends in a tab
            // instead, so rows paste into a spreadsheet as the whole section's copy does.
            textStorage?.enumerateAttribute(.paragraphStyle, in: selected) { style, range, _ in
                let end = NSMaxRange(range) - 1 - selected.location
                guard let cell = (style as? NSParagraphStyle)?.textBlocks.first as? NSTextTableBlock,
                      cell.startingColumn < cell.table.numberOfColumns - 1,
                      text.character(at: end) == 0x0A
                else { return }
                text.replaceCharacters(in: NSRange(location: end, length: 1), with: "\t")
            }
            // Without images' attachment characters, and with list items' and cells' line
            // separators as line breaks.
            copyToPasteboard((text as String)
                .replacingOccurrences(of: "\u{FFFC}", with: "")
                .replacingOccurrences(of: "\u{2028}", with: "\n"))
        } else if stops.indices.contains(picked) {
            copyToPasteboard(stops[picked].text)
        }
    }

    /// Moves `highlight`, a sibling behind this view, onto the picked section, across the
    /// panel, or link, just around its text.
    func placeHighlight() {
        guard let container = highlight.superview, stops.indices.contains(picked) else { return }
        highlight.frame = convert(area(of: picked), to: container)
    }

    /// Where the `index`th stop's highlight goes.
    private func area(of index: Int) -> NSRect {
        guard let layoutManager, let textContainer else { return .zero }
        let glyphs = layoutManager.glyphRange(forCharacterRange: stops[index].range, actualCharacterRange: nil)
        let box = layoutManager.boundingRect(forGlyphRange: glyphs, in: textContainer)
            .offsetBy(dx: textContainerOrigin.x, dy: textContainerOrigin.y)
        return stops[index].link == nil
            ? NSRect(x: Metrics.inset, y: box.minY - Metrics.inset,
                     width: bounds.width - Metrics.inset * 2, height: box.height + Metrics.inset * 2)
            : box.insetBy(dx: -3, dy: -1)
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSTextFieldDelegate, NSWindowDelegate, NSMenuDelegate {
    lazy var launcher = Launcher(listener: MainRelay { [weak self] in self?.resultsChanged() })
    let accessibility = Accessibility()
    lazy var windows = Windows(accessibility: accessibility)
    // Non-activating, so the app the user was in stays frontmost: window snapping acts on it.
    let panel = Panel(
        contentRect: NSRect(x: 0, y: 0, width: Metrics.width, height: PanelMetrics.comfortable.header),
        styleMask: [.borderless, .nonactivatingPanel],
        backing: .buffered,
        defer: false
    )
    let content = NSVisualEffectView()
    let field = NSTextField()
    let loadingBar = LoadingBar()
    /// Says in the empty panel's search bar that plugins have updates; untitled when none do.
    let badge = NSButton()
    /// The scrolled content of `results`.
    let list = FlippedView()
    lazy var results = scrollView(holding: list)
    /// Shown in place of the field and list while an item's detail is open.
    var detail: DetailPane?
    /// Every group's items, in the order shown.
    var items: [Item] = []
    /// Each item's row; group headers sit between them in `list`.
    var rows: [Row] = []
    /// The core decides which item is picked; this only mirrors it, to draw.
    var picked = 0 {
        didSet { highlightPicked() }
    }
    /// How much of the query's start is a plugin's keyword.
    private var keywordLength = 0
    /// The picked item's action waiting for a second ↵, which its row shows.
    var confirming: Confirming?
    var summoned: CFAbsoluteTime?
    var metrics = PanelMetrics.comfortable
    /// A plugin's results changed while the panel was hidden or showed a detail, or it hasn't
    /// been drawn yet.
    var resultsStale = true
    /// The registered hotkeys by their Carbon hotkey IDs: the ref to unregister each, and what it
    /// does. IDs aren't reused, so a press queued before a reload can't run another binding.
    var hotkeys: [UInt32: (ref: EventHotKeyRef, action: () -> Void)] = [:]
    var nextHotkeyID: UInt32 = 0
    /// The hotkeys the settings ask for.
    var bindings: [HotkeyBinding] = []
    /// While the settings window records a hotkey, none is registered.
    var hotkeysPaused = false
    /// Problems with the settings that came while an alert about earlier ones showed; shown
    /// after it, rather than in an alert on top.
    var pendingProblems: [String]?
    var showingProblems = false
    /// Built only while the settings show it, so hiding it frees it.
    var statusItem: NSStatusItem?

    func applicationDidFinishLaunching(_: Notification) {
        // Lazy only so the relay can reach `self`; plugins start their background work now rather
        // than on the first keystroke.
        _ = launcher
        buildPanel()
        handleHotkeys()
        apply(launcher.settings())
        // The settings window writes the file, then asks for it to be read again.
        DistributedNotificationCenter.default().addObserver(
            forName: reloadSettingsNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, let settings = self.launcher.reloadWrittenSettings() else { return }
                self.apply(settings)
            }
        }
        for (name, paused) in [(pauseHotkeysNotification, true), (resumeHotkeysNotification, false)] {
            DistributedNotificationCenter.default().addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.pauseHotkeys(paused) }
            }
        }
        // Should the settings window quit or crash while recording, the hotkeys still come back.
        NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didTerminateApplicationNotification, object: nil, queue: .main
        ) { [weak self] notification in
            let app = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
            guard app?.bundleIdentifier == settingsBundleIdentifier else { return }
            MainActor.assumeIsolated { self?.pauseHotkeys(false) }
        }
        // Opens the panel at launch with this query, for measuring without the hotkey.
        if let query = ProcessInfo.processInfo.environment["LAUNCHER_OPEN"] {
            // Apps the launcher opens inherit its environment.
            unsetenv("LAUNCHER_OPEN")
            field.stringValue = query
            refresh()
            summon(at: started)
        }
    }

    func buildPanel() {
        panel.isFloatingPanel = true
        panel.level = .floating
        panel.backgroundColor = .clear
        panel.isOpaque = false
        panel.hasShadow = true
        panel.delegate = self
        // Not `NSGlassEffectView`, whose blur is too light at the empty panel's height to hide
        // the text behind it.
        content.material = .popover
        content.blendingMode = .behindWindow
        // The panel never makes the app active, which the default state follows.
        content.state = .active
        content.maskImage = roundedMask(radius: Metrics.panelRadius)
        panel.contentView = content

        field.isBordered = false
        field.drawsBackground = false
        field.focusRingType = .none
        field.placeholderString = "Search, calculate, convert…"
        // One line that scrolls sideways: a pasted token would otherwise wrap onto a clipped second line.
        field.usesSingleLineMode = true
        field.cell?.isScrollable = true
        field.delegate = self
        field.autoresizingMask = [.width, .minYMargin]
        // A fixed height: `resize` reads it as the list's, so the panel growing mustn't stretch it.
        results.autoresizingMask = [.width]
        content.addSubview(field)
        content.addSubview(results)
        content.addSubview(loadingBar)
        badge.isBordered = false
        badge.font = .systemFont(ofSize: 13)
        badge.refusesFirstResponder = true
        badge.target = self
        badge.action = #selector(browsePlugins)
        badge.autoresizingMask = [.minXMargin, .minYMargin]
        content.addSubview(badge)
        resize()
    }

    func handleHotkeys() {
        var pressed = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
        let delegate = Unmanaged.passUnretained(self).toOpaque()
        InstallEventHandler(GetApplicationEventTarget(), { _, event, context in
            guard let event, let context else { return OSStatus(eventNotHandledErr) }
            var hotkeyID = EventHotKeyID()
            let status = GetEventParameter(
                event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID),
                nil, MemoryLayout<EventHotKeyID>.size, nil, &hotkeyID
            )
            guard status == noErr else { return status }
            let delegate = Unmanaged<AppDelegate>.fromOpaque(context).takeUnretainedValue()
            return MainActor.assumeIsolated {
                guard let hotkey = delegate.hotkeys[hotkeyID.id] else { return OSStatus(eventNotHandledErr) }
                hotkey.action()
                return noErr
            }
        }, 1, &pressed, delegate, nil)
    }

    @objc func reloadSettings() {
        if let settings = launcher.reloadSettings() { apply(settings) }
    }

    /// Registers the settings' hotkeys in place of those from before, and shows what's wrong
    /// with the settings, if anything.
    func apply(_ settings: Settings) {
        bindings = settings.bindings
        showStatusItem(settings.menuBar)
        let metrics = PanelMetrics(settings.density)
        field.font = .systemFont(ofSize: metrics.fieldSize)
        if metrics != self.metrics {
            self.metrics = metrics
            if panel.isVisible {
                refresh()
                // An open detail keeps `refresh` from fitting the panel to the new header.
                if detail != nil { resize() }
            }
        }
        let problems = [settings.problem].compactMap { $0 } + registerHotkeys()
        problems.forEach(log)
        // The alert's modal loop still runs reloads, so a save while it shows lands here.
        guard !showingProblems else {
            pendingProblems = problems
            return
        }
        showingProblems = true
        var showing = problems
        while !showing.isEmpty {
            pendingProblems = nil
            showAlert("Some settings don't work", showing.joined(separator: "\n\n"))
            showing = pendingProblems ?? []
        }
        showingProblems = false
    }

    func showStatusItem(_ shown: Bool) {
        if !shown, let statusItem {
            NSStatusBar.system.removeStatusItem(statusItem)
            self.statusItem = nil
        } else if shown, statusItem == nil {
            let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
            item.button?.image = NSImage(systemSymbolName: "command", accessibilityDescription: "Launcher")
            let menu = NSMenu()
            for (title, action, key) in [
                ("Open Launcher", #selector(openPanel), ""),
                ("Settings…", #selector(openSettingsWindow), ","),
                ("Open Settings File", #selector(openSettingsFile), ""),
                ("Reload Settings", #selector(reloadSettings), ""),
                ("Launch at Login", #selector(toggleLaunchAtLogin), ""),
            ] {
                menu.addItem(withTitle: title, action: action, keyEquivalent: key).target = self
            }
            menu.addItem(.separator())
            menu.addItem(withTitle: "Quit Launcher", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
                .target = NSApp
            menu.delegate = self
            item.menu = menu
            statusItem = item
        }
    }

    @objc func openPanel() {
        summon(at: CFAbsoluteTimeGetCurrent())
    }

    @objc func openSettingsWindow() {
        hide()
        showSettingsWindow()
    }

    func showSettingsWindow() {
        if !openSettings() {
            showAlert("Can't open the settings", "\(Bundle.main.bundlePath) has no settings window.")
        }
    }

    @objc func browsePlugins() {
        hide()
        openPluginsPage()
    }

    /// Opens the config file in the app that opens `.toml` files, else TextEdit, writing it first
    /// when there's none.
    @objc func openSettingsFile() {
        do throws(SettingsFileProblem) {
            let (file, editor) = try settingsFileEditor()
            open(file, with: editor)
        } catch {
            showAlert("Can't open the settings", error.reason)
        }
    }

    /// Ticks Launch at Login from the system's state each time the menu opens, since System
    /// Settings can change it too.
    func menuNeedsUpdate(_ menu: NSMenu) {
        let state: NSControl.StateValue = switch try? loginItem().status {
        case .enabled: .on
        case .requiresApproval: .mixed
        default: .off
        }
        menu.items.first { $0.action == #selector(toggleLaunchAtLogin) }?.state = state
    }

    @objc func toggleLaunchAtLogin() {
        let status: SMAppService.Status
        do {
            let item = try loginItem()
            try setLaunchAtLogin(item.status != .enabled)
            status = item.status
        } catch {
            log("can't change launch at login: \(error)")
            showAlert("Can't change Launch at Login", error.localizedDescription)
            return
        }
        // Registered, but off in System Settings, as when the user turned it off there.
        guard status == .requiresApproval else { return }
        if showAlert(
            "Turn on Launcher in Login Items",
            loginItemApproval,
            buttons: ["Open Login Items", "Cancel"]
        ) == .alertFirstButtonReturn {
            SMAppService.openSystemSettingsLoginItems()
        }
    }

    /// Registers the bindings' hotkeys in place of those from before; returns why any couldn't be.
    func registerHotkeys() -> [String] {
        for hotkey in hotkeys.values {
            UnregisterEventHotKey(hotkey.ref)
        }
        hotkeys = [:]
        return hotkeysPaused ? [] : bindings.compactMap(register)
    }

    func pauseHotkeys(_ paused: Bool) {
        guard paused != hotkeysPaused else { return }
        hotkeysPaused = paused
        registerHotkeys().forEach(log)
    }

    /// Its action runs when the hotkey is pressed, whichever app is frontmost. Returns why it
    /// couldn't be registered.
    func register(_ binding: HotkeyBinding) -> String? {
        guard let keyCode = binding.hotkey.keyCode else { return "\(binding.setting): no such key." }
        var registered: EventHotKeyRef?
        let id = nextHotkeyID
        nextHotkeyID &+= 1
        // Exclusive, so the hotkey isn't acted on twice: registering fails while another app
        // holds it exclusively, and apps that registered it plainly stop getting it.
        let status = RegisterEventHotKey(
            UInt32(keyCode), UInt32(binding.hotkey.carbonModifiers),
            EventHotKeyID(signature: 0x4C4E_4348, id: id),
            GetApplicationEventTarget(), OptionBits(kEventHotKeyExclusive), &registered
        )
        guard status == noErr, let registered else {
            let reason = status == eventHotKeyExistsErr ? "another app holds this hotkey exclusively" : "error \(status)"
            return "\(binding.setting): \(reason)."
        }
        hotkeys[id] = (registered, { [unowned self, action = binding.action] in
            if let action { windows.perform(action) } else { summon(at: CFAbsoluteTimeGetCurrent()) }
        })
        return nil
    }

    func summon(at time: CFAbsoluteTime) {
        summoned = time
        // ⌥Space while the panel is still key comes here without hiding it first.
        closeDetail()
        launcher.shown()
        refreshIfStale()
        if let screen = NSScreen.main {
            let frame = screen.visibleFrame
            panel.setFrameTopLeftPoint(NSPoint(x: frame.midX - panel.frame.width / 2, y: frame.maxY - 180))
        }
        panel.makeKeyAndOrderFront(nil)
        focusField()
    }

    func hide() {
        loadingBar.isLoading = false
        closeDetail()
        panel.orderOut(nil)
        launcher.hidden()
        // Hiding ended it, so the row must show its item when the panel comes back.
        if confirming != nil { resultsStale = true }
    }

    func windowDidBecomeKey(_: Notification) {
        guard let summoned else { return }
        self.summoned = nil
        log(String(format: "summon to focus: %.1f ms", (CFAbsoluteTimeGetCurrent() - summoned) * 1000))
    }

    /// Another app's panel, such as a clipboard history's or the emoji picker, can take the keyboard
    /// without that app coming to the front, and gives it back when it closes. The panel stays
    /// meanwhile, so what that app pastes lands in the query; anything else that takes the keyboard
    /// hides it.
    func windowDidResignKey(_: Notification) {
        hideUnlessLent()
    }

    /// Checked a moment after the keyboard goes, as the other panel isn't on screen yet, then again
    /// until the keyboard is back or that panel has closed.
    func hideUnlessLent() {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { [weak self] in
            guard let self, panel.isVisible, !panel.isKeyWindow else { return }
            if anotherAppsPanelIsAbove() { hideUnlessLent() } else { hide() }
        }
    }

    /// Above the normal level, only the window server's own windows show otherwise.
    func anotherAppsPanelIsAbove() -> Bool {
        let above = CGWindowListCopyWindowInfo(.optionOnScreenAboveWindow, CGWindowID(panel.windowNumber))
        let ours = ProcessInfo.processInfo.processIdentifier
        return (above as? [[String: Any]] ?? []).contains { window in
            (window[kCGWindowLayer as String] as? Int ?? 0) > 0
                && window[kCGWindowOwnerPID as String] as? pid_t != ours
                && window[kCGWindowOwnerName as String] as? String != "Window Server"
        }
    }

    /// A plugin's background work finished, so the shown query may have other results now,
    /// or an invoked plugin produced an action to run.
    func resultsChanged() {
        if let action = launcher.takeAction() {
            switch action {
            case let .fill(text):
                fill(text)
                return
            case .nothing:
                clearAndHide()
                return
            case .copy, .paste, .open, .reveal, .openUrl, .openSettings:
                clearAndHide()
                run(action, choice: nil)
                return
            case .invoke:
                break
            }
        }
        guard panel.isVisible else {
            resultsStale = true
            return
        }
        refresh()
    }

    func focusField() {
        panel.makeFirstResponder(field)
        colourKeyword()
    }

    /// In the text of the field's editor, which it has only while focused, and starts plain.
    private func colourKeyword() {
        guard let text = (field.currentEditor() as? NSTextView)?.textStorage, keywordLength <= text.length
        else { return }
        text.addAttribute(.foregroundColor, value: NSColor.labelColor, range: NSRange(location: 0, length: text.length))
        text.addAttribute(
            .foregroundColor, value: NSColor.controlAccentColor, range: NSRange(location: 0, length: keywordLength)
        )
    }

    func refreshIfStale() {
        if resultsStale { refresh() }
    }

    /// Rebuilds the rows. For the same query, the item the user moved to stays picked, as rows
    /// may come and go; otherwise the top result is.
    func refresh() {
        resultsStale = false
        let shown = launcher.query(query: field.stringValue)
        keywordLength = Int(shown.keywordLength)
        colourKeyword()
        loadingBar.isLoading = shown.loading
        let groups = shown.groups
        items = groups.flatMap(\.items)
        confirming = shown.confirming
        if let confirming {
            // Shows the item again once the confirmation stops waiting.
            DispatchQueue.main.asyncAfter(deadline: .now() + Double(confirming.remainingMs) / 1000) { [weak self] in
                guard let self, self.confirming != nil, panel.isVisible, detail == nil else { return }
                refresh()
            }
        }
        let notice = field.stringValue.isEmpty ? launcher.pluginNotice() : nil
        badge.title = notice.map { "\($0.text) · ⌘U" } ?? ""
        if let notice {
            badge.contentTintColor = notice.warns ? .systemRed : .secondaryLabelColor
            badge.sizeToFit()
        }
        if detail != nil {
            // The rows are behind it, so they wait until it closes: an answer streaming into it
            // comes here many times a second.
            picked = Int(shown.picked)
            resultsStale = true
            updateDetail()
            return
        }
        rows = []
        list.subviews.forEach { $0.removeFromSuperview() }
        // Eight rows under their header, and room for the next group's header to show there's more.
        let maxHeight = Metrics.inset * 2 + metrics.groupHeader * 2 + 8 * (metrics.row + 2)
        let titleX = Metrics.inset + 12
        var y = Metrics.inset
        // Rows often share an icon, such as their plugin's, whose file is then read once.
        var images: [Icon: NSImage] = [:]
        for group in groups {
            let header = NSTextField(labelWithString: group.name)
            header.font = .systemFont(ofSize: 12, weight: .semibold)
            header.textColor = .secondaryLabelColor
            header.frame = NSRect(x: titleX, y: y + metrics.groupHeader - 19, width: Metrics.width - titleX * 2, height: 16)
            list.addSubview(header)
            // A group's first row reaches up over its header.
            var top = y - Metrics.inset
            y += metrics.groupHeader
            for item in group.items {
                let asking = rows.count == Int(shown.picked) ? confirming?.prompt : nil
                let icon = asking == nil ? item.icon : .warning
                let image = images[icon] ?? icon.image(side: metrics.icon)
                images[icon] = image
                let row = row(for: item, at: rows.count, asking: asking, image: image, frame: NSRect(
                    x: Metrics.inset, y: y, width: Metrics.width - Metrics.inset * 2, height: metrics.row
                ))
                row.reach = NSRect(x: 0, y: top, width: Metrics.width, height: y + metrics.row + Metrics.inset - top)
                list.addSubview(row)
                rows.append(row)
                y += metrics.row + 2
                top = y - Metrics.inset
            }
        }
        let height = groups.isEmpty ? 0 : y + Metrics.inset
        list.frame = NSRect(x: 0, y: 0, width: Metrics.width, height: height)
        results.frame = NSRect(x: 0, y: 0, width: Metrics.width, height: min(height, maxHeight))
        resize()
        show(Int(shown.picked))
        if shown.opensDetail, items.indices.contains(picked) { showDetail(of: picked) }
    }

    /// `item`'s row, the `index`th in `items`, or while an action of it waits for a second ↵,
    /// the confirmation `asking`.
    func row(for item: Item, at index: Int, asking: String?, image: NSImage, frame: NSRect) -> Row {
        let row = Row(frame: frame)
        row.clicked = { [unowned self] in choose(index) }
        row.hovered = { [unowned self] in
            guard picked != index else { return }
            picked = Int(launcher.pick(index: UInt32(index)))
            redrawEndedConfirmation()
        }
        row.icon.image = image
        row.icon.frame = NSRect(x: 10, y: metrics.centredInRow(metrics.icon), width: metrics.icon, height: metrics.icon)
        row.title.font = .systemFont(ofSize: metrics.titleSize, weight: .semibold)
        row.subtitle.font = .systemFont(ofSize: metrics.subtitleSize)
        let titleX = row.icon.frame.maxX + 8
        row.title.stringValue = asking ?? item.title
        // The shell names its own keys, so plugins' subtitles say only what an item is.
        var keys = ""
        switch item.action {
        case .copy: keys = "↵ copies"
        case .paste: keys = "↵ pastes"
        case .open, .openUrl, .openSettings: keys = "↵ opens"
        case .reveal: keys = "↵ shows in Finder"
        case .fill: keys = "↵ fills"
        case .invoke: keys = "↵ runs"
        case .nothing: row.titleColor = .secondaryLabelColor
        }
        let subtitle = asking == nil ? [item.subtitle, keys] + (item.hasDetail ? ["→ details"] : []) : ["↵ again to confirm"]
        row.subtitle.stringValue = subtitle
            .filter { !$0.isEmpty }
            .joined(separator: " · ")
        // A long subtitle loses its start, such as an app's folder, rather than the keys.
        row.subtitle.lineBreakMode = .byTruncatingHead
        row.title.lineBreakMode = .byTruncatingTail
        let layout = RowLayout(
            titleX: titleX, end: row.frame.width - 12,
            title: row.title.fittingSize.width, subtitle: row.subtitle.fittingSize.width
        )
        row.subtitle.frame = NSRect(
            x: layout.subtitleX, y: metrics.centredInRow(metrics.subtitleHeight),
            width: layout.subtitleWidth, height: metrics.subtitleHeight
        )
        row.title.frame = NSRect(
            x: titleX, y: metrics.centredInRow(metrics.titleHeight), width: layout.titleWidth, height: metrics.titleHeight
        )
        return row
    }

    /// Fits the panel to what it shows, keeping its top edge where it is.
    func resize() {
        let height = metrics.header + (detail?.bodyHeight ?? results.frame.height)
        var frame = panel.frame
        frame.origin.y += frame.height - height
        frame.size.height = height
        panel.setFrame(frame, display: true)
        // A point above centre, which lines the text up with the header's middle.
        field.frame = NSRect(
            x: 18, y: height - metrics.header + metrics.centredInHeader(metrics.fieldHeight) + 1,
            width: Metrics.width - 36, height: metrics.fieldHeight
        )
        badge.isHidden = detail != nil || badge.title.isEmpty
        if !badge.isHidden {
            badge.setFrameOrigin(NSPoint(
                x: Metrics.width - 18 - badge.frame.width,
                y: height - metrics.header + metrics.centredInHeader(badge.frame.height)
            ))
            field.frame.size.width -= badge.frame.width + 12
        }
        field.isHidden = detail != nil
        results.isHidden = detail != nil
        loadingBar.frame = NSRect(x: 0, y: height - metrics.header, width: Metrics.width, height: 2)
        detail?.frame = NSRect(x: 0, y: 0, width: Metrics.width, height: height)
    }

    /// Moving the selection only recolours rows; rebuilding them would fetch every icon again.
    func highlightPicked() {
        for (index, row) in rows.enumerated() {
            row.isPicked = index == picked
        }
    }

    /// Shows the `index`th item picked and scrolls its row into view. Hover sets `picked` alone:
    /// scrolling under the pointer would pick the row that slides beneath it, and scroll again.
    func show(_ index: Int) {
        picked = index
        if rows.indices.contains(index) { list.scrollToVisible(rows[index].reach) }
    }

    /// The core ends a confirmation when the selection moves, so its row shows its item again.
    func redrawEndedConfirmation() {
        if confirming != nil { refresh() }
    }

    func showDetail(of index: Int) {
        // Going back after a refresh returns to the item the detail showed.
        picked = Int(launcher.pick(index: UInt32(index)))
        redrawEndedConfirmation()
        // Built only now, as most items are never opened.
        let pane = detailPane(of: index, sections: launcher.detail(choice: items[index].choice))
        detail = pane
        // Below the loading bar, which shows while an answer streams into it.
        content.addSubview(pane, positioned: .below, relativeTo: loadingBar)
        resize()
        panel.makeFirstResponder(pane.text)
    }

    func detailPane(of index: Int, sections: [Section]) -> DetailPane {
        let pane = DetailPane(item: items[index], sections: sections, metrics: metrics)
        pane.text.back = { [unowned self] in
            closeDetail()
            refreshIfStale()
            focusField()
            field.currentEditor()?.moveToEndOfDocument(nil)
        }
        pane.text.run = { [unowned self] in choose(index) }
        return pane
    }

    /// Shows the open detail's sections again if its item's changed, such as while a plugin
    /// streams its answer. A pane scrolled to its end stays there as the text grows.
    func updateDetail() {
        guard let detail, items.indices.contains(picked),
              items[picked].title == detail.item.title, items[picked].subtitle == detail.item.subtitle
        else { return }
        let sections = launcher.detail(choice: items[picked].choice)
        guard sections != detail.sections else { return }
        let scrolled = detail.scrolled
        let pane = detailPane(of: picked, sections: sections)
        content.replaceSubview(detail, with: pane)
        self.detail = pane
        resize()
        pane.scroll(to: scrolled)
        panel.makeFirstResponder(pane.text)
    }

    /// The pane is rebuilt each time it opens, so nothing stays resident once it closes.
    func closeDetail() {
        guard let detail else { return }
        detail.removeFromSuperview()
        self.detail = nil
        resize()
    }

    func choose(_ index: Int) {
        guard items.indices.contains(index) else {
            clearAndHide()
            return
        }
        // The row shows the confirmation in place of its item, so ↵ runs what it asks about.
        if index == picked, let confirming {
            activate(confirming.entry.action, confirms: true, choice: confirming.entry.choice)
        } else {
            activate(items[index].action, confirms: items[index].confirms, choice: items[index].choice)
        }
    }

    /// Runs `action`, or when it `confirms` and this is the first ↵ on it, shows the row asking
    /// for a second.
    func activate(_ action: Action, confirms: Bool, choice: Choice) {
        if confirms, !launcher.confirm(choice: choice) {
            closeDetail()
            refresh()
            return
        }
        switch action {
        case .nothing:
            return
        case let .fill(text):
            closeDetail()
            fill(text)
        case .invoke:
            closeDetail()
            launcher.invoke(choice: choice)
            refresh()
        case .copy, .paste, .open, .reveal, .openUrl, .openSettings:
            clearAndHide()
            run(action, choice: choice)
        }
    }

    func fill(_ text: String) {
        field.stringValue = text
        focusField()
        field.currentEditor()?.moveToEndOfDocument(nil)
        refresh()
    }

    /// Hidden before an action runs, so plugins drop work for the query before an open, which
    /// finishes later, starts.
    func clearAndHide() {
        field.stringValue = ""
        // First, so refreshing drops the rows behind it.
        closeDetail()
        refresh()
        hide()
    }

    /// ⌘K: the picked item's actions in a menu below its row, or below the title while its
    /// detail shows. Built each time, as most items' menus are never opened.
    @objc func showActions() {
        guard items.indices.contains(picked), detail != nil || rows.indices.contains(picked) else { return }
        let entries = launcher.actions(choice: items[picked].choice)
        guard !entries.isEmpty else { return }
        let menu = NSMenu()
        menu.autoenablesItems = false
        for entry in entries {
            let menuItem = menu.addItem(
                // An ellipsis, as macOS marks a command that asks before it acts.
                withTitle: entry.action.menuTitle + (entry.confirms ? "…" : ""),
                action: #selector(runMenuAction), keyEquivalent: ""
            )
            menuItem.target = self
            menuItem.representedObject = entry
        }
        let (view, point): (NSView, NSPoint) = if let detail {
            (detail, NSPoint(x: 12, y: detail.bodyHeight))
        } else {
            (rows[picked], NSPoint(x: rows[picked].title.frame.minX - 12, y: 0))
        }
        // Placed by its first entry, which the menu then highlights, so ↵ runs the item's own
        // action and ↓ reaches the next.
        menu.popUp(positioning: menu.items.first, at: point, in: view)
    }

    @objc func runMenuAction(_ sender: NSMenuItem) {
        guard let entry = sender.representedObject as? MenuAction else { return }
        activate(entry.action, confirms: entry.confirms, choice: entry.choice)
    }

    func run(_ action: Action, choice: Choice?) {
        switch action {
        case let .copy(text):
            if copyToPasteboard(text), let choice { launcher.ran(choice: choice) }
        case let .paste(text):
            guard accessibility.isTrusted else {
                log("no Accessibility permission to paste, so copying instead")
                run(.copy(text: text), choice: choice)
                accessibility.explain(
                    "Launcher copied it instead of pasting",
                    "Press ⌘V to paste it. To paste straight away next time, turn Launcher on in System Settings › Privacy & Security › Accessibility."
                )
                return
            }
            if paste(text), let choice { launcher.ran(choice: choice) }
        case let .open(path):
            open(URL(fileURLWithPath: path)) { if let choice { self.launcher.ran(choice: choice) } }
        case let .reveal(path):
            NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
            if let choice { launcher.ran(choice: choice) }
        case let .openUrl(address):
            guard let url = URL(string: address) else {
                log("can't open a malformed web address")
                return
            }
            open(url) { if let choice { self.launcher.ran(choice: choice) } }
        case let .openSettings(page):
            switch page {
            case .general: showSettingsWindow()
            case .plugins: openPluginsPage()
            }
            if let choice { launcher.ran(choice: choice) }
        case .fill, .invoke, .nothing:
            break
        }
    }

    func controlTextDidChange(_: Notification) {
        refresh()
    }

    func control(_: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        switch selector {
        case #selector(NSResponder.moveDown(_:)) where !items.isEmpty:
            show(Int(launcher.down()))
            redrawEndedConfirmation()
        case #selector(NSResponder.moveUp(_:)) where !items.isEmpty:
            show(Int(launcher.up()))
            redrawEndedConfirmation()
        // Only from the end of the query, so → still moves the caret elsewhere.
        case #selector(NSResponder.moveRight(_:))
            where textView.selectedRange() == NSRange(location: (textView.string as NSString).length, length: 0)
            && items.indices.contains(picked) && items[picked].hasDetail:
            showDetail(of: picked)
        case #selector(NSResponder.insertNewline(_:)):
            choose(picked)
            return true
        case #selector(NSResponder.cancelOperation(_:)):
            hide()
            return true
        default:
            return false
        }
        return true
    }
}

/// Hands the core's calls, which come on its background threads, to the main actor.
final class MainRelay: ResultsListener, Sendable {
    let changed: @MainActor @Sendable () -> Void

    init(_ changed: @escaping @MainActor @Sendable () -> Void) {
        self.changed = changed
    }

    func resultsChanged() {
        DispatchQueue.main.async { MainActor.assumeIsolated { self.changed() } }
    }
}

@MainActor
func titleLabel(_ string: String) -> NSTextField {
    let label = NSTextField(labelWithString: string)
    label.font = .systemFont(ofSize: 17, weight: .semibold)
    return label
}

@MainActor
func hintLabel(_ string: String) -> NSTextField {
    let label = NSTextField(labelWithString: string)
    label.font = .systemFont(ofSize: 13)
    label.textColor = .secondaryLabelColor
    label.alignment = .right
    return label
}

/// Opens `url`, a file or web address, in `app`, or else its default app, then runs `opened`. A
/// failure shows an alert, since the panel has already closed, so nothing else would show it.
@MainActor
func open(_ url: URL, with app: URL? = nil, opened: @escaping @MainActor @Sendable () -> Void = {}) {
    let finished: @Sendable (NSRunningApplication?, (any Error)?) -> Void = { _, error in
        let failure = error?.localizedDescription
        Task { @MainActor in
            guard let failure else { return opened() }
            if url.isFileURL {
                log("can't open \(url.path): \(failure)")
                showAlert("Can't open \(FileManager.default.displayName(atPath: url.path))", failure)
            } else {
                // The host only: the rest can be a search, and the log is kept on disk.
                let host = url.host() ?? "the web address"
                log("can't open \(host): \(failure)")
                showAlert("Can't open \(host)", failure)
            }
        }
    }
    let configuration = NSWorkspace.OpenConfiguration()
    if let app {
        NSWorkspace.shared.open([url], withApplicationAt: app, configuration: configuration, completionHandler: finished)
    } else {
        NSWorkspace.shared.open(url, configuration: configuration, completionHandler: finished)
    }
}

/// Activates the app to show the alert, then gives focus back: window management acts on the
/// frontmost app. Returns which of `buttons` was clicked, from `.alertFirstButtonReturn`.
@MainActor
@discardableResult
func showAlert(_ message: String, _ detail: String, buttons: [String] = []) -> NSApplication.ModalResponse {
    let alert = NSAlert()
    alert.messageText = message
    alert.informativeText = detail
    for button in buttons {
        alert.addButton(withTitle: button)
    }
    let previous = NSWorkspace.shared.frontmostApplication
    NSApp.activate()
    let response = alert.runModal()
    previous?.activate()
    return response
}

extension Action {
    /// How an item's menu names it: the shell names its own actions, as it does its keys.
    var menuTitle: String {
        switch self {
        case let .copy(text): "Copy “\(menuPreview(text))”"
        case let .paste(text): "Paste “\(menuPreview(text))”"
        case .open, .openUrl, .openSettings: "Open"
        case .reveal: "Show in Finder"
        case .fill: "Fill"
        case let .invoke(title): title
        case .nothing: ""
        }
    }
}

/// Text marked `transient` is there only to paste: clipboard managers that follow nspasteboard.org's
/// convention leave it out of their history.
@discardableResult
func copyToPasteboard(_ text: String, transient: Bool = false) -> Bool {
    let pasteboard = NSPasteboard.general
    pasteboard.clearContents()
    let marked = !transient
        || pasteboard.setData(Data(), forType: NSPasteboard.PasteboardType("org.nspasteboard.TransientType"))
    if marked, pasteboard.setString(text, forType: .string) { return true }
    // Not the text itself: it can be a token's claims, and the log is kept on disk.
    log("can't copy \(text.count) characters to the pasteboard")
    return false
}

/// Types `text` into the frontmost app with ⌘V, through the pasteboard, and puts back what the
/// pasteboard held a moment later, once the app has read it.
@MainActor
func paste(_ text: String) -> Bool {
    let pasteboard = NSPasteboard.general
    let earlier = (pasteboard.pasteboardItems ?? []).map { item in
        let copy = NSPasteboardItem()
        for type in item.types {
            if let data = item.data(forType: type) { copy.setData(data, forType: type) }
        }
        return copy
    }
    guard copyToPasteboard(text, transient: true) else { return false }
    let pasted = pasteboard.changeCount
    let source = CGEventSource(stateID: .combinedSessionState)
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: source, virtualKey: CGKeyCode(kVK_ANSI_V), keyDown: down)
        event?.flags = .maskCommand
        event?.post(tap: .cghidEventTap)
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
        // Something else was copied meanwhile, which the user wants to keep.
        guard pasteboard.changeCount == pasted else { return }
        pasteboard.clearContents()
        pasteboard.writeObjects(earlier)
    }
    return true
}

func log(_ message: String) {
    // The non-throwing `write` raises when stderr is a file a full disk refuses, and there's
    // nowhere left to report that.
    try? FileHandle.standardError.write(contentsOf: Data((message + "\n").utf8))
}

/// Starts the app again from its real path when it was run through a symlink, such as the `launcher`
/// Homebrew links, since `Bundle.main` finds the bundle only from the path that was run.
func followLinkToBundle() {
    var size: UInt32 = 0
    _NSGetExecutablePath(nil, &size)
    var path = [CChar](repeating: 0, count: Int(size))
    var status = stat()
    guard _NSGetExecutablePath(&path, &size) == 0, lstat(path, &status) == 0, status.st_mode & S_IFMT == S_IFLNK,
          let target = realpath(path, nil) else { return }
    defer { free(target) }
    execv(target, CommandLine.unsafeArgv)
    log("can't run \(String(cString: target)): \(String(cString: strerror(errno)))")
}

followLinkToBundle()

// `Launcher config init`, `Launcher secret set kagi.token` and `Launcher login on`, from the app's own binary, so there's no separate
// tool to build and sign.
do {
    // A block, so `arguments` stays local rather than a global every file could see.
    let arguments = Array(CommandLine.arguments.dropFirst())
    if let status = helpCommand(arguments) ?? loginCommand(arguments) ?? settingsCommand(arguments) ?? runCommand(arguments: arguments) {
        if changesPlugins(arguments: arguments) {
            // A launcher already running loads the plugins as they are now.
            post(reloadSettingsNotification)
        }
        exit(status)
    }
}

startLog()
MainActor.assumeIsolated {
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    let delegate = AppDelegate()
    app.delegate = delegate
    app.run()
}
