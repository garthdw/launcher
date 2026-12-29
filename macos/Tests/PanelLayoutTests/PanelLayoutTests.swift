import CoreGraphics
import PanelLayout
import Testing

/// A row 570 points wide, about the panel's: the title from 46, the subtitle ending at 616.
private func layout(title: CGFloat, subtitle: CGFloat) -> RowLayout {
    RowLayout(titleX: 46, end: 616, title: title, subtitle: subtitle)
}

@Test func bothShowWholeWhenThereIsRoom() {
    let row = layout(title: 100, subtitle: 150)
    #expect(row.subtitleX == 466, "right-aligned at the end")
    #expect(row.subtitleWidth == 150)
    #expect(row.titleWidth == 416, "the title has the room up to the subtitle")
}

@Test func aLongTitleLeavesTheSubtitleWhole() {
    let row = layout(title: 900, subtitle: 150)
    #expect(row.subtitleX == 466)
    #expect(row.subtitleWidth == 150)
    #expect(row.titleWidth == 416, "the title loses its end")
}

@Test func aLongSubtitleTakesTheRoomAShortTitleLeaves() {
    let row = layout(title: 100, subtitle: 900)
    #expect(row.subtitleX == 150, "just after the title")
    #expect(row.subtitleWidth == 466)
    #expect(row.titleWidth == 100, "the title stays whole")
}

@Test func aLongSubtitleLeavesALongTitleUpTo396() {
    let row = layout(title: 900, subtitle: 900)
    #expect(row.subtitleX == 396)
    #expect(row.subtitleWidth == 220, "keeping its end, the keys")
    #expect(row.titleWidth == 346)
}

@Test func aNarrowRowKeepsTheSubtitleAfterTheTitle() {
    let row = RowLayout(titleX: 46, end: 200, title: 900, subtitle: 900)
    #expect(row.subtitleX == 50)
    #expect(row.titleWidth == 0)
}

@Test func stepsWrapAtEitherEnd() {
    #expect(step(0, by: 1, count: 3) == 1)
    #expect(step(2, by: 1, count: 3) == 0)
    #expect(step(0, by: -1, count: 3) == 2)
    #expect(step(0, by: -4, count: 3) == 2, "however far")
}

@Test func columnsThatFitKeepTheirWidths() {
    #expect(columnWidths(needed: [50, 200, 100], available: 400) == [50, 200, 100])
    #expect(columnWidths(needed: [], available: 400) == [])
}

@Test func tooWideColumnsShareWhatNarrowOnesLeave() {
    #expect(columnWidths(needed: [50, 900, 300], available: 450) == [50, 200, 200])
    #expect(columnWidths(needed: [50, 900, 180], available: 450) == [50, 220, 180],
            "a column that fits once a wider one shrinks keeps its width")
    #expect(columnWidths(needed: [600, 900], available: 400) == [200, 200])
}

@Test func aMenuShowsTextOnOneLineCutToItsLimit() {
    #expect(menuPreview("2000 m") == "2000 m")
    #expect(menuPreview("{\n  \"sub\": \"ada\"\n}", limit: 40) == "{ \"sub\": \"ada\" }", "whitespace runs become one space")
    #expect(menuPreview("abcdefghij", limit: 5) == "abcd…")
    #expect(menuPreview("abcde", limit: 5) == "abcde", "exactly the limit stays whole")
}

@Test func aPickedSectionScrollsIntoViewAsLittleAsItCan() {
    #expect(scrollOffset(showing: 20...80, in: 0...100) == 0, "already in view")
    #expect(scrollOffset(showing: 90...130, in: 0...100) == 30, "below")
    #expect(scrollOffset(showing: 20...80, in: 50...150) == 20, "above")
}

@Test func aSectionTallerThanTheViewFillsIt() {
    #expect(scrollOffset(showing: 110...400, in: 0...100) == 110, "from above, at its start")
    #expect(scrollOffset(showing: 110...400, in: 420...520) == 300, "from below, at its end")
    #expect(scrollOffset(showing: 110...400, in: 200...300) == 200, "within it, where it is")
}

@Test func steppingScrollsUntilTheNextSectionIsReached() {
    #expect(scrollOffset(towards: 400...500, direction: 1, in: 0...100, line: 10) == 60, "a few lines")
    #expect(scrollOffset(towards: 400...500, direction: 1, in: 280...380, line: 10) == 300, "no further than it")
    #expect(scrollOffset(towards: 400...500, direction: 1, in: 300...400, line: 10) == nil, "reached")
    #expect(scrollOffset(towards: 0...100, direction: -1, in: 300...400, line: 10) == 240, "back up")
    #expect(scrollOffset(towards: 0...100, direction: -1, in: 100...200, line: 10) == nil)
}
