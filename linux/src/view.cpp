#include "toolkit.h"

#include <KIO/ApplicationLauncherJob>
#include <KIO/CommandLauncherJob>
#include <KIO/OpenUrlJob>
#include <KService>
#include <KWindowEffects>
#include <LayerShellQt/Window>

#include <QAbstractListModel>
#include <QAbstractTextDocumentLayout>
#include <QApplication>
#include <QClipboard>
#include <QHBoxLayout>
#include <QImageReader>
#include <QInputMethodEvent>
#include <QKeyEvent>
#include <QLabel>
#include <QLineEdit>
#include <QListView>
#include <QMenu>
#include <QMessageBox>
#include <QMimeData>
#include <QPainter>
#include <QPainterPath>
#include <QScrollBar>
#include <QStyledItemDelegate>
#include <QTextBlock>
#include <QTextBrowser>
#include <QTextCharFormat>
#include <QTextDocumentFragment>
#include <QTextTable>
#include <QTextFragment>
#include <QTimer>
#include <QVBoxLayout>
#include <QWindow>
#include <wayland-client-core.h>

#include <algorithm>
#include <cmath>
#include <functional>
#include <optional>
#include <vector>

namespace {

constexpr int panelWidth = 640;
constexpr int panelRadius = 10;
constexpr int inset = 6;
constexpr int maxDetailHeight = 420;
constexpr int fromTop = 180;

// In logical pixels.
struct Sizes {
    int header;
    int query;
    int groupHeader;
    int row;
    int icon;
    int title;
    int subtitle;
};
constexpr Sizes comfortable{56, 20, 28, 44, 28, 16, 13};
constexpr Sizes compact{44, 17, 24, 32, 20, 14, 12};

QFont sized(QFont font, int pixels, bool strong = false)
{
    font.setPixelSize(pixels);
    if (strong) {
        font.setWeight(QFont::DemiBold);
    }
    return font;
}

struct Entry {
    bool header;
    bool muted;
    QString title;
    QString subtitle;
    QIcon icon;
    bool isTemplate;
    std::optional<QColor> swatch;
};

class Rows : public QAbstractListModel
{
public:
    std::vector<Entry> entries;
    // The row of each item, as headers aren't items.
    std::vector<int> itemRows;

    void set(const Row *rows, size_t count, int iconSide)
    {
        beginResetModel();
        entries.clear();
        itemRows.clear();
        for (size_t index = 0; index < count; ++index) {
            const Row &row = rows[index];
            if (!row.header) {
                itemRows.push_back(int(index));
            }
            entries.push_back({
                row.header,
                row.muted,
                string(row.title),
                string(row.subtitle),
                row.header ? QIcon() : icon(row.icon, iconSide),
                row.icon.kind == IconKind::Template,
                row.icon.kind == IconKind::Colour ? std::optional(QColor::fromRgba(row.icon.colour)) : std::nullopt,
            });
        }
        endResetModel();
    }

    std::optional<size_t> itemAt(const QModelIndex &index) const
    {
        const auto found = std::find(itemRows.begin(), itemRows.end(), index.isValid() ? index.row() : -1);
        return found == itemRows.end() ? std::nullopt : std::optional(size_t(found - itemRows.begin()));
    }

    int rowCount(const QModelIndex &parent) const override
    {
        return parent.isValid() ? 0 : int(entries.size());
    }

    // For screen readers; `RowPainter` draws the entries themselves.
    QVariant data(const QModelIndex &index, int role) const override
    {
        const Entry &entry = entries[size_t(index.row())];
        switch (role) {
        case Qt::DisplayRole:
            return entry.title;
        case Qt::AccessibleDescriptionRole:
            return entry.subtitle;
        default:
            return {};
        }
    }

    Qt::ItemFlags flags(const QModelIndex &index) const override
    {
        return entries[size_t(index.row())].header ? Qt::NoItemFlags : Qt::ItemIsEnabled | Qt::ItemIsSelectable;
    }
};

class RowPainter : public QStyledItemDelegate
{
public:
    explicit RowPainter(const Rows &rows)
        : m_rows(rows)
    {
    }

    Sizes sizes = comfortable;

    QSize sizeHint(const QStyleOptionViewItem &, const QModelIndex &index) const override
    {
        const Entry &entry = m_rows.entries[size_t(index.row())];
        return {panelWidth - inset * 2, entry.header ? sizes.groupHeader : sizes.row};
    }

