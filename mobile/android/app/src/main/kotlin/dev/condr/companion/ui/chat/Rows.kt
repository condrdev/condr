package dev.condr.companion.ui.chat

import android.text.format.DateUtils
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.condr.companion.R
import dev.condr.companion.model.OpenChat
import dev.condr.companion.model.fileName
import dev.condr.companion.ui.LocalStores
import kotlinx.coroutines.launch
import uniffi.condr_mobile.ChatImage
import uniffi.condr_mobile.ChatPart
import uniffi.condr_mobile.ChatRowContent
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.TurnOutcome

// The conversation's rows that are not an answer's text (ADR 0115).

/** What the rows ask of their page. */
class RowActions(
  val steps: (row: String) -> Unit,
  val step: (id: String) -> Unit,
  val file: (turn: String, path: String) -> Unit,
  val hold: (key: String, row: String, at: Offset) -> Unit,
)

@Composable
fun RowView(line: RowLine, chat: OpenChat, agent: String, actions: RowActions) {
  when (val content = line.row.content) {
    is ChatRowContent.Message ->
      if (content.sending) SendingRow(content.parts, chat)
      else MessageRow(line, content, chat, actions)
    is ChatRowContent.Steps ->
      StepsRow(content) {
        val only = content.only
        if (only != null) actions.step(only) else actions.steps(line.row.id)
      }
    is ChatRowContent.Running -> RunningRow(content)
    is ChatRowContent.Files -> FilesCard(content, actions)
    is ChatRowContent.Outcome -> OutcomeRow(content, chat)
    is ChatRowContent.Marker -> MarkerRow(markerText(content, agent, chat.offer))
    is ChatRowContent.Unsupported ->
      Problem(stringResource(R.string.request_newer, agent), content.summary)
    is ChatRowContent.Unknown ->
      Problem(stringResource(R.string.chat_unknown), content.summary, failed = false)
    is ChatRowContent.Answer -> {}
  }
}

/** A message's words, with its files by name and its references as they were written. */
private fun messageText(parts: List<ChatPart>, names: Color): AnnotatedString =
  buildAnnotatedString {
    for (part in parts) {
      when (part) {
        is ChatPart.Text -> append(part.text)
        is ChatPart.Reference -> withStyle(SpanStyle(color = names)) { append("@${part.path}") }
        is ChatPart.File ->
          withStyle(SpanStyle(color = names)) {
            append(fileName(part.path))
            append(" ")
          }
        is ChatPart.Image -> {}
      }
    }
  }

@Composable
private fun MessageRow(
  line: RowLine,
  message: ChatRowContent.Message,
  chat: OpenChat,
  actions: RowActions,
) {
  val label = stringResource(R.string.actions)
  MessageColumn(
    Modifier.pointerInput(line.key) {
      detectTapGestures(onLongPress = { actions.hold(line.key, line.row.id, it) })
    },
  ) {
    message.sender?.let {
      Text(
        senderName(it),
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
      )
    }
    MessageParts(
      message.parts,
      chat,
      Modifier.semantics {
        onLongClick(label) {
          actions.hold(line.key, line.row.id, Offset.Zero)
          true
        }
      },
    )
    val id = message.message
    if (message.unconfirmed) {
      Row(verticalAlignment = Alignment.CenterVertically) {
        Text(
          stringResource(R.string.message_unconfirmed),
          style = MaterialTheme.typography.labelMedium,
          color = MaterialTheme.colorScheme.error,
        )
        if (id != null)
          TextButton(onClick = { chat.sendAgain(id) }) {
            Text(stringResource(R.string.message_resend))
          }
      }
    }
  }
}

/** A message the computer has not answered yet. */
@Composable
fun SendingRow(parts: List<ChatPart>, chat: OpenChat) =
  MessageColumn(Modifier.sending(stringResource(R.string.sending))) { MessageParts(parts, chat) }

@Composable
private fun MessageColumn(modifier: Modifier, content: @Composable ColumnScope.() -> Unit) =
  Column(
    horizontalAlignment = Alignment.End,
    verticalArrangement = Arrangement.spacedBy(6.dp),
    modifier =
      modifier.fillMaxWidth().padding(start = 56.dp, end = MARGIN, top = 24.dp, bottom = 12.dp),
    content = content,
  )

@Composable
private fun MessageParts(parts: List<ChatPart>, chat: OpenChat, modifier: Modifier = Modifier) {
  for (part in parts.filterIsInstance<ChatPart.Image>()) {
    Picture(part.image, chat, 176.dp, modifier.widthIn(max = 240.dp))
  }
  val text = messageText(parts, MaterialTheme.colorScheme.primary)
  if (text.isNotBlank()) MessageText(text, textModifier = modifier)
}

/** What a person wrote, on a tint. */
@Composable
fun MessageText(
  text: AnnotatedString,
  modifier: Modifier = Modifier,
  textModifier: Modifier = Modifier,
) {
  Surface(
    shape = RoundedCornerShape(20.dp, 20.dp, 6.dp, 20.dp),
    color = MaterialTheme.colorScheme.secondaryContainer,
    modifier = modifier,
  ) {
    Text(
      text,
      // The spacing of an answer's text.
      style = MaterialTheme.typography.bodyLarge.copy(letterSpacing = 0.sp),
      color = MaterialTheme.colorScheme.onSecondaryContainer,
      modifier = textModifier.padding(horizontal = 14.dp, vertical = 10.dp),
    )
  }
}

