package dev.condr.companion.ui.chat

import android.os.SystemClock
import androidx.annotation.DrawableRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.Attachment
import dev.condr.companion.model.Completing
import dev.condr.companion.model.Edit
import dev.condr.companion.model.OpenChat
import dev.condr.companion.model.OpenRoom
import dev.condr.companion.model.completing
import dev.condr.companion.model.fileName
import dev.condr.companion.ui.LocalStores
import dev.condr.companion.ui.agents.AgentMarks
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import uniffi.condr_mobile.AgentView
import uniffi.condr_mobile.ChatCommand
import uniffi.condr_mobile.ChatFile
import uniffi.condr_mobile.ChatPart
import uniffi.condr_mobile.chatTextIsFile

/** What the composer asks of its page. */
class ComposerActions(
  val add: () -> Unit,
  val runsWith: (RunsWith?) -> Unit,
  /** A long text that was pasted, which goes as a file. */
  val attachText: (String) -> Unit,
)

/**
 * One capsule (ADR 0115): what goes with the message, the text, the Agent's mark for what it runs
 * with, and send. It grows with the text and stands on two rows from the second line on.
 */
@Composable
fun Composer(
  chat: OpenChat,
  agent: AgentView?,
  actions: ComposerActions,
  focus: FocusRequester,
  /** The Member of a group chat whose Chat it is (ADR 0120). */
  member: String? = null,
) {
  val writing = chat.writing
  val now = chat.now
  val edit = writing.edit
  // An edited message does not wait for it.
  val running = now?.running == true && edit == null
  LaunchedEffect(edit) { if (edit != null) focus.requestFocus() }
  Column(Modifier.fillMaxWidth()) {
    val asked = completing(writing.typed.text, writing.typed.selection.end)
    if (asked != null && writing.typed.selection.collapsed) Completions(chat, asked, actions)
    if (chat.suggestion.isNotEmpty() && !isSqueezed()) Suggestion(chat)
    val refusesImages = now?.takesImages == false && writing.attached.any { it.isImage }
    if (refusesImages) Note(stringResource(R.string.model_takes_no_images))
    val hint =
      when {
        running ->
          if (now.steers && LocalStores.current.preferences.steers)
            stringResource(R.string.steer_agent)
          else stringResource(R.string.queue_message)
        member != null -> stringResource(R.string.goes_to, member)
        now?.empty == true -> stringResource(R.string.how_can_i_help)
        else -> null
      }
    WritingCapsule(
      chat,
      hint,
      actions,
      focus,
      over = { if (edit != null) EditBar(edit, chat) },
    ) {
      RunsWithButton(chat, agent) { actions.runsWith(null) }
      SendButton(chat, enabled = !refusesImages, actions.runsWith)
    }
  }
}

/** What is being written, with what goes with it, between the way to add more and `end`. */
@Composable
fun WritingCapsule(
  room: OpenRoom,
  hint: String?,
  actions: ComposerActions,
  focus: FocusRequester,
  over: @Composable () -> Unit,
  end: @Composable RowScope.() -> Unit,
) {
  val writing = room.writing
  Surface(
    shape = RoundedCornerShape(28.dp),
    color = MaterialTheme.colorScheme.surfaceContainerHigh,
    modifier = Modifier.fillMaxWidth(),
  ) {
    Column {
      over()
      Capsule(
        attached = { if (writing.attached.isNotEmpty()) Attached(room) },
        field = {
          BasicTextField(
            value = writing.typed,
            onValueChange = { value ->
              val pasted = pasted(writing.typed.text, value)
              if (pasted == null) writing.type(value) else actions.attachText(pasted)
            },
            maxLines = 8,
            textStyle =
              MaterialTheme.typography.bodyLarge.copy(color = MaterialTheme.colorScheme.onSurface),
            cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
            keyboardOptions =
              KeyboardOptions(
                capitalization = KeyboardCapitalization.Sentences,
                autoCorrectEnabled = true,
              ),
            modifier = Modifier.fillMaxWidth().testTag("message").focusRequester(focus),
            decorationBox = { inner ->
              Box(Modifier.padding(vertical = 14.dp)) {
                if (writing.typed.text.isEmpty()) {
                  val field = stringResource(R.string.message)
                  Text(
                    hint.orEmpty(),
                    // With nothing to say it is still a field for something.
                    modifier =
                      if (hint == null) Modifier.semantics { contentDescription = field }
                      else Modifier,
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                  )
                }
                inner()
              }
            },
          )
        },
        plus = {
          IconButton(onClick = actions.add, modifier = Modifier.padding(4.dp).size(48.dp)) {
            Icon(Icons.Filled.Add, contentDescription = stringResource(R.string.add))
          }
        },
        end = {
          Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.padding(4.dp).height(48.dp),
            content = end,
          )
        },
        lines = writing.typed.text.count { it == '\n' } + 1,
      )
    }
  }
}

