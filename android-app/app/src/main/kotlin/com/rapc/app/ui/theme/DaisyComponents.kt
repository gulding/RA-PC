package com.rapc.app.ui.theme

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
fun DaisyCard(
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit
) {
    val d = LocalDaisyPalette.current
    Surface(
        modifier = modifier.fillMaxWidth(),
        shape = RoundedCornerShape(d.roundedBox),
        color = d.base200,
        border = BorderStroke(1.dp, d.base300)
    ) {
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
            content = content
        )
    }
}

@Composable
fun DaisyBadge(
    text: String,
    tint: Color,
    modifier: Modifier = Modifier
) {
    Surface(
        modifier = modifier,
        shape = RoundedCornerShape(999.dp),
        color = tint.copy(alpha = 0.16f),
        border = BorderStroke(1.dp, tint.copy(alpha = 0.36f))
    ) {
        Text(
            text = text,
            color = tint,
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 3.dp)
        )
    }
}

data class DaisyJoinItem(
    val label: String,
    val selected: Boolean = false,
    val danger: Boolean = false,
    val onClick: () -> Unit
)

@Composable
fun DaisyJoinRow(
    items: List<DaisyJoinItem>,
    modifier: Modifier = Modifier
) {
    val d = LocalDaisyPalette.current
    val shape = RoundedCornerShape(d.roundedBtn)
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(shape)
            .background(d.base100)
            .border(1.dp, d.base300, shape)
    ) {
        items.forEachIndexed { idx, item ->
            val bg = when {
                item.selected -> d.primary
                item.danger -> d.error.copy(alpha = 0.14f)
                else -> d.base200
            }
            val fg = when {
                item.selected -> d.primaryContent
                item.danger -> d.error
                else -> d.baseContent
            }
            Box(
                modifier = Modifier
                    .weight(1f)
                    .background(bg)
                    .clickable(onClick = item.onClick)
                    .padding(vertical = 10.dp, horizontal = 6.dp),
                contentAlignment = Alignment.Center
            ) {
                Text(
                    text = item.label,
                    color = fg,
                    fontSize = 12.sp,
                    fontWeight = if (item.selected || item.danger) FontWeight.Bold else FontWeight.Medium,
                    maxLines = 1
                )
            }
            if (idx < items.lastIndex) {
                Box(
                    modifier = Modifier
                        .background(d.base300)
                        .padding(horizontal = 0.5.dp)
                )
            }
        }
    }
}
