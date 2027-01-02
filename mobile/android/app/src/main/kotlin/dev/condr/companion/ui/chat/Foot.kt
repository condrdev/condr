package dev.condr.companion.ui.chat

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.OpenChat
import dev.condr.companion.model.Outgoing
import dev.condr.companion.model.fileName
import dev.condr.companion.ui.theme.phrased
import uniffi.condr_mobile.ChatNow
import uniffi.condr_mobile.ChatPart
import uniffi.condr_mobile.ChatPhase
import uniffi.condr_mobile.ChatProblem
import uniffi.condr_mobile.ChatQueue
import uniffi.condr_mobile.ChatQueued

/** How long what took another's place under a finger takes no tap, in milliseconds. */
const val SETTLES = 600L

// What stands between the conversation and the composer (ADR 0115).

/** How far the to-do list is, and how many subagents and background tasks are at work. */
@Composable
fun NowTags(now: ChatNow, open: () -> Unit) {
  Surface(
    onClick = open,
    shape = RoundedCornerShape(20.dp),
    color = MaterialTheme.colorScheme.surfaceContainer,
    contentColor = MaterialTheme.colorScheme.onSurfaceVariant,
    modifier = Modifier.padding(bottom = 8.dp).testTag("now"),
  ) {
    Row(
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(14.dp),
      modifier = Modifier.heightIn(min = 40.dp).padding(horizontal = 14.dp),
    ) {
      if (now.todo.isNotEmpty())
        Tag(R.drawable.ic_checklist, todoText(now.todo), stringResource(R.string.step_todo))
      if (now.subagents.isNotEmpty()) {
        val count = now.subagents.size
        Tag(R.drawable.ic_subagent, pluralStringResource(R.plurals.subagents, count, count))
      }
      if (now.background.isNotEmpty()) {
        val count = now.background.size
        Tag(R.drawable.ic_terminal, pluralStringResource(R.plurals.background_tasks, count, count))
      }
    }
  }
}

@Composable
private fun Tag(@DrawableRes icon: Int, text: String, name: String? = null) =
  Row(
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(6.dp),
  ) {
    Icon(painterResource(icon), contentDescription = name, modifier = Modifier.size(18.dp))
    Text(text, style = MaterialTheme.typography.labelLarge, maxLines = 1)
  }

/** The messages that wait for their Turn, and why they do where they are held. */
@Composable
fun QueueBox(chat: OpenChat, agent: String) {
  val now = chat.now
  val queue = chat.queue ?: ChatQueue(emptyList(), null, false)
  val sending = chat.writing.sending.filter { it.queues }
  if (queue.messages.isEmpty() && sending.isEmpty()) return
  val pause = queue.paused?.takeIf { queue.messages.isNotEmpty() }
  QueueTray(
    pause?.let { pauseText(it, agent) },
    goOn = if (queue.goesOn) chat::goOn else null,
    sending,
  ) {
    items(queue.messages, key = { it.id }) { message ->
      QueuedRow(
        message,
        // It joins the Turn under way, which there has to be, and a command never does, nor what
        // is to take another's place.
        sendsNow = now?.steers == true && !message.command && message.edits == null,
        chat,
      )
    }
  }
}

/** What waits, under why it does where it is held; `sending` is on its way there. */
@Composable
fun QueueTray(
  paused: String?,
  goOn: (() -> Unit)?,
  sending: List<Outgoing>,
  /** Whether anything does, or it is only held. */
  some: Boolean = true,
  waiting: LazyListScope.() -> Unit,
) {
  Surface(
    shape = RoundedCornerShape(20.dp),
    color = MaterialTheme.colorScheme.surfaceContainer,
    modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp).testTag("queue"),
  ) {
    Column {
      if (paused != null) {
        Row(
          verticalAlignment = Alignment.CenterVertically,
          modifier = Modifier.heightIn(min = 48.dp).padding(start = 14.dp, end = 4.dp),
        ) {
          Text(
            paused,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.weight(1f),
          )
          if (goOn != null) TextButton(onClick = goOn) { Text(stringResource(R.string.go_on)) }
        }
        if (some) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
      }
      LazyColumn(Modifier.heightIn(max = 156.dp)) {
        waiting()
        items(sending) { message ->
          QueueRow(null, message.parts, Modifier.sending(stringResource(R.string.sending)))
        }
      }
    }
  }
}

/** How a message looks that is still on its way. */
fun Modifier.sending(said: String): Modifier = alpha(0.6f).semantics { stateDescription = said }

