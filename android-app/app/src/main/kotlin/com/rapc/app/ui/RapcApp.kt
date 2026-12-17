package com.rapc.app.ui

import android.content.pm.ActivityInfo
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.DesktopWindows
import androidx.compose.material.icons.filled.Fingerprint
import androidx.compose.material.icons.filled.Palette
import androidx.compose.material.icons.filled.QrCodeScanner
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.ScreenRotation
import androidx.compose.material.icons.filled.Security
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.StopCircle
import androidx.compose.material.icons.filled.Wifi
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.fragment.app.FragmentActivity
import com.rapc.app.model.AppUiPrefs
import com.rapc.app.model.InputMode
import com.rapc.app.model.PcLiveStatus
import com.rapc.app.model.PcProfile
import com.rapc.app.model.QualityPreset
import com.rapc.app.model.RotationPolicy
import com.rapc.app.remote.RemoteScreenView
import com.rapc.app.ui.theme.DaisyBadge
import com.rapc.app.ui.theme.DaisyCard
import com.rapc.app.ui.theme.DaisyJoinItem
import com.rapc.app.ui.theme.DaisyJoinRow
import com.rapc.app.ui.theme.DaisyThemes
import com.rapc.app.ui.theme.LocalDaisyPalette

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RapcApp(
    activity: FragmentActivity,
    viewModel: RapcViewModel
) {
    val daisy = LocalDaisyPalette.current
    val profiles by viewModel.profiles.collectAsState()
    val uiPrefs by viewModel.uiPrefs.collectAsState()
    val liveStatuses by viewModel.liveStatus.collectAsState()
    val activeRemotePc by viewModel.activeRemotePc.collectAsState()
    val remoteState by viewModel.remoteState.collectAsState()
    val bannerMessage by viewModel.bannerMessage.collectAsState()

    var selectedTab by remember { mutableIntStateOf(0) } // 0 = My PCs, 1 = Security, 2 = Themes
    var showQrScanner by remember { mutableStateOf(false) }
    var editingProfile by remember { mutableStateOf<PcProfile?>(null) }

    val snackbarHostState = remember { SnackbarHostState() }
    LaunchedEffect(bannerMessage) {
        bannerMessage?.let { msg ->
            snackbarHostState.showSnackbar(msg)
            viewModel.clearBanner()
        }
    }

    // Sync system bar icon contrast with active DaisyUI theme (light Nord vs dark themes)
    LaunchedEffect(daisy.isLight, activeRemotePc) {
        val controller = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
        controller.isAppearanceLightStatusBars = daisy.isLight && activeRemotePc == null
        controller.isAppearanceLightNavigationBars = daisy.isLight && activeRemotePc == null
        if (activeRemotePc == null) {
            controller.show(WindowInsetsCompat.Type.systemBars())
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        }
    }

    // Fullscreen Adaptive Auto-Rotating Remote Desktop Viewer
    val currentRemote = activeRemotePc
    if (currentRemote != null) {
        DisposableEffect(Unit) {
            onDispose {
                val ctrl = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
                ctrl.show(WindowInsetsCompat.Type.systemBars())
                activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
            }
        }
        RemoteScreenView(
            activity = activity,
            pc = currentRemote,
            sessionState = remoteState,
            rotationPolicy = uiPrefs.rotationPolicy,
            sessionManager = viewModel.sessionManager,
            onCycleRotationPolicy = { viewModel.cycleRotationPolicy() },
            onPowerAction = { action -> viewModel.sendPowerAction(activity, currentRemote, action) },
            onExit = { viewModel.exitRemoteSession() }
        )
        return
    }

    // Layout 3: DaisyUI v5 Bottom Dock & Thumb-First Dashboard
    Scaffold(
        containerColor = daisy.base100,
        snackbarHost = { SnackbarHost(snackbarHostState) },
        topBar = {
            TopAppBar(
                colors = TopAppBarDefaults.topAppBarColors(
                    containerColor = daisy.base200,
                    titleContentColor = daisy.baseContent
                ),
                title = {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp)
                    ) {
                        Box(
                            modifier = Modifier
                                .size(32.dp)
                                .clip(RoundedCornerShape(daisy.roundedBtn))
                                .background(daisy.primary),
                            contentAlignment = Alignment.Center
                        ) {
                            Text(
                                "R",
                                color = daisy.primaryContent,
                                fontWeight = FontWeight.ExtraBold,
                                fontSize = 16.sp
                            )
                        }
                        Column {
                            Text("RA-PC", fontWeight = FontWeight.Bold, fontSize = 17.sp)
                            Text(
                                "Rust P2P • ${daisy.label}",
                                fontSize = 11.sp,
                                color = daisy.mutedContent
                            )
                        }
                    }
                },
                actions = {
                    IconButton(onClick = { viewModel.refreshAllStatuses() }) {
                        Icon(Icons.Default.Refresh, contentDescription = "Refresh", tint = daisy.primary)
                    }
                    Surface(
                        onClick = { showQrScanner = true },
                        shape = RoundedCornerShape(999.dp),
                        color = daisy.primary.copy(alpha = 0.16f),
                        border = BorderStroke(1.dp, daisy.primary.copy(alpha = 0.36f)),
                        modifier = Modifier.padding(end = 10.dp)
                    ) {
                        Row(
                            modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(5.dp)
                        ) {
                            Icon(
                                Icons.Default.QrCodeScanner,
                                contentDescription = null,
                                tint = daisy.primary,
                                modifier = Modifier.size(16.dp)
                            )
                            Text(
                                "Pair QR",
                                color = daisy.primary,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Bold
                            )
                        }
                    }
                }
            )
        },
        bottomBar = {
            DaisyBottomDock(
                selectedTab = selectedTab,
                onSelect = { selectedTab = it }
            )
        }
    ) { padding ->
        when (selectedTab) {
            0 -> MyPcsTab(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(padding),
                profiles = profiles,
                liveStatuses = liveStatuses,
                uiPrefs = uiPrefs,
                onPairClick = { showQrScanner = true },
                onConnect = { pc -> viewModel.connectRemote(activity, pc) },
                onWake = { pc -> viewModel.wakePc(pc) },
                onPower = { pc, action -> viewModel.sendPowerAction(activity, pc, action) },
                onKick = { pc -> viewModel.kickSession(pc) },
                onSettings = { pc -> editingProfile = pc },
                onCycleRotation = { viewModel.cycleRotationPolicy() }
            )

            1 -> SecurityTab(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(padding),
                profiles = profiles,
                liveStatuses = liveStatuses,
                onKick = { pc -> viewModel.kickSession(pc) }
            )

            2 -> ThemesAndRotationTab(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(padding),
                uiPrefs = uiPrefs,
                onSelectTheme = { viewModel.setDaisyTheme(it) },
                onSelectRotation = { viewModel.setRotationPolicy(it) },
                onSelectInputMode = { viewModel.setDefaultInputMode(it) },
                onSelectQualityPreset = { viewModel.setDefaultQualityPreset(it) }
            )
        }
    }

    if (showQrScanner) {
        QrScannerDialog(
            onScanned = { raw ->
                showQrScanner = false
                viewModel.pairFromQrString(raw)
            },
            onDismiss = { showQrScanner = false }
        )
    }

    editingProfile?.let { prof ->
        PcSettingsDialog(
            profile = prof,
            onSave = { updated ->
                viewModel.updateProfile(updated)
                editingProfile = null
            },
            onDelete = { toDelete ->
                viewModel.deleteProfile(toDelete)
                editingProfile = null
            },
            onDismiss = { editingProfile = null }
        )
    }
}

