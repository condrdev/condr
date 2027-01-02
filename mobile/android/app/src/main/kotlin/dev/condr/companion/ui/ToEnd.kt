package dev.condr.companion.ui

import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.SmallFloatingActionButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.Dp
import dev.condr.companion.R

/**
 * Leads from a corner of what scrolls to its end. A tap that lands beside it, as far as `margin`
 * goes, is meant for it and not for what is behind.
 */
@Composable
fun BoxScope.ToEnd(says: String, margin: Dp, go: () -> Unit) {
  val goes by rememberUpdatedState(go)
  Box(
    Modifier.align(Alignment.BottomEnd)
      .pointerInput(Unit) { detectTapGestures { goes() } }
      .padding(margin),
  ) {
    SmallFloatingActionButton(onClick = go) {
      Icon(painterResource(R.drawable.ic_arrow_down), contentDescription = says)
    }
  }
}