/** An image of the conversation, fetched from the Device as it comes into view. */
@Composable
fun Picture(image: ChatImage, chat: OpenChat, height: Dp, modifier: Modifier = Modifier) {
  val name = image.name ?: stringResource(R.string.image)
  val shown by
    produceState<Result<ImageBitmap>?>(
      Pictures.known(image.id)?.let { Result.success(it) },
      image.id,
      chat.catchUps,
    ) {
      if (value?.isSuccess == true) return@produceState
      value =
        try {
          Pictures.decoded(image.id, chat.image(image.id))?.let { Result.success(it) }
            ?: Result.failure(MobileException.Invalid(name))
        } catch (failure: MobileException) {
          Result.failure(failure)
        }
    }
  val shape = RoundedCornerShape(16.dp)
  val picture = shown?.getOrNull()
  val failure = shown?.exceptionOrNull()
  when {
    picture != null ->
      Image(
        picture,
        contentDescription = name,
        contentScale = ContentScale.Fit,
        modifier = modifier.heightIn(max = height).clip(shape),
      )
    failure != null ->
      Text(
        stringResource(R.string.image_not_shown, failure.message ?: name),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier =
          modifier.background(MaterialTheme.colorScheme.surfaceContainerHigh, shape).padding(12.dp),
      )
    else ->
      Box(
        Modifier.size(height).background(MaterialTheme.colorScheme.surfaceContainerHigh, shape),
        contentAlignment = Alignment.Center,
      ) {
        CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
      }
  }
}

/** `+5 −3`, in a diff's own colours, which do not follow the wallpaper. */
@Composable
fun DiffCount(added: UInt, deleted: UInt) {
  Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
    val style = MaterialTheme.typography.labelMedium.copy(fontFamily = FontFamily.Monospace)
    if (added > 0u) Text("+$added", style = style, color = addedColor())
    if (deleted > 0u) Text("−$deleted", style = style, color = deletedColor())
  }
}

@Composable
fun addedColor(): Color = if (isSystemInDarkTheme()) Color(0xFF3FB950) else Color(0xFF1A7F37)

@Composable
fun deletedColor(): Color = if (isSystemInDarkTheme()) Color(0xFFF85149) else Color(0xFFCF222E)

/** As many files as a card lists before the rest is asked for. */
private const val MOST_FILES = 8

@Composable
private fun FilesCard(content: ChatRowContent.Files, actions: RowActions) {
  var all by rememberSaveable { mutableStateOf(false) }
  Card(
    shape = RoundedCornerShape(16.dp),
    colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
    modifier = Modifier.fillMaxWidth().padding(horizontal = MARGIN).padding(top = 14.dp),
  ) {
    FileRow(
      name = {
        Icon(
          painterResource(R.drawable.ic_diff),
          contentDescription = null,
          modifier = Modifier.size(18.dp),
        )
        Text(
          pluralStringResource(R.plurals.files_changed, content.files.size, content.files.size),
          style = MaterialTheme.typography.titleSmall,
          modifier = Modifier.weight(1f),
        )
      },
      content.added,
      content.deleted,
    )
    val shown = if (all) content.files else content.files.take(MOST_FILES)
    for (file in shown) {
      HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
      FileRow(
        name = {
          Text(
            file.path,
            style = MaterialTheme.typography.bodyMedium,
            fontFamily = FontFamily.Monospace,
            maxLines = 1,
            // A path is told apart by its end.
            overflow = TextOverflow.StartEllipsis,
            modifier = Modifier.weight(1f),
          )
        },
        file.added,
        file.deleted,
      ) {
        actions.file(content.turn, file.path)
      }
    }
    if (shown.size < content.files.size) {
      HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
      TextButton(onClick = { all = true }, Modifier.fillMaxWidth()) {
        Text(stringResource(R.string.and_more, content.files.size - shown.size))
      }
    }
  }
}

@Composable
private fun FileRow(
  name: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit,
  added: UInt,
  deleted: UInt,
  open: (() -> Unit)? = null,
) {
  Row(
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(10.dp),
    modifier =
      Modifier.fillMaxWidth()
        .then(if (open != null) Modifier.clickable(onClick = open) else Modifier)
        .heightIn(min = 48.dp)
        .padding(start = 14.dp, end = if (open == null) 40.dp else 12.dp),
  ) {
    name()
    DiffCount(added, deleted)
    if (open != null)
      Icon(
        Icons.AutoMirrored.Filled.KeyboardArrowRight,
        contentDescription = null,
        tint = MaterialTheme.colorScheme.outline,
        modifier = Modifier.size(18.dp),
      )
  }
}

