// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 Linux Qt6 GUI Wrapper — MainWindow implementation.

#include "MainWindow.h"

#include <QApplication>
#include <QCheckBox>
#include <QComboBox>
#include <QCoreApplication>
#include <QDir>
#include <QFile>
#include <QFileDialog>
#include <QFileInfo>
#include <QGridLayout>
#include <QGroupBox>
#include <QHBoxLayout>
#include <QLabel>
#include <QLineEdit>
#include <QList>
#include <QMessageBox>
#include <QPixmap>
#include <QPlainTextEdit>
#include <QProcess>
#include <QPushButton>
#include <QSize>
#include <QSpinBox>
#include <QStandardPaths>
#include <QStatusBar>
#include <QTabWidget>
#include <QTextCursor>
#include <QVBoxLayout>
#include <QWidget>

MainWindow::MainWindow(const QString& versionStr, QWidget* parent)
    : QMainWindow(parent), m_version(versionStr) {
    setWindowTitle(QStringLiteral("OpenGP150 Suite — Linux Qt6 (%1)").arg(m_version));
    resize(980, 680);
    setMinimumSize(780, 540);

    m_cliPath = findTool(QStringLiteral("opengp150"));
    m_suitePath = findTool(QStringLiteral("gp150-suite"));

    m_proc = new QProcess(this);
    connect(m_proc, &QProcess::readyReadStandardOutput, this, &MainWindow::onProcStdout);
    connect(m_proc, &QProcess::readyReadStandardError, this, &MainWindow::onProcStderr);
    connect(m_proc, qOverload<int, QProcess::ExitStatus>(&QProcess::finished),
            this, [this](int exitCode, QProcess::ExitStatus) { onProcFinished(exitCode); });

    applyStudioGraphiteTheme();
    buildUi();

    statusBar()->showMessage(
        QStringLiteral("CLI: %1  |  Rig Editor: %2")
            .arg(m_cliPath.isEmpty() ? QStringLiteral("not found") : m_cliPath,
                 m_suitePath.isEmpty() ? QStringLiteral("not found") : m_suitePath));
}

MainWindow::~MainWindow() {
    if (m_proc && m_proc->state() != QProcess::NotRunning) {
        m_proc->kill();
        m_proc->waitForFinished(1000);
    }
}

void MainWindow::applyStudioGraphiteTheme() {
    setStyleSheet(QStringLiteral(R"(
        QMainWindow, QWidget {
            background-color: #12151C;
            color: #E5E7EB;
            font-size: 13px;
        }
        QGroupBox {
            background-color: #1B202A;
            border: 1px solid #2A3140;
            border-radius: 8px;
            margin-top: 10px;
            padding: 12px 10px 10px 10px;
            font-weight: 600;
            color: #38BDF8;
        }
        QGroupBox::title {
            subcontrol-origin: margin;
            left: 10px;
            padding: 0 4px;
        }
        QTabWidget::pane {
            border: 1px solid #2A3140;
            border-radius: 6px;
            background-color: #1B202A;
        }
        QTabBar::tab {
            background-color: #161A22;
            color: #9CA3AF;
            border: 1px solid #2A3140;
            border-bottom: none;
            padding: 8px 14px;
            margin-right: 2px;
            border-top-left-radius: 6px;
            border-top-right-radius: 6px;
        }
        QTabBar::tab:selected {
            background-color: #1B202A;
            color: #38BDF8;
            font-weight: 600;
        }
        QPushButton {
            background-color: #232A37;
            color: #E5E7EB;
            border: 1px solid #2A3140;
            border-radius: 6px;
            padding: 7px 14px;
            font-weight: 500;
        }
        QPushButton:hover {
            border-color: #38BDF8;
            background-color: #293242;
        }
        QPushButton:pressed {
            background-color: #1E2530;
        }
        QPushButton:disabled {
            color: #6B7280;
            background-color: #181C24;
        }
        QPushButton#accentBtn {
            background-color: #0C4A6E;
            border-color: #38BDF8;
            color: #E0F2FE;
            font-weight: 600;
        }
        QPushButton#accentBtn:hover {
            background-color: #0369A1;
        }
        QPushButton#dangerBtn {
            background-color: #451A1A;
            border-color: #EF4444;
            color: #FEE2E2;
            font-weight: 600;
        }
        QPushButton#dangerBtn:hover {
            background-color: #7F1D1D;
        }
        QLineEdit, QSpinBox, QComboBox, QPlainTextEdit {
            background-color: #0F1218;
            color: #E5E7EB;
            border: 1px solid #2A3140;
            border-radius: 5px;
            padding: 5px 8px;
        }
        QPlainTextEdit {
            font-family: monospace;
            font-size: 12px;
        }
        QStatusBar {
            background-color: #0F1218;
            color: #9CA3AF;
            border-top: 1px solid #2A3140;
        }
        QLabel#mutedLabel {
            color: #9CA3AF;
        }
        QLabel#dangerBanner {
            background-color: #3A1616;
            border: 1px solid #EF4444;
            border-radius: 6px;
            padding: 10px;
            color: #FECACA;
            font-weight: 600;
        }
    )"));
}

