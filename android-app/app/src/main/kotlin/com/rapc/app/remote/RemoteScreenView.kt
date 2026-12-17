package com.rapc.app.remote

import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.ContentPaste
import androidx.compose.material.icons.filled.Keyboard
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.Monitor
import androidx.compose.material.icons.filled.Mouse
import androidx.compose.material.icons.filled.PowerSettingsNew
import androidx.compose.material.icons.filled.ScreenRotation
import androidx.compose.material.icons.filled.Security
import androidx.compose.material.icons.filled.TouchApp
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material.icons.filled.Visibility
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.movableContentOf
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
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.fragment.app.FragmentActivity
import com.rapc.app.model.InputMode
import com.rapc.app.model.PcProfile
import com.rapc.app.model.QualityPreset
import com.rapc.app.model.RemoteSessionUiState
import com.rapc.app.model.RotationPolicy
import com.rapc.app.ui.theme.DaisyBadge
import com.rapc.app.ui.theme.DaisyJoinItem
import com.rapc.app.ui.theme.DaisyJoinRow
import com.rapc.app.ui.theme.LocalDaisyPalette
import kotlin.math.abs

private object WinVk {
    const val BACK = 0x08
    const val TAB = 0x09
    const val RETURN = 0x0D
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
    activity: FragmentActivity,
    pc: PcProfile,
    sessionState: RemoteSessionUiState,
    rotationPolicy: RotationPolicy,
    sessionManager: RemoteSessionManager,
    onCycleRotationPolicy: () -> Unit,
    onPowerAction: (String) -> Unit,
    onExit: () -> Unit
) {
    val d = LocalDaisyPalette.current
    val configuration = LocalConfiguration.current
    val isLandscape = configuration.orientation == Configuration.ORIENTATION_LANDSCAPE

    // In-app Auto-Rotation (FULL_SENSOR works even when Android's system Auto-Rotate is OFF!)
    LaunchedEffect(rotationPolicy) {
        activity.requestedOrientation = when (rotationPolicy) {
            RotationPolicy.AUTO -> ActivityInfo.SCREEN_ORIENTATION_FULL_SENSOR
            RotationPolicy.LANDSCAPE -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
            RotationPolicy.PORTRAIT -> ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        }
    }

    // Automatic Immersive Fullscreen in Landscape; normal bars in Portrait
    LaunchedEffect(isLandscape) {
        val controller = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
        controller.systemBarsBehavior =
            WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        if (isLandscape) {
            controller.hide(WindowInsetsCompat.Type.systemBars())
        } else {
            controller.show(WindowInsetsCompat.Type.systemBars())
        }
    }

    var dockExpanded by remember { mutableStateOf(true) }
    var showKeyboardBar by remember { mutableStateOf(false) }
    var showQualityMenu by remember { mutableStateOf(false) }
    var showDisplayMenu by remember { mutableStateOf(false) }
    var showClipboardMenu by remember { mutableStateOf(false) }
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

    // Keep the exact same SurfaceView instance alive across Portrait <-> Landscape rotations
    // so MediaCodec never tears down or drops frames while rotating!
    val persistentVideoSurface = remember {
        movableContentOf {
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
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(if (isLandscape) Color.Black else d.base100)
    ) {
        if (isLandscape) {
            // =================================================================
            // LANDSCAPE: 100% Edge-to-Edge Fullscreen + Frosted DaisyUI v5 Dock
            // =================================================================
            Box(
                modifier = Modifier
                    .align(Alignment.Center)
                    .fillMaxHeight()
                    .aspectRatio(aspectRatio, matchHeightConstraintsFirst = true)
                    .onSizeChanged { surfaceSize = it }
                    .graphicsLayer {
                        scaleX = zoomScale
                        scaleY = zoomScale
                        translationX = panOffset.x
                        translationY = panOffset.y
                    }
                    .pointerInput(sessionState.inputMode, sessionState.viewOnly, zoomScale) {
                        handleVideoGestures(
                            sessionManager = sessionManager,
                            inputMode = sessionState.inputMode,
                            viewOnly = sessionState.viewOnly,
                            getSurfaceSize = { surfaceSize },
                            getZoom = { zoomScale },
                            setZoom = { zoomScale = it },
                            getPan = { panOffset },
                            setPan = { panOffset = it }
                        )
                    }
            ) {
                persistentVideoSurface()
            }

            // Frosted DaisyUI v5 Floating Bottom Dock (or tiny collapsed handle)
            Column(
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .padding(bottom = 10.dp, start = 12.dp, end = 12.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                if (showKeyboardBar && !sessionState.viewOnly) {
                    KeyboardInputBar(
                        ctrlSticky = ctrlSticky,
                        altSticky = altSticky,
                        winSticky = winSticky,
                        textInput = textInput,
                        onToggleCtrl = { ctrlSticky = !ctrlSticky; sessionManager.sendKey(WinVk.CONTROL, ctrlSticky) },
                        onToggleAlt = { altSticky = !altSticky; sessionManager.sendKey(WinVk.MENU_ALT, altSticky) },
                        onToggleWin = { winSticky = !winSticky; sessionManager.sendKey(WinVk.LWIN, winSticky) },
                        onTextChange = { next ->
                            forwardTypedDiff(textInput, next, sessionManager)
                            textInput = next
                        },
                        onEnter = { sessionManager.tapKey(WinVk.RETURN); textInput = "" },
                        sessionManager = sessionManager
                    )
                }

                if (dockExpanded) {
                    Surface(
                        shape = RoundedCornerShape(22.dp),
                        color = d.base200.copy(alpha = 0.90f),
                        border = BorderStroke(1.dp, d.base300),
                        tonalElevation = 10.dp
                    ) {
                        Row(
                            modifier = Modifier
                                .horizontalScroll(rememberScrollState())
                                .padding(horizontal = 10.dp, vertical = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp)
                        ) {
                            // Live route + FPS badge
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(5.dp)
                            ) {
                                Box(
                                    Modifier
                                        .size(8.dp)
                                        .clip(CircleShape)
                                        .background(if (sessionState.connected) d.success else d.warning)
                                )
                                Text(
                                    "${sessionState.route.ifBlank { "Live" }} • ${sessionState.fps}fps • ${sessionState.rttMs}ms",
                                    fontFamily = FontFamily.Monospace,
                                    fontSize = 11.sp,
                                    color = d.baseContent
                                )
                            }

                            // Primary Trackpad / Direct Touch pill
                            DockPillButton(
                                label = sessionState.inputMode.label,
                                icon = if (sessionState.inputMode == InputMode.TRACKPAD) Icons.Default.Mouse else Icons.Default.TouchApp,
                                highlighted = true,
                                onClick = {
                                    val next = if (sessionState.inputMode == InputMode.TRACKPAD) {
                                        InputMode.DIRECT_TOUCH
                                    } else {
                                        InputMode.TRACKPAD
                                    }
                                    sessionManager.setInputMode(next)
                                }
                            )

                            // Keyboard toggle
                            DockPillButton(
                                label = "Keys",
                                icon = Icons.Default.Keyboard,
                                highlighted = showKeyboardBar,
                                onClick = { showKeyboardBar = !showKeyboardBar }
                            )

                            // 1-Tap Rotation Lock Cycle
                            DockPillButton(
                                label = rotationPolicy.shortLabel,
                                icon = Icons.Default.ScreenRotation,
                                highlighted = rotationPolicy != RotationPolicy.AUTO,
                                onClick = onCycleRotationPolicy
                            )

                            // View-Only safety toggle
                            DockPillButton(
                                label = if (sessionState.viewOnly) "Locked" else "View",
                                icon = Icons.Default.Visibility,
                                highlighted = sessionState.viewOnly,
                                onClick = { sessionManager.setViewOnly(!sessionState.viewOnly) }
                            )

                            // Clipboard menu
                            Box {
                                DockPillButton(
                                    label = "Clip",
                                    icon = Icons.Default.ContentPaste,
                                    onClick = { showClipboardMenu = true }
                                )
                                DropdownMenu(expanded = showClipboardMenu, onDismissRequest = { showClipboardMenu = false }) {
                                    DropdownMenuItem(
                                        text = { Text("Push Clipboard → PC") },
                                        leadingIcon = { Icon(Icons.Default.ContentPaste, null) },
                                        onClick = { showClipboardMenu = false; sessionManager.pushLocalClipboardToPc() }
                                    )
                                    DropdownMenuItem(
                                        text = { Text("Pull Clipboard ← PC") },
                                        leadingIcon = { Icon(Icons.Default.ContentCopy, null) },
                                        onClick = { showClipboardMenu = false; sessionManager.pullClipboardFromPc() }
                                    )
                                }
                            }

                            // Quality preset
                            Box {
                                DockPillButton(
                                    label = sessionState.qualityPreset.shortLabel,
                                    icon = Icons.Default.Tune,
                                    onClick = { showQualityMenu = true }
                                )
                                DropdownMenu(expanded = showQualityMenu, onDismissRequest = { showQualityMenu = false }) {
                                    QualityPreset.entries.forEach { preset ->
                                        DropdownMenuItem(
                                            text = { Text(preset.label) },
                                            onClick = { showQualityMenu = false; sessionManager.setQualityPreset(preset) }
                                        )
                                    }
                                }
                            }

                            // Multi-monitor switcher
                            if (sessionState.displays.size > 1) {
                                Box {
                                    DockPillButton(
                                        label = "Mon ${sessionState.activeDisplay + 1}",
                                        icon = Icons.Default.Monitor,
                                        onClick = { showDisplayMenu = true }
                                    )
                                    DropdownMenu(expanded = showDisplayMenu, onDismissRequest = { showDisplayMenu = false }) {
                                        sessionState.displays.forEach { disp ->
                                            DropdownMenuItem(
                                                text = { Text("#${disp.index + 1} ${disp.name} (${disp.width}x${disp.height})") },
                                                onClick = { showDisplayMenu = false; sessionManager.selectDisplay(disp.index) }
                                            )
                                        }
                                    }
                                }
                            }

                            // Quick Power menu
                            Box {
                                DockPillButton(
                                    label = "Power",
                                    icon = Icons.Default.PowerSettingsNew,
                                    onClick = { showPowerMenu = true }
                                )
                                DropdownMenu(expanded = showPowerMenu, onDismissRequest = { showPowerMenu = false }) {
                                    DropdownMenuItem(
                                        text = { Text("Lock PC") },
                                        leadingIcon = { Icon(Icons.Default.Lock, null) },
                                        onClick = { showPowerMenu = false; onPowerAction("lock") }
                                    )
                                    DropdownMenuItem(text = { Text("Sleep PC") }, onClick = { showPowerMenu = false; onPowerAction("sleep") })
                                    DropdownMenuItem(text = { Text("Restart PC") }, onClick = { showPowerMenu = false; onPowerAction("restart") })
                                    DropdownMenuItem(text = { Text("Shutdown PC", color = d.error) }, onClick = { showPowerMenu = false; onPowerAction("shutdown") })
                                }
                            }

                            // Collapse Dock Handle
                            DockPillButton(
                                label = "Hide",
                                onClick = { dockExpanded = false; showKeyboardBar = false }
                            )

                            // Exit (X) — cleanly disconnects WITHOUT locking PC
                            IconButton(
                                onClick = { sessionManager.disconnect(); onExit() },
                                modifier = Modifier.size(30.dp)
                            ) {
                                Icon(Icons.Default.Close, contentDescription = "Disconnect", tint = d.error)
                            }
                        }
                    }
                } else {
                    // Ultra-minimal floating summon pill (never blocks Windows taskbar)
                    Surface(
                        onClick = { dockExpanded = true },
                        shape = RoundedCornerShape(999.dp),
                        color = d.base200.copy(alpha = 0.72f),
                        border = BorderStroke(1.dp, d.primary.copy(alpha = 0.55f))
                    ) {
                        Row(
                            modifier = Modifier.padding(horizontal = 14.dp, vertical = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            Box(Modifier.size(6.dp).clip(CircleShape).background(d.primary))
                            Text("Controls", fontSize = 11.sp, color = d.baseContent, fontWeight = FontWeight.SemiBold)
                        }
                    }
                }
            }
        } else {
            // =================================================================
            // PORTRAIT: Unobstructed 16:9 Screen + Dedicated Split Trackpad & Thumb Scroll Bar
            // =================================================================
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .statusBarsPadding()
                    .navigationBarsPadding()
            ) {
                // Compact DaisyUI Top Status & Quick Action Bar
                Surface(
                    color = d.base200,
                    border = BorderStroke(1.dp, d.base300)
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 10.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            Box(
                                Modifier
                                    .size(8.dp)
                                    .clip(CircleShape)
                                    .background(if (sessionState.connected) d.success else d.warning)
                            )
                            Text(
                                "${sessionState.route.ifBlank { pc.name }} • ${sessionState.fps}fps • ${sessionState.rttMs}ms",
                                fontFamily = FontFamily.Monospace,
                                fontSize = 11.sp,
                                color = d.baseContent
                            )
                        }
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            // 1-tap Rotate Policy button
                            Surface(
                                onClick = onCycleRotationPolicy,
                                shape = RoundedCornerShape(999.dp),
                                color = d.primary.copy(alpha = 0.16f),
                                border = BorderStroke(1.dp, d.primary.copy(alpha = 0.35f))
                            ) {
                                Row(
                                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(4.dp)
                                ) {
                                    Icon(Icons.Default.ScreenRotation, null, tint = d.primary, modifier = Modifier.size(13.dp))
                                    Text(rotationPolicy.shortLabel, fontSize = 10.sp, color = d.primary, fontWeight = FontWeight.Bold)
                                }
                            }

                            // View-Only badge toggle
                            Surface(
                                onClick = { sessionManager.setViewOnly(!sessionState.viewOnly) },
                                shape = RoundedCornerShape(999.dp),
                                color = if (sessionState.viewOnly) d.warning.copy(alpha = 0.2f) else d.base300
                            ) {
                                Icon(
                                    Icons.Default.Visibility,
                                    contentDescription = "View Only",
                                    tint = if (sessionState.viewOnly) d.warning else d.mutedContent,
                                    modifier = Modifier.padding(5.dp).size(15.dp)
                                )
                            }

                            IconButton(
                                onClick = { sessionManager.disconnect(); onExit() },
                                modifier = Modifier.size(28.dp)
                            ) {
                                Icon(Icons.Default.Close, contentDescription = "Disconnect", tint = d.error)
                            }
                        }
                    }
                }

                // 16:9 Live Unobstructed Video Viewport (supports pinch-zoom & direct touch taps)
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .aspectRatio(aspectRatio)
                        .background(Color.Black)
                        .onSizeChanged { surfaceSize = it }
                        .graphicsLayer {
                            scaleX = zoomScale
                            scaleY = zoomScale
                            translationX = panOffset.x
                            translationY = panOffset.y
                        }
                        .pointerInput(sessionState.viewOnly, zoomScale) {
                            handleVideoGestures(
                                sessionManager = sessionManager,
                                inputMode = InputMode.DIRECT_TOUCH,
                                viewOnly = sessionState.viewOnly,
                                getSurfaceSize = { surfaceSize },
                                getZoom = { zoomScale },
                                setZoom = { zoomScale = it },
                                getPan = { panOffset },
                                setPan = { panOffset = it }
                            )
                        }
                ) {
                    persistentVideoSurface()
                }

                // Lower Thumb-Ergonomic Half: Special Keys + Trackpad + Right-Edge Scroll Bar + Joined L/Type/R Bar
                Column(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxWidth()
                        .background(d.base100)
                        .padding(10.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    // PC Special Keys & Quick Tools Row
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        SpecialKeyChip("Ctrl", ctrlSticky) {
                            ctrlSticky = !ctrlSticky
                            sessionManager.sendKey(WinVk.CONTROL, ctrlSticky)
                        }
                        SpecialKeyChip("Alt", altSticky) {
                            altSticky = !altSticky
                            sessionManager.sendKey(WinVk.MENU_ALT, altSticky)
                        }
                        SpecialKeyChip("Win", winSticky) {
                            winSticky = !winSticky
                            sessionManager.sendKey(WinVk.LWIN, winSticky)
                        }
                        listOf(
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
                            "F5" to WinVk.F5
                        ).forEach { (label, vk) ->
                            SpecialKeyChip(label, false) { sessionManager.tapKey(vk) }
                        }
                        Surface(
                            onClick = { sessionManager.sendCtrlAltDel() },
                            shape = RoundedCornerShape(d.roundedBtn),
                            color = d.warning.copy(alpha = 0.18f),
                            border = BorderStroke(1.dp, d.warning.copy(alpha = 0.4f))
                        ) {
                            Text(
                                "Ctrl+Alt+Del",
                                color = d.warning,
                                fontSize = 11.sp,
                                fontWeight = FontWeight.Bold,
                                modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp)
                            )
                        }
                        SpecialKeyChip("Push Clip", false) { sessionManager.pushLocalClipboardToPc() }
                        SpecialKeyChip("Pull Clip", false) { sessionManager.pullClipboardFromPc() }
                        Box {
                            SpecialKeyChip("Qual: ${sessionState.qualityPreset.shortLabel}", false) { showQualityMenu = true }
                            DropdownMenu(expanded = showQualityMenu, onDismissRequest = { showQualityMenu = false }) {
                                QualityPreset.entries.forEach { preset ->
                                    DropdownMenuItem(
                                        text = { Text(preset.label) },
                                        onClick = { showQualityMenu = false; sessionManager.setQualityPreset(preset) }
                                    )
                                }
                            }
                        }
                        SpecialKeyChip("Lock PC", false) { onPowerAction("lock") }
                    }

                    // Expandable Keyboard Text Input Bar (for typing text & Windows PINs)
                    if (showKeyboardBar && !sessionState.viewOnly) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp)
                        ) {
                            OutlinedTextField(
                                value = textInput,
                                onValueChange = { next ->
                                    forwardTypedDiff(textInput, next, sessionManager)
                                    textInput = next
                                },
                                placeholder = { Text("Type text or Windows PIN...", fontSize = 13.sp) },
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
                                Text("Enter", color = d.primary, fontWeight = FontWeight.Bold)
                            }
                        }
                    }

                    // Precision Trackpad + Dedicated Right-Edge Thumb Scroll Bar (Layout 3 signature!)
                    Row(
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        // Giant Precision Trackpad Surface
                        Box(
                            modifier = Modifier
                                .weight(1f)
                                .fillMaxHeight()
                                .clip(RoundedCornerShape(d.roundedBox))
                                .background(d.base200)
                                .border(1.5.dp, d.primary.copy(alpha = 0.35f), RoundedCornerShape(d.roundedBox))
                                .pointerInput(sessionState.viewOnly) {
                                    awaitEachGesture {
                                        val first = awaitFirstDown(requireUnconsumed = false)
                                        val downTime = System.currentTimeMillis()
                                        var lastPos = first.position
                                        var totalMoved = 0f
                                        var maxPointers = 1
                                        while (true) {
                                            val ev = awaitPointerEvent()
                                            val pressed = ev.changes.filter { it.pressed }
                                            if (pressed.size > maxPointers) maxPointers = pressed.size
                                            if (pressed.isEmpty()) {
                                                val elapsed = System.currentTimeMillis() - downTime
                                                if (elapsed < 240 && totalMoved < 20f && !sessionState.viewOnly) {
                                                    sessionManager.sendClick(if (maxPointers >= 2) 1 else 0)
                                                }
                                                break
                                            }
                                            if (pressed.size >= 2) {
                                                val pan = ev.calculatePan()
                                                if (!sessionState.viewOnly && abs(pan.y) > 2f) {
                                                    sessionManager.sendScroll(0, (pan.y * 4f).toInt())
                                                }
                                                totalMoved += pan.getDistance()
                                                pressed.forEach { it.consume() }
                                            } else {
                                                val cur = pressed[0].position
                                                val delta = cur - lastPos
                                                lastPos = cur
                                                totalMoved += delta.getDistance()
                                                if (!sessionState.viewOnly && totalMoved > 3f) {
                                                    val accel = (1.2f + (delta.getDistance() / 24f)).coerceIn(1.15f, 3.4f)
                                                    sessionManager.sendMouseMoveRel(delta.x * accel, delta.y * accel)
                                                }
                                                pressed[0].consume()
                                            }
                                        }
                                    }
                                },
                            contentAlignment = Alignment.Center
                        ) {
                            Column(
                                horizontalAlignment = Alignment.CenterHorizontally,
                                verticalArrangement = Arrangement.spacedBy(4.dp),
                                modifier = Modifier.padding(16.dp)
                            ) {
                                Text(
                                    if (sessionState.viewOnly) "View-Only Safety Lock Active" else "Precision Trackpad",
                                    color = if (sessionState.viewOnly) d.warning else d.primary,
                                    fontWeight = FontWeight.Bold,
                                    fontSize = 14.sp
                                )
                                Text(
                                    "Drag cursor • 1-tap Left • 2-tap Right • Tilt sideways for Fullscreen",
                                    color = d.mutedContent,
                                    fontSize = 11.sp
                                )
                            }
                        }

                        // Dedicated Right-Edge Thumb Scroll Strip (▲ SCR ▼)
                        Column(
                            modifier = Modifier
                                .width(42.dp)
                                .fillMaxHeight()
                                .clip(RoundedCornerShape(d.roundedBtn))
                                .background(d.base200)
                                .border(1.dp, d.base300, RoundedCornerShape(d.roundedBtn))
                                .pointerInput(sessionState.viewOnly) {
                                    awaitEachGesture {
                                        val first = awaitFirstDown(requireUnconsumed = false)
                                        var lastY = first.position.y
                                        while (true) {
                                            val ev = awaitPointerEvent()
                                            val pressed = ev.changes.filter { it.pressed }
                                            if (pressed.isEmpty()) break
                                            val curY = pressed[0].position.y
                                            val dy = curY - lastY
                                            lastY = curY
                                            if (!sessionState.viewOnly && abs(dy) > 1.5f) {
                                                sessionManager.sendScroll(0, (dy * 5f).toInt())
                                            }
                                            pressed[0].consume()
                                        }
                                    }
                                }
                                .padding(vertical = 12.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.SpaceBetween
                        ) {
                            Text("▲", color = d.primary, fontSize = 11.sp)
                            Text("SCR", color = d.mutedContent, fontSize = 9.sp, fontWeight = FontWeight.Bold)
                            Text("▼", color = d.primary, fontSize = 11.sp)
                        }
                    }

                    // Bottom DaisyUI Joined Bar: Left Click | ⌨ Type / PIN | Right Click
                    DaisyJoinRow(
                        items = listOf(
                            DaisyJoinItem("Left Click") { sessionManager.sendClick(0) },
                            DaisyJoinItem(
                                label = if (showKeyboardBar) "Hide Keys" else "⌨ Type / PIN",
                                selected = showKeyboardBar
                            ) { showKeyboardBar = !showKeyboardBar },
                            DaisyJoinItem("Right Click") { sessionManager.sendClick(1) }
                        )
                    )
                }
            }
        }

        // Connecting / Disconnected Overlay (Works cleanly in both Portrait & Landscape)
        if (!sessionState.connected) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(d.base100.copy(alpha = 0.85f)),
                contentAlignment = Alignment.Center
            ) {
                Surface(
                    shape = RoundedCornerShape(d.roundedBox),
                    color = d.base200,
                    border = BorderStroke(1.dp, d.base300),
                    modifier = Modifier.padding(24.dp)
                ) {
                    Column(
                        modifier = Modifier.padding(24.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(12.dp)
                    ) {
                        if (sessionState.connecting) {
                            CircularProgressIndicator(color = d.primary)
                            Text(
                                "Connecting Encrypted QUIC / P2P...",
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.Bold,
                                color = d.baseContent
                            )
                            Text(
                                "Verifying hardware Keystore challenge for ${pc.name}",
                                style = MaterialTheme.typography.bodySmall,
                                color = d.mutedContent
                            )
                        } else {
                            Icon(Icons.Default.Security, null, tint = d.error, modifier = Modifier.size(36.dp))
                            Text("Session Ended", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold, color = d.baseContent)
                            Text(sessionState.disconnectReason ?: "Disconnected", style = MaterialTheme.typography.bodySmall, color = d.mutedContent)
                            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                TextButton(onClick = onExit) { Text("Back", color = d.mutedContent) }
                                TextButton(onClick = { sessionManager.connect(pc, sessionState.qualityPreset) }) {
                                    Text("Reconnect", color = d.primary, fontWeight = FontWeight.Bold)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun DockPillButton(
    label: String,
    icon: androidx.compose.ui.graphics.vector.ImageVector? = null,
    highlighted: Boolean = false,
    onClick: () -> Unit
) {
    val d = LocalDaisyPalette.current
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(d.roundedBtn),
        color = if (highlighted) d.primary else d.base300
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 9.dp, vertical = 5.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            if (icon != null) {
                Icon(
                    icon,
                    contentDescription = label,
                    tint = if (highlighted) d.primaryContent else d.baseContent,
                    modifier = Modifier.size(14.dp)
                )
            }
            Text(
                label,
                color = if (highlighted) d.primaryContent else d.baseContent,
                fontSize = 11.sp,
                fontWeight = if (highlighted) FontWeight.Bold else FontWeight.Medium
            )
        }
    }
}

@Composable
private fun SpecialKeyChip(
    label: String,
    active: Boolean,
    onClick: () -> Unit
) {
    val d = LocalDaisyPalette.current
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(d.roundedBtn),
        color = if (active) d.primary else d.base200,
        border = BorderStroke(1.dp, if (active) d.primary else d.base300)
    ) {
        Text(
            label,
            color = if (active) d.primaryContent else d.baseContent,
            fontSize = 11.sp,
            fontWeight = if (active) FontWeight.Bold else FontWeight.Medium,
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp)
        )
    }
}

@Composable
private fun KeyboardInputBar(
    ctrlSticky: Boolean,
    altSticky: Boolean,
    winSticky: Boolean,
    textInput: String,
    onToggleCtrl: () -> Unit,
    onToggleAlt: () -> Unit,
    onToggleWin: () -> Unit,
    onTextChange: (String) -> Unit,
    onEnter: () -> Unit,
    sessionManager: RemoteSessionManager
) {
    val d = LocalDaisyPalette.current
    Surface(
        shape = RoundedCornerShape(d.roundedBox),
        color = d.base200.copy(alpha = 0.94f),
        border = BorderStroke(1.dp, d.base300),
        modifier = Modifier.fillMaxWidth()
    ) {
        Column(modifier = Modifier.padding(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(
                modifier = Modifier.horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                SpecialKeyChip("Ctrl", ctrlSticky, onToggleCtrl)
                SpecialKeyChip("Alt", altSticky, onToggleAlt)
                SpecialKeyChip("Win", winSticky, onToggleWin)
                listOf("Esc" to WinVk.ESCAPE, "Tab" to WinVk.TAB, "Del" to WinVk.DELETE, "F4" to WinVk.F4, "F11" to WinVk.F11)
                    .forEach { (lbl, vk) -> SpecialKeyChip(lbl, false) { sessionManager.tapKey(vk) } }
                SpecialKeyChip("Ctrl+Alt+Del", false) { sessionManager.sendCtrlAltDel() }
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = textInput,
                    onValueChange = onTextChange,
                    placeholder = { Text("Type text to PC...", fontSize = 12.sp) },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                    keyboardActions = KeyboardActions(onSend = { onEnter() }),
                    modifier = Modifier.weight(1f)
                )
                TextButton(onClick = onEnter) {
                    Text("Enter", color = d.primary, fontWeight = FontWeight.Bold)
                }
            }
        }
    }
}

private fun forwardTypedDiff(prev: String, next: String, sessionManager: RemoteSessionManager) {
    if (next.length > prev.length) {
        sessionManager.sendUnicode(next.substring(prev.length))
    } else if (next.length < prev.length) {
        repeat(prev.length - next.length) {
            sessionManager.tapKey(WinVk.BACK)
        }
    }
}

private suspend fun androidx.compose.ui.input.pointer.PointerInputScope.handleVideoGestures(
    sessionManager: RemoteSessionManager,
    inputMode: InputMode,
    viewOnly: Boolean,
    getSurfaceSize: () -> IntSize,
    getZoom: () -> Float,
    setZoom: (Float) -> Unit,
    getPan: () -> Offset,
    setPan: (Offset) -> Unit
) {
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
                if (elapsed < 260 && totalMoved < 22f && !viewOnly) {
                    if (maxPointers >= 2) {
                        sessionManager.sendClick(1)
                    } else {
                        val sz = getSurfaceSize()
                        if (inputMode == InputMode.DIRECT_TOUCH && sz.width > 0 && sz.height > 0) {
                            sessionManager.sendMouseMoveAbs(
                                (startPos.x / sz.width.toFloat()).coerceIn(0f, 1f),
                                (startPos.y / sz.height.toFloat()).coerceIn(0f, 1f)
                            )
                        }
                        sessionManager.sendClick(0)
                    }
                }
                break
            }

            if (pressed.size >= 2) {
                val zoomChange = event.calculateZoom()
                val panChange = event.calculatePan()
                if (abs(zoomChange - 1f) > 0.02f) {
                    val nextZoom = (getZoom() * zoomChange).coerceIn(1f, 4f)
                    setZoom(nextZoom)
                    if (nextZoom <= 1.01f) setPan(Offset.Zero)
                } else if (getZoom() > 1.05f) {
                    val curPan = getPan()
                    setPan(
                        Offset(
                            (curPan.x + panChange.x).coerceIn(-800f, 800f),
                            (curPan.y + panChange.y).coerceIn(-800f, 800f)
                        )
                    )
                } else if (!viewOnly && abs(panChange.y) > 2f) {
                    sessionManager.sendScroll(0, (panChange.y * 4f).toInt())
                }
                totalMoved += panChange.getDistance()
                pressed.forEach { it.consume() }
            } else {
                val cur = pressed[0].position
                val delta = cur - lastSinglePos
                lastSinglePos = cur
                totalMoved += delta.getDistance()

                if (!viewOnly && totalMoved > 4f) {
                    if (inputMode == InputMode.TRACKPAD) {
                        val accel = (1.15f + (delta.getDistance() / 28f)).coerceIn(1.1f, 3.2f)
                        sessionManager.sendMouseMoveRel(delta.x * accel, delta.y * accel)
                    } else {
                        val sz = getSurfaceSize()
                        if (sz.width > 0 && sz.height > 0) {
                            sessionManager.sendMouseMoveAbs(
                                (cur.x / sz.width.toFloat()).coerceIn(0f, 1f),
                                (cur.y / sz.height.toFloat()).coerceIn(0f, 1f)
                            )
                        }
                    }
                }
                pressed[0].consume()
            }
        }
    }
}