/** What the CLI expects next. Taking it brings no keyboard: it may go as it is. */
@Composable
private fun Suggestion(chat: OpenChat) {
  Surface(
    shape = RoundedCornerShape(20.dp),
    color = MaterialTheme.colorScheme.surfaceContainer,
    modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp),
  ) {
    Row(
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(10.dp),
      modifier =
        Modifier.clickable(
            onClickLabel = stringResource(R.string.use_suggestion),
            role = Role.Button,
            onClick = chat::takeSuggestion,
          )
          .heightIn(min = 48.dp)
          .padding(horizontal = 18.dp, vertical = 8.dp)
          .testTag("suggestion"),
    ) {
      Text(
        queuedText(chat.suggestion, ""),
        style = MaterialTheme.typography.bodyMedium,
        maxLines = 2,
        overflow = TextOverflow.Ellipsis,
        modifier = Modifier.weight(1f),
      )
      Icon(
        painterResource(R.drawable.ic_arrow_down_left),
        contentDescription = null,
        tint = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.size(18.dp),
      )
    }
  }
}

/** Says that a message is being edited, and is the way out. */
@Composable
private fun EditBar(edit: Edit, chat: OpenChat) {
  val filesStay by produceState(false, edit, chat.conversation) { value = chat.filesStay(edit.row) }
  WritingBar(
    R.drawable.ic_edit,
    listOfNotNull(
        stringResource(R.string.edit_message),
        if (filesStay) stringResource(R.string.file_changes_stay) else null,
      )
      .joinToString(" · "),
    stringResource(R.string.cancel),
    chat.writing::leaveEdit,
    Modifier.testTag("editing"),
  )
}

/** What is being written is for something: what for, and the way out. */
@Composable
fun WritingBar(
  @DrawableRes icon: Int,
  text: String,
  cancel: String,
  leave: () -> Unit,
  modifier: Modifier = Modifier,
  maxLines: Int = Int.MAX_VALUE,
) {
  Row(
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(10.dp),
    modifier = modifier.padding(start = 18.dp, end = 4.dp),
  ) {
    Icon(
      painterResource(icon),
      contentDescription = null,
      tint = MaterialTheme.colorScheme.onSurfaceVariant,
      modifier = Modifier.size(18.dp),
    )
    Text(
      text,
      style = MaterialTheme.typography.labelLarge,
      color = MaterialTheme.colorScheme.onSurfaceVariant,
      maxLines = maxLines,
      overflow = TextOverflow.Ellipsis,
      modifier = Modifier.weight(1f),
    )
    IconButton(onClick = leave, Modifier.size(48.dp)) {
      Icon(
        painterResource(R.drawable.ic_close),
        contentDescription = cancel,
        tint = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.size(18.dp),
      )
    }
  }
}

