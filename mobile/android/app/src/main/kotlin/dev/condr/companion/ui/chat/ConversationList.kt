package dev.condr.companion.ui.chat

import androidx.compose.foundation.layout.size
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.DeviceRoute
import dev.condr.companion.model.OpenChat
import dev.condr.companion.ui.LocalStores
import dev.condr.companion.ui.devices.ItemText
import kotlinx.coroutines.launch
import uniffi.condr_mobile.ChatEditing
import uniffi.condr_mobile.ChatRowContent

/** A Chat's conversation (ADR 0115). */
@Composable
fun ConversationList(
  chat: OpenChat,
  agent: String,
  steps: (row: String) -> Unit,
  step: (id: String) -> Unit,
  file: (turn: String, path: String) -> Unit,
  select: (row: String) -> Unit,
  modifier: Modifier = Modifier,
) {
  val scope = rememberCoroutineScope()
  val session = LocalStores.current.session
  val router = LocalStores.current.router
  // The page's and not the menu's, which may be closed meanwhile.
  val fork: (String, () -> Unit) -> Unit = { row, done ->
    scope.launch {
      val forked = chat.fork(row)
      done()
      if (forked != null) {
        // Its page closes if the Pane is not known yet.
        session.refresh()
        router.path.add(DeviceRoute.Pane(forked))
      }
    }
  }
  TalkList(
    chat,
    { chat.conversation },
    ::lines,
    sendingRow = { SendingRow(it.parts, chat) },
    menu = { held, dismiss -> RowMenu(held, chat, select, fork, dismiss) },
    modifier,
    // From the message that is edited on, all goes once it is sent.
    edited = chat.writing.edit?.row,
  ) { line, hold ->
    val actions = remember(chat, steps, step, file, hold) { RowActions(steps, step, file, hold) }
    when (line) {
      is RowLine -> RowView(line, chat, agent, actions)
      is AnswerEnd -> AnswerEndRow(line, chat)
    }
  }
}

/** A message can be edited, and another Chat begin with an answer. */
@Composable
private fun RowMenu(
  held: Held,
  chat: OpenChat,
  select: (String) -> Unit,
  fork: (String, done: () -> Unit) -> Unit,
  dismiss: () -> Unit,
) {
  TextItems(held.row, chat, select, dismiss)
  when (val content = chat.conversation.rows.firstOrNull { it.id == held.row }?.content) {
    is ChatRowContent.Message ->
      if (chat.canWrite && content.editing != ChatEditing.NO) {
        val compacted = content.editing == ChatEditing.COMPACTED
        DropdownMenuItem(
          text = {
            val reason = stringResource(R.string.edit_compacted).takeIf { compacted }
            ItemText(stringResource(R.string.edit), reason)
          },
          leadingIcon = { Icon(painterResource(R.drawable.ic_edit), null) },
          enabled = !compacted,
          onClick = {
            dismiss()
            chat.writing.edit(held.row, content.parts)
          },
        )
      }
    is ChatRowContent.Answer ->
      if (content.foot?.forks == true)
        DropdownMenuItem(
          text = { Text(stringResource(R.string.fork)) },
          leadingIcon = { Icon(painterResource(R.drawable.ic_branch), null) },
          trailingIcon = {
            if (chat.forking) CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
          },
          enabled = !chat.forking,
          onClick = { fork(held.row, dismiss) },
        )
    else -> {}
  }
}
