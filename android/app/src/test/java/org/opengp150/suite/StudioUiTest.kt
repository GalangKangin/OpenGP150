// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite

import androidx.compose.ui.graphics.toArgb
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengp150.suite.protocol.CmdBuilders
import org.opengp150.suite.ui.KnobMath
import org.opengp150.suite.ui.StudioColors

class StudioUiTest {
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
        val params = FloatArray(15)
        params[0] = 120f
        params[3] = 6f
        params[4] = 800f
        params[5] = 1.4f
        params[11] = 4000f
        val g = KnobMath.peqBlockAsGlobalSettings(3, params)
        assertNotNull(g)
        assertTrue(KnobMath.evalEqMagDb(g!!, 40.0) < -6f)
        assertTrue(KnobMath.evalEqMagDb(g, 800.0) > 4.5f)
        assertTrue(KnobMath.evalEqMagDb(g, 12000.0) < -6f)

        val wire = CmdBuilders.chainOrder(IntArray(12) { it })
        assertEquals(16, wire.size)
        assertArrayEquals(byteArrayOf(0x34, 0x30, 0x10, 0x00), wire.sliceArray(0 until 4))
    }

    @Test
    fun ampMixCategoryDualMicCabAndAmpCabMatchContracts() {
        val catMix = org.opengp150.suite.protocol.BlockCatalog.CAT_AMP_MIX
        assertEquals(13, org.opengp150.suite.protocol.BlockCatalog.CATEGORY_COUNT)
        assertEquals("AMIX", org.opengp150.suite.protocol.BlockCatalog.categoryShortName(catMix))

        val mixId = org.opengp150.suite.protocol.BlockCatalog.effectIdForModel(catMix, 0)
        assertEquals(catMix, org.opengp150.suite.protocol.BlockCatalog.categoryFromId(4, mixId))
        val mixSpecs = org.opengp150.suite.protocol.BlockCatalog.paramSpecs(4, mixId)
        assertEquals(15, mixSpecs.size)
        assertEquals("Src A", mixSpecs.first { it.idx == 0 }.label)
        assertEquals("Src B", mixSpecs.first { it.idx == 6 }.label)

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
    }
}
