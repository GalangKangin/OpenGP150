// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengp150.suite.protocol.NamDiagSnapshot
import org.opengp150.suite.protocol.ProtocolConst
import org.opengp150.suite.protocol.WhiteboxCatalog
import org.opengp150.suite.protocol.WhiteboxRoutingPreset
import org.opengp150.suite.protocol.WhiteboxSpec
import org.opengp150.suite.protocol.WhiteboxStage

class WhiteboxTest {
    @Test
    fun routingPermsPresetsAndSwapMatchRustContract() {
        assertEquals(0x330FA, ProtocolConst.CMD_CUSTOM_WHITEBOX)
        assertEquals(0x330EC, ProtocolConst.CMD_CUSTOM_NAM_DIAG)
        assertEquals(24, WhiteboxCatalog.ROUTING_PERMS_4.size)
        assertEquals(24, WhiteboxCatalog.ROUTING_PERMS_4.toSet().size)
        assertEquals(listOf(0, 1, 2, 3), WhiteboxCatalog.ROUTING_PERMS_4[0])  // Classic
        assertEquals(listOf(0, 1, 3, 2), WhiteboxCatalog.ROUTING_PERMS_4[1])  // LegacyPostEq
        assertEquals(listOf(0, 2, 1, 3), WhiteboxCatalog.ROUTING_PERMS_4[2])  // PreStack
        assertEquals(listOf(1, 0, 2, 3), WhiteboxCatalog.ROUTING_PERMS_4[6])  // PostPreampEq

        val base = WhiteboxSpec()
        val mid = base.withRoutingPreset(WhiteboxRoutingPreset.MID_STACK)
        assertEquals(24, mid.routingCode())
        assertTrue(mid.midStackSplit)
        assertEquals(WhiteboxRoutingPreset.MID_STACK, mid.routingPreset())

        val swapped = base.swapRoutingStages(1, 2)
        assertEquals(listOf(0, 2, 1, 3), swapped.routingOrder)
        assertFalse(swapped.midStackSplit)
        assertEquals(WhiteboxRoutingPreset.PRE_STACK, swapped.routingPreset())
        assertEquals(2, swapped.routingCode())
    }

    @Test
    fun owbx80ByteRoundTripPacksRoutingAndSchematicIdInByte7() {
        val spec = WhiteboxSpec(
            enabled = false,
            topology = 2,
            routingOrder = listOf(0, 2, 1, 3),
            activeSchematicId = 3, // CT120
            name = "Citrus Test",
            preHpfHz = 62.5f,
            driveDb = 33.5f,
            bass = 64f,
            mid = 70f,
            treble = 54f,
            levelDb = -1.5f,
        )
        val wire = spec.encode()
        assertEquals(80, wire.size)
        assertEquals('O'.code.toByte(), wire[0])
        assertEquals('W'.code.toByte(), wire[1])
        assertEquals('B'.code.toByte(), wire[2])
        assertEquals('X'.code.toByte(), wire[3])
        assertEquals(0, wire[6].toInt())
        val byte7 = wire[7].toInt() and 0xFF
        assertEquals(2, byte7 and 0x1F)
        assertEquals(3, (byte7 ushr 5) and 0x07)

        val dec = WhiteboxSpec.decode(wire)
        assertNotNull(dec)
        assertEquals(spec, dec)

        // Mid-Stack (code 24) + TRDCH3 (id 7) round-trip
        val midSpec = spec.withRoutingPreset(WhiteboxRoutingPreset.MID_STACK).copy(activeSchematicId = 7, enabled = true)
        val decMid = WhiteboxSpec.decode(midSpec.encode())!!
        assertTrue(decMid.midStackSplit)
        assertEquals(24, decMid.routingCode())
        assertEquals(7, decMid.activeSchematicId)
        assertTrue(decMid.enabled)
    }

    @Test
    fun ampNetlistRoutingRoundTripAndBuiltinSchematicSeeds() {
        assertEquals(16, WhiteboxCatalog.BUILTIN_AMPS.size)
        // Verify OWBX 80 B v1 high-bit activeSchematicId packing (out[6] bits 1..3) across ALL 16 amps
        for (id in 0 until 16) {
            val s = WhiteboxSpec.fromBuiltin(id, enabled = (id % 2 == 1))
            val enc = s.encode()
            assertEquals(80, enc.size)
            val dec = WhiteboxSpec.decode(enc)!!
            assertEquals(id, dec.activeSchematicId)
            assertEquals(id % 2 == 1, dec.enabled)
            assertEquals(WhiteboxCatalog.ampCategory(id), WhiteboxCatalog.BUILTIN_AMPS[id].category)
        }
        val ct = WhiteboxSpec.fromBuiltin(3, enabled = false)
        assertEquals(3, ct.activeSchematicId)
        assertEquals("Citrus Roar 120", ct.name)
        assertFalse(ct.enabled)

        val custom = ct.withRoutingPreset(WhiteboxRoutingPreset.MID_STACK).copy(driveDb = 36f)
        val text = custom.toAmpNetlist()
        assertTrue(text.contains("[routing]"))
        assertTrue(text.contains("preset = mid_stack"))
        assertTrue(text.contains("schematic = ct120"))
        val parsed = WhiteboxSpec.fromAmpNetlist(text)
        assertTrue(parsed.midStackSplit)
        assertEquals(3, parsed.activeSchematicId)
        assertEquals(36f, parsed.driveDb, 1e-3f)

        val customOrder = """
            [routing]
            preset = custom
            order = tonestack, pre, power, preamp
            schematic = stk800
            [preamp]
            drive_db = 28.0 dB
        """.trimIndent()
        val p2 = WhiteboxSpec.fromAmpNetlist(customOrder)
        assertEquals(
            listOf(WhiteboxStage.TONESTACK, WhiteboxStage.PRE, WhiteboxStage.POWER, WhiteboxStage.PREAMP),
            p2.routingOrder,
        )
        assertEquals(2, p2.activeSchematicId)
        assertEquals(28.0f, p2.driveDb, 1e-3f)
    }

    @Test
    fun namDiagTelemetryDecodesWbCycles() {
        val raw = ByteArray(52)
        raw[34] = 150.toByte() // 600 MHz
        raw[35] = 52
        // wb_cycles = 28300 LE = 0x00006E8C
        raw[48] = 0x8C.toByte()
        raw[49] = 0x6E.toByte()
        val dec = NamDiagSnapshot.decode(raw)
        assertNotNull(dec)
        assertEquals(600, dec!!.cpuMhz)
        assertEquals(52, dec.dieTempC)
        assertEquals(28300L, dec.wbCycles)
    }
}
