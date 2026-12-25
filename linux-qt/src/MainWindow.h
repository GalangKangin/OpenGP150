// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 Linux Qt6 GUI Wrapper — MainWindow declaration.

#pragma once

#include <QList>
#include <QMainWindow>
#include <QString>
#include <QStringList>
#include <QTemporaryDir>
#include <functional>

class QCheckBox;
class QComboBox;
class QLabel;
class QLineEdit;
class QPlainTextEdit;
class QProcess;
class QPushButton;
class QSpinBox;
class QTabWidget;

class MainWindow : public QMainWindow {
    Q_OBJECT

public:
    explicit MainWindow(const QString& versionStr, QWidget* parent = nullptr);
    ~MainWindow() override;

private slots:
    void onRefreshHardware();
    void onLaunchSuite();
    void onLaunchEmulator();
    void onProbePreset();
    void onSendRawMidi();
    void onBrowseFirmware();
    void onVerifyFirmware();
    void onFlashFirmware();
    void onRenderEmuPreview();
    void onSaveEmuPreview();
    void onBrowseUserFx();
    void onFactoryReset(const QString& scope);
    void onProcStdout();
    void onProcStderr();
    void onProcFinished(int exitCode);

private:
    void applyStudioGraphiteTheme();
    void buildUi();
    QWidget* buildOverviewTab();
    QWidget* buildRigControlTab();
    QWidget* buildFirmwareTab();
    QWidget* buildEmulatorTab();
    QWidget* buildSystemTab();
    QWidget* buildConsoleTab();

    QString findTool(const QString& name) const;
    void runCli(const QStringList& args,
                bool allowBle = true,
                std::function<void(int, const QString&)> onDone = {});
    void appendLog(const QString& text);
    void setBusy(bool busy);

    QString m_version;
    QString m_cliPath;
    QString m_suitePath;
    QProcess* m_proc = nullptr;
    QString m_procStdoutBuf;
    std::function<void(int, const QString&)> m_onProcDone;
    QTemporaryDir m_tempDir;
    QString m_lastPreviewPng;

    QTabWidget* m_tabs = nullptr;
    QCheckBox* m_bleCheck = nullptr;
    QLabel* m_toolStatusLabel = nullptr;

    QSpinBox* m_probeSlotSpin = nullptr;
    QComboBox* m_cpuModeCombo = nullptr;
    QComboBox* m_extJackCombo = nullptr;
    QLineEdit* m_rawMidiEdit = nullptr;

    QLineEdit* m_fxPathEdit = nullptr;
    QSpinBox* m_fxSlotSpin = nullptr;
    QComboBox* m_fxCatCombo = nullptr;
    QSpinBox* m_fxChainSpin = nullptr;

    QLineEdit* m_fwPathEdit = nullptr;
    QCheckBox* m_fwVirtualCheck = nullptr;
    QLabel* m_fwVerifyLabel = nullptr;

    QComboBox* m_emuScreenCombo = nullptr;
    QLabel* m_emuPreviewLabel = nullptr;
    QPushButton* m_emuSaveBtn = nullptr;

    QPlainTextEdit* m_logView = nullptr;
    QList<QPushButton*> m_actionButtons;
};
