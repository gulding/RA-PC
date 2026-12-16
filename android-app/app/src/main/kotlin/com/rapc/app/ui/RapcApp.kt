package com.rapc.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.HelpOutline
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Bedtime
import androidx.compose.material.icons.filled.DesktopWindows
import androidx.compose.material.icons.filled.Fingerprint
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.PowerSettingsNew
import androidx.compose.material.icons.filled.QrCodeScanner
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.RestartAlt
import androidx.compose.material.icons.filled.Security
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.StopCircle
import androidx.compose.material.icons.filled.Wifi
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilledTonalButton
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
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.fragment.app.FragmentActivity
import com.rapc.app.model.PcLiveStatus
import com.rapc.app.model.PcProfile
import com.rapc.app.remote.RemoteScreenView
import com.rapc.app.ui.theme.AccentAmber
import com.rapc.app.ui.theme.AccentCrimson
import com.rapc.app.ui.theme.AccentCyan
import com.rapc.app.ui.theme.AccentEmerald
import com.rapc.app.ui.theme.BgObsidian
import com.rapc.app.ui.theme.SurfaceDark
import com.rapc.app.ui.theme.SurfaceElevated
import com.rapc.app.ui.theme.TextMuted

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RapcApp(
    activity: FragmentActivity,
    viewModel: RapcViewModel
) {
    val profiles by viewModel.profiles.collectAsState()
    val liveStatuses by viewModel.liveStatus.collectAsState()
    val activeRemotePc by viewModel.activeRemotePc.collectAsState()
    val remoteState by viewModel.remoteState.collectAsState()
    val bannerMessage by viewModel.bannerMessage.collectAsState()

    var showQrScanner by remember { mutableStateOf(false) }
    var showGuide by remember { mutableStateOf(false) }
    var editingProfile by remember { mutableStateOf<PcProfile?>(null) }

    val snackbarHostState = remember { SnackbarHostState() }
    LaunchedEffect(bannerMessage) {
        bannerMessage?.let { msg ->
            snackbarHostState.showSnackbar(msg)
            viewModel.clearBanner()
        }
    }

    // Fullscreen Remote Desktop Viewer when a session is active
    val currentRemote = activeRemotePc
    if (currentRemote != null) {
        RemoteScreenView(
            pc = currentRemote,
            sessionState = remoteState,
            sessionManager = viewModel.sessionManager,
            onPowerAction = { action -> viewModel.sendPowerAction(activity, currentRemote, action) },
            onExit = { viewModel.exitRemoteSession() }
        )
        return
    }

    Scaffold(
        containerColor = BgObsidian,
        snackbarHost = { SnackbarHost(snackbarHostState) },
        topBar = {
            TopAppBar(
                colors = TopAppBarDefaults.topAppBarColors(containerColor = BgObsidian),
                title = {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp)
                    ) {
                        Icon(
                            Icons.Default.Security,
                            contentDescription = null,
                            tint = AccentCyan,
                            modifier = Modifier.size(26.dp)
                        )
                        Column {
                            Text("RA-PC", fontWeight = FontWeight.Bold, fontSize = 19.sp)
                            Text(
                                "Built-In P2P QUIC • Post-Quantum E2E",
                                fontSize = 11.sp,
                                color = TextMuted
                            )
                        }
                    }
                },
                actions = {
                    IconButton(onClick = { viewModel.refreshAllStatuses() }) {
                        Icon(Icons.Default.Refresh, contentDescription = "Refresh", tint = AccentCyan)
                    }
                    IconButton(onClick = { showGuide = true }) {
                        Icon(Icons.AutoMirrored.Filled.HelpOutline, contentDescription = "Setup & Security Guide", tint = TextMuted)
                    }
                }
            )
        },
        floatingActionButton = {
            ExtendedFloatingActionButton(
                onClick = { showQrScanner = true },
                containerColor = AccentCyan,
                contentColor = Color(0xFF04131E),
                icon = { Icon(Icons.Default.QrCodeScanner, contentDescription = null) },
                text = { Text("Pair PC", fontWeight = FontWeight.SemiBold) }
            )
        }
    ) { padding ->
        if (profiles.isEmpty()) {
            EmptyDashboard(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(padding),
                onPairClick = { showQrScanner = true },
                onGuideClick = { showGuide = true }
            )
        } else {
            LazyColumn(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(padding),
                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp)
            ) {
                items(profiles, key = { it.id }) { pc ->
                    val status = liveStatuses[pc.id] ?: PcLiveStatus()
                    PcControlCard(
                        pc = pc,
                        live = status,
                        onConnectRemote = { viewModel.connectRemote(activity, pc) },
                        onWake = { viewModel.wakePc(pc) },
                        onPower = { action -> viewModel.sendPowerAction(activity, pc, action) },
                        onKick = { viewModel.kickSession(pc) },
                        onSettings = { editingProfile = pc }
                    )
                }
                item { Spacer(Modifier.height(72.dp)) }
            }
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

    if (showGuide) {
        SecurityGuideDialog(onDismiss = { showGuide = false })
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
private fun EmptyDashboard(
    modifier: Modifier,
    onPairClick: () -> Unit,
    onGuideClick: () -> Unit
) {
    Column(
        modifier = modifier.padding(32.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center
    ) {
        Surface(
            shape = CircleShape,
            color = SurfaceElevated,
            modifier = Modifier.size(84.dp)
        ) {
            Box(contentAlignment = Alignment.Center) {
                Icon(
                    Icons.Default.DesktopWindows,
                    contentDescription = null,
                    tint = AccentCyan,
                    modifier = Modifier.size(44.dp)
                )
            }
        }
        Spacer(Modifier.height(20.dp))
        Text(
            "No Windows PCs Paired Yet",
            style = MaterialTheme.typography.titleLarge,
            fontWeight = FontWeight.Bold
        )
        Spacer(Modifier.height(8.dp))
        Text(
            "Run `rapc-agent run --pair-on-start` (or `rapc-agent pair` after installing the service) on your PC and scan the 60-second QR code.",
            style = MaterialTheme.typography.bodyMedium,
            color = TextMuted
        )
        Spacer(Modifier.height(24.dp))
        Button(
            onClick = onPairClick,
            colors = ButtonDefaults.buttonColors(containerColor = AccentCyan, contentColor = Color(0xFF04131E))
        ) {
            Icon(Icons.Default.Add, contentDescription = null)
            Spacer(Modifier.width(8.dp))
            Text("Scan Pairing QR Code", fontWeight = FontWeight.SemiBold)
        }
        Spacer(Modifier.height(10.dp))
        OutlinedButton(onClick = onGuideClick) {
            Text("View Anywhere P2P & Security Guide")
        }
    }
}

@Composable
private fun PcControlCard(
    pc: PcProfile,
    live: PcLiveStatus,
    onConnectRemote: () -> Unit,
    onWake: () -> Unit,
    onPower: (String) -> Unit,
    onKick: () -> Unit,
    onSettings: () -> Unit
) {
    Card(
        shape = RoundedCornerShape(20.dp),
        colors = CardDefaults.cardColors(containerColor = SurfaceDark),
        modifier = Modifier.fillMaxWidth()
    ) {
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp)
                ) {
                    Box(
                        modifier = Modifier
                            .size(12.dp)
                            .clip(CircleShape)
                            .background(if (live.online) AccentEmerald else TextMuted)
                    )
                    Column {
                        Text(
                            pc.name,
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.Bold
                        )
                        Text(
                            text = buildString {
                                append(if (live.online) "Online via ${live.route}" else "Offline")
                                if (pc.irohId.isNotBlank()) append(" • P2P Anywhere Ready")
                                else if (pc.wanHost.isNotBlank()) append(" • WAN Ready")
                            },
                            fontSize = 12.sp,
                            color = if (live.online) AccentEmerald else TextMuted
                        )
                    }
                }
                IconButton(onClick = onSettings) {
                    Icon(Icons.Default.Settings, contentDescription = "PC Settings", tint = TextMuted)
                }
            }

            // Active session warning badge + emergency Kick button
            live.status?.activeSession?.let { active ->
                Surface(
                    shape = RoundedCornerShape(12.dp),
                    color = Color(0x22FBBF24),
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Row(
                        modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween
                    ) {
                        Text(
                            "Active session: ${active.deviceName}",
                            fontSize = 12.sp,
                            color = AccentAmber,
                            fontWeight = FontWeight.Medium
                        )
                        OutlinedButton(onClick = onKick, contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp)) {
                            Icon(Icons.Default.StopCircle, null, tint = AccentCrimson, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(4.dp))
                            Text("Kick", fontSize = 12.sp, color = AccentCrimson)
                        }
                    }
                }
            }

            // Primary CTA: Remote Desktop Control (with hardware Biometric shield) or Wake-on-LAN
            if (live.online) {
                Button(
                    onClick = onConnectRemote,
                    modifier = Modifier.fillMaxWidth().height(50.dp),
                    shape = RoundedCornerShape(14.dp),
                    colors = ButtonDefaults.buttonColors(
                        containerColor = AccentCyan,
                        contentColor = Color(0xFF04131E)
                    )
                ) {
                    Icon(
                        if (pc.requireBiometricForRemote) Icons.Default.Fingerprint else Icons.Default.DesktopWindows,
                        contentDescription = null
                    )
                    Spacer(Modifier.width(8.dp))
                    Text("Control Desktop (QUIC)", fontWeight = FontWeight.Bold, fontSize = 15.sp)
                }
            } else {
                Button(
                    onClick = onWake,
                    modifier = Modifier.fillMaxWidth().height(50.dp),
                    shape = RoundedCornerShape(14.dp),
                    colors = ButtonDefaults.buttonColors(
                        containerColor = AccentEmerald,
                        contentColor = Color(0xFF031A12)
                    )
                ) {
                    Icon(Icons.Default.Wifi, contentDescription = null)
                    Spacer(Modifier.width(8.dp))
                    Text("Wake PC (Magic Packet)", fontWeight = FontWeight.Bold, fontSize = 15.sp)
                }
            }

            // Quick Power Row (always available when online)
            if (live.online) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    FilledTonalButton(
                        onClick = { onPower("lock") },
                        modifier = Modifier.weight(1f),
                        contentPadding = PaddingValues(vertical = 8.dp)
                    ) {
                        Icon(Icons.Default.Lock, null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(4.dp))
                        Text("Lock", fontSize = 12.sp)
                    }
                    FilledTonalButton(
                        onClick = { onPower("sleep") },
                        modifier = Modifier.weight(1f),
                        contentPadding = PaddingValues(vertical = 8.dp)
                    ) {
                        Icon(Icons.Default.Bedtime, null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(4.dp))
                        Text("Sleep", fontSize = 12.sp)
                    }
                    FilledTonalButton(
                        onClick = { onPower("restart") },
                        modifier = Modifier.weight(1f),
                        contentPadding = PaddingValues(vertical = 8.dp)
                    ) {
                        Icon(Icons.Default.RestartAlt, null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(4.dp))
                        Text("Reboot", fontSize = 12.sp)
                    }
                    FilledTonalButton(
                        onClick = { onPower("shutdown") },
                        modifier = Modifier.weight(1f),
                        contentPadding = PaddingValues(vertical = 8.dp)
                    ) {
                        Icon(
                            Icons.Default.PowerSettingsNew,
                            null,
                            tint = AccentCrimson,
                            modifier = Modifier.size(16.dp)
                        )
                        Spacer(Modifier.width(4.dp))
                        Text("Off", fontSize = 12.sp, color = AccentCrimson)
                    }
                }
            }
        }
    }
}
