package com.artem.easyremote

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetAddress

/** Wake-on-LAN: a "magic packet" tells a sleeping PC's network card to switch the PC on. Works on the local network only. */
object Wake {
    /** `aa:bb:cc:dd:ee:ff` / `AA-BB-…` → 6 bytes, or null. */
    fun macBytes(mac: String): ByteArray? {
        val parts = mac.trim().split(':', '-')
        if (parts.size != 6) return null
        val out = ByteArray(6)
        for ((i, p) in parts.withIndex()) {
            if (p.length != 2) return null
            out[i] = (p.toIntOrNull(16) ?: return null).toByte()
        }
        return out
    }

    /** 6 × 0xFF, then the MAC 16 times (102 bytes). */
    fun magicPacket(mac: ByteArray): ByteArray {
        require(mac.size == 6)
        val p = ByteArray(6 + 16 * 6) { 0xFF.toByte() }
        for (i in 0 until 16) System.arraycopy(mac, 0, p, 6 + i * 6, 6)
        return p
    }

    /** Broadcast address of the network that [ip] (4 bytes) with [prefix] bits belongs to. */
    fun directedBroadcast(ip: ByteArray, prefix: Int): ByteArray {
        require(ip.size == 4 && prefix in 0..32)
        val mask = if (prefix == 0) 0 else (-1 shl (32 - prefix))
        val addr = ip.fold(0) { a, b -> (a shl 8) or (b.toInt() and 0xFF) }
        val bc = addr or mask.inv()
        return ByteArray(4) { i -> (bc ushr (24 - 8 * i)).toByte() }
    }

    /** Broadcast addresses to send to: the Wi-Fi network's own broadcast address and the general one. */
    private fun targets(context: Context): List<InetAddress> {
        val out = ArrayList<InetAddress>()
        try {
            val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
            // the Wi-Fi network, even if mobile data is the default one
            val net = cm.allNetworks.firstOrNull { cm.getNetworkCapabilities(it)?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true }
                ?: cm.activeNetwork
            cm.getLinkProperties(net)?.linkAddresses?.forEach { la ->
                val a = la.address
                if (a is Inet4Address) out.add(InetAddress.getByAddress(directedBroadcast(a.address, la.prefixLength)))
            }
        } catch (_: Exception) {
        }
        out.add(InetAddress.getByName("255.255.255.255"))
        return out.distinct()
    }

    /** Send the magic packet for each MAC (to ports 9 and 7). Blocking: call from a background thread. Returns packets sent. */
    fun send(context: Context, macs: List<String>): Int {
        val dest = targets(context)
        var sent = 0
        DatagramSocket().use { s ->
            s.broadcast = true
            for (mac in macs.mapNotNull { macBytes(it) }) {
                val data = magicPacket(mac)
                for (d in dest) for (port in intArrayOf(9, 7)) {
                    try {
                        s.send(DatagramPacket(data, data.size, d, port))
                        sent++
                    } catch (_: Exception) {
                    }
                }
            }
        }
        return sent
    }
}