QString MainWindow::findTool(const QString& name) const {
    const QString appDir = QCoreApplication::applicationDirPath();
    const QStringList candidates = {
        appDir + QLatin1Char('/') + name,
        appDir + QStringLiteral("/../target/release/") + name,
        QDir::currentPath() + QStringLiteral("/target/release/") + name,
    };
    for (const QString& c : candidates) {
        const QFileInfo fi(c);
        if (fi.exists() && fi.isExecutable()) {
            return fi.absoluteFilePath();
        }
    }
    return QStandardPaths::findExecutable(name);
}

void MainWindow::buildUi() {
    auto* central = new QWidget(this);
    auto* root = new QVBoxLayout(central);
    root->setContentsMargins(12, 12, 12, 8);
    root->setSpacing(10);

    // Top bar
    auto* topBar = new QHBoxLayout();
    auto* title = new QLabel(QStringLiteral("OpenGP150  ·  Linux Qt6 Suite"), central);
    title->setStyleSheet(QStringLiteral("font-size: 17px; font-weight: 700; color: #38BDF8;"));
    topBar->addWidget(title);
    topBar->addStretch();

    m_bleCheck = new QCheckBox(QStringLiteral("BLE-MIDI (--ble)"), central);
    topBar->addWidget(m_bleCheck);

    auto* suiteBtn = new QPushButton(QStringLiteral("Launch Full Rig Editor"), central);
    suiteBtn->setObjectName(QStringLiteral("accentBtn"));
    suiteBtn->setEnabled(!m_suitePath.isEmpty());
    connect(suiteBtn, &QPushButton::clicked, this, &MainWindow::onLaunchSuite);
    topBar->addWidget(suiteBtn);

    auto* emuBtn = new QPushButton(QStringLiteral("Launch 1:1 Emulator"), central);
    emuBtn->setEnabled(!m_cliPath.isEmpty());
    connect(emuBtn, &QPushButton::clicked, this, &MainWindow::onLaunchEmulator);
    topBar->addWidget(emuBtn);

    auto* refreshBtn = new QPushButton(QStringLiteral("Refresh Hardware"), central);
    m_actionButtons.append(refreshBtn);
    connect(refreshBtn, &QPushButton::clicked, this, &MainWindow::onRefreshHardware);
    topBar->addWidget(refreshBtn);

    root->addLayout(topBar);

    m_toolStatusLabel = new QLabel(
        QStringLiteral("Backend: %1   |   Rig Editor: %2   |   v%3")
            .arg(m_cliPath.isEmpty() ? QStringLiteral("MISSING (place opengp150 beside opengp150-qt)") : QFileInfo(m_cliPath).fileName(),
                 m_suitePath.isEmpty() ? QStringLiteral("not installed") : QFileInfo(m_suitePath).fileName(),
                 m_version),
        central);
    m_toolStatusLabel->setObjectName(QStringLiteral("mutedLabel"));
    root->addWidget(m_toolStatusLabel);

    m_tabs = new QTabWidget(central);
    m_tabs->addTab(buildOverviewTab(), QStringLiteral("Overview & Diagnostics"));
    m_tabs->addTab(buildRigControlTab(), QStringLiteral("Presets, Looper & MIDI"));
    m_tabs->addTab(buildFirmwareTab(), QStringLiteral("Firmware Updater"));
    m_tabs->addTab(buildEmulatorTab(), QStringLiteral("Emulator & Guide Captures"));
    m_tabs->addTab(buildSystemTab(), QStringLiteral("System & Factory Reset"));
    m_tabs->addTab(buildConsoleTab(), QStringLiteral("Console Log"));
    root->addWidget(m_tabs, 1);

    setCentralWidget(central);
}

