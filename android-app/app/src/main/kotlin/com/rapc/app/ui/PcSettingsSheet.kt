package com.rapc.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rapc.app.model.PcProfile
import com.rapc.app.ui.theme.AccentCrimson

@Composable
fun PcSettingsDialog(
    profile: PcProfile,
    onSave: (PcProfile) -> Unit,
    onDelete: (PcProfile) -> Unit,
    onDismiss: () -> Unit
) {
    var name by remember { mutableStateOf(profile.name) }
    var lanHost by remember { mutableStateOf(profile.lanHost) }
    var wanHost by remember { mutableStateOf(profile.wanHost) }
    var irohId by remember { mutableStateOf(profile.irohId) }
    var httpsPort by remember { mutableStateOf(profile.httpsPort.toString()) }
    var quicPort by remember { mutableStateOf(profile.quicPort.toString()) }
    var mac by remember { mutableStateOf(profile.macAddress) }
    var broadcast by remember { mutableStateOf(profile.broadcastIp) }
    var bioRemote by remember { mutableStateOf(profile.requireBiometricForRemote) }
    var bioPower by remember { mutableStateOf(profile.requireBiometricForPower) }
    var defaultViewOnly by remember { mutableStateOf(profile.defaultViewOnly) }
    var confirmDelete by remember { mutableStateOf(false) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("PC Settings & Security") },
        text = {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it },
                    label = { Text("PC Name") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                OutlinedTextField(
                    value = lanHost,
                    onValueChange = { lanHost = it },
                    label = { Text("Home Wi-Fi (LAN) IP") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                OutlinedTextField(
                    value = irohId,
                    onValueChange = { irohId = it },
                    label = { Text("Built-In P2P ID (Free Anywhere — No VPN Needed)") },
                    placeholder = { Text("Auto-filled during QR pairing") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                OutlinedTextField(
                    value = wanHost,
                    onValueChange = { wanHost = it },
                    label = { Text("Optional Manual WAN / Tailscale IP") },
                    placeholder = { Text("Optional — leave blank to use Built-In P2P") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = httpsPort,
                        onValueChange = { httpsPort = it.filter(Char::isDigit) },
                        label = { Text("HTTPS Port") },
                        singleLine = true,
                        modifier = Modifier.weight(1f)
                    )
                    OutlinedTextField(
                        value = quicPort,
                        onValueChange = { quicPort = it.filter(Char::isDigit) },
                        label = { Text("QUIC Port") },
                        singleLine = true,
                        modifier = Modifier.weight(1f)
                    )
                }
                OutlinedTextField(
                    value = mac,
                    onValueChange = { mac = it },
                    label = { Text("MAC Address (Wake-on-LAN)") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                OutlinedTextField(
                    value = broadcast,
                    onValueChange = { broadcast = it },
                    label = { Text("LAN Broadcast IP") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )

                HorizontalDivider(modifier = Modifier.padding(vertical = 4.dp))

                SettingSwitchRow(
                    title = "Require Biometric / PIN for Remote Desktop",
                    checked = bioRemote,
                    onCheckedChange = { bioRemote = it }
                )
                SettingSwitchRow(
                    title = "Require Biometric / PIN for Power Actions",
                    checked = bioPower,
                    onCheckedChange = { bioPower = it }
                )
                SettingSwitchRow(
                    title = "Start Remote Sessions in View-Only Mode",
                    checked = defaultViewOnly,
                    onCheckedChange = { defaultViewOnly = it }
                )

                HorizontalDivider(modifier = Modifier.padding(vertical = 4.dp))
                Text("Pinned TLS 1.3 SHA-256 Fingerprint:", style = MaterialTheme.typography.labelSmall)
                Text(
                    profile.certFingerprintSha256,
                    fontFamily = FontFamily.Monospace,
                    fontSize = 10.sp
                )

                Spacer(Modifier.height(6.dp))
                if (!confirmDelete) {
                    TextButton(onClick = { confirmDelete = true }) {
                        Text("Remove / Unpair PC", color = AccentCrimson)
                    }
                } else {
                    Button(
                        onClick = { onDelete(profile) },
                        colors = ButtonDefaults.buttonColors(containerColor = AccentCrimson),
                        modifier = Modifier.fillMaxWidth()
                    ) {
                        Text("Confirm Remove & Delete Hardware Key")
                    }
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    onSave(
                        profile.copy(
                            name = name.trim().ifBlank { profile.name },
                            lanHost = lanHost.trim(),
                            wanHost = wanHost.trim(),
                            irohId = irohId.trim(),
                            httpsPort = httpsPort.toIntOrNull()?.coerceIn(1, 65535) ?: 51830,
                            quicPort = quicPort.toIntOrNull()?.coerceIn(1, 65535) ?: 51832,
                            macAddress = mac.trim(),
                            broadcastIp = broadcast.trim().ifBlank { "255.255.255.255" },
                            requireBiometricForRemote = bioRemote,
                            requireBiometricForPower = bioPower,
                            defaultViewOnly = defaultViewOnly
                        )
                    )
                }
            ) {
                Text("Save")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        }
    )
}

@Composable
private fun SettingSwitchRow(
    title: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween
    ) {
        Text(title, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
        Switch(checked = checked, onCheckedChange = onCheckedChange)
    }
}
