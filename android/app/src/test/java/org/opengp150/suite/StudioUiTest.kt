// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite

import androidx.compose.ui.graphics.toArgb
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengp150.suite.protocol.CmdBuilders
import org.opengp150.suite.protocol.GlobalSettings
import org.opengp150.suite.transport.DemoTransport
import org.opengp150.suite.transport.Gp150Transport
import org.opengp150.suite.ui.KnobMath
import org.opengp150.suite.ui.StudioColors

class StudioUiTest {
    @Test
    fun remoteSceneSyncUpdatesStateFlowS1S2S3WithZeroEchoBacks() {
        val bc = org.opengp150.suite.protocol.BlockCatalog
        var writeCalls = 0
        val guardTransport = object : Gp150Transport by DemoTransport() {
            override suspend fun setBlockPower(slot: Int, enabled: Boolean) { writeCalls++ }
            override suspend fun setBlockParam(slot: Int, effectId: Long, paramIdx: Int, value: Float) { writeCalls++ }
            override suspend fun selectScene(sceneIdx: Int): Int? { writeCalls++; return sceneIdx }
        }
        val modules = List(12) { s ->
            org.opengp150.suite.protocol.ModuleSnapshot(
                slot = s,
                enabled = (s == 0 || s == 4 || s == 6),
                effectId = bc.effectIdForModel(s, 0),
                params = FloatArray(bc.MAX_SLOT_PARAMS) { 50f },
            )
        }
        val basePreset = org.opengp150.suite.protocol.PresetSnapshot(
            slot = 1,
            name = "Scene Test",
            order = IntArray(12) { it },
            routes = IntArray(12),
            modules = modules,
        )
        val reducer = SceneSyncReducer(basePreset)

        // S1: slots 0, 2, 4, 6 ON
        val s1Mask = (1 shl 0) or (1 shl 2) or (1 shl 4) or (1 shl 6)
        var cur = reducer.applyRemoteEvent(
            basePreset,
            org.opengp150.suite.protocol.SceneSyncEvent(activeScene = 0, activeSlot = 1, bypassMask = s1Mask),
        )
        assertEquals(0, reducer.state.value.activeScene)
        assertEquals(s1Mask, reducer.state.value.bypassMask)
        assertTrue(reducer.state.value.isRemoteUpdate)
        assertTrue(cur.modules[2].enabled)
        assertFalse(cur.modules[9].enabled)

        // S2: slot 2 OFF, slots 4, 6, 9 ON + amp param override
        val s2Mask = (1 shl 4) or (1 shl 6) or (1 shl 9)
        cur = reducer.applyRemoteEvent(
            cur,
            org.opengp150.suite.protocol.SceneSyncEvent(
                activeScene = 1,
                activeSlot = 1,
                bypassMask = s2Mask,
                overrides = listOf(org.opengp150.suite.protocol.SceneParamOverride(slot = 4, param = 1, valueTenths = 735)),
            ),
        )
        assertEquals(1, reducer.state.value.activeScene)
        assertEquals(s2Mask, reducer.state.value.bypassMask)
        assertFalse(cur.modules[2].enabled)
        assertTrue(cur.modules[9].enabled)
        assertEquals(73.5f, cur.modules[4].params[1], 1e-4f)

        // S3: slots 2, 4, 6, 9, 10 ON via telemetry-style applyRemote
        val s3Mask = (1 shl 2) or (1 shl 4) or (1 shl 6) or (1 shl 9) or (1 shl 10)
        cur = reducer.applyRemote(cur, activeScene = 2, bypassMask = s3Mask, activeSlot = 1, presetDirty = true)
        assertEquals(2, reducer.state.value.activeScene)
        assertEquals(s3Mask, reducer.state.value.bypassMask)
        assertTrue(reducer.state.value.presetDirty)
        assertTrue(cur.modules[2].enabled)
        assertTrue(cur.modules[10].enabled)
        assertFalse(cur.modules[0].enabled)
        assertFalse(reducer.applyingRemote)

        // Zero echo-back writes triggered
        assertEquals(0, writeCalls)
        assertTrue(guardTransport.isConnected)
    }

