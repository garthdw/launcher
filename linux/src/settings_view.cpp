#include "settings_view.h"

#include "toolkit.h"

#include <KKeySequenceRecorder>
#include <KWindowSystem>

#include <QApplication>
#include <QCheckBox>
#include <QComboBox>
#include <QGridLayout>
#include <QHBoxLayout>
#include <QKeyEvent>
#include <QLabel>
#include <QLineEdit>
#include <QListWidget>
#include <QPushButton>
#include <QScrollArea>
#include <QShortcut>
#include <QStackedWidget>
#include <QVBoxLayout>
#include <QWheelEvent>
#include <QWindow>

#include <functional>
#include <memory>
#include <vector>

namespace {

constexpr int sidebarWidth = 200;
constexpr int iconSide = 22;

using Changed = std::function<void(const QString &)>;

QLabel *richLabel()
{
    auto *label = new QLabel;
    label->setTextFormat(Qt::RichText);
    label->setWordWrap(true);
    label->setTextInteractionFlags(Qt::TextBrowserInteraction);
    QObject::connect(label, &QLabel::linkActivated, label, [](const QString &address) {
        openAddress(address, QStringLiteral("the link"));
    });
    return label;
}

QLabel *descriptionLabel(const QString &html)
{
    QLabel *label = richLabel();
    label->setText(html);
    QFont font = label->font();
    font.setPointSizeF(font.pointSizeF() * 0.9);
    label->setFont(font);
    QPalette palette = label->palette();
    palette.setColor(QPalette::WindowText, faded(palette.color(QPalette::WindowText), 0.7));
    label->setPalette(palette);
    return label;
}

QLabel *problemLabel()
{
    QLabel *label = richLabel();
    QPalette palette = label->palette();
    const bool dark = palette.color(QPalette::Window).lightness() < 128;
    palette.setColor(QPalette::WindowText, dark ? QColor(0xf0, 0x6a, 0x72) : QColor(0xbf, 0x03, 0x03));
    label->setPalette(palette);
    label->hide();
    return label;
}

void showIn(QLabel *label, const QString &html)
{
    label->setText(html);
    label->setVisible(!html.isEmpty());
}

// Changes only while it has the focus, so scrolling the page past it doesn't.
class Choices : public QComboBox
{
public:
    Choices()
    {
        setFocusPolicy(Qt::StrongFocus);
    }

protected:
    void wheelEvent(QWheelEvent *event) override
    {
        if (hasFocus()) {
            QComboBox::wheelEvent(event);
        } else {
            event->ignore();
        }
    }
};

// A setting's control: a widget that shows the value it's given and reports the user's.
class Control : public QWidget
{
public:
    explicit Control(Changed changed)
        : changed(std::move(changed))
    {
        m_layout.setContentsMargins(0, 0, 0, 0);
    }

    virtual void setValue(const QString &value) = 0;
    virtual void clear() {}

protected:
    Changed changed;
    QHBoxLayout m_layout{this};
};

class Toggle : public Control
{
public:
    Toggle(const QString &title, Changed changed)
        : Control(std::move(changed))
        , m_box(title)
    {
        m_layout.addWidget(&m_box);
        m_layout.addStretch();
        connect(&m_box, &QCheckBox::clicked, this, [this](bool on) {
            this->changed(on ? QStringLiteral("true") : QStringLiteral("false"));
        });
        setFocusProxy(&m_box);
    }

    void setValue(const QString &value) override
    {
        m_box.setChecked(value == u"true");
    }

private:
    QCheckBox m_box;
};

class Choice : public Control
{
public:
    Choice(const Field &field, Changed changed)
        : Control(std::move(changed))
    {
        for (size_t index = 0; index < field.choice_count; ++index) {
            m_box.addItem(string(field.choices[index]));
        }
        m_layout.addWidget(&m_box);
        m_layout.addStretch();
        connect(&m_box, &QComboBox::textActivated, this, this->changed);
        setFocusProxy(&m_box);
    }

    void setValue(const QString &value) override
    {
        m_box.setCurrentText(value);
    }

private:
    Choices m_box;
};

// Reports its value on Enter or when it loses the focus, not at every key, which would write
// half-typed values.
class Line : public Control
{
public:
    Line(const QString &placeholder, Changed changed)
        : Control(std::move(changed))
    {
        m_line.setPlaceholderText(placeholder);
        m_layout.addWidget(&m_line);
        connect(&m_line, &QLineEdit::editingFinished, this, [this] {
            if (m_line.text() != m_value) {
                this->changed(m_line.text());
            }
        });
        setFocusProxy(&m_line);
    }