/** The pasted part of `after`, where it is too long for a message; nothing else is that long. */
private fun pasted(before: String, after: TextFieldValue): String? {
  val text = after.text
  // No shorter text is over the limit, which is in bytes.
  if (text.length - before.length < 8 * 1024) return null
  val head = before.commonPrefixWith(text).length
  val tail = before.drop(head).commonSuffixWith(text.drop(head)).length
  return text.substring(head, text.length - tail).takeIf { chatTextIsFile(it) }
}

/** The field between its buttons, or over them once it needs more than a line. */
@Composable
private fun Capsule(
  attached: @Composable () -> Unit,
  field: @Composable () -> Unit,
  plus: @Composable () -> Unit,
  end: @Composable () -> Unit,
  lines: Int,
) {
  Layout(contents = listOf(attached, field, plus, end)) { (attached, field, plus, end), room ->
    val loose = Constraints(maxWidth = room.maxWidth)
    val left = plus.first().measure(loose)
    val right = end.first().measure(loose)
    val narrow = room.maxWidth - left.width - right.width
    val tall =
      attached.isNotEmpty() ||
        lines > 1 ||
        field.first().maxIntrinsicWidth(Constraints.Infinity) > narrow
    if (!tall) {
      val text = field.first().measure(Constraints.fixedWidth(narrow))
      val height = maxOf(text.height, left.height, right.height)
      return@Layout layout(room.maxWidth, height) {
        left.place(0, height - left.height)
        text.place(left.width, (height - text.height) / 2)
        right.place(room.maxWidth - right.width, height - right.height)
      }
    }
    val margin = 18.dp.roundToPx()
    val pieces = attached.map { it.measure(loose) }
    val above = pieces.sumOf { it.height }
    val under = maxOf(left.height, right.height)
    val text =
      field
        .first()
        .measure(
          Constraints(
            minWidth = room.maxWidth - 2 * margin,
            maxWidth = room.maxWidth - 2 * margin,
            maxHeight =
              if (room.hasBoundedHeight) maxOf(0, room.maxHeight - above - under)
              else Constraints.Infinity,
          ),
        )
    layout(room.maxWidth, above + text.height + under) {
      var y = 0
      for (piece in pieces) {
        piece.place(0, y)
        y += piece.height
      }
      text.place(margin, y)
      y += text.height
      left.place(0, y)
      right.place(room.maxWidth - right.width, y)
    }
  }
}

@Composable
private fun Note(text: String) {
  Text(
    text,
    style = MaterialTheme.typography.labelMedium,
    color = MaterialTheme.colorScheme.error,
    modifier =
      Modifier.padding(horizontal = 18.dp, vertical = 6.dp).semantics {
        liveRegion = LiveRegionMode.Polite
      },
  )
}

/** The Agent's mark: opens what it runs with. */
@Composable
private fun RunsWithButton(chat: OpenChat, agent: AgentView?, open: () -> Unit) {
  val now = chat.now
  val offer = chat.offer
  val said =
    listOfNotNull(
      agent?.label,
      offer?.models?.firstOrNull { it.id == now?.model }?.label,
      now?.effort?.let { effortLabel(offer, it) },
      offer?.modes?.firstOrNull { it.id == now?.mode }?.label,
    )
  val unknown = stringResource(R.string.agent)
  Row(
    verticalAlignment = Alignment.CenterVertically,
    modifier =
      Modifier.clip(CircleShape)
        .clickable(role = Role.Button, onClick = open)
        .heightIn(min = 48.dp)
        .padding(horizontal = 8.dp)
        .testTag("runs with")
        .semantics { contentDescription = said.joinToString().ifEmpty { unknown } },
  ) {
    Icon(
      painterResource(AgentMarks.resource(agent?.kind) ?: R.drawable.ic_chat),
      contentDescription = null,
      modifier = Modifier.size(20.dp),
    )
    Icon(
      Icons.Filled.KeyboardArrowDown,
      contentDescription = null,
      tint = MaterialTheme.colorScheme.onSurfaceVariant,
      modifier = Modifier.size(16.dp),
    )
  }
}