QWidget* MainWindow::buildOverviewTab() {
    auto* w = new QWidget();
    auto* layout = new QVBoxLayout(w);
    layout->setContentsMargins(14, 14, 14, 14);
    layout->setSpacing(12);

    auto* connBox = new QGroupBox(QStringLiteral("Connection & Discovery"), w);
    auto* connRow = new QHBoxLayout(connBox);
    auto* portsBtn = new QPushButton(QStringLiteral("Scan USB-MIDI Ports"), connBox);
    auto* bleBtn = new QPushButton(QStringLiteral("Scan BLE-MIDI"), connBox);
    m_actionButtons << portsBtn << bleBtn;
    connect(portsBtn, &QPushButton::clicked, this, [this]() { runCli({QStringLiteral("--ports")}, false); });
    connect(bleBtn, &QPushButton::clicked, this, [this]() { runCli({QStringLiteral("--scan-ble")}, false); });
    connRow->addWidget(portsBtn);
    connRow->addWidget(bleBtn);
    connRow->addStretch();
    layout->addWidget(connBox);

    auto* diagBox = new QGroupBox(QStringLiteral("Live Hardware Diagnostics"), w);
    auto* grid = new QGridLayout(diagBox);

    m_probeSlotSpin = new QSpinBox(diagBox);
    m_probeSlotSpin->setRange(1, 99);
    m_probeSlotSpin->setValue(1);
    auto* probeBtn = new QPushButton(QStringLiteral("Probe Preset"), diagBox);
    auto* audioDiagBtn = new QPushButton(QStringLiteral("Audio / DSP Diag"), diagBox);
    auto* flashDiagBtn = new QPushButton(QStringLiteral("SPI NOR Flash Diag"), diagBox);
    auto* midiDiagBtn = new QPushButton(QStringLiteral("MIDI / Stomp Diag"), diagBox);
    auto* stressBtn = new QPushButton(QStringLiteral("NAM Switch Stress (10x)"), diagBox);
    m_actionButtons << probeBtn << audioDiagBtn << flashDiagBtn << midiDiagBtn << stressBtn;

    connect(probeBtn, &QPushButton::clicked, this, &MainWindow::onProbePreset);
    connect(audioDiagBtn, &QPushButton::clicked, this, [this]() { runCli({QStringLiteral("--audio-diag")}); });
    connect(flashDiagBtn, &QPushButton::clicked, this, [this]() { runCli({QStringLiteral("--flash-diag")}); });
    connect(midiDiagBtn, &QPushButton::clicked, this, [this]() { runCli({QStringLiteral("--midi-diag")}); });
    connect(stressBtn, &QPushButton::clicked, this, [this]() { runCli({QStringLiteral("--switch-stress"), QStringLiteral("10")}); });

    grid->addWidget(new QLabel(QStringLiteral("Slot (1..99):"), diagBox), 0, 0);
    grid->addWidget(m_probeSlotSpin, 0, 1);
    grid->addWidget(probeBtn, 0, 2);
    grid->addWidget(audioDiagBtn, 1, 0);
    grid->addWidget(flashDiagBtn, 1, 1);
    grid->addWidget(midiDiagBtn, 1, 2);
    grid->addWidget(stressBtn, 2, 0);
    layout->addWidget(diagBox);

    auto* hint = new QLabel(
        QStringLiteral("Tip: All diagnostic output streams directly to the Console Log tab. "
                       "Install udev rules (packaging/99-opengp150.rules) for non-root USB-C access."),
        w);
    hint->setObjectName(QStringLiteral("mutedLabel"));
    hint->setWordWrap(true);
    layout->addWidget(hint);
    layout->addStretch();
    return w;
}

