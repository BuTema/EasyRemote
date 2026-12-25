package com.artem.easyremote.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.FastForward
import androidx.compose.material.icons.filled.FastRewind
import androidx.compose.material.icons.filled.Fullscreen
import androidx.compose.material.icons.filled.FullscreenExit
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.VolumeOff
import androidx.compose.material.icons.filled.VolumeDown
import androidx.compose.material.icons.filled.VolumeUp
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.artem.easyremote.Proto
import com.artem.easyremote.RemoteController
import com.artem.easyremote.VolumeInfo
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * Touch-friendly button that fires on finger-down (no tap delay) and can repeat while held.
 */
@Composable
fun PadButton(
    description: String,
    modifier: Modifier = Modifier,
    label: String? = null,
    icon: ImageVector? = null,
    active: Boolean = false,
    /** red background (used by Mute while the PC is muted) */
    danger: Boolean = false,
    repeat: Boolean = false,
    repeatMs: Long = 90L,
    /** also fires once when the button is held for [LONG_PRESS_MS] (the normal press has already fired on touch-down) */
    onLongPress: (() -> Unit)? = null,
    /** custom content drawn in the foreground colour instead of [icon] / [label] */
    content: (@Composable (fg: Color) -> Unit)? = null,
    onPress: () -> Unit,
) {
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    val current by rememberUpdatedState(onPress)
    val currentLong by rememberUpdatedState(onLongPress)
    var pressed by remember { mutableStateOf(false) }
    val scheme = MaterialTheme.colorScheme
    val bg = when {
        danger -> if (pressed) Color(0xFFB71C1C) else Color(0xFFD32F2F)
        pressed -> scheme.primary
        active -> scheme.tertiaryContainer
        else -> scheme.secondaryContainer
    }
    val fg = when {
        danger -> Color.White
        pressed -> scheme.onPrimary
        active -> scheme.onTertiaryContainer
        else -> scheme.onSecondaryContainer
    }
    Box(
        modifier
            .clip(RoundedCornerShape(14.dp))
            .background(bg)
            .semantics(mergeDescendants = true) {
                contentDescription = description
                role = Role.Button
                onClick(label = description) { current(); true }
            }
            .pointerInput(repeat, repeatMs, onLongPress != null) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    pressed = true
                    view.performHapticFeedback(android.view.HapticFeedbackConstants.KEYBOARD_TAP)
                    current()
                    val job = if (repeat) {
                        scope.launch {
                            delay(400)
                            while (true) {
                                current()
                                delay(repeatMs)
                            }
                        }
                    } else if (currentLong != null) {
                        scope.launch {
                            delay(LONG_PRESS_MS)
                            view.performHapticFeedback(android.view.HapticFeedbackConstants.LONG_PRESS)
                            currentLong?.invoke()
                        }
                    } else {
                        null
                    }
                    waitForUpOrCancellation()
                    job?.cancel()
                    pressed = false
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        if (content != null) content(fg)
        if (icon != null) Icon(icon, contentDescription = null, tint = fg)
        if (label != null) Text(label, color = fg, fontWeight = FontWeight.SemiBold)
    }
}

private const val LONG_PRESS_MS = 500L

private val CELL_HEIGHT = 50.dp
/** gap between the media buttons */
private val CELL_GAP = 6.dp
/** gap between the arrow / Esc / Enter buttons: half of the media gap */
private val NAV_GAP = 3.dp
/** the rows of both groups use the same vertical gap so that they stay aligned */
private val ROW_GAP = 3.dp
/** clear space between the navigation group and the media group */
private val GROUP_GAP = 24.dp

/**
 * The control panel: two groups side by side, each with two aligned rows of two buttons.
 *
 *   (connection status)                        |  (volume bar)
 *   Esc (exit fullscreen)  F (fullscreen; hold = F11)   |  Volume -        Volume +
 *   Mute                   Play/Pause       |  Rewind (Left)   Forward (Right)
 *
 * The keyboard button sits between Left and Right click, under the touchpad.
 * Narrow panes (landscape) stack the two groups instead of putting them side by side.
 */
@Composable
fun Controls(
    c: RemoteController,
    volume: VolumeInfo?,
    modifier: Modifier = Modifier,
    stacked: Boolean = false,
    /** shown under the left group, level with the volume bar under the right group */
    status: (@Composable () -> Unit)? = null,
) {
    if (stacked) {
        Column(modifier, verticalArrangement = Arrangement.spacedBy(GROUP_GAP)) {
            LeftGroup(c, volume, Modifier.fillMaxWidth(), status)
            RightGroup(c, volume, Modifier.fillMaxWidth())
        }
    } else {
        Row(modifier, horizontalArrangement = Arrangement.spacedBy(GROUP_GAP)) {
            LeftGroup(c, volume, Modifier.weight(1f), status)
            RightGroup(c, volume, Modifier.weight(1f))
        }
    }
}