/**
 * Sends, into the Turn under way or not as Settings has it; interrupts while the Agent works and
 * nothing is written; a long press offers both ways to send.
 */
@Composable
private fun SendButton(chat: OpenChat, enabled: Boolean, runsWith: (RunsWith?) -> Unit) {
  val haptics = LocalHapticFeedback.current
  val writing = chat.writing
  val now = chat.now
  val editing = writing.edit != null
  val interrupts = now?.working == true && writing.isEmpty && !editing
  val ready = now != null && !now.updating && now.ended == null
  val sends = enabled && ready && !writing.isEmpty && writing.isWhole
  val works = if (interrupts) ready else sends
  var menu by remember { mutableStateOf(false) }
  var sentAt by remember { mutableLongStateOf(0) }
  val label = stringResource(if (interrupts) R.string.interrupt else R.string.send)
  val steers = sends && now.steers && !editing
  val steersFirst = LocalStores.current.preferences.steers

  fun send(steer: Boolean) {
    menu = false
    haptics.performHapticFeedback(HapticFeedbackType.KeyboardTap)
    val own = if (writing.attached.isEmpty()) opened(writing.typed.text, chat.commands) else null
    if (own == null) {
      chat.send(steer)
      sentAt = SystemClock.uptimeMillis()
    } else {
      writing.set("")
      runsWith(own.page)
    }
  }
  Box(
    Modifier.size(48.dp)
      .clip(CircleShape)
      .combinedClickable(
        enabled = works,
        role = Role.Button,
        onLongClickLabel = if (steers) stringResource(R.string.steer) else null,
        onLongClick =
          if (steers) {
            {
              haptics.performHapticFeedback(HapticFeedbackType.LongPress)
              menu = true
            }
          } else null,
        onClick = {
          // The second tap of a double tap on Send lands on Stop, or on what was put aside.
          if (SystemClock.uptimeMillis() - sentAt > SETTLES) {
            if (interrupts) chat.interrupt() else send(steersFirst)
          }
        },
      )
      .testTag("send")
      .semantics { contentDescription = label },
    contentAlignment = Alignment.Center,
  ) {
    SendFace(if (interrupts) R.drawable.ic_stop else R.drawable.ic_send, works)
    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
      DropdownMenuItem(
        text = { Text(stringResource(R.string.queue)) },
        leadingIcon = { Icon(painterResource(R.drawable.ic_clock), null) },
        onClick = { send(steer = false) },
      )
      DropdownMenuItem(
        text = { Text(stringResource(R.string.steer)) },
        leadingIcon = { Icon(painterResource(R.drawable.ic_bolt), null) },
        onClick = { send(steer = true) },
      )
    }
  }
}

@Composable
fun SendFace(@DrawableRes icon: Int, works: Boolean) =
  Box(
    Modifier.size(40.dp)
      .background(
        if (works) MaterialTheme.colorScheme.primary
        else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.1f),
        CircleShape,
      ),
    contentAlignment = Alignment.Center,
  ) {
    Icon(
      painterResource(icon),
      contentDescription = null,
      tint =
        if (works) MaterialTheme.colorScheme.onPrimary
        else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.38f),
      modifier = Modifier.size(20.dp),
    )
  }

// What goes with a message

@Composable
private fun Attached(room: OpenRoom) {
  Row(
    horizontalArrangement = Arrangement.spacedBy(8.dp),
    verticalAlignment = Alignment.CenterVertically,
    modifier =
      Modifier.fillMaxWidth()
        .horizontalScroll(rememberScrollState())
        .padding(start = 14.dp, end = 14.dp, top = 14.dp),
  ) {
    for (attachment in room.writing.attached) AttachmentTile(attachment, room)
  }
}

