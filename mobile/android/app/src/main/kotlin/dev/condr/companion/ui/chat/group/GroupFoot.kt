package dev.condr.companion.ui.chat.group

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.Asked
import dev.condr.companion.model.OpenGroup
import dev.condr.companion.ui.chat.QueueRow
import dev.condr.companion.ui.chat.QueueTray
import dev.condr.companion.ui.chat.RequestDock
import dev.condr.companion.ui.chat.TakeBack
import dev.condr.companion.ui.chat.TrustDock
import dev.condr.companion.ui.chat.senderName

// What stands between what was said in a group chat and its composer (ADR 0120).

/** Why no Member is woken, where none is, and what of the person's waits for one. */
@Composable
fun GroupQueue(group: OpenGroup) {
  val paused = group.now?.paused
  val queue = group.now?.queue.orEmpty()
  val sending = group.writing.sending.filter { it.queues }
  val some = queue.isNotEmpty() || sending.isNotEmpty()
  if (paused == null && !some) return
  QueueTray(
    paused?.let { pausedText(it) },
    goOn = if (paused != null) group::goOn else null,
    sending,
    some,
  ) {
    items(queue, key = { it.id }) { message ->
      QueueRow(
        listOfNotNull(
            message.sender?.let { senderName(it) },
            stringResource(R.string.waits_for, namesText(message.to)),
          )
          .joinToString(" · "),
        message.parts,
      ) {
        TakeBack { group.takeBack(message) }
      }
    }
  }
}

/** What a Member waits for, the one at `at` of `all`. */
@Composable
fun AskedDock(
  asked: Asked,
  folder: String,
  at: Int,
  all: Int,
  fold: () -> Unit,
  turn: (Int) -> Unit,
) {
  val pager: @Composable () -> Unit = { if (all > 1) Pager(at, all, turn) }
  val request = asked.request
  if (request == null) TrustDock(folder, asked.chat, asked.member, fold, pager)
  else RequestDock(request, asked.chat, asked.member.agent, fold, asked.member, pager)
}

/** `2/3`, between the one before and the one after. */
@Composable
private fun Pager(at: Int, all: Int, turn: (Int) -> Unit) {
  Row(verticalAlignment = Alignment.CenterVertically) {
    IconButton(
      onClick = { turn(at - 1) },
      enabled = at > 0,
      modifier = Modifier.size(36.dp, 48.dp),
    ) {
      Icon(
        Icons.AutoMirrored.Filled.KeyboardArrowLeft,
        contentDescription = stringResource(R.string.request_before),
      )
    }
    Text(
      "${at + 1}/$all",
      style = MaterialTheme.typography.labelLarge,
      color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    IconButton(
      onClick = { turn(at + 1) },
      enabled = at < all - 1,
      modifier = Modifier.size(36.dp, 48.dp),
    ) {
      Icon(
        Icons.AutoMirrored.Filled.KeyboardArrowRight,
        contentDescription = stringResource(R.string.request_next),
      )
    }
  }
}