QWidget* MainWindow::buildRigControlTab() {
    auto* w = new QWidget();
    auto* layout = new QVBoxLayout(w);
    layout->setContentsMargins(14, 14, 14, 14);
    layout->setSpacing(12);

    auto* sceneBox = new QGroupBox(QStringLiteral("Gapless Scenes (S1..S4)"), w);
    auto* sceneRow = new QHBoxLayout(sceneBox);
    for (int s = 1; s <= 4; ++s) {
        auto* btn = new QPushButton(QStringLiteral("Scene S%1").arg(s), sceneBox);
        m_actionButtons.append(btn);
        connect(btn, &QPushButton::clicked, this, [this, s]() {
            runCli({QStringLiteral("--scene"), QString::number(s)});
        });
        sceneRow->addWidget(btn);
    }
    sceneRow->addStretch();
    layout->addWidget(sceneBox);

    auto* looperBox = new QGroupBox(QStringLiteral("3-Minute SDRAM Looper"), w);
    auto* looperRow = new QHBoxLayout(looperBox);
    const QStringList ops = {
        QStringLiteral("status"), QStringLiteral("rec"), QStringLiteral("stop"),
        QStringLiteral("undo"), QStringLiteral("clear"), QStringLiteral("pre"), QStringLiteral("post")
    };
    for (const QString& op : ops) {
        auto* btn = new QPushButton(op.toUpper(), looperBox);
        m_actionButtons.append(btn);
        connect(btn, &QPushButton::clicked, this, [this, op]() {
            runCli({QStringLiteral("--looper"), op});
        });
        looperRow->addWidget(btn);
    }
    layout->addWidget(looperBox);

    auto* hwBox = new QGroupBox(QStringLiteral("CPU Mode, EXP/FS Jack & Bluetooth"), w);
    auto* hwGrid = new QGridLayout(hwBox);
    m_cpuModeCombo = new QComboBox(hwBox);
    m_cpuModeCombo->addItems({
        QStringLiteral("0 — AUTO (528-792 MHz)"),
        QStringLiteral("1 — ECO (528 MHz)"),
        QStringLiteral("2 — STOCK (600 MHz)"),
        QStringLiteral("3 — BOOST (720 MHz)"),
        QStringLiteral("4 — TURBO (792 MHz)"),
        QStringLiteral("5 — EXTREME (864 MHz)")
    });
    auto* setCpuBtn = new QPushButton(QStringLiteral("Apply CPU Mode"), hwBox);
    m_actionButtons.append(setCpuBtn);
    connect(setCpuBtn, &QPushButton::clicked, this, [this]() {
        runCli({QStringLiteral("--cpu-mode"), QString::number(m_cpuModeCombo->currentIndex())});
    });

    m_extJackCombo = new QComboBox(hwBox);
    m_extJackCombo->addItems({
        QStringLiteral("0 — Dual FS"),
        QStringLiteral("1 — Ext EXP"),
        QStringLiteral("2 — TRS MIDI")
    });
    auto* setJackBtn = new QPushButton(QStringLiteral("Apply Jack Mode"), hwBox);
    m_actionButtons.append(setJackBtn);
    connect(setJackBtn, &QPushButton::clicked, this, [this]() {
        runCli({QStringLiteral("--ext-jack"), QString::number(m_extJackCombo->currentIndex())});
    });

    auto* btOnBtn = new QPushButton(QStringLiteral("BT ON"), hwBox);
    auto* btOffBtn = new QPushButton(QStringLiteral("BT OFF"), hwBox);
    m_actionButtons << btOnBtn << btOffBtn;
    connect(btOnBtn, &QPushButton::clicked, this, [this]() { runCli({QStringLiteral("--bt"), QStringLiteral("on")}); });
    connect(btOffBtn, &QPushButton::clicked, this, [this]() { runCli({QStringLiteral("--bt"), QStringLiteral("off")}); });

    hwGrid->addWidget(new QLabel(QStringLiteral("CPU Mode:"), hwBox), 0, 0);
    hwGrid->addWidget(m_cpuModeCombo, 0, 1);
    hwGrid->addWidget(setCpuBtn, 0, 2);
    hwGrid->addWidget(new QLabel(QStringLiteral("EXT Jack:"), hwBox), 1, 0);
    hwGrid->addWidget(m_extJackCombo, 1, 1);
    hwGrid->addWidget(setJackBtn, 1, 2);
    hwGrid->addWidget(new QLabel(QStringLiteral("Bluetooth:"), hwBox), 2, 0);
    hwGrid->addWidget(btOnBtn, 2, 1);
    hwGrid->addWidget(btOffBtn, 2, 2);
    layout->addWidget(hwBox);

    auto* midiBox = new QGroupBox(QStringLiteral("Raw USB-MIDI Sender"), w);
    auto* midiRow = new QHBoxLayout(midiBox);
    m_rawMidiEdit = new QLineEdit(midiBox);
    m_rawMidiEdit->setPlaceholderText(QStringLiteral("e.g. C0 01 or B0 14 7F"));
    auto* sendMidiBtn = new QPushButton(QStringLiteral("Send MIDI Hex"), midiBox);
    m_actionButtons.append(sendMidiBtn);
    connect(sendMidiBtn, &QPushButton::clicked, this, &MainWindow::onSendRawMidi);
    midiRow->addWidget(m_rawMidiEdit, 1);
    midiRow->addWidget(sendMidiBtn);
    layout->addWidget(midiBox);

    auto* fxBox = new QGroupBox(QStringLiteral("Custom C/C++ FX Plugins (.ogfx)"), w);
    auto* fxGrid = new QGridLayout(fxBox);

    m_fxPathEdit = new QLineEdit(fxBox);
    m_fxPathEdit->setPlaceholderText(QStringLiteral("Select compiled .ogfx plugin"));
    auto* fxBrowseBtn = new QPushButton(QStringLiteral("Browse..."), fxBox);
    connect(fxBrowseBtn, &QPushButton::clicked, this, &MainWindow::onBrowseUserFx);

    m_fxSlotSpin = new QSpinBox(fxBox);
    m_fxSlotSpin->setRange(0, 7);
    m_fxSlotSpin->setValue(0);

    m_fxCatCombo = new QComboBox(fxBox);
    m_fxCatCombo->addItems({
        QStringLiteral("pre"), QStringLiteral("wah"), QStringLiteral("dst"),
        QStringLiteral("amp"), QStringLiteral("nr"), QStringLiteral("cab"),
        QStringLiteral("eq"), QStringLiteral("mod"), QStringLiteral("dly"),
        QStringLiteral("rvb"), QStringLiteral("vol"), QStringLiteral("other")
    });
    m_fxCatCombo->setCurrentText(QStringLiteral("dst"));

    m_fxChainSpin = new QSpinBox(fxBox);
    m_fxChainSpin->setRange(1, 12);
    m_fxChainSpin->setValue(3);

    auto* fxUploadBtn = new QPushButton(QStringLiteral("Upload .ogfx"), fxBox);
    fxUploadBtn->setObjectName(QStringLiteral("accentBtn"));
    auto* fxListBtn = new QPushButton(QStringLiteral("List FX"), fxBox);
    auto* fxClassifyBtn = new QPushButton(QStringLiteral("Re-Classify"), fxBox);
    auto* fxAssignBtn = new QPushButton(QStringLiteral("Assign"), fxBox);
    auto* fxDeleteBtn = new QPushButton(QStringLiteral("Delete"), fxBox);
    fxDeleteBtn->setObjectName(QStringLiteral("dangerBtn"));
    m_actionButtons << fxUploadBtn << fxListBtn << fxClassifyBtn << fxAssignBtn << fxDeleteBtn;

    connect(fxUploadBtn, &QPushButton::clicked, this, [this]() {
        const QString path = m_fxPathEdit->text().trimmed();
        if (path.isEmpty()) {
            QMessageBox::warning(this, QStringLiteral("No Plugin Selected"), QStringLiteral("Choose an .ogfx file first."));
            return;
        }
        runCli({
            QStringLiteral("--upload-fx"), path,
            QStringLiteral("--slot"), QString::number(m_fxSlotSpin->value()),
            QStringLiteral("--category"), m_fxCatCombo->currentText()
        });
    });
    connect(fxListBtn, &QPushButton::clicked, this, [this]() {
        runCli({QStringLiteral("--list-fx")});
    });
    connect(fxClassifyBtn, &QPushButton::clicked, this, [this]() {
        runCli({
            QStringLiteral("--classify-fx"),
            QString::number(m_fxSlotSpin->value()),
            m_fxCatCombo->currentText()
        });
    });
    connect(fxAssignBtn, &QPushButton::clicked, this, [this]() {
        runCli({
            QStringLiteral("--assign-fx"),
            QString::number(m_fxSlotSpin->value()),
            QString::number(m_fxChainSpin->value())
        });
    });
    connect(fxDeleteBtn, &QPushButton::clicked, this, [this]() {
        runCli({
            QStringLiteral("--delete-fx"),
            QString::number(m_fxSlotSpin->value())
        });
    });

    fxGrid->addWidget(new QLabel(QStringLiteral("Plugin File:"), fxBox), 0, 0);
    fxGrid->addWidget(m_fxPathEdit, 0, 1, 1, 3);
    fxGrid->addWidget(fxBrowseBtn, 0, 4);
    fxGrid->addWidget(new QLabel(QStringLiteral("Slot (0..7):"), fxBox), 1, 0);
    fxGrid->addWidget(m_fxSlotSpin, 1, 1);
    fxGrid->addWidget(new QLabel(QStringLiteral("Category:"), fxBox), 1, 2);
    fxGrid->addWidget(m_fxCatCombo, 1, 3);
    fxGrid->addWidget(new QLabel(QStringLiteral("Chain (1..12):"), fxBox), 1, 4);
    fxGrid->addWidget(m_fxChainSpin, 1, 5);
    fxGrid->addWidget(fxUploadBtn, 2, 0);
    fxGrid->addWidget(fxListBtn, 2, 1);
    fxGrid->addWidget(fxClassifyBtn, 2, 2);
    fxGrid->addWidget(fxAssignBtn, 2, 3);
    fxGrid->addWidget(fxDeleteBtn, 2, 4);
    layout->addWidget(fxBox);

    layout->addStretch();
    return w;
}