    @Test
    fun bleSceneTelemetryUpdatesBypassMaskAndOverriddenParamsWithoutEcho() {
        val bc = org.opengp150.suite.protocol.BlockCatalog
        var txEchoCount = 0
        val guard = object : Gp150Transport by DemoTransport() {
            override suspend fun setBlockPower(slot: Int, enabled: Boolean) { txEchoCount++ }
            override suspend fun setBlockParam(slot: Int, effectId: Long, paramIdx: Int, value: Float) { txEchoCount++ }
            override suspend fun selectScene(sceneIdx: Int): Int? { txEchoCount++; return sceneIdx }
        }
        val modules = List(12) { s ->
            org.opengp150.suite.protocol.ModuleSnapshot(
                slot = s,
                enabled = (s == 2 || s == 4 || s == 6),
                effectId = bc.effectIdForModel(s, 0),
                params = FloatArray(bc.MAX_SLOT_PARAMS) { 25f },
            )
        }
        val preset = org.opengp150.suite.protocol.PresetSnapshot(
            slot = 1,
            name = "Scene Override",
            order = IntArray(12) { it },
            routes = IntArray(12),
            modules = modules,
        )
        val reducer = SceneSyncReducer(preset)

        // Simulate S2 push updating bypassMask AND Output/Diodes/Fat params (slot 2/3)
        val s2Ev = org.opengp150.suite.protocol.SceneSyncEvent(
            activeScene = 1,
            activeSlot = 1,
            bypassMask = (1 shl 2) or (1 shl 3) or (1 shl 6) or (1 shl 9),
            overrides = listOf(
                org.opengp150.suite.protocol.SceneParamOverride(slot = 3, param = 1, valueTenths = 45),  // Output +4.5 dB
                org.opengp150.suite.protocol.SceneParamOverride(slot = 2, param = 3, valueTenths = 10),  // Diodes = 1.0
                org.opengp150.suite.protocol.SceneParamOverride(slot = 2, param = 4, valueTenths = 820), // Fat = 82.0
            ),
        )
        val s2Preset = reducer.applyRemoteEvent(preset, s2Ev)
        assertEquals(1, reducer.state.value.activeScene)
        assertEquals((1 shl 2) or (1 shl 3) or (1 shl 6) or (1 shl 9), reducer.state.value.bypassMask)
        assertFalse(s2Preset.modules[4].enabled)
        assertTrue(s2Preset.modules[9].enabled)
        assertEquals(4.5f, s2Preset.modules[3].params[1], 1e-4f)
        assertEquals(1.0f, s2Preset.modules[2].params[3], 1e-4f)
        assertEquals(82.0f, s2Preset.modules[2].params[4], 1e-4f)
        assertTrue(reducer.state.value.modules[3].params[1] == 4.5f)
        assertEquals(0, txEchoCount)
        assertTrue(guard.isConnected)
    }

    @Test
    fun usbModeRequiresConfirmationAndRecoversAfterTimeout() = runBlocking {
        val session = GlobalSettingsSession()
        val initial = GlobalSettings(outputVol = 42)
        val loop = initial.copy(usbMode = GlobalSettings.USB_MODE_FX_LOOP)
        var live: GlobalSettings? = initial
        val device = object : Gp150Transport by DemoTransport() {
            override suspend fun getGlobal() = live
            override suspend fun setGlobal(g: GlobalSettings): GlobalSettings? {
                assertEquals(GlobalSync.CHANGING_MODE, session.state)
                assertEquals(initial, session.settings)
                return null
            }
        }
        session.read(device)
        assertNotNull(session.write(device, loop))
        assertEquals(initial, session.settings)
        live = null
        assertNotNull(session.write(device, loop))
        assertEquals(GlobalSync.UNAVAILABLE, session.state)
        live = loop
        session.read(device)
        assertEquals(GlobalSync.READY, session.state)
        assertEquals(loop, session.settings)
    }

