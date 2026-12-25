// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 Linux Qt6 GUI Wrapper — Entry point.

#include "MainWindow.h"
#include "opengp150_qt_version.h"

#include <QApplication>
#include <QCommandLineParser>
#include <QString>

#ifndef OPENGP150_QT_VERSION
#define OPENGP150_QT_VERSION "0.5.3-hotfix.3"
#endif

int main(int argc, char* argv[]) {
    QApplication app(argc, argv);
    QApplication::setApplicationName(QStringLiteral("opengp150-qt"));
    QApplication::setApplicationDisplayName(QStringLiteral("OpenGP150 Linux Suite (Qt6)"));
    QApplication::setApplicationVersion(QStringLiteral(OPENGP150_QT_VERSION));
    QApplication::setOrganizationName(QStringLiteral("OpenGP150"));

    QCommandLineParser parser;
    parser.setApplicationDescription(
        QStringLiteral("Native Qt6 desktop wrapper for the OpenGP150 firmware CLI and hardware emulator."));
    parser.addHelpOption();
    parser.addVersionOption();
    parser.process(app);

    MainWindow win(QApplication::applicationVersion());
    win.show();
    return app.exec();
}