@Composable
private fun DaisyBottomDock(
    selectedTab: Int,
    onSelect: (Int) -> Unit
) {
    val d = LocalDaisyPalette.current
    val tabs = listOf(
        Triple("My PCs", Icons.Default.DesktopWindows, 0),
        Triple("Security", Icons.Default.Security, 1),
        Triple("Themes", Icons.Default.Palette, 2)
    )
    Surface(
        color = d.base200,
        border = BorderStroke(1.dp, d.base300)
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .padding(horizontal = 8.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.SpaceEvenly
        ) {
            tabs.forEach { (label, icon, idx) ->
                val active = selectedTab == idx
                val pillColor = if (active) d.primary.copy(alpha = 0.16f) else Color.Transparent
                val contentColor = if (active) d.primary else d.mutedContent
                Column(
                    modifier = Modifier
                        .weight(1f)
                        .clip(RoundedCornerShape(d.roundedBtn))
                        .background(pillColor)
                        .clickable { onSelect(idx) }
                        .padding(vertical = 8.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(3.dp)
                ) {
                    Icon(icon, contentDescription = label, tint = contentColor, modifier = Modifier.size(20.dp))
                    Text(
                        label,
                        color = contentColor,
                        fontSize = 11.sp,
                        fontWeight = if (active) FontWeight.Bold else FontWeight.Medium
                    )
                }
            }
        }
    }
}

@Composable
private fun MyPcsTab(
    modifier: Modifier,
    profiles: List<PcProfile>,
    liveStatuses: Map<String, PcLiveStatus>,
    uiPrefs: AppUiPrefs,
    onPairClick: () -> Unit,
    onConnect: (PcProfile) -> Unit,
    onWake: (PcProfile) -> Unit,
    onPower: (PcProfile, String) -> Unit,
    onKick: (PcProfile) -> Unit,
    onSettings: (PcProfile) -> Unit,
    onCycleRotation: () -> Unit
) {
    val d = LocalDaisyPalette.current
    if (profiles.isEmpty()) {
        Column(
            modifier = modifier.padding(24.dp),
            verticalArrangement = Arrangement.Bottom,
            horizontalAlignment = Alignment.CenterHorizontally
        ) {
            Spacer(Modifier.weight(1f))
            Box(
                modifier = Modifier
                    .size(80.dp)
                    .clip(RoundedCornerShape(24.dp))
                    .background(d.primary.copy(alpha = 0.14f))
                    .border(1.dp, d.primary.copy(alpha = 0.35f), RoundedCornerShape(24.dp)),
                contentAlignment = Alignment.Center
            ) {
                Icon(Icons.Default.DesktopWindows, null, tint = d.primary, modifier = Modifier.size(40.dp))
            }
            Spacer(Modifier.height(18.dp))
            Text("No Windows PCs Paired Yet", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold, color = d.baseContent)
            Spacer(Modifier.height(8.dp))
            Text(
                "Run `rapc-agent pair` on your Windows PC and scan the QR code — works on both Home Wi-Fi and 4G/5G via built-in P2P!",
                style = MaterialTheme.typography.bodyMedium,
                color = d.mutedContent
            )
            Spacer(Modifier.weight(1f))
            DaisyCard {
                Button(
                    onClick = onPairClick,
                    shape = RoundedCornerShape(d.roundedBtn),
                    colors = ButtonDefaults.buttonColors(containerColor = d.primary, contentColor = d.primaryContent),
                    modifier = Modifier.fillMaxWidth().height(50.dp)
                ) {
                    Icon(Icons.Default.Add, null)
                    Spacer(Modifier.width(8.dp))
                    Text("Scan Pairing QR Code", fontWeight = FontWeight.Bold, fontSize = 15.sp)
                }
            }
        }
        return
    }

    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        items(profiles, key = { it.id }) { pc ->
            val live = liveStatuses[pc.id] ?: PcLiveStatus()
            DaisyPcCard(
                pc = pc,
                live = live,
                rotationPolicy = uiPrefs.rotationPolicy,
                onConnect = { onConnect(pc) },
                onWake = { onWake(pc) },
                onPower = { act -> onPower(pc, act) },
                onKick = { onKick(pc) },
                onSettings = { onSettings(pc) },
                onCycleRotation = onCycleRotation
            )
        }
    }
}