/** The Turn under way, and how long it has been. */
@Composable
private fun RunningRow(content: ChatRowContent.Running) {
  Row(
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(8.dp),
    modifier = Modifier.heightIn(min = 44.dp).padding(horizontal = MARGIN).testTag("running"),
  ) {
    Box(Modifier.size(20.dp), contentAlignment = Alignment.Center) {
      // A Request holds it up.
      if (content.held)
        Icon(
          painterResource(R.drawable.ic_clock),
          contentDescription = null,
          tint = MaterialTheme.colorScheme.onSurfaceVariant,
          modifier = Modifier.size(18.dp),
        )
      else CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
    }
    content.startedAt?.let {
      Text(
        durationText(sinceNow(it)),
        style = MaterialTheme.typography.labelLarge,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
      )
    }
  }
}

@Composable
private fun OutcomeRow(content: ChatRowContent.Outcome, chat: OpenChat) {
  val interrupted =
    content.by?.let { stringResource(R.string.marker_interrupted_by, senderName(it)) }
      ?: stringResource(R.string.marker_interrupted)
  val title =
    when {
      content.cutByRestart -> stringResource(R.string.turn_server_restarted)
      content.outcome == TurnOutcome.FAILED -> stringResource(R.string.turn_failed)
      content.outcome == TurnOutcome.LOST -> stringResource(R.string.turn_lost)
      content.outcome == TurnOutcome.INTERRUPTED -> interrupted
      else -> stringResource(R.string.turn_unknown)
    }
  val timed = listOfNotNull(title, content.took?.let { durationText(it) }).joinToString(" · ")
  if (content.outcome == TurnOutcome.INTERRUPTED && !content.cutByRestart && !content.goesOn)
    return MarkerRow(timed)
  Problem(
    timed,
    content.detail,
    failed = content.outcome == TurnOutcome.FAILED,
  ) {
    if (content.goesOn && chat.canWrite && chat.writing.sending.isEmpty())
      OutlinedButton(onClick = { chat.goOn() }) {
        Text(
          stringResource(
            if (content.outcome == TurnOutcome.FAILED) R.string.retry else R.string.go_on,
          ),
        )
      }
  }
}

/** Something that went wrong, whole, with what can be done about it. */
@Composable
fun Problem(
  title: String,
  detail: String?,
  failed: Boolean = true,
  actions: @Composable () -> Unit = {},
) {
  Card(
    shape = RoundedCornerShape(16.dp),
    colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
    modifier = Modifier.fillMaxWidth().padding(horizontal = MARGIN).padding(top = 14.dp),
  ) {
    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
      Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
      ) {
        Icon(
          Icons.Filled.Warning,
          contentDescription = null,
          tint =
            if (failed) MaterialTheme.colorScheme.error
            else MaterialTheme.colorScheme.onSurfaceVariant,
          modifier = Modifier.size(18.dp),
        )
        Text(title, style = MaterialTheme.typography.titleSmall)
      }
      if (!detail.isNullOrBlank())
        Text(
          detail,
          style = MaterialTheme.typography.bodyMedium,
          color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
      actions()
    }
  }
}

/** A line across the conversation where something happened to it. */
@Composable
fun MarkerRow(text: String) {
  Row(
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(12.dp),
    modifier = Modifier.fillMaxWidth().padding(horizontal = MARGIN, vertical = 16.dp),
  ) {
    HorizontalDivider(Modifier.weight(1f), color = MaterialTheme.colorScheme.outlineVariant)
    Text(
      text,
      style = MaterialTheme.typography.labelMedium,
      color = MaterialTheme.colorScheme.onSurfaceVariant,
      textAlign = TextAlign.Center,
      modifier = Modifier.widthIn(max = 260.dp),
    )
    HorizontalDivider(Modifier.weight(1f), color = MaterialTheme.colorScheme.outlineVariant)
  }
}

@Composable
fun AnswerEndRow(line: AnswerEnd, chat: OpenChat) {
  val session = LocalStores.current.session
  val scope = rememberCoroutineScope()
  val context = LocalContext.current
  Column(Modifier.padding(start = 4.dp, top = 2.dp)) {
    line.cut?.let {
      Text(
        stringResource(R.string.chat_cut, sizeText(it)),
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(start = 12.dp, top = 8.dp),
      )
    }
    val foot = line.foot ?: return@Column
    Row(verticalAlignment = Alignment.CenterVertically) {
      IconButton(onClick = { scope.launch { chat.text(line.row)?.let(session::copy) } }) {
        Icon(
          painterResource(R.drawable.ic_copy),
          contentDescription = stringResource(R.string.copy),
          tint = MaterialTheme.colorScheme.onSurfaceVariant,
          modifier = Modifier.size(18.dp),
        )
      }
      val time =
        remember(foot.endedAt, context) {
          foot.endedAt?.toLong()?.let {
            val day = if (DateUtils.isToday(it)) 0 else DateUtils.FORMAT_SHOW_DATE
            val style = DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_ABBREV_MONTH or day
            DateUtils.formatDateTime(context, it, style)
          }
        }
      val end = listOfNotNull(foot.took?.let { durationText(it) }, time).joinToString(" · ")
      if (end.isNotEmpty())
        Text(
          end,
          style = MaterialTheme.typography.labelMedium,
          fontWeight = FontWeight.Normal,
          color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
  }
}
