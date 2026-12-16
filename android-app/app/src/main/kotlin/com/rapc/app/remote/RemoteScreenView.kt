package com.rapc.app.remote

import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.ContentPaste
import androidx.compose.material.icons.filled.ExpandLess
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material.icons.filled.Keyboard
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.Monitor
import androidx.compose.material.icons.filled.Mouse
import androidx.compose.material.icons.filled.PowerSettingsNew
import androidx.compose.material.icons.filled.Security
import androidx.compose.material.icons.filled.TouchApp
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material.icons.filled.Visibility
import androidx.compose.material3.AssistChip
import androidx.compose.material3.AssistChipDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.rapc.app.model.InputMode
import com.rapc.app.model.PcProfile
import com.rapc.app.model.QualityPreset
import com.rapc.app.model.RemoteSessionUiState
import com.rapc.app.ui.theme.AccentAmber
import com.rapc.app.ui.theme.AccentCrimson
import com.rapc.app.ui.theme.AccentCyan
import com.rapc.app.ui.theme.AccentEmerald
import com.rapc.app.ui.theme.SurfaceDark
import kotlin.math.abs

// Standard Windows Virtual-Key constants for the PC Shortcut Bar
private object WinVk {
    const val BACK = 0x08
    const val TAB = 0x09
    const val RETURN = 0x0D
    const val SHIFT = 0x10
    const val CONTROL = 0x11
    const val MENU_ALT = 0x12
    const val ESCAPE = 0x1B
    const val LEFT = 0x25
    const val UP = 0x26
    const val RIGHT = 0x27
    const val DOWN = 0x28
    const val DELETE = 0x2E
    const val LWIN = 0x5B
    const val F4 = 0x73
    const val F5 = 0x74
    const val F11 = 0x7A
}