    void paint(QPainter *painter, const QStyleOptionViewItem &option, const QModelIndex &index) const override
    {
        const Entry &entry = m_rows.entries[size_t(index.row())];
        const QPalette &palette = option.palette;
        QRect area = option.rect.adjusted(12, 0, -12, 0);
        painter->save();
        if (entry.header) {
            painter->setFont(sized(option.font, 12, true));
            // A header can't be picked, which would otherwise draw it as disabled.
            painter->setPen(faded(palette.color(QPalette::Active, QPalette::Text), 0.7));
            painter->drawText(area.adjusted(0, 0, 0, -4), Qt::AlignLeft | Qt::AlignBottom, entry.title);
            painter->restore();
            return;
        }

        const bool picked = option.state & QStyle::State_Selected;
        QStyleOptionViewItem background = option;
        background.state |= QStyle::State_Active;
        background.state.setFlag(QStyle::State_MouseOver, false);
        background.showDecorationSelected = true;
        background.viewItemPosition = QStyleOptionViewItem::OnlyOne;
        option.widget->style()->drawPrimitive(QStyle::PE_PanelItemViewItem, &background, painter, option.widget);

        const QColor text = palette.color(QPalette::Active, picked ? QPalette::HighlightedText : QPalette::Text);
        const QRect iconArea(area.left(), area.top() + (area.height() - sizes.icon) / 2, sizes.icon, sizes.icon);
        paintIcon(painter, entry, iconArea, text, picked);
        area.setLeft(iconArea.right() + 11);

        // Each takes the room the other leaves; when both are long, the subtitle keeps the last
        // 220 pixels and loses its start, such as a file's folder, rather than the keys.
        const QFont titleFont = sized(option.font, sizes.title, true);
        const QFont subtitleFont = sized(option.font, sizes.subtitle);
        const int subtitleNeeds = QFontMetrics(subtitleFont).horizontalAdvance(entry.subtitle) + 1;
        const int titleNeeds = QFontMetrics(titleFont).horizontalAdvance(entry.title) + 1;
        const int gap = 8;
        const int subtitleWidth = std::min(subtitleNeeds, std::max(220, area.width() - titleNeeds - gap));
        QRect titleArea = area;
        titleArea.setWidth(area.width() - subtitleWidth - gap);
        QRect subtitleArea = area;
        subtitleArea.setLeft(area.right() - subtitleWidth + 1);

        painter->setFont(titleFont);
        painter->setPen(entry.muted && !picked ? faded(text, 0.7) : text);
        painter->drawText(titleArea, Qt::AlignLeft | Qt::AlignVCenter,
                          painter->fontMetrics().elidedText(entry.title, Qt::ElideRight, titleArea.width()));
        painter->setFont(subtitleFont);
        painter->setPen(picked ? text : faded(text, 0.7));
        painter->drawText(subtitleArea, Qt::AlignRight | Qt::AlignVCenter,
                          painter->fontMetrics().elidedText(entry.subtitle, Qt::ElideLeft, subtitleArea.width()));
        painter->restore();
    }

private:
    static void paintIcon(QPainter *painter, const Entry &entry, const QRect &area, const QColor &text, bool picked)
    {
        if (entry.swatch) {
            painter->save();
            painter->setRenderHint(QPainter::Antialiasing);
            // The border keeps white and clear colours in view.
            painter->setPen(faded(text, 0.3));
            painter->setBrush(*entry.swatch);
            const qreal margin = area.width() / 6.0;
            painter->drawRoundedRect(QRectF(area).adjusted(margin, margin, -margin, -margin), 4, 4);
            painter->restore();
            return;
        }
        const qreal ratio = painter->device()->devicePixelRatio();
        QPixmap pixmap = entry.icon.pixmap(area.size(), ratio, picked ? QIcon::Selected : QIcon::Normal);
        if (entry.isTemplate) {
            QPainter tint(&pixmap);
            tint.setCompositionMode(QPainter::CompositionMode_SourceIn);
            tint.fillRect(pixmap.rect(), text);
        }
        const QSizeF size = pixmap.deviceIndependentSize();
        painter->drawPixmap(QPointF(area.x() + (area.width() - size.width()) / 2,
                                    area.y() + (area.height() - size.height()) / 2),
                            pixmap);
    }

    const Rows &m_rows;
};

// Only the handle: a style's own bar has a dividing line and colours for an opaque window. The style
// still says where the handle is.
class ScrollHandle : public QScrollBar
{
public:
    ScrollHandle()
    {
        setAttribute(Qt::WA_OpaquePaintEvent, false);
        setAttribute(Qt::WA_Hover);
    }

    QSize sizeHint() const override
    {
        return {10, QScrollBar::sizeHint().height()};
    }

protected:
    void paintEvent(QPaintEvent *) override
    {
        QStyleOptionSlider option;
        initStyleOption(&option);
        const QRect slider = style()->subControlRect(QStyle::CC_ScrollBar, &option, QStyle::SC_ScrollBarSlider, this);
        constexpr qreal thickness = 4;
        const QRectF handle((width() - thickness) / 2, slider.top(), thickness, slider.height());
        QPainter painter(this);
        painter.setRenderHint(QPainter::Antialiasing);
        painter.setPen(Qt::NoPen);
        painter.setBrush(faded(palette().color(QPalette::WindowText), isSliderDown() || underMouse() ? 0.6 : 0.3));
        painter.drawRoundedRect(handle, thickness / 2, thickness / 2);
    }
};

// Lets the panel show through a list or text in it, which scrolls only up and down.
void showThrough(QAbstractScrollArea *area)
{
    area->setFrameShape(QFrame::NoFrame);
    area->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    area->setVerticalScrollBar(new ScrollHandle);
    area->viewport()->setAutoFillBackground(false);
    // Breeze fills in behind the scroll bar with it.
    QPalette palette = area->palette();
    palette.setColor(QPalette::Base, Qt::transparent);
    area->setPalette(palette);
}

class ResultList : public QListView
{
public:
    explicit ResultList(const Handlers &handlers)
        : m_handlers(handlers)
        , painter(rows)
    {
        setModel(&rows);
        setItemDelegate(&painter);
        showThrough(this);
        setFocusPolicy(Qt::NoFocus);
        setMouseTracking(true);
        setVerticalScrollMode(ScrollPerPixel);
        setEditTriggers(NoEditTriggers);
        setViewportMargins(inset - 1, 0, inset - 1, 0);
    }