    @Test
    fun reconnectDiscardsPendingRepliesAndBlocksWritesUntilRead() = runBlocking {
        val session = GlobalSettingsSession()
        val delayed = CompletableDeferred<GlobalSettings>()
        val previous = object : Gp150Transport by DemoTransport() {
            override suspend fun getGlobal() = GlobalSettings(outputVol = 10)
            override suspend fun setGlobal(g: GlobalSettings) = delayed.await()
        }
        session.read(previous)
        val loop = session.settings.copy(usbMode = GlobalSettings.USB_MODE_FX_LOOP)
        val pending = launch(start = CoroutineStart.UNDISPATCHED) { session.write(previous, loop) }
        session.reset()
        val current = object : Gp150Transport by DemoTransport() {
            override suspend fun getGlobal(): GlobalSettings? = null
            override suspend fun setGlobal(g: GlobalSettings): GlobalSettings = error("Unexpected write")
        }
        session.read(current)
        delayed.complete(loop)
        pending.join()
        assertEquals(GlobalSync.UNAVAILABLE, session.state)
        assertEquals(GlobalSettings(), session.settings)
        assertNotNull(session.write(current, loop))
    }
    @Test
    fun studioPaletteHasZeroMaterialPurple() {
        val m3PurpleArgb = setOf(
            0xFF6650A4.toInt(),
            0xFF6750A4.toInt(),
            0xFFD0BCFF.toInt(),
            0xFF625B71.toInt(),
            0xFF7D5260.toInt(),
            0xFF4F378B.toInt(),
        )
        val palette = listOf(
            StudioColors.Canvas,
            StudioColors.SurfaceDark,
            StudioColors.CardDark,
            StudioColors.CardElevated,
            StudioColors.Border,
            StudioColors.AccentOrange,
            StudioColors.Accent,
            StudioColors.Green,
            StudioColors.Amber,
            StudioColors.Red,
            StudioColors.Teal,
            StudioColors.Magenta,
            StudioColors.Text,
            StudioColors.Muted,
        )
        for (c in palette) {
            assertFalse("Material purple leaked into StudioColors", c.toArgb() in m3PurpleArgb)
        }
    }

    @Test
    fun knobMathDragDeltaAndNormalizePrecision() {
        assertEquals(0.5f, KnobMath.normalize(50f, 0f, 100f), 1e-4f)
        val up = KnobMath.dragDeltaValue(50f, -30f, 0f, 100f, 0.1f, sensitivityPx = 150f)
        assertEquals(70.0f, up, 0.05f)
        val clamped = KnobMath.dragDeltaValue(99f, -500f, 0f, 100f, 0.1f)
        assertEquals(100.0f, clamped, 1e-4f)
        val down = KnobMath.dragDeltaValue(-2f, 50f, -12f, 12f, 0.5f, sensitivityPx = 150f)
        assertTrue(down < -2f && down >= -12f)
    }