@Composable
fun RemoteScreenView(
    pc: PcProfile,
    sessionState: RemoteSessionUiState,
    sessionManager: RemoteSessionManager,
    onPowerAction: (String) -> Unit,
    onExit: () -> Unit
) {
    var toolbarExpanded by remember { mutableStateOf(false) }
    var showKeyboardBar by remember { mutableStateOf(false) }
    var showQualityMenu by remember { mutableStateOf(false) }
    var showDisplayMenu by remember { mutableStateOf(false) }
    var showPowerMenu by remember { mutableStateOf(false) }

    var ctrlSticky by remember { mutableStateOf(false) }
    var altSticky by remember { mutableStateOf(false) }
    var winSticky by remember { mutableStateOf(false) }
    var textInput by remember { mutableStateOf("") }

    var zoomScale by remember { mutableFloatStateOf(1f) }
    var panOffset by remember { mutableStateOf(Offset.Zero) }
    var surfaceSize by remember { mutableStateOf(IntSize.Zero) }

    DisposableEffect(Unit) {
        onDispose {
            sessionManager.attachSurface(null)
        }
    }

    val aspectRatio = remember(sessionState.width, sessionState.height) {
        val w = sessionState.width.coerceAtLeast(1).toFloat()
        val h = sessionState.height.coerceAtLeast(1).toFloat()
        (w / h).coerceIn(0.5f, 3.0f)
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black)
    ) {
        // Live Hardware-Decoded Video Surface + Trackpad/Touch/Pinch Gesture Layer
        Box(
            modifier = Modifier
                .align(Alignment.Center)
                .fillMaxWidth()
                .aspectRatio(aspectRatio)
                .onSizeChanged { surfaceSize = it }
                .graphicsLayer {
                    scaleX = zoomScale
                    scaleY = zoomScale
                    translationX = panOffset.x
                    translationY = panOffset.y
                }
                .pointerInput(sessionState.inputMode, sessionState.viewOnly, zoomScale) {
                    awaitEachGesture {
                        val firstDown = awaitFirstDown(requireUnconsumed = false)
                        val startPos = firstDown.position
                        val downTime = System.currentTimeMillis()
                        var totalMoved = 0f
                        var maxPointers = 1
                        var lastSinglePos = startPos

                        while (true) {
                            val event = awaitPointerEvent()
                            val pressed = event.changes.filter { it.pressed }
                            if (pressed.size > maxPointers) maxPointers = pressed.size

                            if (pressed.isEmpty()) {
                                val elapsed = System.currentTimeMillis() - downTime
                                if (elapsed < 260 && totalMoved < 22f && !sessionState.viewOnly) {
                                    if (maxPointers >= 2) {
                                        // 2-finger tap = Right Click
                                        sessionManager.sendClick(1)
                                    } else {
                                        if (sessionState.inputMode == InputMode.DIRECT_TOUCH && surfaceSize.width > 0 && surfaceSize.height > 0) {
                                            val nx = (startPos.x / surfaceSize.width.toFloat()).coerceIn(0f, 1f)
                                            val ny = (startPos.y / surfaceSize.height.toFloat()).coerceIn(0f, 1f)
                                            sessionManager.sendMouseMoveAbs(nx, ny)
                                        }
                                        // 1-finger tap = Left Click
                                        sessionManager.sendClick(0)
                                    }
                                }
                                break
                            }

                            if (pressed.size >= 2) {
                                val zoomChange = event.calculateZoom()
                                val panChange = event.calculatePan()
                                if (abs(zoomChange - 1f) > 0.02f) {
                                    val nextZoom = (zoomScale * zoomChange).coerceIn(1f, 4f)
                                    zoomScale = nextZoom
                                    if (nextZoom <= 1.01f) panOffset = Offset.Zero
                                } else if (zoomScale > 1.05f) {
                                    panOffset = Offset(
                                        x = (panOffset.x + panChange.x).coerceIn(-800f, 800f),
                                        y = (panOffset.y + panChange.y).coerceIn(-800f, 800f)
                                    )
                                } else if (!sessionState.viewOnly && abs(panChange.y) > 2f) {
                                    // 2-finger vertical drag = Mouse Scroll Wheel
                                    sessionManager.sendScroll(0, (panChange.y * 4f).toInt())
                                }
                                totalMoved += panChange.getDistance()
                                pressed.forEach { it.consume() }
                            } else {
                                val cur = pressed[0].position
                                val delta = cur - lastSinglePos
                                lastSinglePos = cur
                                totalMoved += delta.getDistance()

                                if (!sessionState.viewOnly && totalMoved > 4f) {
                                    if (sessionState.inputMode == InputMode.TRACKPAD) {
                                        // Velocity-scaled trackpad movement for precision on 6-inch screens
                                        val speed = delta.getDistance()
                                        val accel = (1.15f + (speed / 28f)).coerceIn(1.1f, 3.2f)
                                        sessionManager.sendMouseMoveRel(delta.x * accel, delta.y * accel)
                                    } else if (surfaceSize.width > 0 && surfaceSize.height > 0) {
                                        val nx = (cur.x / surfaceSize.width.toFloat()).coerceIn(0f, 1f)
                                        val ny = (cur.y / surfaceSize.height.toFloat()).coerceIn(0f, 1f)
                                        sessionManager.sendMouseMoveAbs(nx, ny)
                                    }
                                }
                                pressed[0].consume()
                            }
                        }
                    }
                }
        ) {
            AndroidView(
                modifier = Modifier.fillMaxSize(),
                factory = { ctx ->
                    SurfaceView(ctx).apply {
                        holder.addCallback(object : SurfaceHolder.Callback {
                            override fun surfaceCreated(holder: SurfaceHolder) {
                                sessionManager.attachSurface(holder.surface)
                            }

                            override fun surfaceChanged(
                                holder: SurfaceHolder,
                                format: Int,
                                width: Int,
                                height: Int
                            ) {
                                sessionManager.attachSurface(holder.surface)
                            }

                            override fun surfaceDestroyed(holder: SurfaceHolder) {
                                sessionManager.attachSurface(null)
                            }
                        })
                    }
                }
            )
        }

        // Connecting / Disconnected Overlay
        if (!sessionState.connected) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(Color(0xCC080D18)),
                contentAlignment = Alignment.Center
            ) {
                Surface(
                    shape = RoundedCornerShape(20.dp),
                    color = SurfaceDark,
                    tonalElevation = 6.dp,
                    modifier = Modifier.padding(24.dp)
                ) {
                    Column(
                        modifier = Modifier.padding(24.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(12.dp)
                    ) {
                        if (sessionState.connecting) {
                            CircularProgressIndicator(color = AccentCyan)
                            Text(
                                "Establishing Pinned TLS 1.3 QUIC...",
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.SemiBold
                            )
                            Text(
                                "Signing hardware Keystore challenge for ${pc.name}",
                                style = MaterialTheme.typography.bodySmall,
                                color = Color(0xFF94A3B8)
                            )
                        } else {
                            Icon(
                                Icons.Default.Security,
                                contentDescription = null,
                                tint = AccentCrimson,
                                modifier = Modifier.size(36.dp)
                            )
                            Text(
                                "Session Ended",
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.Bold
                            )
                            Text(
                                sessionState.disconnectReason ?: "Disconnected",
                                style = MaterialTheme.typography.bodySmall,
                                color = Color(0xFF94A3B8)
                            )
                            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                TextButton(onClick = onExit) { Text("Back") }
                                TextButton(onClick = { sessionManager.connect(pc, sessionState.qualityPreset) }) {
                                    Text("Reconnect", color = AccentCyan)
                                }
                            }
                        }
                    }
                }
            }
        }

        // Top Collapsible Floating Control Pill
        Column(
            modifier = Modifier
                .align(Alignment.TopCenter)
                .statusBarsPadding()
                .padding(horizontal = 10.dp, vertical = 6.dp),
            horizontalAlignment = Alignment.CenterHorizontally
        ) {
            Surface(
                shape = RoundedCornerShape(24.dp),
                color = Color(0xD90E1729),
                tonalElevation = 8.dp
            ) {
                Row(
                    modifier = Modifier.padding(horizontal = 12.dp, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Box(
                        modifier = Modifier
                            .size(8.dp)
                            .clip(RoundedCornerShape(4.dp))
                            .background(if (sessionState.connected) AccentEmerald else AccentAmber)
                    )
                    Text(
                        text = buildString {
                            append(sessionState.route.ifBlank { pc.name })
                            if (sessionState.connected) {
                                append(" • ${sessionState.width}x${sessionState.height}")
                                append(" ${sessionState.fps}fps • ${sessionState.rttMs}ms")
                            }
                        },
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium,
                        color = Color.White
                    )
                    if (sessionState.viewOnly) {
                        Text(
                            "VIEW ONLY",
                            fontSize = 10.sp,
                            fontWeight = FontWeight.Bold,
                            color = AccentAmber
                        )
                    }
                    IconButton(
                        onClick = { toolbarExpanded = !toolbarExpanded },
                        modifier = Modifier.size(28.dp)
                    ) {
                        Icon(
                            if (toolbarExpanded) Icons.Default.ExpandLess else Icons.Default.ExpandMore,
                            contentDescription = "Toggle Controls",
                            tint = AccentCyan
                        )
                    }
                    IconButton(
                        onClick = {
                            sessionManager.disconnect()
                            onExit()
                        },
                        modifier = Modifier.size(28.dp)
                    ) {
                        Icon(
                            Icons.Default.Close,
                            contentDescription = "Disconnect",
                            tint = AccentCrimson
                        )
                    }
                }
            }

            if (toolbarExpanded) {
                Spacer(Modifier.height(6.dp))
                Surface(
                    shape = RoundedCornerShape(16.dp),
                    color = Color(0xE60F192D),
                    tonalElevation = 8.dp
                ) {
                    Row(
                        modifier = Modifier
                            .horizontalScroll(rememberScrollState())
                            .padding(horizontal = 10.dp, vertical = 6.dp),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        // Input mode toggle (Trackpad vs Direct Touch)
                        FilterChip(
                            selected = sessionState.inputMode == InputMode.TRACKPAD,
                            onClick = {
                                val next = if (sessionState.inputMode == InputMode.TRACKPAD) {
                                    InputMode.DIRECT_TOUCH
                                } else {
                                    InputMode.TRACKPAD
                                }
                                sessionManager.setInputMode(next)
                            },
                            label = { Text(sessionState.inputMode.label, fontSize = 12.sp) },
                            leadingIcon = {
                                Icon(
                                    if (sessionState.inputMode == InputMode.TRACKPAD) Icons.Default.Mouse else Icons.Default.TouchApp,
                                    contentDescription = null,
                                    modifier = Modifier.size(16.dp)
                                )
                            }
                        )

                        // View-only safety lock
                        FilterChip(
                            selected = sessionState.viewOnly,
                            onClick = { sessionManager.setViewOnly(!sessionState.viewOnly) },
                            label = { Text("View Only", fontSize = 12.sp) },
                            leadingIcon = {
                                Icon(Icons.Default.Visibility, null, modifier = Modifier.size(16.dp))
                            }
                        )

                        // Keyboard + PC Shortcut Bar
                        FilterChip(
                            selected = showKeyboardBar,
                            onClick = { showKeyboardBar = !showKeyboardBar },
                            label = { Text("Keys", fontSize = 12.sp) },
                            leadingIcon = {
                                Icon(Icons.Default.Keyboard, null, modifier = Modifier.size(16.dp))
                            }
                        )

                        // Quality Preset Menu
                        Box {
                            AssistChip(
                                onClick = { showQualityMenu = true },
                                label = { Text(sessionState.qualityPreset.label.substringBefore(" "), fontSize = 12.sp) },
                                leadingIcon = { Icon(Icons.Default.Tune, null, Modifier.size(16.dp)) }
                            )
                            DropdownMenu(expanded = showQualityMenu, onDismissRequest = { showQualityMenu = false }) {
                                QualityPreset.entries.forEach { preset ->
                                    DropdownMenuItem(
                                        text = { Text("${preset.label} (${preset.fps}fps)") },
                                        onClick = {
                                            showQualityMenu = false
                                            sessionManager.setQualityPreset(preset)
                                        }
                                    )
                                }
                            }
                        }

                        // Monitor switcher
                        if (sessionState.displays.size > 1) {
                            Box {
                                AssistChip(
                                    onClick = { showDisplayMenu = true },
                                    label = { Text("Mon ${sessionState.activeDisplay + 1}", fontSize = 12.sp) },
                                    leadingIcon = { Icon(Icons.Default.Monitor, null, Modifier.size(16.dp)) }
                                )
                                DropdownMenu(expanded = showDisplayMenu, onDismissRequest = { showDisplayMenu = false }) {
                                    sessionState.displays.forEach { d ->
                                        DropdownMenuItem(
                                            text = { Text("#${d.index + 1} ${d.name} (${d.width}x${d.height})") },
                                            onClick = {
                                                showDisplayMenu = false
                                                sessionManager.selectDisplay(d.index)
                                            }
                                        )
                                    }
                                }
                            }
                        }

                        // Opt-in Clipboard Push / Pull
                        AssistChip(
                            onClick = { sessionManager.pushLocalClipboardToPc() },
                            label = { Text("Push Clip", fontSize = 12.sp) },
                            leadingIcon = { Icon(Icons.Default.ContentPaste, null, Modifier.size(16.dp)) }
                        )
                        AssistChip(
                            onClick = { sessionManager.pullClipboardFromPc() },
                            label = { Text("Pull Clip", fontSize = 12.sp) },
                            leadingIcon = { Icon(Icons.Default.ContentCopy, null, Modifier.size(16.dp)) }
                        )

                        // Quick Power Actions
                        Box {
                            AssistChip(
                                onClick = { showPowerMenu = true },
                                label = { Text("Power", fontSize = 12.sp) },
                                leadingIcon = {
                                    Icon(
                                        Icons.Default.PowerSettingsNew,
                                        null,
                                        tint = AccentCrimson,
                                        modifier = Modifier.size(16.dp)
                                    )
                                }
                            )
                            DropdownMenu(expanded = showPowerMenu, onDismissRequest = { showPowerMenu = false }) {
                                DropdownMenuItem(
                                    text = { Text("Lock PC") },
                                    leadingIcon = { Icon(Icons.Default.Lock, null) },
                                    onClick = { showPowerMenu = false; onPowerAction("lock") }
                                )
                                DropdownMenuItem(
                                    text = { Text("Sleep PC") },
                                    onClick = { showPowerMenu = false; onPowerAction("sleep") }
                                )
                                DropdownMenuItem(
                                    text = { Text("Restart PC") },
                                    onClick = { showPowerMenu = false; onPowerAction("restart") }
                                )
                                DropdownMenuItem(
                                    text = { Text("Shutdown PC", color = AccentCrimson) },
                                    onClick = { showPowerMenu = false; onPowerAction("shutdown") }
                                )
                            }
                        }
                    }
                }
            }
        }

        // Bottom PC Special Keys + Phone Keyboard Bar
        if (showKeyboardBar && !sessionState.viewOnly) {
            Surface(
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .fillMaxWidth(),
                color = Color(0xEB0E1729),
                tonalElevation = 10.dp
            ) {
                Column(modifier = Modifier.padding(8.dp)) {
                    Row(
                        modifier = Modifier.horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        FilterChip(
                            selected = ctrlSticky,
                            onClick = {
                                ctrlSticky = !ctrlSticky
                                sessionManager.sendKey(WinVk.CONTROL, ctrlSticky)
                            },
                            label = { Text("Ctrl", fontSize = 12.sp) }
                        )
                        FilterChip(
                            selected = altSticky,
                            onClick = {
                                altSticky = !altSticky
                                sessionManager.sendKey(WinVk.MENU_ALT, altSticky)
                            },
                            label = { Text("Alt", fontSize = 12.sp) }
                        )
                        FilterChip(
                            selected = winSticky,
                            onClick = {
                                winSticky = !winSticky
                                sessionManager.sendKey(WinVk.LWIN, winSticky)
                            },
                            label = { Text("Win", fontSize = 12.sp) }
                        )

                        val quickKeys = listOf(
                            "Esc" to WinVk.ESCAPE,
                            "Tab" to WinVk.TAB,
                            "Enter" to WinVk.RETURN,
                            "Bksp" to WinVk.BACK,
                            "Del" to WinVk.DELETE,
                            "←" to WinVk.LEFT,
                            "↑" to WinVk.UP,
                            "↓" to WinVk.DOWN,
                            "→" to WinVk.RIGHT,
                            "F4" to WinVk.F4,
                            "F5" to WinVk.F5,
                            "F11" to WinVk.F11
                        )
                        quickKeys.forEach { (label, vk) ->
                            AssistChip(
                                onClick = { sessionManager.tapKey(vk) },
                                label = { Text(label, fontSize = 12.sp) }
                            )
                        }

                        AssistChip(
                            onClick = { sessionManager.sendCtrlAltDel() },
                            label = { Text("Ctrl+Alt+Del", fontSize = 12.sp, color = AccentAmber) },
                            colors = AssistChipDefaults.assistChipColors(containerColor = Color(0x33FBBF24))
                        )
                        AssistChip(
                            onClick = { sessionManager.sendClick(1) },
                            label = { Text("Right-Click", fontSize = 12.sp) }
                        )
                    }

                    Spacer(Modifier.height(6.dp))
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        OutlinedTextField(
                            value = textInput,
                            onValueChange = { next ->
                                if (next.length > textInput.length) {
                                    val added = next.substring(textInput.length)
                                    sessionManager.sendUnicode(added)
                                } else if (next.length < textInput.length) {
                                    repeat(textInput.length - next.length) {
                                        sessionManager.tapKey(WinVk.BACK)
                                    }
                                }
                                textInput = next
                            },
                            placeholder = { Text("Type text to PC (Unicode & PINs)...", fontSize = 13.sp) },
                            singleLine = true,
                            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                            keyboardActions = KeyboardActions(onSend = {
                                sessionManager.tapKey(WinVk.RETURN)
                                textInput = ""
                            }),
                            modifier = Modifier.weight(1f)
                        )
                        TextButton(onClick = {
                            sessionManager.tapKey(WinVk.RETURN)
                            textInput = ""
                        }) {
                            Text("Enter", color = AccentCyan)
                        }
                    }
                }
            }
        }
    }
}