QWidget* MainWindow::buildFirmwareTab() {
    auto* w = new QWidget();
    auto* layout = new QVBoxLayout(w);
    layout->setContentsMargins(14, 14, 14, 14);
    layout->setSpacing(12);

    auto* fileBox = new QGroupBox(QStringLiteral("HTFW Firmware Image (.bin)"), w);
    auto* fileRow = new QHBoxLayout(fileBox);
    m_fwPathEdit = new QLineEdit(fileBox);
    m_fwPathEdit->setPlaceholderText(QStringLiteral("Select OpenGP150-FW-*.bin"));
    auto* browseBtn = new QPushButton(QStringLiteral("Browse..."), fileBox);
    connect(browseBtn, &QPushButton::clicked, this, &MainWindow::onBrowseFirmware);
    fileRow->addWidget(m_fwPathEdit, 1);
    fileRow->addWidget(browseBtn);
    layout->addWidget(fileBox);

    auto* optBox = new QGroupBox(QStringLiteral("Safety-Gated Flashing"), w);
    auto* optLayout = new QVBoxLayout(optBox);
    m_fwVirtualCheck = new QCheckBox(QStringLiteral("Virtual Dry-Run (--virtual — no hardware writes)"), optBox);
    optLayout->addWidget(m_fwVirtualCheck);

    auto* btnRow = new QHBoxLayout();
    auto* verifyBtn = new QPushButton(QStringLiteral("1. Verify Firmware (--verify-fw)"), optBox);
    auto* flashBtn = new QPushButton(QStringLiteral("2. Verify & Flash Firmware"), optBox);
    flashBtn->setObjectName(QStringLiteral("accentBtn"));
    m_actionButtons << verifyBtn << flashBtn;
    connect(verifyBtn, &QPushButton::clicked, this, &MainWindow::onVerifyFirmware);
    connect(flashBtn, &QPushButton::clicked, this, &MainWindow::onFlashFirmware);
    btnRow->addWidget(verifyBtn);
    btnRow->addWidget(flashBtn);
    btnRow->addStretch();
    optLayout->addLayout(btnRow);

    m_fwVerifyLabel = new QLabel(QStringLiteral("Status: No image verified yet."), optBox);
    m_fwVerifyLabel->setObjectName(QStringLiteral("mutedLabel"));
    optLayout->addWidget(m_fwVerifyLabel);
    layout->addWidget(optBox);

    auto* safetyNote = new QLabel(
        QStringLiteral("Hardware Safety Gate: Clicking 'Verify & Flash Firmware' always runs "
                       "'opengp150 --verify-fw <bin>' first and refuses to flash unless output "
                       "explicitly confirms 'SAFE FOR PHYSICAL GP-150 HARDWARE'."),
        w);
    safetyNote->setObjectName(QStringLiteral("mutedLabel"));
    safetyNote->setWordWrap(true);
    layout->addWidget(safetyNote);
    layout->addStretch();
    return w;
}

