package com.artem.easyremote

/**
 * Where a PC can be reached from. A PC has several addresses: the ones on the home network and,
 * when the PC runs Tailscale, a 100.x / *.ts.net one that works from any network.
 * "Local" = reachable only from the same network; everything else needs remote access.
 */
object Addr {
    private fun octets(host: String): List<Int>? {
        val p = host.split('.')
        if (p.size != 4) return null
        val n = p.map { it.toIntOrNull() ?: return null }
        return if (n.all { it in 0..255 }) n else null
    }

    private fun isIpv6(h: String) = h.contains(':')

    /** True when [host] can only be a device on the local network (private / link-local / .local names). */
    fun isLocal(host: String): Boolean {
        val h = host.trim().trim('[', ']').lowercase().trimEnd('.')
        if (h.isEmpty()) return false
        octets(h)?.let { (a, b) ->
            return a == 127 || a == 10 || (a == 172 && b in 16..31) || (a == 192 && b == 168) || (a == 169 && b == 254)
        }
        if (isIpv6(h)) {
            return h == "::1" || h.startsWith("fe8") || h.startsWith("fe9") || h.startsWith("fea") ||
                h.startsWith("feb") || h.startsWith("fc") || h.startsWith("fd")
        }
        if (h.endsWith(".ts.net")) return false
        // plain LAN names: "mypc", "mypc.local", "mypc.lan"
        return !h.contains('.') || h.endsWith(".local") || h.endsWith(".lan") ||
            h.endsWith(".home.arpa") || h.endsWith(".localdomain")
    }

    /** Tailscale address: 100.64.0.0/10 or a MagicDNS name. */
    fun isTailscale(host: String): Boolean {
        val h = host.trim().lowercase().trimEnd('.')
        octets(h)?.let { (a, b) -> return a == 100 && b in 64..127 }
        return h.endsWith(".ts.net")
    }

    /** Every address known for [pc]: the last one that worked first. */
    fun known(pc: Pc): List<String> = (listOf(pc.host) + pc.addrs).filter { it.isNotBlank() }.distinct()

    class Target(val host: String, val port: Int)

    /**
     * What to try, in order. [seen] is the address mDNS currently shows for this PC (certainly on the
     * network, so first). Local addresses go before remote ones. With [remoteAllowed] false the remote
     * ones are left out and [Plan.locked] says some were skipped.
     */
    class Plan(val targets: List<Target>, val locked: Boolean)

    fun plan(pc: Pc, seen: Target?, remoteAllowed: Boolean): Plan {
        val all = ArrayList<Target>()
        if (seen != null) all.add(seen)
        for (h in known(pc)) all.add(Target(h, pc.port))
        val unique = all.distinctBy { it.host.lowercase() to it.port }
        val (local, remote) = unique.partition { isLocal(it.host) }
        return if (remoteAllowed) Plan(local + remote, false) else Plan(local, remote.isNotEmpty())
    }

    /**
     * [pc] after a successful connection to [host]:[port]: that address becomes the preferred one and the
     * addresses the PC reported replace the stale ones. An old agent reports nothing: keep what we had.
     */
    fun learned(pc: Pc, host: String, port: Int, reported: List<String>, macs: List<String> = emptyList()): Pc {
        val clean = reported.map { it.trim() }.filter { it.isNotEmpty() }.distinct()
        val others = if (clean.isEmpty()) known(pc) else clean
        val cards = macs.mapNotNull { m -> m.trim().lowercase().takeIf { Wake.macBytes(it) != null } }.distinct()
        return pc.copy(
            host = host, port = port,
            addrs = others.filter { !it.equals(host, ignoreCase = true) },
            macs = cards.ifEmpty { pc.macs },
        )
    }
}