@Composable
private fun AttachmentTile(attachment: Attachment, room: OpenRoom) {
  val name =
    attachment.name ?: stringResource(if (attachment.isImage) R.string.image else R.string.files)
  val problem = attachment.problem
  val uploading = attachment.part == null && problem == null
  val said =
    listOfNotNull(name, if (uploading) stringResource(R.string.uploading) else problem)
      .joinToString()
  Row(
    verticalAlignment = Alignment.CenterVertically,
    modifier =
      Modifier.height(56.dp)
        .clip(RoundedCornerShape(14.dp))
        .background(MaterialTheme.colorScheme.surfaceContainerHighest),
  ) {
    Box(
      Modifier.fillMaxHeight()
        .widthIn(min = 56.dp, max = 200.dp)
        .then(
          if (problem == null) Modifier
          else
            Modifier.clickable(onClickLabel = stringResource(R.string.retry)) {
              room.attachAgain(attachment)
            },
        )
        .semantics(mergeDescendants = true) { contentDescription = said },
      contentAlignment = Alignment.Center,
    ) {
      if (attachment.isImage) Thumbnail(attachment, room)
      else
        Row(
          verticalAlignment = Alignment.CenterVertically,
          horizontalArrangement = Arrangement.spacedBy(8.dp),
          modifier = Modifier.padding(start = 12.dp),
        ) {
          Icon(painterResource(R.drawable.ic_file), null, Modifier.size(20.dp))
          Text(
            name,
            style = MaterialTheme.typography.bodyMedium,
            maxLines = 1,
            overflow = TextOverflow.MiddleEllipsis,
          )
        }
      if (uploading || problem != null)
        Box(
          Modifier.matchParentSize()
            .background(MaterialTheme.colorScheme.surface.copy(alpha = 0.6f)),
          contentAlignment = Alignment.Center,
        ) {
          if (uploading) CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
          else
            Icon(
              Icons.Filled.Refresh,
              contentDescription = null,
              tint = MaterialTheme.colorScheme.error,
            )
        }
    }
    IconButton(onClick = { room.writing.remove(attachment) }, Modifier.size(48.dp)) {
      Icon(
        painterResource(R.drawable.ic_close),
        contentDescription = stringResource(R.string.remove_attachment, name),
        tint = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.size(18.dp),
      )
    }
  }
}

@Composable
private fun Thumbnail(attachment: Attachment, room: OpenRoom) {
  val shown by
    produceState<ImageBitmap?>(null, attachment) {
      val source = attachment.source as? Attachment.Source.Picture ?: return@produceState
      value = withContext(Dispatchers.Default) { Pictures.decode(source.jpeg, 256) }
    }
  val image = (attachment.part?.part as? ChatPart.Image)?.image
  shown?.let {
    Image(
      it,
      contentDescription = null,
      contentScale = ContentScale.Crop,
      modifier = Modifier.size(56.dp),
    )
  }
  // One of a draft that was kept, or of a message taken back: only the Device has it.
  if (attachment.source == null && image != null) Picture(image, room, 56.dp)
}

// What `/` and `@` list

/** One of what `/` or `@` offers. */
class Offered(
  val name: String,
  val hint: String?,
  val detail: String?,
  @DrawableRes val icon: Int? = null,
  /** It is a command or a path. */
  val code: Boolean = true,
  val pick: () -> Unit,
)

@Composable
private fun Completions(chat: OpenChat, asked: Completing, actions: ComposerActions) {
  val commands = if (asked.sign == '/') matching(chat.commands, asked.query) else emptyList()
  Completions(
    chat,
    asked,
    commands.map { command ->
      Offered("/${command.name}", command.hint, command.said()) {
        val own = command.opens()
        if (own == null) chat.writing.replace(asked.range, "/${command.name} ")
        else {
          chat.writing.replace(asked.range, "")
          actions.runsWith(own.page)
        }
      }
    },
  )
}