    // Eight rows under their header, and room for the next group's header to show there's more.
    int fittingHeight() const
    {
        if (rows.entries.empty()) {
            return 0;
        }
        int height = 0;
        for (const Entry &entry : rows.entries) {
            height += entry.header ? painter.sizes.groupHeader : painter.sizes.row;
        }
        return std::min(height, painter.sizes.groupHeader * 2 + painter.sizes.row * 8);
    }

    void pick(size_t item, bool scroll)
    {
        if (item >= rows.itemRows.size()) {
            return;
        }
        const int row = rows.itemRows[item];
        selectionModel()->setCurrentIndex(rows.index(row), QItemSelectionModel::ClearAndSelect);
        if (scroll) {
            // With its group's header when it's the first there.
            if (row > 0 && rows.entries[size_t(row - 1)].header) {
                scrollTo(rows.index(row - 1));
            }
            scrollTo(rows.index(row));
        }
    }

    std::optional<QRect> pickedArea() const
    {
        const QModelIndex index = currentIndex();
        return index.isValid() ? std::optional(visualRect(index)) : std::nullopt;
    }

protected:
    // Only a pointer that moved: rows rebuilt under a resting one mustn't take the selection.
    void mouseMoveEvent(QMouseEvent *event) override
    {
        if (const auto item = rows.itemAt(indexAt(event->position().toPoint()))) {
            m_handlers.hovered(*item);
        }
    }

    void mousePressEvent(QMouseEvent *event) override
    {
        m_pressed = event->button() == Qt::LeftButton ? rows.itemAt(indexAt(event->position().toPoint())) : std::nullopt;
    }

    // Like a button: letting go elsewhere cancels the click.
    void mouseReleaseEvent(QMouseEvent *event) override
    {
        const auto pressed = std::exchange(m_pressed, std::nullopt);
        if (pressed && pressed == rows.itemAt(indexAt(event->position().toPoint()))) {
            m_handlers.clicked(*pressed);
        }
    }

    void mouseDoubleClickEvent(QMouseEvent *event) override
    {
        mousePressEvent(event);
    }

    // `QListView` paints the current row; the picked one is all that should stand out.
    void currentChanged(const QModelIndex &, const QModelIndex &) override
    {
    }

private:
    const Handlers &m_handlers;
    std::optional<size_t> m_pressed;

public:
    Rows rows;
    RowPainter painter;
};

// A hairline whose highlight glides side to side while a plugin is loading.
class LoadingBar : public QWidget
{
public:
    explicit LoadingBar(QWidget *parent)
        : QWidget(parent)
    {
        setAttribute(Qt::WA_TransparentForMouseEvents);
        m_timer.setInterval(16);
        m_timer.callOnTimeout(this, [this] {
            m_phase = std::fmod(m_phase + 0.016 / 1.8, 1.0);
            update();
        });
        hide();
    }

    void setLoading(bool loading)
    {
        setVisible(loading);
        if (loading) {
            m_timer.start();
        } else {
            m_timer.stop();
        }
    }

protected:
    void paintEvent(QPaintEvent *) override
    {
        const qreal glow = width() * 0.45;
        const qreal along = (1 - std::cos(m_phase * 2 * M_PI)) / 2;
        const qreal left = along * (width() - glow);
        QLinearGradient gradient(left, 0, left + glow, 0);
        const QColor accent = palette().color(QPalette::Active, QPalette::Highlight);
        gradient.setColorAt(0, faded(accent, 0));
        gradient.setColorAt(0.5, accent);
        gradient.setColorAt(1, faded(accent, 0));
        QPainter(this).fillRect(QRectF(left, 0, glow, height()), gradient);
    }

private:
    QTimer m_timer;
    qreal m_phase = 0;
};

// An item's sections: ↑ and ↓ step through them and the links in each, for Ctrl+C to copy and ↵
// to open, and the mouse can select any part.
class DetailText : public QTextBrowser
{
public:
    explicit DetailText(const Handlers &handlers)
        : m_handlers(handlers)
    {
        showThrough(this);
        setOpenLinks(false);
        setUndoRedoEnabled(false);
        document()->setDocumentMargin(14);
        connect(this, &QTextBrowser::anchorClicked, this, [this](const QUrl &url) {
            open(url.toString(QUrl::FullyEncoded));
        });
    }