@Composable
fun QueueRow(
  /** Who wrote it, or whom it is for. */
  label: String?,
  parts: List<ChatPart>,
  modifier: Modifier = Modifier,
  /** It is to take another's place. */
  edits: Boolean = false,
  actions: @Composable () -> Unit = {},
) {
  Row(
    verticalAlignment = Alignment.CenterVertically,
    modifier = modifier.heightIn(min = 48.dp).padding(start = 14.dp, end = 4.dp),
  ) {
    Icon(
      painterResource(if (edits) R.drawable.ic_edit else R.drawable.ic_clock),
      contentDescription = if (edits) stringResource(R.string.edit_message) else null,
      tint = MaterialTheme.colorScheme.onSurfaceVariant,
      modifier = Modifier.size(18.dp),
    )
    Column(Modifier.weight(1f).padding(horizontal = 10.dp)) {
      label?.let {
        Text(
          it,
          style = MaterialTheme.typography.labelSmall,
          color = MaterialTheme.colorScheme.onSurfaceVariant,
          maxLines = 1,
        )
      }
      Text(
        queuedText(parts, stringResource(R.string.image)),
        style = MaterialTheme.typography.bodyMedium,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
      )
    }
    actions()
  }
}

@Composable
private fun QueuedRow(message: ChatQueued, sendsNow: Boolean, chat: OpenChat) {
  QueueRow(message.sender?.let { senderName(it) }, message.parts, edits = message.edits != null) {
    if (sendsNow)
      IconButton(onClick = { chat.sendNow(message.id) }) {
        Icon(
          painterResource(R.drawable.ic_bolt),
          contentDescription = stringResource(R.string.send_now),
          modifier = Modifier.size(20.dp),
        )
      }
    TakeBack { chat.takeBack(message) }
  }
}

@Composable
fun TakeBack(take: () -> Unit) =
  IconButton(onClick = take) {
    Icon(
      painterResource(R.drawable.ic_undo),
      contentDescription = stringResource(R.string.take_back),
      modifier = Modifier.size(20.dp),
    )
  }

/** A message in one line. */
fun queuedText(parts: List<ChatPart>, image: String): String =
  parts
    .joinToString(" ") { part ->
      when (part) {
        is ChatPart.Text -> part.text.trim().replace(Regex("\\s+"), " ")
        is ChatPart.Mention -> part.text
        is ChatPart.Reference -> "@${part.path}"
        is ChatPart.File -> fileName(part.path)
        is ChatPart.Image -> part.image.name ?: image
      }
    }
    .trim()

/** A problem of the whole Chat that leaves its conversation readable. */
@Composable
fun ProblemLine(
  phase: ChatPhase.Problem,
  chat: OpenChat,
  agent: String,
  goBack: () -> Unit,
  goTo: (pane: ULong) -> Unit,
) {
  val pane = phase.pane
  val title =
    when (phase.kind) {
      ChatProblem.HELD_ELSEWHERE ->
        stringResource(if (pane != null) R.string.held_by_pane else R.string.held)
      ChatProblem.CONVERSATION_GONE -> stringResource(R.string.conversation_gone)
      ChatProblem.HANDOVER_FAILED -> stringResource(R.string.handover_failed)
      else -> stringResource(R.string.start_failed, agent)
    }
  val under: (@Composable () -> Unit)? =
    if (phase.kind != ChatProblem.HANDOVER_FAILED) null
    else {
      {
        TextButton(onClick = goBack) { Text(stringResource(R.string.handover_back)) }
        TextButton(onClick = chat::goOn) { Text(stringResource(R.string.retry)) }
      }
    }
  FootProblem(title, phase.message, under) {
    when {
      under != null -> {}
      phase.kind == ChatProblem.HELD_ELSEWHERE && pane != null ->
        TextButton(onClick = { goTo(pane) }) { Text(stringResource(R.string.go_to_pane)) }
      phase.kind == ChatProblem.CONVERSATION_GONE ->
        TextButton(onClick = { chat.command("/clear") }) {
          Text(stringResource(R.string.start_anew))
        }
      else -> TextButton(onClick = chat::goOn) { Text(stringResource(R.string.retry)) }
    }
  }
}

@Composable
fun FootProblem(
  title: String,
  detail: String?,
  /** Where one action does not do. */
  under: (@Composable () -> Unit)? = null,
  action: @Composable () -> Unit,
) {
  Surface(
    shape = RoundedCornerShape(20.dp),
    color = MaterialTheme.colorScheme.surfaceContainer,
    modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp).testTag("problem"),
  ) {
    Column(Modifier.padding(start = 14.dp, end = 4.dp)) {
      Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.heightIn(min = 48.dp),
      ) {
        Icon(
          Icons.Filled.Warning,
          contentDescription = null,
          tint = MaterialTheme.colorScheme.error,
          modifier = Modifier.size(18.dp),
        )
        Column(Modifier.weight(1f).padding(horizontal = 10.dp, vertical = 10.dp)) {
          Text(title, style = MaterialTheme.typography.bodyMedium.phrased)
          if (!detail.isNullOrBlank())
            Text(
              detail.trim(),
              style = MaterialTheme.typography.bodySmall,
              color = MaterialTheme.colorScheme.onSurfaceVariant,
              maxLines = 6,
              overflow = TextOverflow.Ellipsis,
            )
        }
        action()
      }
      if (under != null)
        FlowRow(horizontalArrangement = Arrangement.End, modifier = Modifier.fillMaxWidth()) {
          under()
        }
    }
  }
}