QWidget* MainWindow::buildEmulatorTab() {
    auto* w = new QWidget();
    auto* layout = new QVBoxLayout(w);
    layout->setContentsMargins(14, 14, 14, 14);
    layout->setSpacing(10);

    auto* ctrlRow = new QHBoxLayout();
    ctrlRow->addWidget(new QLabel(QStringLiteral("LCD Screen:"), w));
    m_emuScreenCombo = new QComboBox(w);
    m_emuScreenCombo->addItems({
        QStringLiteral("home"),
        QStringLiteral("stomp"),
        QStringLiteral("params"),
        QStringLiteral("chain"),
        QStringLiteral("global"),
        QStringLiteral("setlist"),
        QStringLiteral("rhythm"),
        QStringLiteral("looper"),
        QStringLiteral("tuner"),
        QStringLiteral("autotrim")
    });
    ctrlRow->addWidget(m_emuScreenCombo);

    auto* renderBtn = new QPushButton(QStringLiteral("Render Preview"), w);
    renderBtn->setObjectName(QStringLiteral("accentBtn"));
    m_actionButtons.append(renderBtn);
    connect(renderBtn, &QPushButton::clicked, this, &MainWindow::onRenderEmuPreview);
    ctrlRow->addWidget(renderBtn);

    m_emuSaveBtn = new QPushButton(QStringLiteral("Save PNG As..."), w);
    m_emuSaveBtn->setEnabled(false);
    connect(m_emuSaveBtn, &QPushButton::clicked, this, &MainWindow::onSaveEmuPreview);
    ctrlRow->addWidget(m_emuSaveBtn);

    auto* liveBtn = new QPushButton(QStringLiteral("Launch Interactive Emulator"), w);
    liveBtn->setEnabled(!m_cliPath.isEmpty());
    connect(liveBtn, &QPushButton::clicked, this, &MainWindow::onLaunchEmulator);
    ctrlRow->addWidget(liveBtn);
    ctrlRow->addStretch();
    layout->addLayout(ctrlRow);

    m_emuPreviewLabel = new QLabel(QStringLiteral("Select a screen and click 'Render Preview' to capture the 1:1 GP-150 LCD."), w);
    m_emuPreviewLabel->setAlignment(Qt::AlignCenter);
    m_emuPreviewLabel->setMinimumHeight(380);
    m_emuPreviewLabel->setStyleSheet(QStringLiteral("background-color: #090B0E; border: 1px solid #2A3140; border-radius: 6px; color: #9CA3AF;"));
    layout->addWidget(m_emuPreviewLabel, 1);

    return w;
}

QWidget* MainWindow::buildSystemTab() {
    auto* w = new QWidget();
    auto* layout = new QVBoxLayout(w);
    layout->setContentsMargins(14, 14, 14, 14);
    layout->setSpacing(12);

    auto* banner = new QLabel(
        QStringLiteral("WARNING: Factory Reset immediately erases selected settings on the connected GP-150 "
                       "without firmware downgrade. Always back up presets, IRs, and NAM captures first."),
        w);
    banner->setObjectName(QStringLiteral("dangerBanner"));
    banner->setWordWrap(true);
    layout->addWidget(banner);

    auto* resetBox = new QGroupBox(QStringLiteral("Factory Reset Scopes"), w);
    auto* resetLayout = new QVBoxLayout(resetBox);

    auto addScopeRow = [&](const QString& label, const QString& desc, const QString& scope) {
        auto* row = new QHBoxLayout();
        auto* lbl = new QLabel(desc, resetBox);
        lbl->setObjectName(QStringLiteral("mutedLabel"));
        lbl->setWordWrap(true);
        auto* btn = new QPushButton(label, resetBox);
        btn->setObjectName(QStringLiteral("dangerBtn"));
        btn->setMinimumWidth(220);
        m_actionButtons.append(btn);
        connect(btn, &QPushButton::clicked, this, [this, scope]() { onFactoryReset(scope); });
        row->addWidget(btn);
        row->addWidget(lbl, 1);
        resetLayout->addLayout(row);
    };

    addScopeRow(QStringLiteral("Reset Global Settings"),
                QStringLiteral("Restores I/O, MIDI, Display, CPU mode, and EXP calibration to defaults (keeps presets/IRs/NAMs)."),
                QStringLiteral("global"));
    addScopeRow(QStringLiteral("Reset Presets & Patches"),
                QStringLiteral("Restores all 99 preset slots and scenes to factory defaults (keeps global settings)."),
                QStringLiteral("patches"));
    addScopeRow(QStringLiteral("FULL Factory Reset (All)"),
                QStringLiteral("Clears global settings, all presets, scenes, setlists, and user IR/NAM asset banks."),
                QStringLiteral("all"));

    layout->addWidget(resetBox);
    layout->addStretch();
    return w;
}

QWidget* MainWindow::buildConsoleTab() {
    auto* w = new QWidget();
    auto* layout = new QVBoxLayout(w);
    layout->setContentsMargins(12, 12, 12, 12);
    layout->setSpacing(8);

    m_logView = new QPlainTextEdit(w);
    m_logView->setReadOnly(true);
    layout->addWidget(m_logView, 1);

    auto* row = new QHBoxLayout();
    auto* clearBtn = new QPushButton(QStringLiteral("Clear Log"), w);
    connect(clearBtn, &QPushButton::clicked, m_logView, &QPlainTextEdit::clear);
    row->addWidget(clearBtn);
    row->addStretch();
    layout->addLayout(row);
    return w;
}

void MainWindow::onRefreshHardware() {
    runCli({QStringLiteral("--ports")}, false, [this](int, const QString&) {
        runCli({QStringLiteral("--audio-diag")}, true);
    });
}