    void set(const DetailSection *sections, size_t count)
    {
        m_stops.clear();
        document()->clear();
        QTextCursor cursor(document());
        cursor.beginEditBlock();
        for (size_t index = 0; index < count; ++index) {
            if (index > 0) {
                cursor.insertBlock(QTextBlockFormat(), QTextCharFormat());
            }
            const int start = cursor.position();
            cursor.insertHtml(string(sections[index].html));
            m_stops.push_back({start, cursor.position(), string(sections[index].copied), {}});
            addLinks(start, cursor.position());
        }
        cursor.endEditBlock();
        // Inserting took the text's own cursor to the end, which Qt scrolls to once it lays it out.
        moveCursor(QTextCursor::Start);
        pick(0);
        verticalScrollBar()->setValue(0);
    }

    int fittingHeight()
    {
        document()->setTextWidth(panelWidth - 2);
        return std::min(int(std::ceil(document()->size().height())), maxDetailHeight);
    }

    // Picks the next stop, or the one before, wrapping at either end. While that's out of view it
    // only scrolls towards it, so all of a section taller than the panel can be read.
    void step(int by)
    {
        const int count = int(m_stops.size());
        if (count == 0) {
            return;
        }
        const int next = m_picked + by;
        const bool wraps = next < 0 || next >= count;
        const QRectF area = wraps ? QRectF(QPointF(), document()->size()) : areaOf(m_stops[size_t(next)]);
        QScrollBar *bar = verticalScrollBar();
        const int hidden = by > 0
            ? int(wraps ? area.bottom() : area.top()) - bar->value() - viewport()->height()
            : bar->value() - int(wraps ? area.top() : area.bottom());
        const int line = fontMetrics().lineSpacing();
        // Less than a line is only the gap before it.
        if (hidden > line) {
            bar->setValue(bar->value() + by * std::min(hidden, line * 6));
            return;
        }
        pick((next + count) % count);
        if (wraps) {
            bar->setValue(by > 0 ? 0 : bar->maximum());
        }
    }

    // Whether the picked stop is a link, which it then opens.
    bool openPicked()
    {
        if (m_stops.empty() || m_stops[size_t(m_picked)].link.isEmpty()) {
            return false;
        }
        open(m_stops[size_t(m_picked)].link);
        return true;
    }

    void copyPicked()
    {
        if (textCursor().hasSelection()) {
            copy();
        } else if (!m_stops.empty()) {
            QApplication::clipboard()->setText(m_stops[size_t(m_picked)].copied);
        }
    }

    // `nullopt` at the end, where it stays as the text grows.
    std::optional<int> scrolled() const
    {
        const QScrollBar *bar = verticalScrollBar();
        return bar->value() >= bar->maximum() ? std::nullopt : std::optional(bar->value());
    }

    void scrollBack(std::optional<int> to)
    {
        verticalScrollBar()->setValue(to.value_or(verticalScrollBar()->maximum()));
    }

    int picked() const
    {
        return m_picked;
    }

    void pick(int stop)
    {
        m_picked = std::clamp(stop, 0, std::max(int(m_stops.size()) - 1, 0));
        QScrollBar *bar = verticalScrollBar();
        // Before setting the text's cursor, which scrolls to it.
        const int scrolled = bar->value();
        // Otherwise Ctrl+C would copy an earlier selection instead of the stop just picked.
        QTextCursor cursor = textCursor();
        cursor.clearSelection();
        setTextCursor(cursor);
        if (!m_stops.empty()) {
            const QRectF area = areaOf(m_stops[size_t(m_picked)]);
            // Scrolled as little as shows all of it, or fills the view with it when it's taller.
            const auto [least, most] = std::minmax({int(area.top()), int(area.bottom()) - viewport()->height()});
            bar->setValue(std::clamp(scrolled, least, most));
        }
        viewport()->update();
    }

protected:
    void paintEvent(QPaintEvent *event) override
    {
        if (!m_stops.empty()) {
            QPainter painter(viewport());
            painter.setRenderHint(QPainter::Antialiasing);
            painter.setPen(Qt::NoPen);
            // Translucent, unlike the list's highlight, so the text keeps its own colours.
            painter.setBrush(faded(palette().color(QPalette::Active, QPalette::Highlight), 0.25));
            painter.drawRoundedRect(areaOf(m_stops[size_t(m_picked)]).translated(0, -verticalScrollBar()->value()), 5, 5);
        }
        QTextBrowser::paintEvent(event);
    }

    // Plain text only: rich text would carry the detail's fonts into whatever it's pasted into.
    QMimeData *createMimeDataFromSelection() const override
    {
        auto *data = new QMimeData;
        data->setText(textCursor().selection().toPlainText().remove(QChar::ObjectReplacementCharacter));
        return data;
    }

