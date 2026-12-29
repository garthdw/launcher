#include "toolkit.h"

#include <QApplication>
#include <QImageReader>
#include <QMimeDatabase>
#include <QPixmap>

#include <cmath>

namespace {

QIcon themeIcon(const QString &names)
{
    for (const QString &name : names.split(u' ')) {
        if (QIcon::hasThemeIcon(name)) {
            return QIcon::fromTheme(name);
        }
    }
    return {};
}

// The picture at `path` no larger than it's drawn, however large the file.
QIcon pictureIcon(const QString &path, int side)
{
    QImageReader reader(path);
    const QSize size = reader.size();
    if (size.isValid()) {
        const int pixels = int(std::ceil(side * qApp->devicePixelRatio()));
        reader.setScaledSize(size.scaled(pixels, pixels, Qt::KeepAspectRatio));
    }
    const QImage image = reader.read();
    return image.isNull() ? themeIcon(QStringLiteral("plugins")) : QIcon(QPixmap::fromImage(image));
}

} // namespace

QApplication *startToolkit()
{
    // `QApplication` keeps references to both.
    static int count = 1;
    static char name[] = "launcher";
    static char *arguments[] = {name, nullptr};
    // Qt loads its OpenGL plugin even for widgets drawn on the CPU, and with it some 30 MB of
    // graphics driver, unless told of one that doesn't exist.
    constexpr auto integration = "QT_WAYLAND_CLIENT_BUFFER_INTEGRATION";
    const bool chosen = qEnvironmentVariableIsSet(integration);
    if (!chosen) {
        qputenv(integration, "none");
    }
    auto *application = new QApplication(count, arguments);
    if (!chosen) {
        // Apps the launcher opens inherit its environment.
        qunsetenv(integration);
    }
    application->setApplicationDisplayName(QStringLiteral("Launcher"));
    application->setDesktopFileName(QStringLiteral("dev.dewet.launcher"));
    return application;
}

QString string(Text text)
{
    return QString::fromUtf8(text.data, qsizetype(text.length));
}

QColor faded(QColor colour, qreal opacity)
{
    colour.setAlphaF(colour.alphaF() * opacity);
    return colour;
}

QIcon launcherIcon()
{
    const QString name = QGuiApplication::desktopFileName();
    if (QIcon::hasThemeIcon(name)) {
        return QIcon::fromTheme(name);
    }
    const Text png = launcher_icon_png();
    QPixmap pixmap;
    pixmap.loadFromData(reinterpret_cast<const uchar *>(png.data), uint(png.length));
    return pixmap;
}

QIcon icon(const RowIcon &icon, int side)
{
    const QString text = string(icon.text);
    switch (icon.kind) {
    case IconKind::Theme:
        return themeIcon(text);
    case IconKind::File: {
        const QMimeType type = QMimeDatabase().mimeTypeForFile(text);
        return themeIcon(type.iconName() + u' ' + type.genericIconName() + QStringLiteral(" unknown"));
    }
    case IconKind::Image:
    case IconKind::Template:
        return pictureIcon(text, side);
    case IconKind::Colour:
        return {};
    case IconKind::Launcher:
        return launcherIcon();
    }
    return {};
}
