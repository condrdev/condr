package dev.condr.companion.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import dev.condr.companion.R
import dev.condr.companion.model.PaneRef
import dev.condr.companion.ui.devices.ConfirmDialog
import kotlinx.coroutines.launch
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.PaneView
import uniffi.condr_mobile.SwitchStep

/**
 * Moves a Pane's conversation between a terminal and a Chat (ADR 0115): how far that is, with a way
 * to give it up, and the question before anything else in the Pane is ended. Returns what starts
 * it.
 */
@Composable
fun rememberSwitching(ref: PaneRef, pane: PaneView): () -> Unit {
  val stores = LocalStores.current
  val session = stores.session
  val scope = rememberCoroutineScope()
  val toChat = !pane.chat
  /** What else runs in the Pane, as the Server lists it. */
  var others by remember { mutableStateOf<String?>(null) }

  fun switch(endOthers: Boolean) {
    scope.launch {
      try {
        session.switchAgent(ref, toChat, endOthers)
      } catch (failure: MobileException.OtherProcesses) {
        others = failure.message
      } catch (_: MobileException.Interrupted) {
        // Given up here.
      } catch (failure: MobileException) {
        failure.message?.let(stores.alerts::report)
      }
    }
  }
  others?.let { running ->
    ConfirmDialog(
      title =
        stringResource(
          if (toChat) R.string.switch_to_chat_title else R.string.switch_to_terminal_title,
        ),
      text =
        stringResource(
          if (toChat) R.string.switch_ends_terminal else R.string.switch_ends_chat,
          running,
        ),
      confirm = stringResource(R.string.switch_now),
      dismiss = { others = null },
    ) {
      switch(endOthers = true)
    }
  }
  pane.switching?.let { step ->
    val agent = pane.agent?.label.orEmpty()
    AlertDialog(
      onDismissRequest = {},
      properties = DialogProperties(dismissOnBackPress = false, dismissOnClickOutside = false),
      text = {
        Row(
          verticalAlignment = Alignment.CenterVertically,
          horizontalArrangement = Arrangement.spacedBy(16.dp),
        ) {
          CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.5.dp)
          Text(
            stringResource(
              when (step) {
                SwitchStep.ENDING -> R.string.switch_ending
                SwitchStep.WAITING -> R.string.switch_waiting
                SwitchStep.STARTING -> R.string.switch_starting
              },
              agent,
            ),
          )
        }
      },
      confirmButton = {
        TextButton(onClick = { session.cancelSwitch(ref) }) {
          Text(stringResource(R.string.cancel))
        }
      },
    )
  }
  return { switch(endOthers = false) }
}

@Composable
fun SwitchItem(toChat: Boolean, switch: () -> Unit) {
  DropdownMenuItem(
    text = {
      Text(stringResource(if (toChat) R.string.switch_to_chat else R.string.switch_to_terminal))
    },
    leadingIcon = {
      Icon(painterResource(if (toChat) R.drawable.ic_chat else R.drawable.ic_terminal), null)
    },
    onClick = switch,
  )
}

/** What a tap on a Pane anywhere in the app does, for TalkBack. */
@Composable
fun opensLabel(ref: PaneRef): String {
  val chat = LocalStores.current.session.pane(ref)?.chat == true
  return stringResource(if (chat) R.string.opens_chat else R.string.opens_terminal)
}
