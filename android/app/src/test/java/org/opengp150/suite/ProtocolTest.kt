// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite.protocol

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ProtocolTest {
    @Test
    fun usbFxLoopModeAndCatalogMatchFirmware() {
        val wire = GlobalSettings(usbMode = 3).encode()
        assertEquals(3, wire[6].toInt())
        assertEquals(3, GlobalSettings.decode(wire)?.usbMode)
        val category = BlockCatalog.CAT_USB_FX_LOOP
        val id = BlockCatalog.effectIdForModel(category, 0)
        assertEquals(0xE40D0001L, id)
        assertEquals(category, BlockCatalog.categoryFromId(0, id))
        val specs = BlockCatalog.paramSpecs(0, id)
        assertEquals(2, specs.size)
        assertEquals("Send", specs[0].label)
        assertEquals("Return", specs[1].label)
        assertEquals(-30f, specs[0].min, 0.001f)
        assertEquals(12f, specs[1].max, 0.001f)
    }

    @Test
    fun trrsMicSettingsRoundtripAndLegacyCompat() {
        // Explicit 0% encodes as 1 so legacy byte 0 decodes to default 80%.
        val g0 = GlobalSettings(
            trrsMicEnabled = true,
            trrsMicVol = 0,
            trrsMicRoute = GlobalSettings.TRRS_MIC_ROUTE_USB_34,
        )
        val w0 = g0.encode()
        assertEquals(91, w0.size)
        assertEquals(1, w0[77].toInt() and 0xFF)
        assertEquals(1, w0[78].toInt() and 0xFF)
        assertEquals(2, w0[79].toInt() and 0xFF)
        val d0 = GlobalSettings.decode(w0)
        assertNotNull(d0)
        assertTrue(d0!!.trrsMicEnabled)
        assertEquals(0, d0.trrsMicVol)
        assertEquals(GlobalSettings.TRRS_MIC_ROUTE_USB_34, d0.trrsMicRoute)

        // All 3 routes and 100% volume round-trip.
        for (route in 0..2) {
            val g = GlobalSettings(trrsMicEnabled = (route != 1), trrsMicVol = 100, trrsMicRoute = route)
            val w = g.encode()
            assertEquals(101, w[78].toInt() and 0xFF)
            assertEquals(g, GlobalSettings.decode(w))
        }

        // Legacy byte 0 at index 78 -> default 80%; truncated 77-byte payload -> safe defaults.
        val legacy = GlobalSettings().encode()
        legacy[77] = 0
        legacy[78] = 0
        legacy[79] = 0
        val dLegacy = GlobalSettings.decode(legacy)
        assertNotNull(dLegacy)
        assertFalse(dLegacy!!.trrsMicEnabled)
        assertEquals(80, dLegacy.trrsMicVol)
        assertEquals(GlobalSettings.TRRS_MIC_ROUTE_PHONE_CAM, dLegacy.trrsMicRoute)

        val dTrunc = GlobalSettings.decode(legacy.copyOfRange(0, 77))
        assertNotNull(dTrunc)
        assertFalse(dTrunc!!.trrsMicEnabled)
        assertEquals(80, dTrunc.trrsMicVol)
        assertEquals(GlobalSettings.TRRS_MIC_ROUTE_PHONE_CAM, dTrunc.trrsMicRoute)
        assertEquals(GlobalSettings.STARTUP_VIEW_RIG_VIEW, dTrunc.startupView)
        assertEquals(GlobalSettings.DEFAULT_FSSD_QUICK_KNOBS, dTrunc.fssdQuickKnobs)
        assertEquals(GlobalSettings.DEFAULT_HOME_QUICK_KNOBS, dTrunc.homeQuickKnobs)
    }

    @Test
    fun startupViewTelemetrySceneAndSceneSyncEventContract() {
        // Default startup_view = 0 (Rig View); 1 = Simplified; WIRE_LEN = 87
        assertEquals(0, GlobalSettings.STARTUP_VIEW_RIG_VIEW)
        assertEquals(1, GlobalSettings.STARTUP_VIEW_SIMPLIFIED)
        assertEquals(20, GlobalSettings.QUICK_KNOB_NAMES.size)
        val simp = GlobalSettings(
            startupView = GlobalSettings.STARTUP_VIEW_SIMPLIFIED,
            fssdQuickKnobs = listOf(4, 9, 11),
            homeQuickKnobs = listOf(17, 18, 19),
        )
        val wire87 = simp.encode()
        assertEquals(91, wire87.size)
        assertEquals(1, wire87[80].toInt() and 0xFF)
        assertEquals(listOf(5, 10, 12), listOf(wire87[81].toInt(), wire87[82].toInt(), wire87[83].toInt()))
        assertEquals(listOf(18, 19, 20), listOf(wire87[84].toInt(), wire87[85].toInt(), wire87[86].toInt()))
        val dec87 = GlobalSettings.decode(wire87)!!
        assertEquals(GlobalSettings.STARTUP_VIEW_SIMPLIFIED, dec87.startupView)
        assertEquals(listOf(4, 9, 11), dec87.fssdQuickKnobs)
        assertEquals(listOf(17, 18, 19), dec87.homeQuickKnobs)

        // Legacy 80 B payload defaults startup_view to 0 (Rig View) and knobs to defaults
        val dec80 = GlobalSettings.decode(wire87.copyOfRange(0, 80))!!
        assertEquals(GlobalSettings.STARTUP_VIEW_RIG_VIEW, dec80.startupView)
        assertEquals(GlobalSettings.DEFAULT_FSSD_QUICK_KNOBS, dec80.fssdQuickKnobs)
        assertEquals(GlobalSettings.DEFAULT_HOME_QUICK_KNOBS, dec80.homeQuickKnobs)

        // Legacy 81 B payload keeps startup_view and defaults quick knobs
        val dec81 = GlobalSettings.decode(wire87.copyOfRange(0, 81))!!
        assertEquals(GlobalSettings.STARTUP_VIEW_SIMPLIFIED, dec81.startupView)
        assertEquals(GlobalSettings.DEFAULT_FSSD_QUICK_KNOBS, dec81.fssdQuickKnobs)
        assertEquals(GlobalSettings.DEFAULT_HOME_QUICK_KNOBS, dec81.homeQuickKnobs)

        // CustomTelemetry 40-byte extension carries active_scene + scene_valid
        val tel40 = ByteArray(40)
        tel40[20] = 5; tel40[21] = 0 // activeSlot = 5
        tel40[22] = 0b0101_0101; tel40[23] = 0x03 // 12-bit mask = 0x0355
        tel40[27] = 100 // 50.0% DSP
        tel40[38] = 2 // activeScene = S3 (idx 2)
        tel40[39] = 1 // sceneValid = true
        val dec40 = TelemetrySnapshot.decode(tel40)
        assertNotNull(dec40)
        assertEquals(5, dec40!!.activeSlot)
        assertEquals(0x0355, dec40.activeBlocksMask)
        assertEquals(2, dec40.activeScene)
        assertTrue(dec40.sceneValid)

        val dec38 = TelemetrySnapshot.decode(tel40.copyOfRange(0, 38))
        assertNotNull(dec38)
        assertEquals(0, dec38!!.activeScene)
        assertFalse(dec38.sceneValid)

        // Unsolicited SceneSyncEvent (CMD_CUSTOM_SCENE_SYNC = 0x330E1)
        assertEquals(0x330E1, ProtocolConst.CMD_CUSTOM_SCENE_SYNC)
        val evBytes = byteArrayOf(
            1, // version
            2, // active_scene (S3)
            7, 0, // active_slot = 7
            0x25, 0x02, // bypass_mask = 0x0225
            0x03, // flags: hasModelOverrides + presetDirty
            1, // override_count = 1
            4, 2, 0x64, 0x01, // slot=4, param=2, value_tenths=356 (35.6)
        )
        val ev = SceneSyncEvent.decode(evBytes)
        assertNotNull(ev)
        assertEquals(2, ev!!.activeScene)
        assertEquals(7, ev.activeSlot)
        assertEquals(0x0225, ev.bypassMask)
        assertTrue(ev.hasModelOverrides)
        assertTrue(ev.presetDirty)
        assertEquals(1, ev.overrides.size)
        assertEquals(4, ev.overrides[0].slot)
        assertEquals(2, ev.overrides[0].param)
        assertEquals(35.6f, ev.overrides[0].value, 1e-4f)
    }

    @Test
    fun directQuickKnobIdsAndCustomLcdLayout223ByteContract() {
        // Direct slot+param encoding/decoding (20..235)
        assertEquals(20, GlobalSettings.QK_DIRECT_BASE)
        assertEquals(235, GlobalSettings.QK_DIRECT_MAX)
        assertEquals(2, GlobalSettings.STARTUP_VIEW_CUSTOM)
        assertEquals(0x330E0, ProtocolConst.CMD_CUSTOM_LCD_LAYOUT)

        for (slot in 0 until 12) {
            for (p in 0 until 18) {
                val id = GlobalSettings.encodeSlotParam(slot, p)
                assertTrue(GlobalSettings.isValidQuickKnobId(id))
                assertEquals(slot to p, GlobalSettings.decodeSlotParam(id))
            }
        }
        assertEquals(null, GlobalSettings.decodeSlotParam(19))
        assertEquals(null, GlobalSettings.decodeSlotParam(236))

        // GlobalSettings round-trip with startupView=2 (Custom) and direct knob IDs
        val g = GlobalSettings(
            startupView = GlobalSettings.STARTUP_VIEW_CUSTOM,
            fssdQuickKnobs = listOf(GlobalSettings.encodeSlotParam(4, 1), 2, GlobalSettings.encodeSlotParam(9, 0)),
            homeQuickKnobs = listOf(GlobalSettings.encodeSlotParam(11, 17), 0, 14),
        )
        val wire = g.encode()
        assertEquals(91, wire.size)
        val dec = GlobalSettings.decode(wire)!!
        assertEquals(GlobalSettings.STARTUP_VIEW_CUSTOM, dec.startupView)
        assertEquals(g.fssdQuickKnobs, dec.fssdQuickKnobs)
        assertEquals(g.homeQuickKnobs, dec.homeQuickKnobs)

        // CustomLcdLayout OGL3 (256 B) encode/decode/CRC validation + 18 kinds + 7 neutral templates
        assertEquals(256, CustomLcdLayout.WIRE_LEN)
        assertEquals(252, CustomLcdLayout.V2_WIRE_LEN)
        assertEquals(223, CustomLcdLayout.V1_WIRE_LEN)
        assertEquals(18, LcdWidgetKind.entries.size)
        assertEquals(7, CustomLcdLayout.TEMPLATE_NAMES.size)
        assertEquals(
            listOf("Compact 3-Knob", "Block Matrix", "FX Chain Grid", "Classic Rig", "Stage Deck", "Big Stage", "Blank Canvas"),
            CustomLcdLayout.TEMPLATE_NAMES,
        )
        for (sid in 0 until CustomLcdLayout.SCREEN_COUNT) {
            for (tIdx in 0 until CustomLcdLayout.TEMPLATE_NAMES.size) {
                val tmpl = CustomLcdLayout.factoryTemplate(tIdx, sid)
                val bytes = tmpl.encode()
                assertEquals(256, bytes.size)
                assertEquals('O'.code.toByte(), bytes[0])
                assertEquals('G'.code.toByte(), bytes[1])
                assertEquals('L'.code.toByte(), bytes[2])
                assertEquals('3'.code.toByte(), bytes[3])
                assertEquals(3, bytes[4].toInt() and 0xFF)
                assertEquals(sid, bytes[5].toInt() and 0xFF)
                val decoded = CustomLcdLayout.decode(bytes)
                assertNotNull(decoded)
                assertEquals(tmpl, decoded)
                assertEquals(CustomLcdLayout.DEFAULT_BTN_MAP, decoded!!.btnMap)

                // Corrupted CRC must be rejected
                val bad = bytes.copyOf()
                bad[10] = (bad[10].toInt() xor 0xFF).toByte()
                assertEquals(null, CustomLcdLayout.decode(bad))
            }
        }

        // OGL3 btn_map round-trip + legacy OGL2 (252 B) backward-compatible decode
        val mappedLayout = CustomLcdLayout(
            screenId = 1,
            btnMap = listOf(
                CustomBtnAction.OriginalView.code,
                CustomBtnAction.Tuner.code,
                CustomBtnAction.CustomPagePrev.code,
                CustomBtnAction.Looper.code,
            ),
        )
        val mappedDec = CustomLcdLayout.decode(mappedLayout.encode())
        assertNotNull(mappedDec)
        assertEquals(mappedLayout.btnMap, mappedDec!!.btnMap)

        val v2 = ByteArray(CustomLcdLayout.V2_WIRE_LEN)
        v2[0] = 'O'.code.toByte(); v2[1] = 'G'.code.toByte(); v2[2] = 'L'.code.toByte(); v2[3] = '2'.code.toByte()
        v2[4] = 2; v2[5] = 2; v2[6] = CustomLcdLayout.FLAG_SCREEN_ENABLED.toByte()
        v2[7] = 0x42; v2[8] = 0x08; v2[9] = 0x3D; v2[10] = 0x05
        v2[11] = 2; v2[12] = 0; v2[13] = 1
        "LEG_V2".toByteArray(Charsets.US_ASCII).copyInto(v2, 14)
        v2[30] = 0
        val v2Crc = Crc.crc16Modbus(v2, 0, CustomLcdLayout.V2_WIRE_LEN - 2)
        v2[CustomLcdLayout.V2_WIRE_LEN - 2] = (v2Crc and 0xFF).toByte()
        v2[CustomLcdLayout.V2_WIRE_LEN - 1] = ((v2Crc ushr 8) and 0xFF).toByte()
        val v2Dec = CustomLcdLayout.decode(v2)
        assertNotNull(v2Dec)
        assertEquals(2, v2Dec!!.screenId)
        assertEquals("LEG_V2", v2Dec.customBanner)
        assertEquals(CustomLcdLayout.DEFAULT_BTN_MAP, v2Dec.btnMap)

        // FS A+B hold mode round-trip + legacy 87 B fallback + Simplified|Original|Custom view order
        assertEquals(GlobalSettings.FS_AB_HOLD_DIRECT_LOOPER, GlobalSettings().fsAbHoldMode)
        val cycleGs = GlobalSettings(fsAbHoldMode = GlobalSettings.FS_AB_HOLD_CYCLE_MODES)
        val cycleWire = cycleGs.encode()
        assertEquals(91, cycleWire.size)
        assertEquals(1, cycleWire[87].toInt() and 0xFF)
        assertEquals(GlobalSettings.FS_AB_HOLD_CYCLE_MODES, GlobalSettings.decode(cycleWire)!!.fsAbHoldMode)
        assertEquals(GlobalSettings.FS_AB_HOLD_DIRECT_LOOPER, GlobalSettings.decode(cycleWire.copyOfRange(0, 87))!!.fsAbHoldMode)
        assertEquals(listOf(1, 0, 2), GlobalSettings.VIEW_MODE_CYCLE_ORDER)
        assertEquals(
            listOf("Simplified", "Original", "Custom"),
            GlobalSettings.VIEW_MODE_CYCLE_ORDER.map { GlobalSettings.startupViewLabel(it) },
        )

        // OGL2 widget style/layout flags, page, zOrder, screenId, and activation flag round-trip
        val styledWidget = LcdWidget(
            kind = LcdWidgetKind.RotaryKnob,
            x = 24,
            y = 48,
            w = 72,
            h = 96,
            arg0 = 5,
            zOrder = 14,
        )
            .withStyle(colorIdx = 9, fontScale = 3, fill = true, border = false)
            .withLayoutFlags(align = 2, radius = 3, hidden = true, page = 6)
        val styledLayout = CustomLcdLayout(
            screenId = 2,
            flags = CustomLcdLayout.FLAG_SCREEN_ENABLED or CustomLcdLayout.FLAG_ACTIVATE_CUSTOM_VIEW,
            bgRgb565 = 0x1082,
            accentRgb565 = 0xF800,
            knobTargets = listOf(1, 2, 3),
            customBanner = "STOMP",
            widgets = listOf(styledWidget, LcdWidget(LcdWidgetKind.LooperMini, 4, 200, 120, 32, zOrder = 1), LcdWidget(LcdWidgetKind.ShapePrim, 0, 196, 320, 2, zOrder = 2)),
        )
        val styledDec = CustomLcdLayout.decode(styledLayout.encode())
        assertNotNull(styledDec)
        assertEquals(2, styledDec!!.screenId)
        assertTrue(styledDec.screenEnabled)
        assertTrue(styledDec.activateCustomView)
        assertEquals(styledLayout, styledDec)
        val w0 = styledDec.widgets[0]
        assertEquals(LcdWidgetKind.RotaryKnob, w0.kind)
        assertEquals(9, w0.colorIdx)
        assertEquals(3, w0.fontScale)
        assertTrue(w0.hasFill)
        assertEquals(false, w0.hasBorder)
        assertEquals(2, w0.align)
        assertEquals(3, w0.radius)
        assertTrue(w0.hidden)
        assertEquals(6, w0.page)
        assertEquals(14, w0.zOrder)

        // Legacy OGL1 (223 B) backward-compatible decode -> Screen 0 OGL2
        val v1 = ByteArray(CustomLcdLayout.V1_WIRE_LEN)
        v1[0] = 'O'.code.toByte(); v1[1] = 'G'.code.toByte(); v1[2] = 'L'.code.toByte(); v1[3] = '1'.code.toByte()
        v1[4] = 1
        v1[5] = 0x42; v1[6] = 0x08 // bgRgb565 = 0x0842
        v1[7] = 0x3D; v1[8] = 0x05 // accentRgb565 = 0x053D
        v1[9] = 2; v1[10] = 0; v1[11] = 1
        "LEGACY".toByteArray(Charsets.US_ASCII).copyInto(v1, 12)
        v1[28] = 1 // 1 widget
        v1[29] = LcdWidgetKind.PresetTitle.code.toByte()
        v1[30] = 8; v1[32] = 12; v1[34] = 200.toByte(); v1[36] = 24
        v1[38] = 2; v1[39] = 0x83.toByte()
        val v1Crc = Crc.crc16Modbus(v1, 0, CustomLcdLayout.V1_WIRE_LEN - 2)
        v1[CustomLcdLayout.V1_WIRE_LEN - 2] = (v1Crc and 0xFF).toByte()
        v1[CustomLcdLayout.V1_WIRE_LEN - 1] = ((v1Crc ushr 8) and 0xFF).toByte()
        val v1Dec = CustomLcdLayout.decode(v1)
        assertNotNull(v1Dec)
        assertEquals(0, v1Dec!!.screenId)
        assertTrue(v1Dec.screenEnabled)
        assertEquals(false, v1Dec.activateCustomView)
        assertEquals("LEGACY", v1Dec.customBanner)
        assertEquals(1, v1Dec.widgets.size)
        assertEquals(LcdWidgetKind.PresetTitle, v1Dec.widgets[0].kind)
        assertEquals(0, v1Dec.widgets[0].arg2)
        assertEquals(0, v1Dec.widgets[0].zOrder)
    }

    @Test
    fun sceneSyncEvent32OverridesAndTruncatedFlagAndDefaultStartupSimplified() {
        // Item 6: new users default to STARTUP_VIEW_SIMPLIFIED (1); legacy <81 B stays 0 (Rig View).
        assertEquals(GlobalSettings.STARTUP_VIEW_SIMPLIFIED, GlobalSettings().startupView)
        val wire80 = GlobalSettings(startupView = GlobalSettings.STARTUP_VIEW_SIMPLIFIED).encode().copyOfRange(0, 80)
        assertEquals(GlobalSettings.STARTUP_VIEW_RIG_VIEW, GlobalSettings.decode(wire80)!!.startupView)

        // Item 1: 15-NAM slot param is strictly 1..15 (15 entries, never 0..15).
        val namSpec = BlockCatalog.paramSpecs(3, BlockCatalog.effectIdForModel(3, 0)).first { it.idx == 6 }
        assertEquals(1f, namSpec.min, 1e-4f)
        assertEquals(15f, namSpec.max, 1e-4f)
        assertEquals(15, BlockCatalog.NAM_BANK)

        // Item 3: SceneSyncEvent supports up to 32 overrides (MAX_WIRE_LEN = 136) and flags bit 2 (overridesTruncated).
        assertEquals(136, SceneSyncEvent.MAX_WIRE_LEN)
        assertEquals(32, SceneSyncEvent.MAX_OVERRIDES)
        val buf = ByteArray(8 + 32 * 4)
        buf[0] = 1 // version
        buf[1] = 2 // S3
        buf[2] = 3; buf[3] = 0 // P003
        buf[4] = 0x55; buf[5] = 0x05 // bypassMask = 0x0555
        buf[6] = 0x06 // presetDirty (0x02) + overridesTruncated (0x04)
        buf[7] = 32 // override_count = 32
        for (i in 0 until 32) {
            val off = 8 + i * 4
            buf[off] = (i % 12).toByte()
            buf[off + 1] = (i % 18).toByte()
            val tenths = -120 + i * 10
            buf[off + 2] = (tenths and 0xFF).toByte()
            buf[off + 3] = ((tenths ushr 8) and 0xFF).toByte()
        }
        val dec = SceneSyncEvent.decode(buf)
        assertNotNull(dec)
        assertEquals(2, dec!!.activeScene)
        assertEquals(3, dec.activeSlot)
        assertEquals(0x0555, dec.bypassMask)
        assertTrue(dec.presetDirty)
        assertTrue(dec.overridesTruncated)
        assertEquals(32, dec.overrides.size)
        assertEquals(-12.0f, dec.overrides[0].value, 1e-4f)
        assertEquals(19.0f, dec.overrides[31].value, 1e-4f)
    }

    @Test
    fun globalSettingsRoundtripAndLegacy34ByteMigration() {
        val g = GlobalSettings(
            outputVol = 72,
            extJackMode = 2, // TRS MIDI
            midiInSource = 0, // TRS IN
            footswitchMode = 1, // Stomp
            eqEnabled = true,
            eqPost = false,
            eqLowCutHz = 80,
            eqHighCutHz = 12000,
            eqBandTypes = 1,
            eqBands = listOf(
                GlobalEqBand(120, 45, 10),
                GlobalEqBand(450, -30, 16),
                GlobalEqBand(1800, 60, 22),
                GlobalEqBand(6000, -25, 9),
            ),
            expTarget = 7, // Pitch Bend
            midiTxFeedback = false,
            midiClockSync = false,
            autoSavePreset = true,
            fineParamStep = true,
            globalCcVol = 7,
            globalCcGain = 14,
            globalCcStompMode = 85,
        )
        val wire = g.encode()
        assertEquals(91, wire.size)
        assertEquals(1, wire[61].toInt() and 0xFF)
        assertEquals(1, wire[62].toInt() and 0xFF)
        assertEquals(g, GlobalSettings.decode(wire))
        assertEquals(0, GlobalSettings().cpuMode)
        assertFalse(GlobalSettings().autoSavePreset)
        assertFalse(GlobalSettings().fineParamStep)
        assertEquals(15, BlockCatalog.NAM_BANK)
        assertFalse(BlockCatalog.formatValue(BlockCatalog.paramSpecs(3, BlockCatalog.effectIdForModel(3, 0)).first { it.idx == 6 }, 0f, 3).contains("Built-in A2 Drive"))

        // Verify midiCcProfile round-trip at wire byte 13 + Poly Drop + CAB IR Res catalog entries
        val gCustomCc = g.copy(midiCcProfile = 1)
        val wireCc = gCustomCc.encode()
        assertEquals(1, wireCc[13].toInt() and 0xFF)
        assertEquals(1, GlobalSettings.decode(wireCc)!!.midiCcProfile)
        assertEquals("Poly Drop", BlockCatalog.categoryModels(0)[4])
        assertEquals("Pitch Shift", BlockCatalog.categoryModels(0)[6])
        assertEquals("Smart Harm", BlockCatalog.categoryModels(0)[7])
        assertEquals("EXP Pitch", BlockCatalog.categoryModels(0)[8])
        assertEquals(9, BlockCatalog.categoryModels(0).size)
        assertEquals(16, BlockCatalog.categoryModels(4).size)
        val pitchSpecs = BlockCatalog.paramSpecs(0, BlockCatalog.effectIdForModel(0, 6))
        assertEquals("Poly", BlockCatalog.formatValue(pitchSpecs.first { it.idx == 4 }, 1f, 0))
        val harmSpecs = BlockCatalog.paramSpecs(0, BlockCatalog.effectIdForModel(0, 7))
        assertEquals("C", BlockCatalog.formatValue(harmSpecs.first { it.idx == 0 }, 0f, 0))
        assertEquals("Mixo", BlockCatalog.formatValue(harmSpecs.first { it.idx == 1 }, 3f, 0))
        assertEquals("+5th", BlockCatalog.formatValue(harmSpecs.first { it.idx == 2 }, 7f, 0))
        val expPitchSpecs = BlockCatalog.paramSpecs(0, BlockCatalog.effectIdForModel(0, 8))
        assertEquals("0>+24", BlockCatalog.formatValue(expPitchSpecs.first { it.idx == 3 }, 2f, 0))

        // GlobalSettings 90-byte enabledFsModes & hybridLayout round-trip + legacy 88 B fallback + >=1 guard
        val fsGs = GlobalSettings(
            setlistInCycle = false,
            enabledFsModes = 0b01010, // Stomp + Hybrid
            hybridLayout = GlobalSettings.HYBRID_LAYOUT_PRESET_FIRST,
        )
        val fsWire = fsGs.encode()
        assertEquals(91, fsWire.size)
        val fsDec = GlobalSettings.decode(fsWire)!!
        assertEquals(0b01010, fsDec.enabledFsModes)
        assertEquals(GlobalSettings.HYBRID_LAYOUT_PRESET_FIRST, fsDec.hybridLayout)
        assertEquals(3, GlobalSettings.nextEnabledFsMode(1, 0b01010))
        assertEquals(1, GlobalSettings.nextEnabledFsMode(3, 0b01010))
        // Guard against 0 mask
        assertEquals(0x01, GlobalSettings.sanitizeEnabledFsModes(0))
        // Legacy 88-byte decode falls back to 0x0F (or 0x1F if setlistInCycle)
        val leg88 = fsWire.copyOfRange(0, 88)
        assertEquals(0x0F, GlobalSettings.decode(leg88)!!.enabledFsModes)
        // adcInputMode round-trip + legacy 90 B fallback
        val adcGs = GlobalSettings(adcInputMode = GlobalSettings.ADC_INPUT_MODE_RIGHT_20DB)
        val adcWire = adcGs.encode()
        assertEquals(91, adcWire.size)
        assertEquals(GlobalSettings.ADC_INPUT_MODE_RIGHT_20DB, GlobalSettings.decode(adcWire)!!.adcInputMode)
        assertEquals(GlobalSettings.ADC_INPUT_MODE_DUAL_AUTO, GlobalSettings.decode(adcWire.copyOfRange(0, 90))!!.adcInputMode)
        // TelemetrySnapshot 44 B USB FX Loop Send/Return meters & clip flags + legacy 40 B decode
        assertEquals(44, TelemetrySnapshot.WIRE_LEN)
        val tel44 = ByteArray(44)
        tel44[20] = 1
        tel44[39] = 0b0000_0011 // sceneValid + sendClip (returnClip false)
        val sPkRaw = (0.98f * 16383f).toInt()
        val rPkRaw = (0.42f * 16383f).toInt()
        tel44[40] = (sPkRaw and 0xFF).toByte(); tel44[41] = ((sPkRaw ushr 8) and 0xFF).toByte()
        tel44[42] = (rPkRaw and 0xFF).toByte(); tel44[43] = ((rPkRaw ushr 8) and 0xFF).toByte()
        val dec44 = TelemetrySnapshot.decode(tel44)!!
        assertTrue(dec44.sceneValid)
        assertTrue(dec44.usbLoopSendClip)
        assertFalse(dec44.usbLoopReturnClip)
        assertTrue(kotlin.math.abs(dec44.usbLoopSendPeak - 0.98f) < 0.005f)
        assertTrue(kotlin.math.abs(dec44.usbLoopReturnPeak - 0.42f) < 0.005f)
        val dec40Leg = TelemetrySnapshot.decode(tel44.copyOfRange(0, 40))!!
        assertEquals(0f, dec40Leg.usbLoopSendPeak)
        assertEquals(0f, dec40Leg.usbLoopReturnPeak)
        // USB FX Loop catalog params (Send / Return -30..+12 dB default 0)
        val loopSpecs = BlockCatalog.paramSpecs(BlockCatalog.CAT_USB_FX_LOOP, BlockCatalog.effectIdForModel(BlockCatalog.CAT_USB_FX_LOOP, 0))
        assertEquals(2, loopSpecs.size)
        assertEquals("Send", loopSpecs[0].label)
        assertEquals(-30f, loopSpecs[0].min)
        assertEquals(12f, loopSpecs[0].max)
        assertEquals("Return", loopSpecs[1].label)
        assertEquals(GlobalSettings.HYBRID_LAYOUT_CLASSIC, GlobalSettings.decode(leg88)!!.hybridLayout)
        val leg88Set = GlobalSettings(setlistInCycle = true).encode().copyOfRange(0, 88)
        assertEquals(0x1F, GlobalSettings.decode(leg88Set)!!.enabledFsModes)
        val cabSpecs = BlockCatalog.paramSpecs(6, BlockCatalog.effectIdForModel(6, 0))
        val irResSpec = cabSpecs.first { it.idx == 16 }
        assertEquals("512", BlockCatalog.formatValue(irResSpec, 0f, 6))
        assertEquals("1024", BlockCatalog.formatValue(irResSpec, 1f, 6))
        assertEquals("2048", BlockCatalog.formatValue(irResSpec, 2f, 6))

        val namParams = BlockCatalog.paramSpecs(3, BlockCatalog.effectIdForModel(3, 0))
        assertEquals(12, namParams.size)
        val outSpec = namParams.first { it.idx == 1 }
        assertEquals("Mute", BlockCatalog.formatValue(outSpec, -24f, 3))
        assertTrue(BlockCatalog.isNamPowerParamDisabled(3, 11, 0f))
        assertTrue(BlockCatalog.isNamPowerParamDisabled(3, 12, 0f))
        assertFalse(BlockCatalog.isNamPowerParamDisabled(3, 11, 1f))

        // Legacy 34-byte flash payload where byte[9] == 0 meant USB should migrate to All (3)
        val legacy = wire.copyOfRange(0, 34)
        legacy[9] = 0
        legacy[12] = 4
        legacy[13] = (-3).toByte()
        legacy[14] = 2
        val dec = GlobalSettings.decode(legacy)
        assertNotNull(dec)
        assertEquals(3, dec!!.midiInSource)
        assertTrue(dec.midiTxFeedback)
        assertTrue(dec.midiClockSync)
        assertEquals(0xFF, dec.globalCcVol)
        assertEquals(40, dec.eqBands[0].gainDb10)
        assertEquals(-30, dec.eqBands[2].gainDb10)
        assertEquals(20, dec.eqBands[3].gainDb10)
    }

    @Test
    fun presetMidiConfigCrc16Roundtrip() {
        val cfg = PresetMidiConfig(
            stomps = List(12) { idx ->
                StompAssign(
                    enabled = idx < 3,
                    triggerKind = if (idx < 2) 0 else 1,
                    midiCh = if (idx == 2) 4 else 0,
                    triggerNum = 20 + idx,
                    behavior = idx % 3,
                    ledColor = idx % 7,
                    targets = listOf(
                        StompTarget(kind = 1, slot = idx.coerceAtMost(11), invert = idx % 2 == 1),
                        StompTarget(),
                        StompTarget(),
                    ),
                )
            },
            ccMaps = List(12) { idx ->
                MidiCcParamMap(
                    enabled = idx == 0,
                    ccNum = 16 + idx,
                    ccLsb = if (idx == 0) 48 else 0xFF,
                    blockSlot = 4,
                    paramIdx = 2,
                    minPct = 10,
                    maxPct = 90,
                    curve = 1,
                    invert = true,
                    mode = 0,
                )
            },
        )
        val wire = cfg.encode()
        assertEquals(PresetMidiConfig.WIRE_LEN, wire.size)
        val decoded = PresetMidiConfig.decode(wire)
        assertEquals(cfg, decoded)

        // Corrupt 1 byte -> must fail CRC
        wire[10] = (wire[10].toInt() xor 0x55).toByte()
        assertEquals(null, PresetMidiConfig.decode(wire))
    }

    @Test
    fun presetSnapshotDecodes18ParamTail() {
        val raw = ByteArray(ProtocolConst.PRESET_LEN)
        raw[0] = 0x11
        raw[1] = 0x30
        raw[4] = 5
        raw[8] = 0x10
        raw[9] = 0x30
        val eid = BlockCatalog.effectIdForModel(7, BlockCatalog.EQ_PARA5)
        val base7 = 0x84 + 7 * 0x44
        raw[base7] = 1
        raw[base7 + 4] = (eid and 0xFF).toByte()
        raw[base7 + 5] = ((eid ushr 8) and 0xFF).toByte()
        raw[base7 + 6] = ((eid ushr 16) and 0xFF).toByte()
        raw[base7 + 7] = ((eid ushr 24) and 0xFF).toByte()
        fun putF32(off: Int, v: Float) {
            val bits = java.lang.Float.floatToRawIntBits(v)
            raw[off] = (bits and 0xFF).toByte()
            raw[off + 1] = ((bits ushr 8) and 0xFF).toByte()
            raw[off + 2] = ((bits ushr 16) and 0xFF).toByte()
            raw[off + 3] = ((bits ushr 24) and 0xFF).toByte()
        }
        putF32(base7 + 8 + 14 * 4, -6.5f)
        putF32(0x3B4 + 7 * 12 + 0, 2.2f)
        putF32(0x3B4 + 7 * 12 + 4, 8500f)
        putF32(0x3B4 + 7 * 12 + 8, 3.5f)
        val decoded = PresetSnapshot.decode(raw)
        assertNotNull(decoded)
        val p7 = decoded!!.modules[7].params
        assertEquals(18, p7.size)
        assertEquals(-6.5f, p7[14], 1e-4f)
        assertEquals(2.2f, p7[15], 1e-4f)
        assertEquals(8500f, p7[16], 1e-4f)
        assertEquals(3.5f, p7[17], 1e-4f)
    }

    @Test
    fun sysexCommandFramingAndUsbPacketPackingRoundtrip() {
        val frames = SysExFramer.buildCommandFrames(
            sub = 3,
            cmd = ProtocolConst.CMD_CUSTOM_GLOBAL,
            payload = byteArrayOf(0x00),
            tag = 7,
        )
        assertEquals(1, frames.size)
        val usbPkts = UsbMidiPackets.packSysEx(frames[0])
        assertTrue(usbPkts.isNotEmpty() && usbPkts.size % 4 == 0)
        val unpacked = UsbMidiPackets.extractBytes(usbPkts, usbPkts.size)
        assertArrayEquals(frames[0], unpacked)

        val parser = SysExParser()
        val ev = parser.receive(unpacked)
        assertTrue(ev is RxEvent.Packet)
        val pkt = ev as RxEvent.Packet
        assertEquals(3, pkt.sub)
        assertEquals(ProtocolConst.CMD_CUSTOM_GLOBAL, pkt.cmd)
        assertArrayEquals(byteArrayOf(0x00), pkt.body)
    }

    @Test
    fun midiDiagSnapshotDecode36Bytes() {
        val raw = ByteArray(MidiDiagSnapshot.WIRE_LEN)
        raw[0] = 5; raw[4] = 2; raw[8] = 9; raw[12] = 3
        raw[16] = 2 // BLE
        raw[17] = 0xB0.toByte(); raw[18] = 24; raw[19] = 127
        raw[20] = 0; raw[21] = 3; raw[22] = 2; raw[23] = 1
        raw[24] = 0x05; raw[25] = 0x00
        raw[26] = 128.toByte(); raw[27] = 0
        raw[28] = 1
        raw[29] = 0
        val diag = MidiDiagSnapshot.decode(raw)
        assertNotNull(diag)
        assertEquals(5L, diag!!.usbMidiRx)
        assertEquals(2L, diag.bleMidiRx)
        assertEquals(9L, diag.trsMidiRx)
        assertEquals(2, diag.jackMode)
        assertEquals(1, diag.footswitchMode)
        assertEquals(5, diag.stompActiveMask)
        assertEquals(128, diag.clockBpm)
    }

    @Test
    fun bleMidiCodecPackAndStreamReassemblyRoundtrip() {
        val frames = SysExFramer.buildCommandFrames(
            sub = 3,
            cmd = ProtocolConst.CMD_PRESET_READ,
            payload = ByteArray(140) { (it and 0x7F).toByte() },
            tag = 9,
            frameSize = 0x78,
        )
        assertTrue(frames.isNotEmpty())
        val parser = SysExParser()
        val bleParser = BleMidiStreamParser()
        var decoded: RxEvent.Packet? = null
        for (mtuCap in listOf(20, 120)) {
            bleParser.reset()
            decoded = null
            for (sysex in frames) {
                val blePkts = BleMidiCodec.pack(sysex, maxPktLen = mtuCap)
                assertTrue(blePkts.all { it.size <= mtuCap })
                for (pkt in blePkts) {
                    bleParser.feed(pkt) { reassembled ->
                        val ev = parser.receive(reassembled)
                        if (ev is RxEvent.Packet) decoded = ev
                    }
                }
            }
            assertNotNull(decoded)
            assertEquals(ProtocolConst.CMD_PRESET_READ, decoded!!.cmd)
        }

        // Also verify continuation packet whose byte[0] is 0xF7 directly
        bleParser.reset()
        var gotEox = false
        val body = ByteArray(25) { (it + 1).toByte() }
        val rawSysex = byteArrayOf(0xF0.toByte()) + body + byteArrayOf(0xF7.toByte())
        bleParser.feed(byteArrayOf(0x80.toByte(), 0x80.toByte(), 0xF0.toByte()) + body.copyOfRange(0, 17)) {
            gotEox = true
        }
        assertTrue(!gotEox)
        bleParser.feed(body.copyOfRange(17, 25)) { gotEox = true }
        assertTrue(!gotEox)
        bleParser.feed(byteArrayOf(0xF7.toByte())) { reassembled ->
            assertArrayEquals(rawSysex, reassembled)
            gotEox = true
        }
        assertTrue(gotEox)
    }

    @Test
    fun cmdBuildersPresetSaveRenameAndBlockControlsMatchWireFormat() {
        assertArrayEquals(
            byteArrayOf(0x11, 0x30, 0x02, 0x00, 0xFF.toByte(), 0xFF.toByte(), 0x01),
            CmdBuilders.presetRead(null),
        )
        assertArrayEquals(
            byteArrayOf(0x11, 0x30, 0x02, 0x00, 0x05, 0x00, 0x00),
            CmdBuilders.presetRead(5),
        )

        val savePayload = CmdBuilders.presetSave(3, "Crunch Lead")
        assertEquals(24, savePayload.size)
        assertArrayEquals(byteArrayOf(0x20, 0x10, 0x18, 0x00, 0x03, 0x00), savePayload.copyOfRange(0, 6))
        assertEquals("Crunch Lead", String(savePayload.copyOfRange(8, 19), Charsets.US_ASCII))
        assertEquals(0, savePayload[19].toInt())

        val renamePayload = CmdBuilders.presetRename(4, "Hi Gain")
        assertEquals(24, renamePayload.size)
        assertArrayEquals(byteArrayOf('!'.code.toByte(), '0'.code.toByte(), 0x18, 0x00, 0x04, 0x00), renamePayload.copyOfRange(0, 6))
        assertEquals("Hi Gain", String(renamePayload.copyOfRange(6, 13), Charsets.US_ASCII))

        // fxSelect: 0x32, 0x30, 0x0C, 0x00 + LE effectId(4..8) + slot(8)
        val sel = CmdBuilders.fxSelect(4, 0xE4040003L)
        assertEquals(12, sel.size)
        assertArrayEquals(byteArrayOf(0x03, 0x00, 0x04, 0xE4.toByte()), sel.copyOfRange(4, 8))
        assertEquals(4, sel[8].toInt() and 0xFF)

        // fxParam: 0x33, 0x30, 0x10, 0x00 + BE effectId(4..8) + LE float(8..12) + slot(12) + paramIdx(13)
        val prm = CmdBuilders.fxParam(4, 0xE4040003L, 2, 0.1f)
        assertEquals(16, prm.size)
        assertArrayEquals(byteArrayOf(0xE4.toByte(), 0x04, 0x00, 0x03), prm.copyOfRange(4, 8))
        val floatBits = (prm[8].toInt() and 0xFF) or
            ((prm[9].toInt() and 0xFF) shl 8) or
            ((prm[10].toInt() and 0xFF) shl 16) or
            ((prm[11].toInt() and 0xFF) shl 24)
        assertEquals(0.1f, Float.fromBits(floatBits), 1e-6f)
        assertEquals(4, prm[12].toInt() and 0xFF)
        assertEquals(2, prm[13].toInt() and 0xFF)
    }

    @Test
    fun blockCatalogOneBasedIdsEmptySentinelAndParamSpecs() {
        assertTrue(BlockCatalog.isEmptyEffect(BlockCatalog.EFFECT_ID_EMPTY))
        assertTrue(BlockCatalog.isEmptyEffect(0xFFFFFFFFL))
        assertFalse(BlockCatalog.isEmptyEffect(0xE4040003L))

        assertEquals(7, BlockCatalog.modelFromId(8, 0xE4080008L)) // Red Bend Pitch Shift
        assertEquals(5, BlockCatalog.modelFromId(7, 0xE4070006L)) // Sculpt 7G 7-Band EQ
        assertEquals(2, BlockCatalog.modelFromId(4, 0xE4040003L)) // Brit Stack 800
        assertEquals(0xE4040003L, BlockCatalog.effectIdForModel(4, 2))

        val namSpecs = BlockCatalog.paramSpecs(3, 0xE4030001L)
        assertEquals(12, namSpecs.size)
        assertTrue(namSpecs.any { it.idx == 1 && it.min == -24f && it.max == 12f })
        assertTrue(namSpecs.any { it.idx == 9 && it.min == -20f && it.max == 24f })
        assertFalse(namSpecs.any { it.idx == 0 })
        assertTrue(BlockCatalog.paramSpecs(5, 0xE4050001L).any { it.idx == 0 && it.min == -80f && it.max == -10f })
    }

    @Test
    fun bleMidiStreamParserHandlesShortProgramChangeAndTelemetryDecode() {
        val bleParser = BleMidiStreamParser()
        val shortMsgs = mutableListOf<ByteArray>()
        val sysexMsgs = mutableListOf<ByteArray>()

        // RFC 7612 short Program Change: header 0x80, timestamp 0x80, status 0xC0, program 0x04 (slot 5)
        bleParser.feed(
            packet = byteArrayOf(0x80.toByte(), 0x80.toByte(), 0xC0.toByte(), 0x04),
            onShortMidi = { shortMsgs += it },
            onSysEx = { sysexMsgs += it },
        )
        assertEquals(0, sysexMsgs.size)
        assertEquals(1, shortMsgs.size)
        assertArrayEquals(byteArrayOf(0xC0.toByte(), 0x04), shortMsgs[0])

        val telemRaw = ByteArray(38)
        telemRaw[20] = 7 // activeSlot LE u16
        telemRaw[22] = 0x55
        telemRaw[23] = 0x0A // activeBlocksMask LE u16 = 0x0A55
        telemRaw[24] = 0x30 // flags: presetDirty (0x10) | outputClip (0x20)
        telemRaw[27] = 84   // dspLoadPct = 84 * 0.5 = 42.0%
        telemRaw[37] = 52   // grDb = -52 * 0.125 = -6.5 dB

        val snap = TelemetrySnapshot.decode(telemRaw)
        assertNotNull(snap)
        assertEquals(7, snap!!.activeSlot)
        assertEquals(42f, snap.dspLoadPct, 1e-4f)
        assertEquals(-6.5f, snap.grDb, 1e-4f)
        assertTrue(snap.presetDirty)
        assertTrue(snap.outputClip)
        assertEquals(0x0A55, snap.activeBlocksMask)
    }

    @Test
    fun assetPrepCompilesWavIrAndNamA2LiteIntoImportRecord() {
        // 1. Minimal 16-bit PCM 48kHz mono RIFF/WAVE IR -> exact 8192-byte i32 LE taps
        val wav = java.io.ByteArrayOutputStream()
        fun le16(v: Int) { wav.write(v and 0xFF); wav.write((v ushr 8) and 0xFF) }
        fun le32(v: Int) { le16(v); le16(v ushr 16) }
        wav.write("RIFF".toByteArray())
        le32(36 + 8)
        wav.write("WAVEfmt ".toByteArray())
        le32(16)
        le16(1) // PCM
        le16(1) // mono
        le32(48000)
        le32(48000 * 2)
        le16(2)
        le16(16)
        wav.write("data".toByteArray())
        le32(8)
        le16(16384); le16(-8192); le16(0); le16(0)

        val irBytes = AssetPrep.prepareIrWav(wav.toByteArray(), 48000).getOrThrow()
        assertEquals(AssetPrep.IMPORT_PAYLOAD_MAX, irBytes.size)
        val recIr = AssetPrep.createImportRecord(false, 2, "StudioCab_4x12.wav", irBytes)
        assertEquals(AssetPrep.IMPORT_RECORD_LEN, recIr.size)
        assertEquals(0x40.toByte(), recIr[0])
        assertEquals(0x10.toByte(), recIr[1])
        assertEquals(2, recIr[4].toInt() and 0xFF)

        // 2. 1871-weight NAM A2-Lite JSON -> valid OPNM v3 (7680 B) with matching CRC32 & NM48 tag
        val weightsJson = List(AssetPrep.A2_LITE_WEIGHT_COUNT) { i -> "%.4f".format((i % 7 - 3) * 0.01) }.joinToString(",")
        val namJson = """
            {
              "version": "0.5.4",
              "architecture": "WaveNet",
              "sample_rate": 48000,
              "metadata": {"input_level_dbu": 12.0, "loudness": -18.0},
              "config": {"head": {"dilation": 2}},
              "weights": [$weightsJson]
            }
        """.trimIndent().toByteArray(Charsets.UTF_8)

        val opnm = AssetPrep.prepareNamA2Lite(namJson).getOrThrow()
        assertEquals(AssetPrep.OPNM_WIRE_LEN, opnm.size)
        assertEquals("OPNM", String(opnm, 0, 4, Charsets.US_ASCII))
        assertEquals(3, opnm[4].toInt() and 0xFF) // OPNM v3
        assertEquals(2, opnm[10].toInt() and 0xFF) // head dilation
        val bb = java.nio.ByteBuffer.wrap(opnm).order(java.nio.ByteOrder.LITTLE_ENDIAN)
        assertEquals(AssetPrep.ieeeCrc32(opnm, AssetPrep.OPNM_V3_HDR_LEN, AssetPrep.OPNM_V3_DATA_LEN), bb.getInt(32))

        val recNam = AssetPrep.createImportRecord(true, 1, "BritStack_Crunch.nam", opnm)
        assertEquals(AssetPrep.IMPORT_RECORD_LEN, recNam.size)
        assertEquals(0x50.toByte(), recNam[0])
        assertEquals(0x10.toByte(), recNam[1])
        assertEquals(1, recNam[4].toInt() and 0xFF)
        assertEquals("NM48", String(recNam, 8168, 4, Charsets.US_ASCII))
        assertTrue(String(recNam, 8172, 16, Charsets.US_ASCII) == "BritStack_Crunch")

        // 3. Gateway v1.1 (#301/#315): reject conditioned / gated / zero head_scale / bad weights
        val condBad = """{"version":"0.7.0","architecture":"WaveNet","config":{"head_scale":1.0,"layers":[{"condition_size":2,"channels":3,"gated":false}]},"weights":[$weightsJson]}""".toByteArray()
        assertTrue(AssetPrep.prepareNamA2Lite(condBad).isFailure)
        val gatedBad = """{"version":"0.7.0","architecture":"WaveNet","config":{"head_scale":1.0,"layers":[{"condition_size":1,"channels":3,"gated":true}]},"weights":[$weightsJson]}""".toByteArray()
        assertTrue(AssetPrep.prepareNamA2Lite(gatedBad).isFailure)
        val zeroHsBad = """{"version":"0.7.0","architecture":"WaveNet","config":{"head_scale":0.0,"layers":[{"condition_size":1,"channels":3,"gated":false}]},"weights":[$weightsJson]}""".toByteArray()
        assertTrue(AssetPrep.prepareNamA2Lite(zeroHsBad).isFailure)

        // 4. Gateway v1.1: Mono-to-Stereo Linear .nam -> STIR + Sequential A2-Lite + Linear Cab
        val linWeights = List(16) { idx -> if (idx == 7 || idx == 15) "0.5" else "0.0" }.joinToString(",")
        val seqJson = """
            {
              "version": "0.6.0",
              "architecture": "Sequential",
              "sample_rate": 48000,
              "config": {
                "models": [
                  {
                    "architecture": "WaveNet",
                    "config": {"head": {"dilation": 2}, "layers": [{"channels": 3, "condition_size": 1, "gated": false}]},
                    "weights": [$weightsJson]
                  },
                  {
                    "architecture": "Linear",
                    "config": {"receptive_field": 8, "bias": false, "in_channels": 1, "out_channels": 2},
                    "weights": [$linWeights]
                  }
                ]
              }
            }
        """.trimIndent().toByteArray(Charsets.UTF_8)
        val seq = AssetPrep.parseSequentialNam(seqJson, 48000).getOrThrow()!!
        assertEquals(2, seq.layerCount)
        assertEquals(AssetPrep.OPNM_WIRE_LEN, seq.stage0Opnm.size)
        assertEquals(2, seq.stage1Summary.outChannels)
        assertEquals("STIR", String(seq.stage1Cab, 0, 4, Charsets.US_ASCII))
    }

    @Test
    fun extremeCpuScenesAndLooperWireContracts() {
        val g = GlobalSettings(cpuMode = 5, footswitchMode = 3)
        val wire = g.encode()
        val dec = GlobalSettings.decode(wire)
        assertNotNull(dec)
        assertEquals(5, dec!!.cpuMode)
        assertEquals(3, dec.footswitchMode)

        val looperBytes = ByteArray(LooperStatus.WIRE_LEN)
        looperBytes[0] = LooperState.OVERDUBBING.code.toByte()
        looperBytes[1] = 0 // Pre-FX
        looperBytes[2] = 90
        looperBytes[3] = 75
        looperBytes[4] = 1
        looperBytes[5] = 0
        looperBytes[6] = 0
        java.nio.ByteBuffer.wrap(looperBytes, 8, 12).order(java.nio.ByteOrder.LITTLE_ENDIAN).apply {
            putInt(12_345)
            putInt(45_000)
            putInt(180_000)
        }
        val lp = LooperStatus.decode(looperBytes)
        assertNotNull(lp)
        assertEquals(LooperState.OVERDUBBING, lp!!.state)
        assertFalse(lp.postFx)
        assertEquals(90, lp.levelPct)
        assertEquals(75, lp.feedbackPct)
        assertTrue(lp.undoAvail)
        assertEquals(12_345L, lp.posMs)
        assertEquals(45_000L, lp.lenMs)
        assertEquals(180_000L, lp.maxMs)

        val sceneBytes = ByteArray(PresetScenesWire.WIRE_LEN)
        "OGS1".toByteArray(Charsets.US_ASCII).copyInto(sceneBytes, 0)
        sceneBytes[4] = 1
        sceneBytes[5] = 2 // S3
        assertEquals(2, PresetScenesWire.decodeActiveScene(sceneBytes))
    }

    @Test
    fun exp2AutoEngageWireRoundtripAndLegacyMigration() {
        val def = GlobalSettings()
        assertEquals(5, def.exp2AutoEngage)
        val wire = def.encode()
        assertEquals(5, wire[63].toInt() and 0xFF)
        assertEquals(def, GlobalSettings.decode(wire))

        val off = def.copy(exp2AutoEngage = 0)
        val offWire = off.encode()
        assertEquals(0xFF, offWire[63].toInt() and 0xFF)
        assertEquals(off, GlobalSettings.decode(offWire))

        val custom = def.copy(exp2AutoEngage = 20)
        assertEquals(custom, GlobalSettings.decode(custom.encode()))

        wire[63] = 0
        assertEquals(5, GlobalSettings.decode(wire)!!.exp2AutoEngage)
    }

    @Test
    fun nambA2LiteAndSlimmableMaxValueMetadataParity() {
        val weights = FloatArray(AssetPrep.A2_LITE_WEIGHT_COUNT) { 0f }
        weights[0] = 0.75f
        weights[AssetPrep.A2_LITE_WEIGHT_COUNT - 1] = 1.0f

        // 1. Build a valid .namb v1 A2-Lite binary and parse via AssetPrep.prepareNamA2Lite
        val total = 102 + weights.size * 4
        val namb = ByteArray(total)
        val bb = java.nio.ByteBuffer.wrap(namb).order(java.nio.ByteOrder.LITTLE_ENDIAN)
        namb[0] = 'B'.code.toByte(); namb[1] = 'M'.code.toByte(); namb[2] = 'A'.code.toByte(); namb[3] = 'N'.code.toByte()
        bb.putShort(4, 1) // version
        bb.putInt(8, total)
        bb.putInt(12, 102)
        bb.putInt(16, weights.size)
        namb[35] = 7 // loudness + in_dbu + out_dbu present
        bb.putDouble(36, 48000.0)
        bb.putDouble(44, -20.0)
        bb.putDouble(52, 6.0)
        bb.putDouble(60, 0.0)
        namb[80] = 3; namb[84] = 1; namb[86] = 1; namb[87] = 0
        bb.putShort(94, 3); bb.putShort(96, 3); bb.putShort(98, 16)
        namb[101] = 23
        for (i in weights.indices) bb.putFloat(102 + i * 4, weights[i])
        var crc = -1
        for (i in 0 until total) {
            if (i in 24..27) continue
            crc = crc xor (namb[i].toInt() and 0xFF)
            repeat(8) { crc = if ((crc and 1) != 0) (crc ushr 1) xor -0x12477CE0 else (crc ushr 1) }
        }
        bb.putInt(24, crc.inv())

        val opnm = AssetPrep.prepareNamA2Lite(namb).getOrThrow()
        assertEquals(AssetPrep.OPNM_WIRE_LEN, opnm.size)
        val opBb = java.nio.ByteBuffer.wrap(opnm).order(java.nio.ByteOrder.LITTLE_ENDIAN)
        assertEquals(48000, opBb.getInt(12))
        assertEquals(-20.0f, opBb.getFloat(44), 1e-4f)

        // 2. SlimmableContainer with `max_value: 0.5` + per-key metadata merge
        val wStr = weights.joinToString(",")
        val slim = """
            {
              "version": "0.6.0",
              "architecture": "SlimmableContainer",
              "sample_rate": 48000,
              "metadata": {"input_level_dbu": 6.0, "loudness": -12.0},
              "weights": [],
              "config": {
                "submodels": [
                  {
                    "min_value": 0.0,
                    "max_value": 0.5,
                    "model": {
                      "architecture": "WaveNet",
                      "metadata": {"loudness": -24.0},
                      "config": {"head_scale": 1.0},
                      "weights": [$wStr]
                    }
                  },
                  {
                    "min_value": 0.5,
                    "max_value": 1.0,
                    "model": {"architecture": "WaveNet", "config": {}, "weights": [1.0, 2.0, 3.0]}
                  }
                ]
              }
            }
        """.trimIndent().toByteArray(Charsets.UTF_8)
        val slimOpnm = AssetPrep.prepareNamA2Lite(slim).getOrThrow()
        val sBb = java.nio.ByteBuffer.wrap(slimOpnm).order(java.nio.ByteOrder.LITTLE_ENDIAN)
        assertEquals(6.0f, sBb.getFloat(36), 1e-4f)
        assertEquals(-24.0f, sBb.getFloat(44), 1e-4f)
    }

    @Test
    fun sequentialNested3StageConvolutionAndValidationParity() {
        val wAmp = FloatArray(AssetPrep.A2_LITE_WEIGHT_COUNT) { 0f }
        wAmp[AssetPrep.A2_LITE_WEIGHT_COUNT - 1] = 1.0f
        val ampStr = wAmp.joinToString(",")

        val nested = """
            {
              "version": "0.7.0",
              "architecture": "Sequential",
              "sample_rate": 48000,
              "metadata": {"output_level_dbu": 12.0},
              "weights": [],
              "config": {
                "models": [
                  {
                    "version": "0.7.0",
                    "architecture": "Sequential",
                    "weights": [],
                    "config": {
                      "models": [{
                        "version": "0.6.0",
                        "architecture": "WaveNet",
                        "config": {"head_scale": 1.0},
                        "weights": [$ampStr]
                      }]
                    }
                  },
                  {
                    "version": "0.7.0",
                    "architecture": "Linear",
                    "config": {"receptive_field": 2, "bias": false, "in_channels": 1, "out_channels": 1},
                    "weights": [0.25, 0.5]
                  },
                  {
                    "version": "0.7.0",
                    "architecture": "Linear",
                    "config": {"receptive_field": 2, "bias": false, "in_channels": 1, "out_channels": 1},
                    "weights": [0.5, 1.0]
                  }
                ]
              }
            }
        """.trimIndent().toByteArray(Charsets.UTF_8)
        val rig = AssetPrep.parseSequentialNam(nested, 48000).getOrThrow()!!
        assertEquals(3, rig.layerCount)
        assertEquals(3, rig.stage1Summary.taps)
        val cabBb = java.nio.ByteBuffer.wrap(rig.stage1Cab).order(java.nio.ByteOrder.LITTLE_ENDIAN)
        assertEquals(0.5, cabBb.getInt(0) / 8388608.0, 1e-5)
        assertEquals(0.5, cabBb.getInt(4) / 8388608.0, 1e-5)
        assertEquals(0.125, cabBb.getInt(8) / 8388608.0, 1e-5)

        val badWeights = """{"version":"0.7.0","architecture":"Sequential","weights":[0.1],"config":{"models":[]}}""".toByteArray()
        assertTrue(AssetPrep.parseSequentialNam(badWeights, 48000).isFailure)
    }

    @Test
    fun stompAssignBlockMaskAndNewKindsWireParity() {
        val tmpl = PresetMidiConfig.fourSwitchTemplate()
        assertEquals(12, tmpl.size)
        assertEquals(5, tmpl[2].targets[0].kind) // Tuner
        assertEquals(4, tmpl[3].targets[0].kind) // Tap Tempo
        assertEquals(16, tmpl[4].targets[0].kind) // A/B Swap
        assertEquals(4, tmpl[4].targets[0].slot) // AMP
        assertEquals(3, tmpl[4].targets[0].param) // NAM
        assertEquals(15, tmpl[5].targets[0].kind) // Multi-Block
        assertEquals((1 shl 9) or (1 shl 10), tmpl[5].blockMask)

        val cfg = PresetMidiConfig(stomps = tmpl)
        val wire = cfg.encode()
        assertEquals(PresetMidiConfig.WIRE_LEN, wire.size)
        // Slot 5 sits at 8 + 5 * 20 = 108 (matching Rust `midi.rs`); blockMask LE bytes at 108 + 6..7 == 0x00, 0x06
        assertEquals(0x00, wire[114].toInt() and 0xFF)
        assertEquals(0x06, wire[115].toInt() and 0xFF)
        val dec = PresetMidiConfig.decode(wire)
        assertEquals(cfg, dec)
    }

    @Test
    fun factoryResetCommandConstantAndWireEncoding() {
        assertEquals(0x330F7, ProtocolConst.CMD_CUSTOM_FACTORY_RESET)
        val frames = SysExFramer.buildCommandFrames(
            sub = 3,
            cmd = ProtocolConst.CMD_CUSTOM_FACTORY_RESET,
            payload = byteArrayOf(2),
            tag = 1,
        )
        assertTrue(frames.isNotEmpty())
        val ev = SysExParser().receive(frames[0]) as RxEvent.Packet
        assertEquals(3, ev.sub)
        assertEquals(ProtocolConst.CMD_CUSTOM_FACTORY_RESET, ev.cmd)
        assertEquals(1, ev.body.size)
        assertEquals(2, ev.body[0].toInt() and 0xFF)
    }

    private fun buildSyntheticValidHtfw(deviceName: String = "GP-150"): ByteArray {
        val s1Len = 1024
        val s2Len = 256
        val app = ByteArray(0x28 + s1Len + s2Len)
        for (i in 0 until 8) app[i] = 0xFF.toByte()
        fun put32(buf: ByteArray, off: Int, v: Long) {
            putLeU32(buf, off, v)
        }
        put32(app, 0x10, 0x0003_8028L)
        put32(app, 0x14, s1Len.toLong())
        put32(app, 0x18, 0x0000_0000L)
        put32(app, 0x1C, 0x0003_8028L + s1Len)
        put32(app, 0x20, s2Len.toLong())
        put32(app, 0x24, 0x8000_0000L)
        // Cortex-M7 vectors inside ITCM at 0x28
        put32(app, 0x28, 0x2000_4000L) // initial SP
        put32(app, 0x2C, 0x0000_0101L) // reset vector (Thumb bit 1)
        for (irq in 16..22) {
            put32(app, 0x28 + irq * 4, 0x0000_0201L)
        }

        val regionCrc = HtfwValidator.crc16Modbus(app)
        val dirSize = 16
        val bin = ByteArray(0x38 + dirSize + app.size)
        bin[0] = 'H'.code.toByte(); bin[1] = 'T'.code.toByte(); bin[2] = 'F'.code.toByte(); bin[3] = 'W'.code.toByte()
        bin[6] = 1; bin[7] = 0 // format_version = 1
        put32(bin, 8, bin.size.toLong())
        val nameBytes = deviceName.toByteArray(Charsets.UTF_8)
        System.arraycopy(nameBytes, 0, bin, 12, minOf(16, nameBytes.size))
        bin[28] = 'V'.code.toByte(); bin[29] = 0; bin[30] = 5; bin[31] = 2
        bin[0x21] = 0 // uncompressed
        bin[0x22] = 1 // 1 region
        put32(bin, 0x24, app.size.toLong())

        // Region #0 entry at 0x38
        bin[0x38] = ((regionCrc ushr 8) and 0xFF).toByte()
        bin[0x39] = (regionCrc and 0xFF).toByte()
        bin[0x3A] = 0xFF.toByte()
        bin[0x3B] = 0x62
        put32(bin, 0x3C, 0x0003_8000L)
        put32(bin, 0x40, 0L)
        put32(bin, 0x44, app.size.toLong())

        System.arraycopy(app, 0, bin, 0x38 + dirSize, app.size)
        val hdrCrc = HtfwValidator.crc16Modbus(bin, 6, bin.size - 6)
        bin[4] = ((hdrCrc ushr 8) and 0xFF).toByte()
        bin[5] = (hdrCrc and 0xFF).toByte()
        return bin
    }

    @Test
    fun usbFirmwareUpdaterVerifierAndMode2Framing() {
        val valid = buildSyntheticValidHtfw()
        val parsed = UsbFirmwareUpdater.verifyFirmwarePackage(valid).getOrThrow()
        assertEquals("GP-150", parsed.deviceName)
        assertEquals("V0.5.2", parsed.version)
        assertEquals(1, parsed.regions.size)

        // Reject truncated, bad header CRC, and wrong device name
        assertTrue(UsbFirmwareUpdater.verifyFirmwarePackage(valid.copyOfRange(0, 32)).isFailure)
        val badCrc = valid.clone().apply { this[valid.lastIndex] = (this[valid.lastIndex].toInt() xor 0xFF).toByte() }
        assertTrue(UsbFirmwareUpdater.verifyFirmwarePackage(badCrc).isFailure)
        assertTrue(UsbFirmwareUpdater.verifyFirmwarePackage(buildSyntheticValidHtfw("OTHER")).isFailure)

        // Mode 2 HEAD / SPEC / BLOCK / reply validation parity with src/protocol.rs
        val head = UsbFirmwareUpdater.buildMode2FwHead(valid).getOrThrow()
        assertEquals(68, head.size)
        assertEquals(0x70, head[0].toInt() and 0xFF)
        assertEquals('H'.code, head[4].toInt() and 0xFF)

        val spec = UsbFirmwareUpdater.buildMode2RegionSpec(0x62, 0x1234, 0xFF, 0x0003_8000L, 4097)
        assertEquals(28, spec.size)
        assertEquals(0x20, spec[0].toInt() and 0xFF)
        assertEquals(0x12, spec[6].toInt() and 0xFF)
        assertEquals(0x34, spec[7].toInt() and 0xFF)
        assertEquals(2L, leU32(spec, 24)) // ceil(4097 / 4096) = 2 blocks

        val blk = UsbFirmwareUpdater.buildMode2FwBlock(1, ByteArray(16) { 0xAA.toByte() })
        assertEquals(24, blk.size)
        assertEquals(0x30, blk[0].toInt() and 0xFF)
        assertEquals(1, blk[4].toInt() and 0xFF)
        assertEquals(16, blk[6].toInt() and 0xFF)

        assertTrue(
            UsbFirmwareUpdater.validateMode2StepReply(
                "block",
                ProtocolConst.CMD_MODE2_FW_BLOCK,
                RxEvent.Packet(ProtocolConst.MODE2_REPLY_SUB_ACK_OK, ProtocolConst.CMD_MODE2_FW_BLOCK, byteArrayOf()),
                true,
            ).isSuccess,
        )
        assertTrue(
            UsbFirmwareUpdater.validateMode2StepReply(
                "block",
                ProtocolConst.CMD_MODE2_FW_BLOCK,
                RxEvent.Packet(0x0D, ProtocolConst.CMD_MODE2_FW_BLOCK, byteArrayOf()),
                true,
            ).isFailure,
        )
        // Transport ACK with null packet accepted when requirePacket = false (0x00070 header)
        assertTrue(
            UsbFirmwareUpdater.validateMode2StepReply(
                "header",
                ProtocolConst.CMD_MODE2_FW_HEAD,
                null,
                false,
            ).isSuccess,
        )

        // Mode 2 SYN / SYN-ACK / ACK wire framing round-trip via SysExParser
        val parser = SysExParser()
        val syn = SysExFramer.buildSynSysEx(0x02)
        val synAck = SysExFramer.buildSynAckSysEx(0x02)
        val ack = SysExFramer.buildAckSysEx(7)
        assertEquals(RxEvent.Control(kind = 0x01, flags = 0x02), parser.receive(syn))
        assertEquals(RxEvent.Control(kind = 0x02, flags = 0x02), parser.receive(synAck))
        assertEquals(RxEvent.Ack(tag = 7, ok = true), parser.receive(ack))

        // NACK frame (flags != 0) must decode as ok = false
        val nackFrame = ByteArray(8)
        nackFrame[0] = 0x7F; nackFrame[5] = 0x01; nackFrame[6] = 7
        nackFrame[1] = (Crc.crc8(nackFrame, 2, nackFrame.size) and 0x7F).toByte()
        assertEquals(RxEvent.Ack(tag = 7, ok = false), parser.receive(SysExFramer.toSysEx(nackFrame)))

        // OGPB CRC32 build identity scanner
        val ogpb = ByteArray(48)
        "OGPB".toByteArray().copyInto(ogpb, 0)
        ogpb[4] = 1
        val bid = 2026121902L
        ogpb[8] = (bid and 0xFF).toByte()
        ogpb[9] = ((bid ushr 8) and 0xFF).toByte()
        ogpb[10] = ((bid ushr 16) and 0xFF).toByte()
        ogpb[11] = ((bid ushr 24) and 0xFF).toByte()
        "1234abcd".toByteArray().copyInto(ogpb, 12)
        "0.5.2-hotfix.1".toByteArray().copyInto(ogpb, 20)
        val crc32 = java.util.zip.CRC32()
        crc32.update(ogpb, 0, 44)
        val cv = crc32.value
        ogpb[44] = (cv and 0xFF).toByte()
        ogpb[45] = ((cv ushr 8) and 0xFF).toByte()
        ogpb[46] = ((cv ushr 16) and 0xFF).toByte()
        ogpb[47] = ((cv ushr 24) and 0xFF).toByte()
        val blob = ByteArray(16) + ogpb + ByteArray(16)
        val found = HtfwValidator.scanBuildIdentity(blob)
        assertNotNull(found)
        assertEquals(bid, found!!.buildId)
        assertEquals("1234abcd", found.gitHash)
        assertEquals("0.5.2-hotfix.1", found.versionStr)
    }

    @Test
    fun globalSettings72ByteExtensionsAndTelemetryExp1B() {
        assertEquals(7, GlobalSettings.FS_LED_WHITE)
        assertEquals(7, GlobalSettings.FS_LED_MAX)
        val g = GlobalSettings(
            exp1ToeThresh = 75,
            exp1ToeCalRaw = 4088,
            irTapsPref = 2,
            sceneLedColors = listOf(1, 4, 5, GlobalSettings.FS_LED_WHITE),
        )
        val wire = g.encode()
        assertEquals(91, wire.size)
        val dec = GlobalSettings.decode(wire)
        assertNotNull(dec)
        assertEquals(75, dec!!.exp1ToeThresh)
        assertEquals(4088, dec.exp1ToeCalRaw)
        assertEquals(2, dec.irTapsPref)
        assertEquals(listOf(1, 4, 5, 7), dec.sceneLedColors)

        // StompAssign White LED (cid = 7) round-trip
        val stompWhite = StompAssign(enabled = true, ledColor = GlobalSettings.FS_LED_WHITE)
        val stompDec = StompAssign.decode(stompWhite.encode(), 0)
        assertNotNull(stompDec)
        assertEquals(GlobalSettings.FS_LED_WHITE, stompDec!!.ledColor)

        // Legacy 64-byte decode defaults cleanly
        val legacy64 = wire.copyOfRange(0, 64)
        val dec64 = GlobalSettings.decode(legacy64)!!
        assertEquals(60, dec64.exp1ToeThresh)
        assertEquals(0, dec64.irTapsPref)
        assertEquals(listOf(2, 3, 5, 6), dec64.sceneLedColors)

        // TelemetrySnapshot exp1BActive flag (bit 6 = 0x40)
        val tel = ByteArray(38)
        tel[20] = 1
        tel[24] = 0x40
        tel[36] = 85
        val snap = TelemetrySnapshot.decode(tel)
        assertNotNull(snap)
        assertTrue(snap!!.exp1BActive)
    }

    @Test
    fun bleMidiCodecPreservesRunningStatusAcrossTimestamps() {
        val events = mutableListOf<ByteArray>()
        val parser = BleMidiStreamParser()
        // MMA BLE MIDI packet: [hdr=0x80, ts=0x81, CC=0xB0, cc=20, val=127, ts=0x82, cc=20, val=0]
        parser.feed(
            packet = byteArrayOf(
                0x80.toByte(), 0x81.toByte(), 0xB0.toByte(), 20, 127,
                0x82.toByte(), 20, 0,
            ),
            onShortMidi = { events.add(it) },
            onSysEx = {},
        )
        assertEquals(2, events.size)
        assertArrayEquals(byteArrayOf(0xB0.toByte(), 20, 127), events[0])
        assertArrayEquals(byteArrayOf(0xB0.toByte(), 20, 0), events[1])
    }

    @Test
    fun presetControlMap28ByteRoundtripAndLegacy24ByteDecode() {
        val cm = PresetControlMap(
            exp = listOf(
                ExpAssign(slot = 11, param = 0, minVal = 0, maxVal = 100),
                ExpAssign(slot = 1, param = 0, minVal = 10, maxVal = 95),
                ExpAssign(slot = 9, param = 2, minVal = 5, maxVal = 80),
            ),
            ctrl = listOf(
                CtrlAssign(mode = 1, targetSlot = 2),
                CtrlAssign(mode = 1, targetSlot = 8),
                CtrlAssign(mode = 2, targetSlot = 9),
            ),
            quickKnobs = listOf(3, 9, 10),
            exp1BAutoAction = 1,
            exp1BToggleMask = (1 shl 1) or (1 shl 9),
        )
        val wire = cm.encode()
        assertEquals(84, wire.size)
        assertEquals(cm, PresetControlMap.decode(wire))

        val legacy24 = wire.copyOfRange(0, 24)
        val dec24 = PresetControlMap.decode(legacy24)
        assertNotNull(dec24)
        assertEquals(0, dec24!!.exp1BAutoAction)
        assertEquals(0, dec24.exp1BToggleMask)
    }

    @Test
    fun ampMixRoutingFormatShowsParallelAndSeriesNotOnOff() {
        val mixSpecs = BlockCatalog.paramSpecs(4, BlockCatalog.effectIdForModel(BlockCatalog.CAT_AMP_MIX, 0))
        val routeSpec = mixSpecs.first { it.idx == 15 }
        assertEquals("Parallel", BlockCatalog.formatValue(routeSpec, 0f, BlockCatalog.CAT_AMP_MIX))
        assertEquals("Series A->B", BlockCatalog.formatValue(routeSpec, 1f, BlockCatalog.CAT_AMP_MIX))
    }

    @Test
    fun assetPrepStrictValidationRejectsBadHeadDilationAndConditionDsp() {
        val badDil = """
            {"architecture":"WaveNet","config":{"layers":[{"channels":3,"condition_size":1,"activation":"LeakyReLU","head":{"dilation":9}}]},"weights":${List(AssetPrep.A2_LITE_WEIGHT_COUNT) { 0.1f }}}
        """.trimIndent().toByteArray()
        assertTrue(AssetPrep.prepareNamA2Lite(badDil).isFailure)

        val badCond = """
            {"architecture":"WaveNet","config":{"condition_dsp":{"type":"x"},"layers":[{"channels":3,"condition_size":1,"activation":"LeakyReLU"}]},"weights":${List(AssetPrep.A2_LITE_WEIGHT_COUNT) { 0.1f }}}
        """.trimIndent().toByteArray()
        assertTrue(AssetPrep.prepareNamA2Lite(badCond).isFailure)
    }

    @Test
    fun userFxProtocolConstantsCatalogAndReclassifyCrc() {
        assertEquals(0x330E2, ProtocolConst.CMD_CUSTOM_USER_FX)
        assertEquals(3, BulkTarget.USER_FX.wire)
        assertEquals(BulkTarget.USER_FX, BulkTarget.fromWire(3))

        val dstId = BlockCatalog.userFxEffectId(2, 5)
        assertTrue(BlockCatalog.isUserFxId(dstId))
        assertEquals(5, BlockCatalog.userFxSlotFromId(dstId))
        assertEquals("DST", BlockCatalog.userFxCatShortName(2))
        assertEquals("MOD", BlockCatalog.userFxCatShortName(8))
        assertEquals("OTHR", BlockCatalog.userFxCatShortName(13))
        assertEquals("Custom FX #6", BlockCatalog.effectTitle(2, dstId))

        val wire = ByteArray(org.opengp150.suite.transport.UserFxSlot.WIRE_LEN)
        wire[0] = 3
        wire[1] = 1
        wire[2] = 8
        wire[3] = 4
        "Tremolo".toByteArray().copyInto(wire, 16)
        "Tester".toByteArray().copyInto(wire, 40)
        val dec = org.opengp150.suite.transport.UserFxSlot.decode(wire)
        assertNotNull(dec)
        assertEquals(3, dec!!.slot)
        assertTrue(dec.occupied)
        assertEquals(8, dec.category)
        assertEquals("MOD", dec.categoryLabel)
        assertEquals(4, dec.paramCount)
        assertEquals("Tremolo", dec.name)
        assertEquals("Tester", dec.author)

        val pkg = ByteArray(256)
        "OGFX".toByteArray().copyInto(pkg, 0)
        pkg[6] = 2
        val re = org.opengp150.suite.transport.UserFxSlot.reclassifyOgfxBytes(pkg, 8)
        assertNotNull(re)
        assertEquals(8, re!![6].toInt() and 0xFF)
        val savedCrc = (re[36].toLong() and 0xFFL) or
            ((re[37].toLong() and 0xFFL) shl 8) or
            ((re[38].toLong() and 0xFFL) shl 16) or
            ((re[39].toLong() and 0xFFL) shl 24)
        val check = re.copyOf()
        check[36] = 0; check[37] = 0; check[38] = 0; check[39] = 0
        assertEquals(crc32Ieee(check), savedCrc)
    }
}
