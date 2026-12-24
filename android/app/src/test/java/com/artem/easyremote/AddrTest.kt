package com.artem.easyremote

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AddrTest {
    private fun pc(host: String = "192.168.1.5", addrs: List<String> = emptyList()) =
        Pc("ab".repeat(32), "PC", host, 47821, "id", "tok", addrs)

    @Test fun lanAddressesAreLocal() {
        for (h in listOf("192.168.0.7", "10.1.2.3", "172.16.0.1", "172.31.255.1", "169.254.3.4", "127.0.0.1",
            "mypc", "mint-pc.local", "mypc.lan", "fe80::1", "fd12::5", "[fe80::2]", "MINT-PC.LOCAL.")) {
            assertTrue(h, Addr.isLocal(h))
        }
    }

    @Test fun everythingElseIsRemote() {
        for (h in listOf("100.101.102.103", "100.64.0.1", "100.127.255.1", "172.15.0.1", "172.32.0.1", "8.8.8.8",
            "mypc.tail1234.ts.net", "example.com", "2001:db8::1", "")) {
            assertFalse(h, Addr.isLocal(h))
        }
    }

    @Test fun tailscaleRange() {
        assertTrue(Addr.isTailscale("100.64.0.1"))
        assertTrue(Addr.isTailscale("100.127.1.1"))
        assertTrue(Addr.isTailscale("pc.tailnet.ts.net"))
        assertFalse(Addr.isTailscale("100.63.0.1"))
        assertFalse(Addr.isTailscale("100.128.0.1"))
        assertFalse(Addr.isTailscale("192.168.1.1"))
    }

    @Test fun planPutsLocalFirstAndLastWorkingFirst() {
        val p = Addr.plan(pc(host = "100.90.1.1", addrs = listOf("192.168.1.5", "10.0.0.9")), null, true)
        assertEquals(listOf("192.168.1.5", "10.0.0.9", "100.90.1.1"), p.targets.map { it.host })
        assertFalse(p.locked)
    }

    @Test fun planUsesMdnsAddressFirstWithoutDuplicates() {
        val p = Addr.plan(pc(addrs = listOf("100.90.1.1")), Addr.Target("192.168.1.5", 50000), true)
        assertEquals(listOf("192.168.1.5:50000", "192.168.1.5:47821", "100.90.1.1:47821"),
            p.targets.map { "${it.host}:${it.port}" })
    }

    @Test fun planWithoutRemoteAccessSkipsRemoteAddresses() {
        val p = Addr.plan(pc(addrs = listOf("100.90.1.1", "pc.x.ts.net")), null, false)
        assertEquals(listOf("192.168.1.5"), p.targets.map { it.host })
        assertTrue(p.locked)
    }

    @Test fun planWithOnlyLocalAddressesIsNotLocked() {
        assertFalse(Addr.plan(pc(), null, false).locked)
    }

    @Test fun learnedAddressesReplaceStaleOnes() {
        val got = Addr.learned(pc(addrs = listOf("192.168.1.99")), "192.168.1.5", 47821, listOf("192.168.1.5", "100.90.1.1"))
        assertEquals("192.168.1.5", got.host)
        assertEquals(listOf("100.90.1.1"), got.addrs)
    }

    @Test fun oldAgentReportsNothingSoKnownAddressesStay() {
        val got = Addr.learned(pc(host = "192.168.1.5", addrs = listOf("100.90.1.1")), "192.168.1.6", 47821, emptyList())
        assertEquals("192.168.1.6", got.host)
        assertEquals(listOf("192.168.1.5", "100.90.1.1"), got.addrs)
    }

    @Test fun connectingOverTailscaleKeepsTheLanAddress() {
        val got = Addr.learned(pc(), "100.90.1.1", 47821, listOf("192.168.1.5", "100.90.1.1"))
        assertEquals("100.90.1.1", got.host)
        assertEquals(listOf("192.168.1.5"), got.addrs)
    }

    @Test fun pcJsonRoundTripAndOldFormat() {
        val p = pc(addrs = listOf("100.90.1.1"))
        assertEquals(p, pcFromJson(pcToJson(p)))
        val old = pcToJson(p).apply { remove("addrs") }
        assertEquals(emptyList<String>(), pcFromJson(old).addrs)
    }

    @Test fun syncFlagSurvivesJsonAndDefaultsToFalse() {
        val p = pc().copy(sync = true)
        assertTrue(pcFromJson(pcToJson(p)).sync)
        assertFalse(pcFromJson(pcToJson(pc()).apply { remove("sync") }).sync)
    }

    @Test fun readyFrameAddresses() {
        assertEquals(listOf("192.168.1.5", "100.90.1.1"),
            parseAddrs(JSONObject("""{"t":"ready","build":"x","addrs":["192.168.1.5","","100.90.1.1"]}""")))
        assertEquals(emptyList<String>(), parseAddrs(JSONObject("""{"t":"ready"}""")))
    }
}