/** One cell of a grid row: a button, or an empty spacer when [content] is null (not focusable). */
@Composable
private fun RowScope.Cell(content: (@Composable (Modifier) -> Unit)?) {
    val m = Modifier.weight(1f).height(CELL_HEIGHT)
    if (content != null) content(m) else Spacer(m)
}

@Composable
private fun LeftGroup(c: RemoteController, volume: VolumeInfo?, modifier: Modifier, status: (@Composable () -> Unit)?) {
    val muted = volume?.muted == true
    Column(modifier, verticalArrangement = Arrangement.spacedBy(ROW_GAP)) {
        // connection status above the buttons, level with the volume bar above the right group
        Box(Modifier.fillMaxWidth().height(16.dp), contentAlignment = Alignment.Center) { status?.invoke() }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(NAV_GAP)) {
            Cell { PadButton("Escape, exit fullscreen", it, icon = Icons.Default.FullscreenExit) { c.key(Proto.KEY_ESC) } }
            // a tap sends the letter F (most players use it for fullscreen); holding the button sends F11 as well
            // (browsers and many apps only know F11)
            Cell {
                PadButton(
                    "Fullscreen: tap sends F, hold sends F11", it, icon = Icons.Default.Fullscreen,
                    onLongPress = { c.key(Proto.KEY_F11) },
                ) { c.key(Proto.KEY_F) }
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(NAV_GAP)) {
            Cell {
                // the state shown here is the one the PC reported, not a guess made on the phone
                // always the muted-speaker icon; only the colour tells the state (red = muted)
                PadButton(
                    description = if (muted) "Unmute" else "Mute",
                    modifier = it,
                    icon = Icons.Default.VolumeOff,
                    danger = muted,
                ) { if (volume == null) c.toggleMute() else c.setMute(!muted) }
            }
            Cell {
                PadButton("Play or pause", it, content = { fg ->
                    // play / pause: both symbols with a slash between them, in the one button
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Default.PlayArrow, contentDescription = null, tint = fg, modifier = Modifier.size(16.dp))
                        Text("/", color = fg, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.titleMedium)
                        Icon(Icons.Default.Pause, contentDescription = null, tint = fg, modifier = Modifier.size(16.dp))
                    }
                }) { c.media(Proto.MEDIA_PLAY_PAUSE) }
            }
        }
    }
}

@Composable
private fun RightGroup(c: RemoteController, volume: VolumeInfo?, modifier: Modifier) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(ROW_GAP)) {
        // the PC's volume as a bar above the volume buttons (red while muted)
        VolumeBar(volume)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(CELL_GAP)) {
            Cell {
                PadButton("Volume down", it, icon = Icons.Default.VolumeDown, repeat = true, repeatMs = 160) {
                    c.volumeSteps(-1)
                }
            }
            Cell {
                PadButton("Volume up", it, icon = Icons.Default.VolumeUp, repeat = true, repeatMs = 160) {
                    c.volumeSteps(1)
                }
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(CELL_GAP)) {
            Cell { PadButton("Left arrow, rewind", it, icon = Icons.Default.FastRewind, repeat = true) { c.key(Proto.KEY_LEFT) } }
            Cell { PadButton("Right arrow, fast forward", it, icon = Icons.Default.FastForward, repeat = true) { c.key(Proto.KEY_RIGHT) } }
        }
    }
}

/** Read-only volume level: a thin bar under the volume buttons. */
@Composable
private fun VolumeBar(volume: VolumeInfo?) {
    val level = ((volume?.percent ?: 0).coerceIn(0, 100)) / 100f
    val muted = volume?.muted == true
    val fill = if (muted) Color(0xFFD32F2F) else MaterialTheme.colorScheme.primary
    Box(
        Modifier
            .fillMaxWidth()
            .height(16.dp)
            .semantics { contentDescription = if (volume == null) "Volume unknown" else "Volume ${volume.percent} percent" + if (muted) ", muted" else "" },
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.fillMaxWidth().height(8.dp).clip(RoundedCornerShape(4.dp)).background(MaterialTheme.colorScheme.secondaryContainer)) {
            Box(Modifier.fillMaxWidth(level).fillMaxHeight().background(fill))
        }
    }
}