    void setValue(const QString &value) override
    {
        // Another field's change mustn't take what's being typed here.
        if (value != m_value || !m_line.isModified()) {
            m_value = value;
            m_line.setText(value);
        }
    }

private:
    QLineEdit m_line;
    QString m_value;
};

// Records the next keys pressed. KDE's recorder has the desktop pass on its own shortcuts
// meanwhile, among them the launcher's.
class Hotkey : public Control
{
public:
    Hotkey(bool optional, Changed changed)
        : Control(std::move(changed))
        , m_recorder(nullptr)
        , m_optional(optional)
    {
        m_button.setMinimumWidth(180);
        m_clear.setIcon(QIcon::fromTheme(QStringLiteral("edit-clear")));
        m_clear.setFlat(true);
        m_clear.setToolTip(QStringLiteral("Turn this hotkey off"));
        m_clear.setAccessibleName(m_clear.toolTip());
        m_layout.addWidget(&m_button);
        m_layout.addWidget(&m_clear);
        m_layout.addStretch();
        m_recorder.setMultiKeyShortcutsAllowed(false);
        connect(&m_button, &QPushButton::clicked, this, [this] {
            m_recorder.setWindow(window()->windowHandle());
            m_recorder.startRecording();
        });
        connect(&m_clear, &QPushButton::clicked, this, [this] { this->changed(QStringLiteral("none")); });
        connect(&m_recorder, &KKeySequenceRecorder::recordingChanged, this, [this] {
            if (m_recorder.isRecording()) {
                qApp->installEventFilter(this);
            } else {
                qApp->removeEventFilter(this);
            }
            show();
        });
        connect(&m_recorder, &KKeySequenceRecorder::gotKeySequence, this, [this](const QKeySequence &keys) {
            if (!keys.isEmpty()) {
                this->changed(written(keys[0]));
            }
        });
        setFocusProxy(&m_button);
    }

    void setValue(const QString &value) override
    {
        m_value = value;
        show();
    }

    bool eventFilter(QObject *, QEvent *event) override
    {
        const bool escape = event->type() == QEvent::KeyPress && static_cast<QKeyEvent *>(event)->key() == Qt::Key_Escape
            && static_cast<QKeyEvent *>(event)->modifiers() == Qt::NoModifier;
        if (escape || event->type() == QEvent::MouseButtonPress || event->type() == QEvent::ApplicationDeactivate) {
            m_recorder.cancelRecording();
            return event->type() != QEvent::ApplicationDeactivate;
        }
        return false;
    }

private:
    void show()
    {
        const bool recording = m_recorder.isRecording();
        const bool none = m_value == u"none";
        m_button.setText(recording ? QStringLiteral("Press a hotkey…") : none ? QStringLiteral("None") : m_value);
        m_clear.setVisible(m_optional && !none && !recording);
    }

    // As the config file writes them. A key it has no name for keeps Qt's, for the core to refuse.
    static QString written(QKeyCombination keys)
    {
        QString text;
        const std::pair<Qt::KeyboardModifier, const char *> modifiers[] = {
            {Qt::ControlModifier, "ctrl+"},
            {Qt::AltModifier, "alt+"},
            {Qt::ShiftModifier, "shift+"},
            {Qt::MetaModifier, "meta+"},
        };
        for (const auto &[modifier, name] : modifiers) {
            if (keys.keyboardModifiers().testFlag(modifier)) {
                text += QLatin1StringView(name);
            }
        }
        switch (keys.key()) {
        case Qt::Key_Return:
        case Qt::Key_Enter:
            return text + QStringLiteral("return");
        case Qt::Key_Backspace:
            return text + QStringLiteral("delete");
        default:
            return text + QKeySequence(keys.key()).toString(QKeySequence::PortableText).toLower();
        }
    }