void MainWindow::onLaunchSuite() {
    if (m_suitePath.isEmpty()) {
        QMessageBox::warning(this, QStringLiteral("Rig Editor Not Found"),
                             QStringLiteral("Could not locate 'gp150-suite'. Place it beside opengp150-qt or on PATH."));
        return;
    }
    appendLog(QStringLiteral("$ %1 (detached)\n").arg(m_suitePath));
    QProcess::startDetached(m_suitePath, {});
}

void MainWindow::onLaunchEmulator() {
    if (m_cliPath.isEmpty()) {
        QMessageBox::warning(this, QStringLiteral("CLI Not Found"),
                             QStringLiteral("Could not locate 'opengp150'. Place it beside opengp150-qt or on PATH."));
        return;
    }
    appendLog(QStringLiteral("$ %1 --emulator (detached)\n").arg(m_cliPath));
    QProcess::startDetached(m_cliPath, {QStringLiteral("--emulator")});
}

void MainWindow::onProbePreset() {
    runCli({QStringLiteral("--probe"), QString::number(m_probeSlotSpin->value())});
}

void MainWindow::onSendRawMidi() {
    const QStringList tokens = m_rawMidiEdit->text().trimmed().split(QLatin1Char(' '), Qt::SkipEmptyParts);
    if (tokens.isEmpty()) {
        return;
    }
    QStringList args{QStringLiteral("--send-midi")};
    args.append(tokens);
    runCli(args);
}

void MainWindow::onBrowseFirmware() {
    const QString path = QFileDialog::getOpenFileName(
        this, QStringLiteral("Select OpenGP150 Firmware (.bin)"),
        QDir::homePath(), QStringLiteral("Firmware Images (*.bin);;All Files (*)"));
    if (!path.isEmpty()) {
        m_fwPathEdit->setText(path);
        m_fwVerifyLabel->setText(QStringLiteral("Status: Ready to verify %1").arg(QFileInfo(path).fileName()));
    }
}

void MainWindow::onBrowseUserFx() {
    const QString path = QFileDialog::getOpenFileName(
        this, QStringLiteral("Select Custom Effect Plugin (.ogfx)"),
        QDir::homePath(), QStringLiteral("OpenGP150 FX Plugins (*.ogfx);;All Files (*)"));
    if (!path.isEmpty()) {
        m_fxPathEdit->setText(path);
    }
}

void MainWindow::onVerifyFirmware() {
    const QString bin = m_fwPathEdit->text().trimmed();
    if (bin.isEmpty()) {
        QMessageBox::information(this, QStringLiteral("Select Firmware"),
                                 QStringLiteral("Choose an OpenGP150-FW-*.bin file first."));
        return;
    }
    runCli({QStringLiteral("--verify-fw"), bin}, false, [this](int code, const QString& out) {
        const bool safe = (code == 0) && out.contains(QStringLiteral("SAFE FOR PHYSICAL GP-150 HARDWARE"));
        m_fwVerifyLabel->setText(
            safe ? QStringLiteral("Status: SAFE FOR PHYSICAL GP-150 HARDWARE")
                 : QStringLiteral("Status: VERIFICATION FAILED (do NOT flash)"));
        m_fwVerifyLabel->setStyleSheet(safe ? QStringLiteral("color: #34D399; font-weight: 600;")
                                            : QStringLiteral("color: #EF4444; font-weight: 600;"));
    });
}

void MainWindow::onFlashFirmware() {
    const QString bin = m_fwPathEdit->text().trimmed();
    if (bin.isEmpty()) {
        QMessageBox::information(this, QStringLiteral("Select Firmware"),
                                 QStringLiteral("Choose an OpenGP150-FW-*.bin file first."));
        return;
    }
    const bool virt = m_fwVirtualCheck->isChecked();
    runCli({QStringLiteral("--verify-fw"), bin}, false, [this, bin, virt](int code, const QString& out) {
        const bool safe = (code == 0) && out.contains(QStringLiteral("SAFE FOR PHYSICAL GP-150 HARDWARE"));
        if (!safe) {
            m_fwVerifyLabel->setText(QStringLiteral("Status: BLOCKED — failed safety verification"));
            m_fwVerifyLabel->setStyleSheet(QStringLiteral("color: #EF4444; font-weight: 600;"));
            QMessageBox::critical(this, QStringLiteral("Firmware Rejected"),
                                  QStringLiteral("Pre-flash verification failed. Flashing was aborted."));
            return;
        }
        m_fwVerifyLabel->setText(QStringLiteral("Status: SAFE FOR PHYSICAL GP-150 HARDWARE"));
        m_fwVerifyLabel->setStyleSheet(QStringLiteral("color: #34D399; font-weight: 600;"));
        if (!virt) {
            const auto ans = QMessageBox::warning(
                this, QStringLiteral("Confirm Live Firmware Flash"),
                QStringLiteral("Verified safe.\n\nFlash '%1' to the connected GP-150 now?\nDo not unplug USB-C during flashing.")
                    .arg(QFileInfo(bin).fileName()),
                QMessageBox::Yes | QMessageBox::Cancel, QMessageBox::Cancel);
            if (ans != QMessageBox::Yes) {
                return;
            }
        }
        QStringList args{QStringLiteral("--flash-fw"), bin};
        if (virt) {
            args.append(QStringLiteral("--virtual"));
        }
        runCli(args, false);
    });
}