@Composable
private fun DaisyPcCard(
    pc: PcProfile,
    live: PcLiveStatus,
    rotationPolicy: RotationPolicy,
    onConnect: () -> Unit,
    onWake: () -> Unit,
    onPower: (String) -> Unit,
    onKick: () -> Unit,
    onSettings: () -> Unit,
    onCycleRotation: () -> Unit
) {
    val d = LocalDaisyPalette.current
    DaisyCard {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Box(
                        modifier = Modifier
                            .size(10.dp)
                            .clip(CircleShape)
                            .background(if (live.online) d.success else d.mutedContent)
                    )
                    Text(pc.name, fontWeight = FontWeight.Bold, fontSize = 16.sp, color = d.baseContent)
                }
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    DaisyBadge(
                        text = if (live.online) "● ${live.route}" else "Offline",
                        tint = if (live.online) d.success else d.mutedContent
                    )
                    if (pc.irohId.isNotBlank()) {
                        DaisyBadge(text = "P2P Anywhere", tint = d.primary)
                    }
                }
            }
            IconButton(onClick = onSettings) {
                Icon(Icons.Default.Settings, contentDescription = "PC Settings", tint = d.mutedContent)
            }
        }

        // Stylized Desktop Preview Banner + Quick Rotation Badge
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(82.dp)
                .clip(RoundedCornerShape(d.roundedBtn))
                .background(
                    Brush.linearGradient(
                        listOf(
                            d.primary.copy(alpha = 0.22f),
                            d.secondary.copy(alpha = 0.22f),
                            d.base100
                        )
                    )
                )
                .border(1.dp, d.base300, RoundedCornerShape(d.roundedBtn))
                .clickable(enabled = live.online, onClick = onConnect)
                .padding(12.dp)
        ) {
            Column(
                modifier = Modifier.align(Alignment.CenterStart),
                verticalArrangement = Arrangement.spacedBy(2.dp)
            ) {
                Text(
                    if (live.online) "Ready • Hardware NVENC H.264" else "Sleeping / Powered Off",
                    color = d.baseContent,
                    fontWeight = FontWeight.SemiBold,
                    fontSize = 13.sp
                )
                Text(
                    if (live.online) "Tilt phone sideways anytime for fullscreen landscape" else "Tap Wake to send Magic Packet on LAN",
                    color = d.mutedContent,
                    fontSize = 11.sp
                )
            }
            Surface(
                onClick = onCycleRotation,
                shape = RoundedCornerShape(999.dp),
                color = d.base200.copy(alpha = 0.9f),
                border = BorderStroke(1.dp, d.base300),
                modifier = Modifier.align(Alignment.TopEnd)
            ) {
                Row(
                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp)
                ) {
                    Icon(Icons.Default.ScreenRotation, null, tint = d.primary, modifier = Modifier.size(13.dp))
                    Text(rotationPolicy.shortLabel, color = d.baseContent, fontSize = 10.sp, fontWeight = FontWeight.Bold)
                }
            }
        }

        // Active session warning + Kick
        live.status?.activeSession?.let { active ->
            Surface(
                shape = RoundedCornerShape(d.roundedBtn),
                color = d.warning.copy(alpha = 0.14f),
                border = BorderStroke(1.dp, d.warning.copy(alpha = 0.35f)),
                modifier = Modifier.fillMaxWidth()
            ) {
                Row(
                    modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Text(
                        "Active: ${active.deviceName}",
                        fontSize = 12.sp,
                        color = d.warning,
                        fontWeight = FontWeight.SemiBold
                    )
                    OutlinedButton(onClick = onKick, contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp)) {
                        Icon(Icons.Default.StopCircle, null, tint = d.error, modifier = Modifier.size(15.dp))
                        Spacer(Modifier.width(4.dp))
                        Text("Kick", fontSize = 11.sp, color = d.error)
                    }
                }
            }
        }

        // Primary Hero Button (Thumb Zone)
        if (live.online) {
            Button(
                onClick = onConnect,
                shape = RoundedCornerShape(d.roundedBtn),
                colors = ButtonDefaults.buttonColors(containerColor = d.primary, contentColor = d.primaryContent),
                modifier = Modifier.fillMaxWidth().height(50.dp)
            ) {
                Icon(
                    if (pc.requireBiometricForRemote) Icons.Default.Fingerprint else Icons.Default.DesktopWindows,
                    contentDescription = null
                )
                Spacer(Modifier.width(8.dp))
                Text("Open Remote Desktop", fontWeight = FontWeight.Bold, fontSize = 15.sp)
            }
        } else {
            Button(
                onClick = onWake,
                shape = RoundedCornerShape(d.roundedBtn),
                colors = ButtonDefaults.buttonColors(containerColor = d.success, contentColor = d.primaryContent),
                modifier = Modifier.fillMaxWidth().height(50.dp)
            ) {
                Icon(Icons.Default.Wifi, contentDescription = null)
                Spacer(Modifier.width(8.dp))
                Text("Wake PC (Magic Packet)", fontWeight = FontWeight.Bold, fontSize = 15.sp)
            }
        }

        // DaisyUI Joined Power Bar
        DaisyJoinRow(
            items = listOf(
                DaisyJoinItem("Wake") { onWake() },
                DaisyJoinItem("Lock") { onPower("lock") },
                DaisyJoinItem("Sleep") { onPower("sleep") },
                DaisyJoinItem("Reboot") { onPower("restart") },
                DaisyJoinItem("Off", danger = true) { onPower("shutdown") }
            )
        )
    }
}

