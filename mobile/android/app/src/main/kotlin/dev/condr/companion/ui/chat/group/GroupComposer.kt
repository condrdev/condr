package dev.condr.companion.ui.chat.group

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.Completing
import dev.condr.companion.model.OpenGroup
import dev.condr.companion.ui.LocalStores
import dev.condr.companion.ui.agents.AgentMarks
import dev.condr.companion.ui.chat.Completions
import dev.condr.companion.ui.chat.ComposerActions
import dev.condr.companion.ui.chat.Offered
import dev.condr.companion.ui.chat.SendFace
import dev.condr.companion.ui.chat.WritingBar
import dev.condr.companion.ui.chat.WritingCapsule
import dev.condr.companion.ui.chat.queuedText
import uniffi.condr_mobile.GroupGoes
import uniffi.condr_mobile.GroupMember
import uniffi.condr_mobile.GroupReplied

/** A Chat's capsule, which says whom what is written goes to instead of what it runs with. */
@Composable
fun GroupComposer(
  group: OpenGroup,
  /** The `@` being written. */
  naming: Completing?,
  actions: ComposerActions,
  focus: FocusRequester,
) {
  val writing = group.writing
  val members = group.members
  val goes by
    produceState<GroupGoes?>(null, group, writing.draft, writing.reply, members) {
      value = group.goes()
    }
  val everyone = stringResource(R.string.everyone)
  if (naming != null)
    Completions(
      group,
      naming,
      members
        .filter { it.name.startsWith(naming.query, ignoreCase = true) }
        .map { member ->
          Offered(
            member.name,
            null,
            doingText(member) ?: member.agent,
            AgentMarks.resource(member.kind) ?: R.drawable.ic_subagent,
            code = false,
          ) {
            writing.name(naming, member.name)
          }
        } +
        listOfNotNull(
          Offered(everyone, null, null, R.drawable.ic_group, code = false) {
              writing.replace(naming.range, "@$everyone ")
            }
            .takeIf { members.size > 1 && everyone.startsWith(naming.query, ignoreCase = true) },
        ),
    )
  WritingCapsule(
    group,
    stringResource(R.string.say_something),
    actions,
    focus,
    over = { writing.reply?.let { ReplyBar(it) { writing.reply = null } } },
  ) {
    goes?.let {
      Recipients(it, members) {
        writing.name()
        focus.requestFocus()
      }
    }
    Send(group, goes)
  }
}

/** What is written answers `to`. */
@Composable
private fun ReplyBar(to: GroupReplied, leave: () -> Unit) {
  WritingBar(
    R.drawable.ic_reply,
    "${authorName(to.by)}: ${queuedText(to.parts, stringResource(R.string.image))}",
    stringResource(R.string.cancel_reply),
    leave,
    Modifier.testTag("replying"),
    maxLines = 1,
  )
}

/** Whom what is written goes to, which is chosen with an `@`. */
@Composable
private fun Recipients(goes: GroupGoes, members: List<GroupMember>, choose: () -> Unit) {
  val names = (goes as? GroupGoes.To)?.names
  val text = names?.let { namesText(it) } ?: stringResource(R.string.everyone)
  val said =
    if (names == null) stringResource(R.string.goes_to_everyone)
    else stringResource(R.string.goes_to, text)
  val kind = names?.singleOrNull()?.let { name -> members.firstOrNull { it.name == name }?.kind }
  Row(
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(6.dp),
    modifier =
      Modifier.clip(CircleShape)
        .clickable(
          onClickLabel = stringResource(R.string.choose_recipient),
          role = Role.Button,
          onClick = choose,
        )
        .heightIn(min = 48.dp)
        .padding(horizontal = 10.dp)
        .testTag("goes to")
        .semantics { contentDescription = said },
  ) {
    Icon(
      painterResource(AgentMarks.resource(kind) ?: R.drawable.ic_group),
      contentDescription = null,
      modifier = Modifier.size(18.dp),
    )
    Text(
      text,
      style = MaterialTheme.typography.labelLarge,
      color = MaterialTheme.colorScheme.onSurfaceVariant,
      maxLines = 1,
      overflow = TextOverflow.Ellipsis,
      modifier = Modifier.widthIn(max = 112.dp),
    )
  }
}

@Composable
private fun Send(group: OpenGroup, goes: GroupGoes?) {
  val haptics = LocalHapticFeedback.current
  val steers = LocalStores.current.preferences.steers
  val writing = group.writing
  val now = group.now
  val works =
    now != null && !now.updating && now.ended == null && !writing.isEmpty && writing.isWhole
  val label = stringResource(R.string.send)
  Box(
    Modifier.size(48.dp)
      .clip(CircleShape)
      .clickable(enabled = works, role = Role.Button) {
        haptics.performHapticFeedback(HapticFeedbackType.KeyboardTap)
        group.send(goes?.let(group::recipients).orEmpty(), steers)
      }
      .testTag("send")
      .semantics { contentDescription = label },
    contentAlignment = Alignment.Center,
  ) {
    SendFace(R.drawable.ic_send, works)
  }
}