/** What may take the place of `asked`: `first`, and after an `@` the files that fit. */
@Composable
fun Completions(room: OpenRoom, asked: Completing, first: List<Offered>) {
  var files by remember { mutableStateOf<List<ChatFile>>(emptyList()) }
  LaunchedEffect(asked) {
    if (asked.sign != '@') {
      files = emptyList()
      return@LaunchedEffect
    }
    delay(120)
    files = room.files(asked.query)
  }
  if (first.isEmpty() && (files.isEmpty() || asked.sign != '@')) return
  Surface(
    shape = RoundedCornerShape(20.dp),
    color = MaterialTheme.colorScheme.surfaceContainer,
    shadowElevation = 3.dp,
    modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp).testTag("completions"),
  ) {
    LazyColumn(Modifier.heightIn(max = 260.dp).padding(vertical = 6.dp)) {
      items(first) { Completion(it) }
      if (asked.sign == '@')
        items(files) { file ->
          Completion(
            Offered(
              fileName(file.path),
              null,
              file.path.dropLast(fileName(file.path).length).trimEnd('/').ifEmpty { null },
              icon = if (file.folder) R.drawable.ic_folder else R.drawable.ic_file,
            ) {
              room.writing.name(asked, file)
            },
          )
        }
    }
  }
}

/** Those `query` is in, the ones it begins first. */
fun matching(commands: List<ChatCommand>, query: String): List<ChatCommand> =
  commands
    .filter { it.name.contains(query, ignoreCase = true) }
    .sortedByDescending { it.name.startsWith(query, ignoreCase = true) }

/** What `text` opens where it is one of Condr's own commands and nothing else. */
fun opened(text: String, commands: List<ChatCommand>): Opens? =
  commands.firstNotNullOfOrNull { command ->
    command.opens().takeIf { text.trim() == "/${command.name}" }
  }

/** A page of the sheet, or without one the sheet itself. */
data class Opens(val page: RunsWith?)

/** What Condr's own `/model`, `/effort` and `/fast` open; none for a command that is sent. */
private fun ChatCommand.opens(): Opens? =
  when {
    !fromCondr -> null
    name == "model" -> Opens(RunsWith.MODEL)
    name == "effort" -> Opens(RunsWith.EFFORT)
    name == "fast" -> Opens(null)
    else -> null
  }

@Composable
private fun ChatCommand.said(): String? =
  when {
    !fromCondr -> description
    name == "clear" -> stringResource(R.string.command_clear)
    name == "model" -> stringResource(R.string.command_model)
    name == "effort" -> stringResource(R.string.command_effort)
    name == "fast" -> stringResource(R.string.command_fast)
    else -> description
  }

@Composable
private fun Completion(offered: Offered) {
  val (hint, detail) = offered.hint to offered.detail
  Row(
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(12.dp),
    modifier =
      Modifier.fillMaxWidth()
        .clickable(onClick = offered.pick)
        .heightIn(min = 48.dp)
        .padding(horizontal = 18.dp, vertical = 6.dp),
  ) {
    if (offered.icon != null)
      Icon(
        painterResource(offered.icon),
        contentDescription = null,
        tint = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.size(18.dp),
      )
    Column(Modifier.weight(1f)) {
      Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(
          offered.name,
          style = MaterialTheme.typography.bodyMedium,
          fontFamily = if (offered.code) FontFamily.Monospace else null,
          maxLines = 1,
          overflow = TextOverflow.MiddleEllipsis,
        )
        if (!hint.isNullOrEmpty())
          Text(
            hint,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.outline,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
          )
      }
      if (!detail.isNullOrBlank())
        Text(
          detail,
          style = MaterialTheme.typography.bodySmall,
          color = MaterialTheme.colorScheme.onSurfaceVariant,
          maxLines = 1,
          overflow = TextOverflow.Ellipsis,
        )
    }
  }
}