    // Decoded no larger than it's shown.
    QVariant loadResource(int type, const QUrl &name) override
    {
        if (type != QTextDocument::ImageResource || !name.isLocalFile()) {
            return {};
        }
        QImageReader reader(name.toLocalFile());
        reader.setAutoTransform(true);
        QSize size = reader.size();
        const qreal ratio = devicePixelRatioF();
        const QSize largest = QSizeF((panelWidth - 40) * ratio, 240 * ratio).toSize();
        if (size.width() > largest.width() || size.height() > largest.height()) {
            reader.setScaledSize(size.scaled(largest, Qt::KeepAspectRatio));
        }
        QImage image = reader.read();
        image.setDevicePixelRatio(ratio);
        return image;
    }

private:
    struct Stop {
        int start;
        int end;
        QString copied;
        // Empty for a section.
        QString link;
    };

    void addLinks(int start, int end)
    {
        for (QTextBlock block = document()->findBlock(start); block.isValid() && block.position() < end; block = block.next()) {
            for (auto at = block.begin(); !at.atEnd(); ++at) {
                const QTextFragment fragment = at.fragment();
                const QString link = fragment.charFormat().anchorHref();
                if (link.isEmpty() || fragment.position() < start) {
                    continue;
                }
                const int fragmentEnd = fragment.position() + fragment.length();
                // Bold or code within a link splits it into fragments.
                if (m_stops.back().link == link && m_stops.back().end == fragment.position()) {
                    m_stops.back().end = fragmentEnd;
                } else {
                    m_stops.push_back({fragment.position(), fragmentEnd, link, link});
                }
            }
        }
    }

    // Where a section's text ends. Qt puts an empty line after a table, such as a list's, which
    // is part of the gap below the section.
    qreal bottomOf(const Stop &section)
    {
        const auto *layout = document()->documentLayout();
        const QTextBlock last = document()->findBlock(section.end);
        const QTextTable *table = last.length() > 1 ? nullptr : QTextCursor(last.previous()).currentTable();
        if (!table) {
            return layout->blockBoundingRect(last).bottom();
        }
        qreal bottom = 0;
        for (int column = 0; column < table->columns(); ++column) {
            const QTextBlock text = table->cellAt(table->rows() - 1, column).lastCursorPosition().block();
            bottom = std::max(bottom, layout->blockBoundingRect(text).bottom());
        }
        return bottom;
    }

    // In the document's coordinates: a section's across the panel, or just around a link's text.
    QRectF areaOf(const Stop &stop)
    {
        QTextCursor cursor(document());
        cursor.setPosition(stop.start);
        const int scrolled = verticalScrollBar()->value();
        if (stop.link.isEmpty()) {
            const auto *layout = document()->documentLayout();
            const QRectF first = layout->blockBoundingRect(document()->findBlock(stop.start));
            return {qreal(inset), first.top() - inset, qreal(viewport()->width() - inset * 2), bottomOf(stop) - first.top() + inset * 2};
        }
        const QRect from = cursorRect(cursor);
        cursor.setPosition(stop.end);
        const QRect to = cursorRect(cursor);
        if (from.top() != to.top()) {
            return QRectF(inset, from.top() + scrolled, viewport()->width() - inset * 2, to.bottom() - from.top());
        }
        return QRectF(from.topLeft(), to.bottomRight()).adjusted(-3, -1, 3, 1).translated(0, scrolled);
    }

    void open(const QString &link)
    {
        withText(link, m_handlers.link_opened);
    }

    const Handlers &m_handlers;
    std::vector<Stop> m_stops;
    int m_picked = 0;
};

// The query, whose start can have a colour of its own.
class QueryField : public QLineEdit
{
public:
    // Until the text changes. `QLineEdit` formats its text only as an input method asks it to.
    void colourStart(int length)
    {
        // Another event would end what's being composed.
        if (m_composing || (length == 0 && !m_coloured)) {
            return;
        }
        m_coloured = length > 0;
        QList<QInputMethodEvent::Attribute> attributes;
        if (m_coloured) {
            QTextCharFormat format;
            format.setForeground(palette().color(QPalette::Active, QPalette::Link));
            attributes.append({QInputMethodEvent::TextFormat, -cursorPosition(), length, format});
        }
        QInputMethodEvent event(QString(), attributes);
        QLineEdit::inputMethodEvent(&event);
    }

protected:
    void inputMethodEvent(QInputMethodEvent *event) override
    {
        m_composing = !event->preeditString().isEmpty();
        QLineEdit::inputMethodEvent(event);
    }

private:
    bool m_composing = false;
    bool m_coloured = false;
};

class Panel : public QWidget
{
public:
    explicit Panel(Handlers handlers)
        : m_handlers(handlers)
        , m_list(m_handlers)
        , m_loading(this)
    {
        setAttribute(Qt::WA_TranslucentBackground);
        setWindowTitle(QStringLiteral("Launcher"));
        resize(panelWidth, comfortable.header);

        m_query.setFrame(false);
        m_query.setPlaceholderText(QStringLiteral("Search, calculate, convert…"));
        QPalette clear = m_query.palette();
        clear.setColor(QPalette::Base, Qt::transparent);
        m_query.setPalette(clear);
        m_query.installEventFilter(this);
        connect(&m_query, &QLineEdit::textEdited, this, [this](const QString &query) {
            withText(query, m_handlers.query_changed);
        });

        m_headerLayout.setContentsMargins(14, 0, 18, 0);
        m_headerLayout.addWidget(&m_query);
        m_headerLayout.addWidget(&m_notice);
        m_notice.hide();

        auto *layout = new QVBoxLayout(this);
        // Keeps scroll bars off the outline and out of the rounded corners.
        layout->setContentsMargins(1, 0, 1, panelRadius / 2);
        layout->setSpacing(0);
        layout->addWidget(&m_header);
        layout->addWidget(&m_list, 1);
        setCompact(false);

        connect(qApp, &QGuiApplication::focusWindowChanged, this, [this](QWindow *window) {
            // Queued, as hiding the panel changes the focus from within a `view_` call.
            QMetaObject::invokeMethod(this, [this, window] { focusChanged(window); }, Qt::QueuedConnection);
        });
    }