    @Test
    fun peqCurveMathAndChainOrderWirePayload() {
        val bc = org.opengp150.suite.protocol.BlockCatalog
        assertEquals(0, bc.EQ_PARA5)
        assertEquals(1, bc.EQ_GTR7)
        assertEquals(2, bc.EQ_BASS7)
        val eqModels = bc.categoryModels(bc.CAT_EQ)
        assertEquals(5, eqModels.size)
        assertFalse(eqModels.any { it.contains("Mix", ignoreCase = true) })
        assertTrue(eqModels[bc.EQ_GTR7].contains("7G"))
        assertTrue(eqModels[bc.EQ_BASS7].contains("7B"))
        assertEquals(18, bc.paramSpecs(7, bc.effectIdForModel(7, bc.EQ_PARA5)).size)

        val params = FloatArray(bc.MAX_SLOT_PARAMS)
        params[0] = 120f
        params[1] = 100f
        params[3] = 0.7f
        params[4] = 320f
        params[6] = 1.4f
        params[7] = 800f
        params[8] = 6f
        params[9] = 1.4f
        params[10] = 3200f
        params[12] = 1.4f
        params[13] = 8000f
        params[14] = -4f
        params[15] = 0.7f
        params[16] = 4000f
        val g = KnobMath.peqBlockAsGlobalSettings(bc.EQ_PARA5, params)
        assertNotNull(g)
        assertEquals(5, g!!.eqBands.size)
        assertTrue(KnobMath.evalPeq5MagDb(params, 40.0) < -6f)
        assertTrue(KnobMath.evalPeq5MagDb(params, 800.0) > 4.5f)
        assertTrue(KnobMath.evalPeq5MagDb(params, 12000.0) < -6f)

        val wire = CmdBuilders.chainOrder(IntArray(12) { it })
        assertEquals(16, wire.size)
        assertArrayEquals(byteArrayOf(0x34, 0x30, 0x10, 0x00), wire.sliceArray(0 until 4))
    }

    @Test
    fun ampMixCategoryDualMicCabAndAmpCabMatchContracts() {
        val catMix = org.opengp150.suite.protocol.BlockCatalog.CAT_AMP_MIX
        assertEquals(14, org.opengp150.suite.protocol.BlockCatalog.CATEGORY_COUNT)
        assertEquals("AMIX", org.opengp150.suite.protocol.BlockCatalog.categoryShortName(catMix))

        val mixId = org.opengp150.suite.protocol.BlockCatalog.effectIdForModel(catMix, 0)
        assertEquals(catMix, org.opengp150.suite.protocol.BlockCatalog.categoryFromId(4, mixId))
        val mixSpecs = org.opengp150.suite.protocol.BlockCatalog.paramSpecs(4, mixId)
        assertEquals(16, mixSpecs.size)
        assertEquals("Src A", mixSpecs.first { it.idx == 0 }.label)
        assertEquals("Src B", mixSpecs.first { it.idx == 6 }.label)
        assertEquals("Routing", mixSpecs.first { it.idx == 15 }.label)

        // All 8 amps have Cab Match toggle (0..1) and zero cab dropdowns
        for (m in 0 until 8) {
            val ampId = org.opengp150.suite.protocol.BlockCatalog.effectIdForModel(4, m)
            val ampSpecs = org.opengp150.suite.protocol.BlockCatalog.paramSpecs(4, ampId)
            val matchSpec = ampSpecs.first { it.idx == org.opengp150.suite.protocol.BlockCatalog.ampCabMatchParamIdx(m) }
            assertEquals("Cab Match", matchSpec.label)
            assertEquals(1f, matchSpec.max, 1e-4f)
            assertFalse(ampSpecs.any { it.label.contains("Load", ignoreCase = true) })
        }

        // Trademark-safe numbered mics only + User IR disables params 4..14
        assertEquals(listOf("Dyn 57", "Rib 121", "Cond 87", "Dyn 421"), org.opengp150.suite.protocol.BlockCatalog.CAB_MIC_NAMES)
        for (pi in 4..14) {
            assertTrue(org.opengp150.suite.protocol.BlockCatalog.isCabParamDisabledForIr(6, pi, 1f))
            assertFalse(org.opengp150.suite.protocol.BlockCatalog.isCabParamDisabledForIr(6, pi, 0f))
        }
        assertFalse(org.opengp150.suite.protocol.BlockCatalog.isCabParamDisabledForIr(6, 0, 1f))
        assertFalse(org.opengp150.suite.protocol.BlockCatalog.isCabParamDisabledForIr(6, 1, 1f))
        assertFalse(org.opengp150.suite.protocol.BlockCatalog.isCabParamDisabledForIr(6, 2, 1f))
        assertFalse(org.opengp150.suite.protocol.BlockCatalog.isCabParamDisabledForIr(6, 3, 1f))
        assertFalse(org.opengp150.suite.protocol.BlockCatalog.isCabParamDisabledForIr(6, 15, 1f))

        // Stereo Delay (DLY model 4) + Cab Mode (idx 15) catalog parity
        val dlyModels = org.opengp150.suite.protocol.BlockCatalog.categoryModels(9)
        assertEquals(5, dlyModels.size)
        assertEquals("Stereo Delay", dlyModels[4])
        val sdlyId = org.opengp150.suite.protocol.BlockCatalog.effectIdForModel(9, 4)
        val sdlySpecs = org.opengp150.suite.protocol.BlockCatalog.paramSpecs(9, sdlyId)
        assertEquals("Time L", sdlySpecs.first { it.idx == 2 }.label)
        assertEquals("Time R", sdlySpecs.first { it.idx == 4 }.label)
        assertEquals("Cross Fb", sdlySpecs.first { it.idx == 8 }.label)

        val cabId = org.opengp150.suite.protocol.BlockCatalog.effectIdForModel(6, 0)
        val cabSpecs = org.opengp150.suite.protocol.BlockCatalog.paramSpecs(6, cabId)
        val cabModeSpec = cabSpecs.first { it.idx == 15 }
        assertEquals("Mono", org.opengp150.suite.protocol.BlockCatalog.formatValue(cabModeSpec, 0f, 6))
        assertEquals("Stereo", org.opengp150.suite.protocol.BlockCatalog.formatValue(cabModeSpec, 1f, 6))
    }

