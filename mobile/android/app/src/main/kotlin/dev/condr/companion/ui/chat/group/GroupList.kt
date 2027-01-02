package dev.condr.companion.ui.chat.group

import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.GroupConversation
import dev.condr.companion.model.OpenGroup
import dev.condr.companion.model.needsYou
import dev.condr.companion.ui.chat.ChangedCard
import dev.condr.companion.ui.chat.Held
import dev.condr.companion.ui.chat.Layouts
import dev.condr.companion.ui.chat.Line
import dev.condr.companion.ui.chat.MARGIN
import dev.condr.companion.ui.chat.MessageLabel
import dev.condr.companion.ui.chat.MessageRow
import dev.condr.companion.ui.chat.Problem
import dev.condr.companion.ui.chat.SendingRow
import dev.condr.companion.ui.chat.TalkList
import dev.condr.companion.ui.chat.TextItems
import dev.condr.companion.ui.chat.senderName
import dev.condr.companion.ui.chat.timeText
import dev.condr.companion.ui.theme.StatusGlyph
import dev.condr.companion.ui.theme.tint
import uniffi.condr_mobile.AgentStatus
import uniffi.condr_mobile.GroupAuthor
import uniffi.condr_mobile.GroupMember
import uniffi.condr_mobile.GroupRow
import uniffi.condr_mobile.GroupRowContent
import uniffi.condr_mobile.GroupSpeaker

/** A row the library gave, other than what was said, whose text is laid out as an answer's. */
private class GroupLine(val row: GroupRow) : Line {
  override val key = "${row.id}"
  override val type
    get() = row.content::class

  override fun equals(other: Any?) = other is GroupLine && other.row === row

  override fun hashCode() = key.hashCode()
}

/** Who said what follows, and when. */
private data class SaidHead(
  val row: ULong,
  val by: GroupSpeaker,
  val reply: GroupAuthor?,
  val at: ULong,
) : Line {
  override val key = "$row/head"
}

/** What the Member changed meanwhile, and whom what it said did not reach. */
private data class SaidEnd(val row: ULong, val said: GroupRowContent.Said) : Line {
  override val key = "$row/end"
}

/** A Member the person waits for, where its answer will stand. */
private data class Awaited(val member: GroupMember) : Line {
  override val key = "awaited ${member.pane}"
  override val trails
    get() = true
}

/** The others at work. */
private data class Others(val members: List<GroupMember>) : Line {
  override val key = "others"
  override val trails
    get() = true
}

/** Who is at work, after all that was said. */
private fun atWork(conversation: GroupConversation): List<Line> {
  // Work in a Member's own Chat leaves a group nobody wrote in as it is.
  if (conversation.rows.isEmpty()) return emptyList()
  val (awaited, rest) = conversation.busy.partition { it.awaited }
  val others = rest.filter { it.status == AgentStatus.WORKING }
  return awaited.map(::Awaited) + listOfNotNull(Others(others).takeIf { others.isNotEmpty() })
}

private fun lines(conversation: GroupConversation, layouts: Layouts): List<Line> {
  val lines = ArrayList<Line>()
  for (row in conversation.rows) {
    val said = row.content as? GroupRowContent.Said
    if (said == null) {
      lines.add(GroupLine(row))
      continue
    }
    lines.add(SaidHead(row.id, said.by, said.reply, row.at))
    lines.addAll(layouts.pieces("${row.id}", said.blocks))
    if (said.changed != null || said.undelivered.isNotEmpty()) lines.add(SaidEnd(row.id, said))
  }
  layouts.keep(conversation.rows.mapTo(HashSet()) { "${it.id}" })
  lines.addAll(atWork(conversation))
  return lines
}

/** What was said in a group chat (ADR 0120). */
@Composable
fun GroupList(
  group: OpenGroup,
  /** Opens a Member's Chat, or what else is in a Pane. */
  open: (ULong) -> Unit,
  /** Opens all of the Members. */
  openAll: () -> Unit,
  select: (row: String) -> Unit,
  reply: (row: String) -> Unit,
  modifier: Modifier = Modifier,
) {
  TalkList(
    group,
    { group.conversation },
    ::lines,
    sendingRow = { message ->
      SendingRow(message.parts, group) { message.reply?.let { ReplyLabel(it.by) } }
    },
    menu = { held, dismiss ->
      DropdownMenuItem(
        text = { Text(stringResource(R.string.reply)) },
        leadingIcon = { Icon(painterResource(R.drawable.ic_reply), null) },
        onClick = {
          dismiss()
          reply(held.row)
        },
      )
      TextItems(held.row, group, select, dismiss)
    },
    modifier,
  ) { line, hold ->
    when (line) {
      is SaidHead ->
        SpeakerRow(line.by, line.at, line.reply, open) { hold(Held(line.key, "${line.row}", it)) }
      is SaidEnd -> SaidEndRow(line.said, open)
      is GroupLine -> GroupRowView(line, group, open, hold)
      is Awaited -> AwaitedRow(line.member, open)
      is Others -> OthersRow(line.members, openAll)
    }
  }
}