    void setCompact(bool isCompact)
    {
        m_list.painter.sizes = isCompact ? compact : comfortable;
        m_header.setFixedHeight(sizes().header);
        m_query.setFont(sized(font(), sizes().query));
        m_notice.setFont(sized(font(), sizes().subtitle));
        fit();
    }

    void setOpacity(int percent)
    {
        m_opacity = percent / 100.0;
        updateBlur();
        update();
    }

    void present()
    {
        if (!windowHandle()) {
            create();
            auto *layer = LayerShellQt::Window::get(windowHandle());
            layer->setScope(QStringLiteral("launcher"));
            layer->setLayer(LayerShellQt::Window::LayerTop);
            layer->setAnchors(LayerShellQt::Window::AnchorTop);
            layer->setMargins({0, fromTop, 0, 0});
            layer->setKeyboardInteractivity(LayerShellQt::Window::KeyboardInteractivityOnDemand);
            // Set by name, as LayerShellQt before 6.6 lacks it, and later ones warn of the old way.
            if (!layer->setProperty("wantsToBeOnActiveScreen", true)) {
                layer->setScreenConfiguration(LayerShellQt::Window::ScreenFromCompositor);
            }
        }
        m_focused = false;
        show();
        updateBlur();
        m_query.setFocus();
        m_query.selectAll();
    }

    void showRows(const Row *rows, size_t count, size_t picked)
    {
        m_list.rows.set(rows, count, sizes().icon);
        fit();
        m_list.pick(picked, true);
    }

    void showDetail(const QString &title, const DetailSection *sections, size_t count)
    {
        const bool updates = m_detail;
        std::optional<int> scrolled = 0;
        int picked = 0;
        if (updates) {
            scrolled = m_detail->scrolled();
            picked = m_detail->picked();
        } else {
            // Built each time it opens, so nothing of it stays in memory once it closes.
            m_detail = new DetailText(m_handlers);
            m_detail->installEventFilter(this);
            m_detail->setFont(sized(font(), 13));
            m_title = new QLabel;
            m_title->setTextFormat(Qt::PlainText);
            m_title->setFont(sized(font(), sizes().title, true));
            m_hint = new QLabel(QStringLiteral("Ctrl+C copies · Ctrl+K actions · Esc goes back"));
            m_hint->setFont(sized(font(), sizes().subtitle));
            m_hint->setForegroundRole(QPalette::PlaceholderText);
            m_headerLayout.addWidget(m_title, 1);
            m_headerLayout.addWidget(m_hint);
            layout()->addWidget(m_detail);
            m_query.hide();
            m_notice.hide();
            m_list.hide();
        }
        m_title->setText(QFontMetrics(m_title->font()).elidedText(title, Qt::ElideRight, 290));
        m_detail->set(sections, count);
        fit();
        if (updates) {
            m_detail->pick(picked);
            m_detail->scrollBack(scrolled);
        }
        m_detail->setFocus();
    }

    void closeDetail()
    {
        if (!m_detail) {
            return;
        }
        // Later, as it can be what's handling the key that closes it.
        for (QWidget *widget : {static_cast<QWidget *>(m_detail), static_cast<QWidget *>(m_title), static_cast<QWidget *>(m_hint)}) {
            widget->hide();
            widget->deleteLater();
        }
        m_detail = nullptr;
        m_title = nullptr;
        m_hint = nullptr;
        m_query.show();
        m_notice.setVisible(!m_notice.text().isEmpty());
        m_list.show();
        fit();
        m_query.setFocus();
        m_query.end(false);
    }

    void setQuery(const QString &query)
    {
        m_query.setText(query);
    }

    void setKeyword(qsizetype length)
    {
        m_query.colourStart(int(length));
    }

    void setNotice(const QString &notice, bool warns)
    {
        m_notice.setText(notice);
        m_notice.setForegroundRole(warns ? QPalette::Text : QPalette::PlaceholderText);
        m_notice.setVisible(!notice.isEmpty() && !m_detail);
    }

    void setLoading(bool loading)
    {
        m_loading.setLoading(loading);
        m_loading.raise();
    }

