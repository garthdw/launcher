// What the panel and the settings window share of Qt.
#pragma once

#include "view.h"

#include <QColor>
#include <QIcon>
#include <QString>

class QApplication;

// Starts Qt, once per process.
QApplication *startToolkit();

QString string(Text text);

template<typename Call>
void withText(const QString &string, Call call)
{
    const QByteArray utf8 = string.toUtf8();
    call(Text{utf8.constData(), size_t(utf8.size())});
}

// Opens a file or web address in its default app, and says in an alert if it can't open `name`.
void openAddress(const QString &address, const QString &name);

QColor faded(QColor colour, qreal opacity);

// The installed icon, or else the one built in.
QIcon launcherIcon();

// `side` in logical pixels.
QIcon icon(const RowIcon &icon, int side);