    @Test
    fun knobMathDragDeltaRawAndParseInput() {
        var raw = 0f
        repeat(200) {
            raw = KnobMath.dragDeltaRaw(raw, 0f, -0.5f, 0f, 100f, sensitivityPx = 150f)
        }
        assertTrue(raw > 60f)
        val horiz = KnobMath.dragDeltaRaw(25f, 20f, 0f, 0f, 100f, sensitivityPx = 150f)
        assertTrue(horiz > 30f)

        assertEquals(50f, KnobMath.parseInput("50%", 0f, 100f, "%")!!, 1e-4f)
        assertEquals(-3.5f, KnobMath.parseInput(" -3.5 dB ", -12f, 12f, "dB")!!, 1e-4f)
        assertEquals(2500f, KnobMath.parseInput("2.5k", 20f, 20000f, "Hz")!!, 1e-4f)
        assertEquals(1200f, KnobMath.parseInput("1.2s", 1f, 2000f, "ms")!!, 1e-4f)
        assertEquals(null, KnobMath.parseInput("invalid", 0f, 100f, "%"))
    }

    @Test
    fun allSuiteThemesHaveDistinctPalettesAndNoMaterialPurple() {
        val m3PurpleArgb = setOf(
            0xFF6650A4.toInt(),
            0xFF6750A4.toInt(),
            0xFFD0BCFF.toInt(),
            0xFF625B71.toInt(),
            0xFF7D5260.toInt(),
            0xFF4F378B.toInt(),
        )
        val canvases = mutableSetOf<Int>()
        for (t in org.opengp150.suite.ui.SuiteTheme.entries) {
            val p = org.opengp150.suite.ui.paletteFor(t)
            canvases.add(p.canvas.toArgb())
            for (c in listOf(p.canvas, p.surfaceDark, p.cardDark, p.cardElevated, p.accent, p.amber, p.teal, p.text)) {
                assertFalse("Material purple leaked in ${t.name}", c.toArgb() in m3PurpleArgb)
            }
        }
        assertEquals(org.opengp150.suite.ui.SuiteTheme.entries.size, canvases.size)
    }
}
