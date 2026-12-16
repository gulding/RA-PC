package com.rapc.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

@Composable
fun SecurityGuideDialog(onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("RA-PC Security & Anywhere Setup") },
        text = {
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                Section("1. Built-In Free Access From Anywhere (Zero VPN / Zero Open Ports)") {
                    "RA-PC includes built-in pure-Rust P2P networking (Iroh QUIC with Post-Quantum ML-KEM-768 " +
                        "TLS 1.3 + automatic UDP hole-punching + end-to-end encrypted relay fallback). " +
                        "Just scan the pairing QR code once — no Tailscale, no VPS, and no router port forwarding required! " +
                        "RA-PC automatically uses direct Home Wi-Fi (LAN) at home and switches to P2P Anywhere on 4G/5G."
                }
                Section("2. Windows Service (Lock Screen & UAC)") {
                    "Run `rapc-agent.exe install` in an Administrator PowerShell window. This registers " +
                        "RAPCAgent as a SYSTEM service so you can see and unlock the Windows Lock Screen, " +
                        "click UAC admin prompts, and send Ctrl+Alt+Del."
                }
                Section("3. Built-In Security Guardrails") {
                    "• Hardware Keystore ECDSA P-256 key (never leaves your phone)\n" +
                        "• Biometric / PIN gate before remote control\n" +
                        "• Auto-releases held keys & auto-locks Windows on disconnect or 10-min idle\n" +
                        "• Local Panic Kill Switch on PC: press Ctrl+Alt+Pause anytime\n" +
                        "• Instant phone revocation: `rapc-agent devices revoke <id>`\n" +
                        "• Explicit opt-in Clipboard Push/Pull (never silently mirrored)"
                }
                Section("4. Touch Controls") {
                    "• Trackpad Mode (default): drag to glide cursor, 1-finger tap = Left Click, " +
                        "2-finger tap = Right Click, 2-finger drag = Scroll, pinch = Zoom.\n" +
                        "• Tap the top pill chevron to toggle Direct Touch, View-Only safety lock, " +
                        "PC Special Keys (Ctrl/Alt/Win/Ctrl+Alt+Del), Quality Preset, or Power."
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text("Got It") }
        }
    )
}

@Composable
private fun Section(title: String, body: () -> String) {
    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Text(title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
        Text(body(), style = MaterialTheme.typography.bodySmall)
    }
}