    QPushButton m_button;
    QPushButton m_clear;
    KKeySequenceRecorder m_recorder;
    QString m_value;
    bool m_optional;
};

// Says whether a secret is stored, and replaces or removes it. It's saved by its button or Enter
// only: a stored one can't be shown again, so a stray edit would lose it.
class Secret : public Control
{
public:
    Secret(Changed changed, std::function<void()> removed)
        : Control(std::move(changed))
    {
        m_line.setEchoMode(QLineEdit::Password);
        m_save.setText(QStringLiteral("Save"));
        m_save.setEnabled(false);
        m_remove.setText(QStringLiteral("Remove"));
        m_layout.addWidget(&m_line, 1);
        m_layout.addWidget(&m_save);
        m_layout.addWidget(&m_remove);
        connect(&m_line, &QLineEdit::textChanged, &m_save, [this](const QString &text) { m_save.setEnabled(!text.isEmpty()); });
        const auto save = [this] {
            if (!m_line.text().isEmpty()) {
                this->changed(m_line.text());
            }
        };
        connect(&m_line, &QLineEdit::returnPressed, this, save);
        connect(&m_save, &QPushButton::clicked, this, save);
        connect(&m_remove, &QPushButton::clicked, this, std::move(removed));
        setFocusProxy(&m_line);
        setValue({});
    }

    void setValue(const QString &value) override
    {
        const bool stored = !value.isEmpty();
        m_line.setPlaceholderText(stored ? QStringLiteral("Stored") : QStringLiteral("Not set"));
        m_remove.setVisible(stored);
    }

    void clear() override
    {
        m_line.clear();
    }

private:
    QLineEdit m_line;
    QPushButton m_save;
    QPushButton m_remove;
};

class Window : public QWidget
{
public:
    Window(SettingsHandlers handlers, const Page *pages, size_t count)
        : m_handlers(handlers)
    {
        setWindowTitle(QStringLiteral("Settings"));
        setWindowIcon(launcherIcon());
        resize(820, 560);

        m_sidebar.setFixedWidth(sidebarWidth);
        m_sidebar.setIconSize({iconSide, iconSide});
        m_sidebar.setFrameShape(QFrame::NoFrame);
        QString group;
        for (size_t index = 0; index < count; ++index) {
            if (const QString heading = string(pages[index].group); heading != group) {
                group = heading;
                addHeading(heading);
            }
            auto *item = new QListWidgetItem(icon(pages[index].icon, iconSide), string(pages[index].title), &m_sidebar);
            item->setData(Qt::UserRole, qulonglong(index));
            m_pages.addWidget(page(index, pages[index]));
        }
        connect(&m_sidebar, &QListWidget::currentItemChanged, this, [this](QListWidgetItem *item) {
            if (item) {
                m_pages.setCurrentIndex(item->data(Qt::UserRole).toInt());
            }
        });
        m_sidebar.setCurrentRow(0);

        auto *file = new QPushButton(QIcon::fromTheme(QStringLiteral("document-edit")), QStringLiteral("Open config.toml"));
        connect(file, &QPushButton::clicked, this, [this] { m_handlers.file_opened(); });

        auto *side = new QVBoxLayout;
        side->addWidget(&m_sidebar);
        side->addWidget(file);
        auto *main = new QVBoxLayout;
        main->addWidget(m_problem);
        main->addWidget(&m_pages);
        auto *layout = new QHBoxLayout(this);
        layout->addLayout(side);
        layout->addLayout(main, 1);

        for (const auto keys : {Qt::CTRL | Qt::Key_W, Qt::CTRL | Qt::Key_Q}) {
            connect(new QShortcut(QKeySequence(keys), this), &QShortcut::activated, this, &QWidget::close);
        }
        connect(qApp, &QGuiApplication::applicationStateChanged, this, [this](Qt::ApplicationState state) {
            if (state == Qt::ApplicationActive) {
                m_handlers.activated();
            }
        });
        // Not a text field, where a stray key would change a setting.
        m_sidebar.setFocus();
    }

    void raise(const QString &token)
    {
        KWindowSystem::setCurrentXdgActivationToken(token);
        KWindowSystem::activateWindow(windowHandle());
    }

    void setValue(size_t page, size_t field, const QString &value)
    {
        m_fields[page][field].control->setValue(value);
    }

    void setBusy(size_t page, size_t field, bool busy)
    {
        m_fields[page][field].control->setEnabled(!busy);
    }

    void clear(size_t page, size_t field)
    {
        m_fields[page][field].control->clear();
    }

    void setProblem(size_t page, size_t field, const QString &problem)
    {
        showIn(m_fields[page][field].problem, problem);
    }

    void showProblem(const QString &problem)
    {
        showIn(m_problem, problem);
    }

protected:
    void closeEvent(QCloseEvent *event) override
    {
        // Reports what was typed in the field that has it.
        if (QWidget *focused = focusWidget()) {
            focused->clearFocus();
        }
        QWidget::closeEvent(event);
    }

private:
    struct Shown {
        Control *control;
        QLabel *problem;
    };