@Composable
private fun GroupRowView(
  line: GroupLine,
  group: OpenGroup,
  open: (ULong) -> Unit,
  hold: (Held) -> Unit,
) {
  when (val content = line.row.content) {
    is GroupRowContent.Mine ->
      MessageRow(
        line,
        line.key,
        content.parts,
        group,
        hold,
        over = {
          content.sender?.let { MessageLabel(senderName(it)) }
          content.reply?.let { ReplyLabel(it) }
        },
      ) {
        Undelivered(content.undelivered)
      }
    is GroupRowContent.Failed ->
      Column {
        SpeakerRow(content.by, line.row.at, null, open)
        Problem(stringResource(R.string.turn_failed), content.detail) {
          if (content.retries)
            OutlinedButton(onClick = { group.retry(line.row.id) }) {
              Text(stringResource(R.string.retry))
            }
        }
      }
    is GroupRowContent.Unknown ->
      Problem(stringResource(R.string.chat_unknown), null, failed = false)
    else ->
      Text(
        quietText(content).orEmpty(),
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        textAlign = TextAlign.Center,
        maxLines = 3,
        overflow = TextOverflow.Ellipsis,
        modifier =
          Modifier.fillMaxWidth().padding(start = 32.dp, end = 32.dp, top = 16.dp, bottom = 4.dp),
      )
  }
}

@Composable
private fun ReplyLabel(to: GroupAuthor) =
  MessageLabel(stringResource(R.string.reply_to, authorName(to)))

@Composable
private fun Undelivered(names: List<String>) {
  if (names.isNotEmpty())
    MessageLabel(
      stringResource(R.string.not_delivered, namesText(names)),
      MaterialTheme.colorScheme.error,
    )
}

/** Who speaks, which opens where it does, with whom it answers and when. */
@Composable
private fun SpeakerRow(
  by: GroupSpeaker,
  at: ULong,
  reply: GroupAuthor?,
  open: (ULong) -> Unit,
  hold: ((Offset) -> Unit)? = null,
) {
  val pane = by.member ?: by.pane
  Row(
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(8.dp),
    modifier =
      Modifier.fillMaxWidth()
        .pointerInput(hold) { if (hold != null) detectTapGestures(onLongPress = hold) }
        .padding(start = MARGIN - 6.dp, end = MARGIN, top = 14.dp),
  ) {
    Row(
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(8.dp),
      modifier =
        Modifier.weight(1f, fill = false)
          .clip(RoundedCornerShape(8.dp))
          .combinedClickable(
            enabled = pane != null,
            onClickLabel = stringResource(R.string.opens_chat),
            onLongClick = hold?.let { { it(Offset.Zero) } },
            onClick = { pane?.let(open) },
          )
          .heightIn(min = 36.dp)
          .padding(horizontal = 6.dp),
    ) {
      MemberMark(by.kind, 18.dp)
      Text(
        speakerName(by),
        style = MaterialTheme.typography.titleSmall,
        fontWeight = FontWeight.SemiBold,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
      )
    }
    reply?.let { ReplyLabel(it) }
    MessageLabel(timeText(at))
  }
}

/** As high as who speaks, which takes its place once it answers. */
@Composable
private fun AwaitedRow(member: GroupMember, open: (ULong) -> Unit) =
  WorkRow(stringResource(R.string.opens_chat), "awaited", { open(member.pane) }) {
    MemberMark(member.kind, 18.dp)
    Text(
      member.name,
      style = MaterialTheme.typography.titleSmall,
      fontWeight = FontWeight.SemiBold,
      maxLines = 1,
    )
    StatusGlyph(member.status, 6.dp)
    WorkText(
      doingText(member).orEmpty(),
      if (member.status.needsYou) member.status.tint
      else MaterialTheme.colorScheme.onSurfaceVariant,
    )
  }

@Composable
private fun OthersRow(members: List<GroupMember>, open: () -> Unit) =
  WorkRow(stringResource(R.string.members), "at work", open) {
    Faces(members.map { it.kind }, 18.dp)
    StatusGlyph(AgentStatus.WORKING, 6.dp)
    WorkText(atWorkText(members.map { it.name }), MaterialTheme.colorScheme.onSurfaceVariant)
    Icon(
      Icons.AutoMirrored.Filled.KeyboardArrowRight,
      contentDescription = null,
      tint = MaterialTheme.colorScheme.onSurfaceVariant,
      modifier = Modifier.size(16.dp),
    )
  }

@Composable
private fun WorkRow(
  opens: String,
  tag: String,
  open: () -> Unit,
  content: @Composable RowScope.() -> Unit,
) =
  Box(Modifier.fillMaxWidth().padding(start = MARGIN - 6.dp, end = MARGIN, top = 14.dp)) {
    Row(
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(8.dp),
      modifier =
        Modifier.clip(RoundedCornerShape(8.dp))
          .clickable(onClickLabel = opens, onClick = open)
          .testTag(tag)
          .heightIn(min = 36.dp)
          .padding(horizontal = 6.dp),
      content = content,
    )
  }

@Composable
private fun RowScope.WorkText(text: String, color: Color) =
  Text(
    text,
    style = MaterialTheme.typography.labelMedium,
    color = color,
    maxLines = 1,
    overflow = TextOverflow.Ellipsis,
    modifier = Modifier.weight(1f, fill = false),
  )

@Composable
private fun SaidEndRow(said: GroupRowContent.Said, open: (ULong) -> Unit) {
  Column {
    said.changed?.let { changed ->
      ChangedCard(
        changed.files.toInt(),
        changed.added,
        changed.deleted,
        said.by.member?.let { { open(it) } },
      )
    }
    Row(Modifier.padding(horizontal = MARGIN, vertical = 6.dp)) { Undelivered(said.undelivered) }
  }
}