    void showMenu(const Text *entries, size_t count)
    {
        auto *menu = new QMenu(this);
        menu->setAttribute(Qt::WA_DeleteOnClose);
        for (size_t index = 0; index < count; ++index) {
            // Doubled, as a single one marks the letter that chooses the entry.
            QAction *action = menu->addAction(string(entries[index]).replace(u'&', QStringLiteral("&&")));
            connect(action, &QAction::triggered, this, [this, index] { m_handlers.menu_chosen(index); });
        }
        menu->setActiveAction(menu->actions().constFirst());
        QPoint below(inset + 12, sizes().header);
        if (const auto picked = m_list.pickedArea(); picked && !m_detail) {
            below = m_list.viewport()->mapTo(this, picked->bottomLeft()) + QPoint(12, 0);
        }
        menu->popup(mapToGlobal(below));
    }

    void pick(size_t item, bool scroll)
    {
        m_list.pick(item, scroll);
    }

protected:
    void paintEvent(QPaintEvent *) override
    {
        const QColor window = palette().color(QPalette::Window);
        const QColor text = palette().color(QPalette::WindowText);
        QPainter painter(this);
        painter.setRenderHint(QPainter::Antialiasing);
        painter.setBrush(m_blurred ? faded(window, m_opacity) : window);
        painter.setPen(faded(text, 0.2));
        painter.drawRoundedRect(QRectF(rect()).adjusted(0.5, 0.5, -0.5, -0.5), panelRadius, panelRadius);
    }

    void resizeEvent(QResizeEvent *) override
    {
        m_loading.setGeometry(panelRadius, sizes().header - 1, width() - panelRadius * 2, 2);
        updateBlur();
    }

    bool eventFilter(QObject *watched, QEvent *event) override
    {
        if (event->type() != QEvent::KeyPress && event->type() != QEvent::ShortcutOverride) {
            return QWidget::eventFilter(watched, event);
        }
        const auto command = commandFor(*static_cast<QKeyEvent *>(event));
        if (!command) {
            return QWidget::eventFilter(watched, event);
        }
        if (event->type() == QEvent::ShortcutOverride) {
            event->accept();
        } else {
            (*command)();
        }
        return true;
    }

private:
    const Sizes &sizes() const
    {
        return m_list.painter.sizes;
    }

    void fit()
    {
        const int body = m_detail ? m_detail->fittingHeight() : m_list.fittingHeight();
        const int below = body > 0 ? layout()->contentsMargins().bottom() : 0;
        setFixedSize(panelWidth, sizes().header + body + below);
    }

    void updateBlur()
    {
        if (!windowHandle() || !isVisible()) {
            return;
        }
        // A solid panel hides the blur, which would still cost the GPU its drawing.
        const bool blurred = m_opacity < 1 && KWindowEffects::isEffectAvailable(KWindowEffects::BlurBehind);
        QPainterPath outline;
        outline.addRoundedRect(rect(), panelRadius, panelRadius);
        KWindowEffects::enableBlurBehind(windowHandle(), blurred, QRegion(outline.toFillPolygon().toPolygon()));
        if (blurred != m_blurred) {
            m_blurred = blurred;
            update();
        }
    }

    // What a key does in the panel; nothing for one the field or text handles itself.
    std::optional<std::function<void()>> commandFor(const QKeyEvent &event)
    {
        const auto send = [this](Command command) {
            return std::function<void()>([this, command] { m_handlers.command(command); });
        };
        const auto modifiers = event.modifiers() & ~Qt::KeypadModifier;
        if (modifiers == Qt::ControlModifier) {
            switch (event.key()) {
            case Qt::Key_K:
                return send(Command::ShowActions);
            case Qt::Key_Comma:
                return send(Command::OpenSettings);
            case Qt::Key_R:
                return send(Command::Reload);
            case Qt::Key_Q:
                return send(Command::Quit);
            case Qt::Key_C:
                if (m_detail) {
                    return [this] { m_detail->copyPicked(); };
                }
                return std::nullopt;
            default:
                return std::nullopt;
            }
        }
        if (modifiers == (Qt::ControlModifier | Qt::AltModifier) && event.key() == Qt::Key_Comma) {
            return send(Command::OpenSettingsFile);
        }
        if (modifiers != Qt::NoModifier) {
            return std::nullopt;
        }
        switch (event.key()) {
        case Qt::Key_Return:
        case Qt::Key_Enter:
            return [this] {
                if (!m_detail || !m_detail->openPicked()) {
                    m_handlers.command(Command::Run);
                }
            };
        case Qt::Key_Escape:
            return send(m_detail ? Command::CloseDetail : Command::Hide);
        case Qt::Key_Up:
            return m_detail ? std::function<void()>([this] { m_detail->step(-1); }) : send(Command::Up);
        case Qt::Key_Down:
            return m_detail ? std::function<void()>([this] { m_detail->step(1); }) : send(Command::Down);
        case Qt::Key_Left:
            return m_detail ? std::optional(send(Command::CloseDetail)) : std::nullopt;
        case Qt::Key_Right:
            // Only from the end of the query, so → still moves the caret elsewhere.
            if (!m_detail && !m_query.hasSelectedText() && m_query.cursorPosition() == m_query.text().size()) {
                return send(Command::OpenDetail);
            }
            return std::nullopt;
        default:
            return std::nullopt;
        }
    }