    void addHeading(const QString &title)
    {
        auto *item = new QListWidgetItem(title, &m_sidebar);
        item->setFlags(Qt::NoItemFlags);
        item->setSizeHint({0, 32});
        item->setTextAlignment(Qt::AlignLeft | Qt::AlignBottom);
        QFont font = m_sidebar.font();
        font.setWeight(QFont::DemiBold);
        item->setFont(font);
    }

    QWidget *page(size_t pageIndex, const Page &page)
    {
        auto *content = new QWidget;
        auto *layout = new QVBoxLayout(content);
        auto *title = new QLabel(string(page.title));
        QFont font = title->font();
        font.setPointSizeF(font.pointSizeF() * 1.4);
        title->setFont(font);
        layout->addWidget(title);
        if (page.description.length > 0) {
            layout->addWidget(descriptionLabel(string(page.description)));
        }
        // `QFormLayout` cuts wrapped text off when a problem shows and makes its row taller.
        auto *form = new QGridLayout;
        form->setVerticalSpacing(14);
        form->setColumnStretch(1, 1);
        layout->addSpacing(8);
        layout->addLayout(form);
        layout->addStretch();
        std::vector<Shown> shown;
        for (size_t index = 0; index < page.field_count; ++index) {
            shown.push_back(add(form, pageIndex, index, page.fields[index]));
        }
        m_fields.push_back(std::move(shown));

        auto *scroller = new QScrollArea;
        scroller->setFrameShape(QFrame::NoFrame);
        scroller->setWidgetResizable(true);
        scroller->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
        scroller->setWidget(content);
        return scroller;
    }

    Shown add(QGridLayout *form, size_t page, size_t index, const Field &field)
    {
        const QString title = string(field.title);
        Control *control = this->control(title, page, index, field);
        QLabel *problem = problemLabel();
        auto *column = new QVBoxLayout;
        column->setSpacing(4);
        column->addWidget(control);
        if (field.description.length > 0) {
            column->addWidget(descriptionLabel(string(field.description)));
        }
        column->addWidget(problem);
        // A checkbox carries its own title.
        auto *label = new QLabel(field.kind == FieldKind::Toggle ? QString() : title + u':');
        label->setBuddy(control);
        // Beside the control's text rather than the column's middle.
        label->setFixedHeight(control->sizeHint().height());
        label->setAlignment(Qt::AlignVCenter);
        const int row = int(index);
        form->addWidget(label, row, 0, Qt::AlignRight | Qt::AlignTop);
        form->addLayout(column, row, 1);
        return {control, problem};
    }

    Control *control(const QString &title, size_t page, size_t index, const Field &field)
    {
        const Changed changed = [this, page, index](const QString &value) {
            withText(value, [&](Text text) { m_handlers.changed(page, index, text); });
        };
        switch (field.kind) {
        case FieldKind::Toggle:
            return new Toggle(title, changed);
        case FieldKind::Choice:
            return new Choice(field, changed);
        case FieldKind::Hotkey:
        case FieldKind::OptionalHotkey:
            return new Hotkey(field.kind == FieldKind::OptionalHotkey, changed);
        case FieldKind::Secret:
            return new Secret(changed, [this, page, index] { m_handlers.secret_removed(page, index); });
        case FieldKind::List:
            return new Line(QStringLiteral("Separated by commas"), changed);
        case FieldKind::Text:
            break;
        }
        return new Line({}, changed);
    }

    SettingsHandlers m_handlers;
    QListWidget m_sidebar;
    QStackedWidget m_pages;
    QLabel *m_problem = problemLabel();
    std::vector<std::vector<Shown>> m_fields;
};

Window *window = nullptr;

} // namespace

void settings_create(SettingsHandlers handlers, const Page *pages, size_t count)
{
    startToolkit();
    window = new Window(handlers, pages, count);
    window->show();
}

void settings_raise(Text token)
{
    window->raise(string(token));
}

void settings_set_value(size_t page, size_t field, Text value)
{
    window->setValue(page, field, string(value));
}

void settings_set_busy(size_t page, size_t field, bool busy)
{
    window->setBusy(page, field, busy);
}

void settings_secret_saved(size_t page, size_t field)
{
    window->clear(page, field);
}

void settings_set_problem(size_t page, size_t field, Text problem)
{
    window->setProblem(page, field, string(problem));
}

void settings_show_problem(Text problem)
{
    window->showProblem(string(problem));
}