@Composable
private fun SecurityTab(
    modifier: Modifier,
    profiles: List<PcProfile>,
    liveStatuses: Map<String, PcLiveStatus>,
    onKick: (PcProfile) -> Unit
) {
    val d = LocalDaisyPalette.current
    Column(
        modifier = modifier
            .verticalScroll(rememberScrollState())
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        // DaisyUI Stats Row
        DaisyJoinRow(
            items = listOf(
                DaisyJoinItem("PQ TLS 1.3", selected = true) {},
                DaisyJoinItem("Keystore P-256") {},
                DaisyJoinItem("0 Open Ports") {}
            )
        )

        DaisyCard {
            Text("Active Protection Stack", fontWeight = FontWeight.Bold, fontSize = 15.sp, color = d.baseContent)
            SecurityRow("Anywhere Transport", "Built-in Rust Iroh P2P (X25519 + ML-KEM-768)")
            SecurityRow("Phone Identity", "Android Keystore Hardware ECDSA P-256")
            SecurityRow("Biometric Gate", "Fingerprint / PIN required before control")
            SecurityRow("Exit (X) Behavior", "Releases held keys cleanly (Auto-Lock OFF)")
            SecurityRow("PC Panic Kill Switch", "Press Ctrl + Alt + Pause on your PC anytime")
            SecurityRow("Pairing Window", "Off by default • 120s single-use QR (LAN + P2P)")
        }

        if (profiles.isNotEmpty()) {
            DaisyCard {
                Text("Paired PCs & Pinned Fingerprints", fontWeight = FontWeight.Bold, fontSize = 15.sp, color = d.baseContent)
                profiles.forEach { pc ->
                    val active = liveStatuses[pc.id]?.status?.activeSession
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(d.roundedBtn))
                            .background(d.base100)
                            .border(1.dp, d.base300, RoundedCornerShape(d.roundedBtn))
                            .padding(10.dp),
                        verticalArrangement = Arrangement.spacedBy(4.dp)
                    ) {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Text(pc.name, fontWeight = FontWeight.Bold, fontSize = 13.sp, color = d.baseContent)
                            if (active != null) {
                                OutlinedButton(onClick = { onKick(pc) }, contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp)) {
                                    Text("Kick Session", color = d.error, fontSize = 11.sp)
                                }
                            }
                        }
                        Text(
                            "TLS SHA-256: ${pc.certFingerprintSha256.take(20)}…",
                            fontFamily = FontFamily.Monospace,
                            fontSize = 11.sp,
                            color = d.mutedContent
                        )
                        if (pc.irohId.isNotBlank()) {
                            Text(
                                "Iroh P2P ID: ${pc.irohId.take(20)}…",
                                fontFamily = FontFamily.Monospace,
                                fontSize = 11.sp,
                                color = d.primary
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SecurityRow(label: String, value: String) {
    val d = LocalDaisyPalette.current
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(label, fontSize = 11.sp, color = d.mutedContent, fontWeight = FontWeight.SemiBold)
        Text(value, fontSize = 13.sp, color = d.baseContent)
    }
}

@Composable
private fun ThemesAndRotationTab(
    modifier: Modifier,
    uiPrefs: AppUiPrefs,
    onSelectTheme: (String) -> Unit,
    onSelectRotation: (RotationPolicy) -> Unit,
    onSelectInputMode: (InputMode) -> Unit,
    onSelectQualityPreset: (QualityPreset) -> Unit
) {
    val d = LocalDaisyPalette.current
    Column(
        modifier = modifier
            .verticalScroll(rememberScrollState())
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        // Default Stream Quality (Smart Auto: Wi-Fi Best / 4G-5G Adaptive)
        DaisyCard {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text("Stream Quality Default", fontWeight = FontWeight.Bold, fontSize = 15.sp, color = d.baseContent)
                DaisyBadge(uiPrefs.defaultQualityPreset.shortLabel, d.success)
            }
            Text(
                "Smart Auto automatically streams Best Quality (1080p @ 90fps) on Wi-Fi and switches to Adaptive (720p @ 60fps) on 4G/5G.",
                fontSize = 12.sp,
                color = d.mutedContent
            )
            DaisyJoinRow(
                items = listOf(
                    QualityPreset.SMART_AUTO,
                    QualityPreset.ULTRA_120,
                    QualityPreset.BEST_WIFI,
                    QualityPreset.ADAPTIVE_MOBILE,
                    QualityPreset.DATA_SAVER
                ).map { preset ->
                    DaisyJoinItem(
                        label = preset.shortLabel,
                        selected = uiPrefs.defaultQualityPreset == preset,
                        onClick = { onSelectQualityPreset(preset) }
                    )
                }
            )
        }
        // In-App Auto-Rotation Policy
        DaisyCard {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text("In-App Auto-Rotation", fontWeight = FontWeight.Bold, fontSize = 15.sp, color = d.baseContent)
                DaisyBadge(uiPrefs.rotationPolicy.shortLabel, d.primary)
            }
            Text(
                "Auto (Full Sensor) rotates the Remote Desktop screen when you tilt your phone — even if Android's system auto-rotate is locked off.",
                fontSize = 12.sp,
                color = d.mutedContent
            )
            DaisyJoinRow(
                items = RotationPolicy.entries.map { policy ->
                    DaisyJoinItem(
                        label = policy.shortLabel,
                        selected = uiPrefs.rotationPolicy == policy,
                        onClick = { onSelectRotation(policy) }
                    )
                }
            )
        }

        // Default Pointer Input Mode
        DaisyCard {
            Text("Default Remote Pointer Mode", fontWeight = FontWeight.Bold, fontSize = 15.sp, color = d.baseContent)
            DaisyJoinRow(
                items = InputMode.entries.map { mode ->
                    DaisyJoinItem(
                        label = mode.label,
                        selected = uiPrefs.defaultInputMode == mode,
                        onClick = { onSelectInputMode(mode) }
                    )
                }
            )
        }

        // Live 7-Theme DaisyUI Theme Switcher
        DaisyCard {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text("DaisyUI Theme", fontWeight = FontWeight.Bold, fontSize = 15.sp, color = d.baseContent)
                DaisyBadge("data-theme=\"${uiPrefs.daisyTheme}\"", d.primary)
            }

            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                DaisyThemes.all.forEach { palette ->
                    val selected = palette.id == uiPrefs.daisyTheme
                    Surface(
                        onClick = { onSelectTheme(palette.id) },
                        shape = RoundedCornerShape(palette.roundedBtn),
                        color = palette.base100,
                        border = BorderStroke(
                            width = if (selected) 2.dp else 1.dp,
                            color = if (selected) palette.primary else palette.base300
                        ),
                        modifier = Modifier.fillMaxWidth()
                    ) {
                        Row(
                            modifier = Modifier.padding(horizontal = 14.dp, vertical = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween
                        ) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(10.dp)
                            ) {
                                Text(
                                    palette.label,
                                    color = palette.baseContent,
                                    fontWeight = FontWeight.Bold,
                                    fontSize = 14.sp
                                )
                                if (selected) {
                                    Icon(Icons.Default.Check, null, tint = palette.primary, modifier = Modifier.size(16.dp))
                                }
                            }
                            Row(horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                                SwatchDot(palette.primary)
                                SwatchDot(palette.secondary)
                                SwatchDot(palette.accent)
                                SwatchDot(palette.success)
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SwatchDot(color: Color) {
    Box(
        modifier = Modifier
            .size(16.dp)
            .clip(RoundedCornerShape(4.dp))
            .background(color)
    )
}