    void focusChanged(QWindow *window)
    {
        if (!isVisible()) {
            return;
        }
        if (window == windowHandle()) {
            if (!std::exchange(m_focused, true)) {
                m_handlers.focused();
            }
        } else if (m_focused && !QApplication::activePopupWidget()) {
            m_focused = false;
            m_handlers.unfocused();
        }
    }

    Handlers m_handlers;
    QWidget m_header;
    QHBoxLayout m_headerLayout{&m_header};
    QueryField m_query;
    QLabel m_notice;
    ResultList m_list;
    LoadingBar m_loading;
    // Only while a detail shows, in place of the query and list.
    DetailText *m_detail = nullptr;
    QLabel *m_title = nullptr;
    QLabel *m_hint = nullptr;
    qreal m_opacity = 1;
    bool m_blurred = false;
    bool m_focused = false;
};

Panel *panel = nullptr;

void alert(const QString &title, const QString &detail)
{
    // Plasma draws the box as a dialog of its own, which takes only the app's icon. The panel
    // shows none, so it isn't held before an alert needs it.
    QApplication::setWindowIcon(launcherIcon());
    auto *box = new QMessageBox(QMessageBox::Warning, QStringLiteral("Launcher"), title, QMessageBox::Ok);
    box->setInformativeText(detail);
    box->setTextFormat(Qt::PlainText);
    box->setAttribute(Qt::WA_DeleteOnClose);
    // The panel still opens while it shows, and has to take keys.
    box->setModal(false);
    box->show();
}

// Starts a job that opens what the user knows as `name`, and says so in an alert if it can't.
void startOpening(KJob *job, const QString &name)
{
    QObject::connect(job, &KJob::result, qApp, [name](KJob *job) {
        if (job->error()) {
            alert(QStringLiteral("Can't open %1").arg(name), job->errorString());
        }
    });
    job->start();
}

} // namespace

void openAddress(const QString &address, const QString &name)
{
    // `QDesktopServices` can't tell when nothing opened: it only hands the address to the portal.
    startOpening(new KIO::OpenUrlJob(QUrl(address)), name);
}

void view_create(Handlers handlers)
{
    QApplication *application = startToolkit();
    application->setQuitOnLastWindowClosed(false);
    // Else a KDE job that ends, such as one that opened a file, ends the launcher.
    application->setQuitLockEnabled(false);
    // KWin says whether it can blur only once asked, and the first opening needs the answer.
    KWindowEffects::isEffectAvailable(KWindowEffects::BlurBehind);
    if (const auto *wayland = application->nativeInterface<QNativeInterface::QWaylandApplication>()) {
        wl_display_roundtrip(wayland->display());
    }
    panel = new Panel(handlers);
}

int view_run()
{
    return QApplication::exec();
}

void view_quit()
{
    QApplication::quit();
}

void view_post(void (*call)(void *), void *context)
{
    QMetaObject::invokeMethod(qApp, [call, context] { call(context); }, Qt::QueuedConnection);
}

void view_after(int milliseconds, void (*call)(void *), void *context)
{
    QTimer::singleShot(milliseconds, qApp, [call, context] { call(context); });
}

void view_set_compact(bool compact)
{
    panel->setCompact(compact);
}

void view_set_opacity(uint8_t percent)
{
    panel->setOpacity(percent);
}

void view_show()
{
    panel->present();
}

void view_hide()
{
    panel->hide();
}

void view_set_query(Text query)
{
    panel->setQuery(string(query));
}

void view_set_keyword(Text keyword)
{
    panel->setKeyword(string(keyword).size());
}

void view_set_loading(bool loading)
{
    panel->setLoading(loading);
}

void view_set_notice(Text notice, bool warns)
{
    panel->setNotice(string(notice), warns);
}

void view_show_rows(const Row *rows, size_t count, size_t picked)
{
    panel->showRows(rows, count, picked);
}

void view_pick(size_t item, bool scroll)
{
    panel->pick(item, scroll);
}

void view_show_detail(Text title, const DetailSection *sections, size_t count)
{
    panel->showDetail(string(title), sections, count);
}

void view_close_detail()
{
    panel->closeDetail();
}

void view_show_menu(const Text *entries, size_t count)
{
    panel->showMenu(entries, count);
}

void view_copy(Text text)
{
    QApplication::clipboard()->setText(string(text));
}

void view_alert(Text title, Text detail)
{
    alert(string(title), string(detail));
}

void view_launch(Text app)
{
    const KService::Ptr service(new KService(string(app)));
    startOpening(new KIO::ApplicationLauncherJob(service), service->name());
}

void view_run_command(Text executable, Text argument)
{
    auto *job = new KIO::CommandLauncherJob(string(executable), {string(argument)});
    job->setDesktopName(QGuiApplication::desktopFileName());
    startOpening(job, QGuiApplication::applicationDisplayName());
}

void view_open(Text address, Text name)
{
    openAddress(string(address), string(name));
}
