@file:OptIn(ExperimentalMaterial3Api::class)

package com.artem.easyremote.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.foundation.clickable
import androidx.compose.material3.TextButton
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.artem.easyremote.RemoteHub
import com.artem.easyremote.AppViewModel

@Composable
fun SettingsScreen(vm: AppViewModel) {
    val s = vm.settings
    val natural by s.naturalScroll.collectAsState()
    val speed by s.pointerSpeed.collectAsState()
    val volKeys by s.volumeKeys.collectAsState()
    val awake by s.keepScreenOn.collectAsState()
    val straight by s.straightAssist.collectAsState()
    val player by s.playerNotification.collectAsState()
    val plain by s.plainNotification.collectAsState()
    val phoneName by s.phoneName.collectAsState()
    var renamingPhone by remember { mutableStateOf(false) }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Settings") },
                navigationIcon = {
                    IconButton(onClick = { vm.back() }) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
                    }
                },
            )
        },
    ) { padding ->
        Column(
            Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState()).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            Row(Modifier.fillMaxWidth().clickable { renamingPhone = true }, verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("This phone's name", style = MaterialTheme.typography.titleMedium)
                    Text(
                        s.effectivePhoneName() + " · how your PCs list this phone",
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                TextButton(onClick = { renamingPhone = true }) { Text("Rename") }
            }
            Column {
                Text("Pointer speed", style = MaterialTheme.typography.titleMedium)
                Slider(value = speed, onValueChange = { s.setPointerSpeed(it) }, valueRange = 0.5f..2.5f)
            }
            SwitchRow("Straight-line assist", "Smooths out small sideways wobble while your finger moves in a straight line", straight) { s.setStraightAssist(it) }
            SwitchRow("Natural scrolling", "Two fingers up moves the page up, like on a phone", natural) { s.setNaturalScroll(it) }
            SwitchRow("Phone volume buttons control the PC", "While a PC is connected", volKeys) { s.setVolumeKeys(it) }
            SwitchRow("Keep screen on", "Uses more battery; the connection pauses when the screen is off", awake) { s.setKeepScreenOn(it) }
            SwitchRow(
                "Player in notifications",
                "Rewind, pause and volume in the notification and on the lock screen while connected. Keeps the connection while the app is in the background.",
                player,
            ) { s.setPlayerNotification(it) }
            SwitchRow(
                "Show the player as a regular notification",
                "Turn this on if the player does not appear in the notification shade or on the lock screen (some systems hide media notifications).",
                plain,
            ) { s.setPlainNotification(it) }
            PlayerStatus()
            RemoteAccessSection(vm)
            AboutSection(vm)
        }
    }

    if (renamingPhone) {
        RenameDialog(
            title = "Rename this phone",
            label = "Phone name",
            initial = s.effectivePhoneName(),
            hint = "Shown in the PC's list of paired phones (easyremote devices, tray menu).",
            onSave = { vm.renamePhone(it); renamingPhone = false },
            onDismiss = { renamingPhone = false },
        )
    }
}

@Composable
internal fun SwitchRow(title: String, subtitle: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            Text(subtitle, style = MaterialTheme.typography.bodySmall)
        }
        Switch(checked = checked, onCheckedChange = onChange)
    }
}


/** What the player notification is doing: for finding out why it does not show. */
@Composable
private fun PlayerStatus() {
    val context = androidx.compose.ui.platform.LocalContext.current
    val log by RemoteHub.log.collectAsState()
    val nm = context.getSystemService(android.app.NotificationManager::class.java)
    val allowed = androidx.core.app.NotificationManagerCompat.from(context).areNotificationsEnabled()
    val channel = nm.getNotificationChannel("player_v3")?.importance
    val shown = nm.activeNotifications.any { it.id == 7 }
    Column(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
        Text("Player status", style = MaterialTheme.typography.labelLarge)
        Text(
            "Android ${android.os.Build.VERSION.SDK_INT} · notifications ${if (allowed) "allowed" else "BLOCKED"} · " +
                "channel importance ${channel ?: "not created yet"} · notification ${if (shown) "showing" else "not showing"}",
            style = MaterialTheme.typography.bodySmall,
        )
        androidx.compose.material3.OutlinedButton(onClick = { com.artem.easyremote.PlayerService.startTest(context) }) {
            Text("Show the player for 1 minute (test)")
        }
        if (log.isEmpty()) Text("Nothing yet: connect to a PC, then come back here.", style = MaterialTheme.typography.bodySmall)
        log.forEach { Text(it, style = MaterialTheme.typography.bodySmall) }
    }
}