void MainWindow::onRenderEmuPreview() {
    if (!m_tempDir.isValid()) {
        QMessageBox::warning(this, QStringLiteral("Temp Dir Error"),
                             QStringLiteral("Unable to create temporary directory for emulator preview."));
        return;
    }
    const QString screen = m_emuScreenCombo->currentText();
    const QString outPath = m_tempDir.filePath(QStringLiteral("emu_%1.png").arg(screen));
    runCli({QStringLiteral("--emu-snapshot"), screen, outPath}, false,
           [this, outPath, screen](int code, const QString&) {
               if (code != 0) {
                   m_emuPreviewLabel->setText(QStringLiteral("Failed to render '%1' (see Console Log).").arg(screen));
                   return;
               }
               QPixmap pix(outPath);
               if (pix.isNull()) {
                   m_emuPreviewLabel->setText(QStringLiteral("Rendered PNG could not be loaded: %1").arg(outPath));
                   return;
               }
               m_lastPreviewPng = outPath;
               m_emuSaveBtn->setEnabled(true);
               const QSize target = m_emuPreviewLabel->size().boundedTo(QSize(640, 480));
               m_emuPreviewLabel->setPixmap(pix.scaled(
                   target.width() > 320 ? target : QSize(640, 480),
                   Qt::KeepAspectRatio, Qt::FastTransformation));
           });
}

void MainWindow::onSaveEmuPreview() {
    if (m_lastPreviewPng.isEmpty() || !QFileInfo::exists(m_lastPreviewPng)) {
        return;
    }
    const QString screen = m_emuScreenCombo->currentText();
    const QString dst = QFileDialog::getSaveFileName(
        this, QStringLiteral("Save Emulator Screenshot"),
        QDir::homePath() + QStringLiteral("/gp150_lcd_%1.png").arg(screen),
        QStringLiteral("PNG Images (*.png)"));
    if (dst.isEmpty()) {
        return;
    }
    QFile::remove(dst);
    if (QFile::copy(m_lastPreviewPng, dst)) {
        statusBar()->showMessage(QStringLiteral("Saved screenshot: %1").arg(dst));
    } else {
        QMessageBox::warning(this, QStringLiteral("Save Failed"),
                             QStringLiteral("Could not write PNG to %1").arg(dst));
    }
}

void MainWindow::onFactoryReset(const QString& scope) {
    const auto ans = QMessageBox::warning(
        this, QStringLiteral("Confirm Factory Reset (%1)").arg(scope.toUpper()),
        QStringLiteral("Run 'opengp150 --factory-reset %1' on the connected GP-150?\n\n"
                       "This cannot be undone.").arg(scope),
        QMessageBox::Yes | QMessageBox::Cancel, QMessageBox::Cancel);
    if (ans != QMessageBox::Yes) {
        return;
    }
    runCli({QStringLiteral("--factory-reset"), scope}, true);
}

void MainWindow::runCli(const QStringList& args,
                        bool allowBle,
                        std::function<void(int, const QString&)> onDone) {
    if (m_cliPath.isEmpty()) {
        QMessageBox::warning(this, QStringLiteral("CLI Not Found"),
                             QStringLiteral("Could not locate 'opengp150'. Place it beside opengp150-qt or on PATH."));
        return;
    }
    if (m_proc->state() != QProcess::NotRunning) {
        statusBar()->showMessage(QStringLiteral("Another command is running — please wait..."));
        return;
    }
    QStringList finalArgs;
    if (allowBle && m_bleCheck && m_bleCheck->isChecked()) {
        finalArgs.append(QStringLiteral("--ble"));
    }
    finalArgs.append(args);

    m_procStdoutBuf.clear();
    m_onProcDone = std::move(onDone);
    appendLog(QStringLiteral("\n$ %1 %2\n").arg(m_cliPath, finalArgs.join(QLatin1Char(' '))));
    setBusy(true);
    m_proc->start(m_cliPath, finalArgs);
}

void MainWindow::onProcStdout() {
    const QString chunk = QString::fromUtf8(m_proc->readAllStandardOutput());
    m_procStdoutBuf.append(chunk);
    appendLog(chunk);
}

void MainWindow::onProcStderr() {
    const QString chunk = QString::fromUtf8(m_proc->readAllStandardError());
    appendLog(chunk);
}

void MainWindow::onProcFinished(int exitCode) {
    setBusy(false);
    appendLog(QStringLiteral("[exit %1]\n").arg(exitCode));
    statusBar()->showMessage(QStringLiteral("Command finished (exit %1)").arg(exitCode));
    auto cb = std::move(m_onProcDone);
    m_onProcDone = {};
    const QString outCopy = m_procStdoutBuf;
    if (cb) {
        cb(exitCode, outCopy);
    }
}

void MainWindow::appendLog(const QString& text) {
    if (!m_logView) {
        return;
    }
    m_logView->moveCursor(QTextCursor::End);
    m_logView->insertPlainText(text);
    m_logView->moveCursor(QTextCursor::End);
}

void MainWindow::setBusy(bool busy) {
    for (QPushButton* btn : m_actionButtons) {
        btn->setEnabled(!busy);
    }
}
