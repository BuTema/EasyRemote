package com.artem.easyremote.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import com.artem.easyremote.AppViewModel

/**
 * Settings card for the "remote access" subscription (Google Play build only; the direct build has
 * no limit, so nothing is shown there). Remote access = connecting from outside the home network
 * through Tailscale, which is a separate free app and account.
 */
@Composable
fun RemoteAccessSection(vm: AppViewModel) {
    val wall by vm.paywall.state.collectAsState()
    if (!wall.enabled) return
    val context = LocalContext.current
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Remote access", style = MaterialTheme.typography.titleMedium)
            Text(
                "On your home Wi-Fi EasyRemote is free. To control a PC from another network (mobile data, office, " +
                    "a trip), the phone and the PC connect through Tailscale.",
                style = MaterialTheme.typography.bodySmall,
            )
            if (wall.remoteAllowed) {
                Text("Remote access is active.", style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary)
            } else {
                Button(
                    onClick = { context.findActivity()?.let { vm.paywall.subscribeRemote(it) } },
                    enabled = !wall.busy,
                    modifier = Modifier.fillMaxWidth(),
                ) { Text("Subscribe" + (wall.remotePrice?.let { " – $it / month" } ?: "")) }
            }
            wall.message?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
            Text(
                "Set-up: install the free Tailscale app on the phone and on the PC and sign in to the same Tailscale " +
                    "account on both. Then run  easyremote status  on the PC: it shows the Tailscale address. " +
                    "The first time, open the PC from this phone on the same Wi-Fi so the app can learn it. " +
                    "Tailscale is a separate service with its own account and terms; it is not part of EasyRemote. " +
                    "Cancel the subscription any time in Google Play.",
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
}
