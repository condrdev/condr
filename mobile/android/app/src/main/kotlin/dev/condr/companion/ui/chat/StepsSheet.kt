package dev.condr.companion.ui.chat

import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.annotation.PluralsRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.condr.companion.R
import dev.condr.companion.model.OpenChat
import dev.condr.companion.model.Viewing
import dev.condr.companion.ui.LocalStores
import dev.condr.companion.ui.theme.tint
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.withContext
import uniffi.condr_mobile.AgentStatus
import uniffi.condr_mobile.ChatDiff
import uniffi.condr_mobile.ChatDiffLine
import uniffi.condr_mobile.ChatDiffLineKind
import uniffi.condr_mobile.ChatRequestContent
import uniffi.condr_mobile.ChatRowContent
import uniffi.condr_mobile.ChatRunningStep
import uniffi.condr_mobile.ChatStep
import uniffi.condr_mobile.ChatStepContent
import uniffi.condr_mobile.ChatStepKind
import uniffi.condr_mobile.ChatStepStatus
import uniffi.condr_mobile.ChatStepsLine
import uniffi.condr_mobile.ChatTodo
import uniffi.condr_mobile.ChatTodoStatus

/**
 * A list of steps, or the page of `first`; a step opens on a page of its own here, a subagent's
 * steps from there (ADR 0115).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun StepsSheet(
  chat: OpenChat,
  dismiss: () -> Unit,
  first: String? = null,
  list: @Composable (open: (String) -> Unit) -> Unit,
) {
  val sheet = rememberBottomSheetState(SheetValue.Hidden)
  /** The steps opened one from another. */
  var path by rememberSaveable { mutableStateOf(listOfNotNull(first)) }
  ModalBottomSheet(onDismissRequest = dismiss, sheetState = sheet) {
    val id = path.lastOrNull()
    if (id == null) {
      list { path += it }
      return@ModalBottomSheet
    }
    val back = { path = path.dropLast(1) }.takeIf { id != first || path.size > 1 }
    if (back != null) BackHandler(onBack = back)
    StepPage(chat, id, open = { path += it }, back)
  }
}

/** The steps of a row, the one under way among them. */
@Composable
fun Steps(chat: OpenChat, row: String, open: (String) -> Unit) {
  var steps by remember { mutableStateOf(emptyList<ChatStep>()) }
  LaunchedEffect(row, chat.stepsRevision) { steps = chat.steps(row) }
  SheetTitle(stringResource(R.string.steps))
  LazyColumn(Modifier.fillMaxWidth().testTag("steps")) {
    items(steps, key = { it.id }) { StepRow(it) { open(it.id) } }
    item { Box(Modifier.padding(bottom = 24.dp)) }
  }
}

/** The to-dos, and the subagents and background tasks at work (ADR 0121). */
@Composable
fun Now(chat: OpenChat, open: (String) -> Unit) {
  val now = chat.now ?: return
  LazyColumn(Modifier.fillMaxWidth().padding(bottom = 24.dp)) {
    if (now.todo.isNotEmpty()) {
      item { SheetTitle(stringResource(R.string.step_todo)) }
      todo(now.todo)
    }
    val stop = chat::stopStep.takeIf { now.stopsSteps }
    running(R.plurals.subagents, now.subagents, open, stop)
    running(R.plurals.background_tasks, now.background, open, stop)
  }
}

/** Each opens its step, and has a button of its own that stops that one. */
private fun LazyListScope.running(
  @PluralsRes title: Int,
  steps: List<ChatRunningStep>,
  open: (String) -> Unit,
  stop: ((String) -> Unit)?,
) {
  if (steps.isNotEmpty()) item { SheetTitle(pluralStringResource(title, steps.size, steps.size)) }
  items(steps, key = { it.step }) { running ->
    Row(
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(14.dp),
      modifier =
        Modifier.fillMaxWidth()
          .clickable { open(running.step) }
          .heightIn(min = 48.dp)
          .padding(start = 24.dp, end = if (stop == null) 24.dp else 12.dp),
    ) {
      CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
      Text(
        running.title,
        style = MaterialTheme.typography.bodyMedium,
        maxLines = 2,
        modifier = Modifier.weight(1f),
      )
      if (stop != null)
        IconButton(
          onClick = { stop(running.step) },
          enabled = !running.stopping,
          modifier = Modifier.testTag("stop step"),
        ) {
          Icon(
            painterResource(R.drawable.ic_stop),
            contentDescription = stringResource(R.string.stop),
            modifier = Modifier.size(20.dp),
          )
        }
    }
  }
}

@Composable
fun SheetTitle(title: String, back: (() -> Unit)? = null, action: @Composable () -> Unit = {}) {
  Row(
    verticalAlignment = Alignment.CenterVertically,
    modifier =
      Modifier.fillMaxWidth()
        .heightIn(min = 48.dp)
        .padding(start = if (back == null) 24.dp else 8.dp, end = 8.dp),
  ) {
    if (back != null)
      IconButton(onClick = back) {
        Icon(
          Icons.AutoMirrored.Filled.ArrowBack,
          contentDescription = stringResource(R.string.back),
        )
      }
    Text(
      title,
      style = MaterialTheme.typography.titleMedium,
      maxLines = 1,
      overflow = TextOverflow.Ellipsis,
      modifier = Modifier.weight(1f).semantics { heading() },
    )
    action()
  }
}

/** To-dos as a list, what is under way marked as such. */
private fun LazyListScope.todo(todo: List<ChatTodo>) {
  items(todo) { item ->
    val said =
      stringResource(
        when (item.status) {
          ChatTodoStatus.PENDING -> R.string.todo_pending
          ChatTodoStatus.RUNNING -> R.string.step_running
          ChatTodoStatus.COMPLETED -> R.string.done
        },
      )
    Row(
      horizontalArrangement = Arrangement.spacedBy(14.dp),
      modifier =
        Modifier.fillMaxWidth()
          .semantics(mergeDescendants = true) { stateDescription = said }
          .padding(horizontal = 24.dp, vertical = 8.dp),
    ) {
      Box(Modifier.size(20.dp), contentAlignment = Alignment.Center) {
        when (item.status) {
          ChatTodoStatus.COMPLETED ->
            Icon(
              Icons.Filled.Check,
              contentDescription = null,
              tint = AgentStatus.DONE.tint,
              modifier = Modifier.size(18.dp),
            )
          ChatTodoStatus.RUNNING ->
            CircularProgressIndicator(Modifier.size(14.dp), strokeWidth = 2.dp)
          ChatTodoStatus.PENDING ->
            Box(
              Modifier.size(8.dp)
                .background(MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(50)),
            )
        }
      }
      val done = item.status == ChatTodoStatus.COMPLETED
      Text(
        item.text,
        style = MaterialTheme.typography.bodyMedium,
        color =
          if (done) MaterialTheme.colorScheme.onSurfaceVariant
          else MaterialTheme.colorScheme.onSurface,
        textDecoration = if (done) TextDecoration.LineThrough else null,
      )
    }
  }
}

/** One step in a line: what it did, to what, and how long it took or what it changed. */
@Composable
private fun StepRow(step: ChatStep, open: () -> Unit) {
  Row(
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(14.dp),
    modifier =
      Modifier.fillMaxWidth()
        .clickable(onClick = open)
        .heightIn(min = 48.dp)
        .padding(horizontal = 24.dp),
  ) {
    StepMark(step.status, step.icon())
    Row(
      Modifier.weight(1f),
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
      StepWords(step)
    }
    StepEnd(step)
  }
}

/**
 * What the Agent did between two things it said, on one line, or does: then what the present step
 * works on is under it.
 */
@Composable
fun StepsRow(content: ChatRowContent.Steps, open: () -> Unit) {
  val color =
    if (content.atWork) MaterialTheme.colorScheme.onSurface
    else MaterialTheme.colorScheme.onSurfaceVariant
  Column(
    Modifier.fillMaxWidth()
      .clickable(onClick = open)
      .padding(horizontal = MARGIN, vertical = 10.dp)
      .testTag("steps row"),
  ) {
    Row(
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(8.dp),
      modifier = Modifier.heightIn(min = 24.dp),
    ) {
      when (val line = content.line) {
        is ChatStepsLine.Step -> {
          // A row leaves a failure to its step.
          val status = content.status.takeIf { it != ChatStepStatus.COMPLETED } ?: line.step.status
          StepMark(status, line.step.icon(), content.waits)
          Row(
            Modifier.weight(1f, fill = false),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
          ) {
            StepWords(line.step, color)
          }
          StepEnd(line.step)
        }
        is ChatStepsLine.Group -> {
          StepMark(content.status, line.kind.icon(), content.waits)
          Text(
            line.purpose ?: countsText(line.counts, content.atWork),
            color = color,
            style = MaterialTheme.typography.bodyMedium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f, fill = false),
          )
          if (line.failed > 0u)
            StepNote(
              stringResource(R.string.group_failed, line.failed.toInt()),
              MaterialTheme.colorScheme.error,
            )
          else StatusNote(content.status)
        }
      }
      Icon(
        Icons.AutoMirrored.Filled.KeyboardArrowRight,
        contentDescription = null,
        tint = MaterialTheme.colorScheme.outline,
        modifier = Modifier.size(18.dp),
      )
    }
    content.now?.let {
      Text(
        workText(it),
        style = MaterialTheme.typography.bodySmall,
        fontFamily = FontFamily.Monospace,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        maxLines = 2,
        overflow = TextOverflow.Ellipsis,
        modifier = Modifier.padding(start = 28.dp, top = 2.dp),
      )
    }
  }
}

@Composable
private fun StepMark(status: ChatStepStatus, @DrawableRes icon: Int, waits: Boolean = false) {
  Box(Modifier.size(20.dp), contentAlignment = Alignment.Center) {
    val failed = status == ChatStepStatus.FAILED
    if (waits)
      Icon(
        Icons.Filled.Warning,
        contentDescription = null,
        tint = AgentStatus.BLOCKED.tint,
        modifier = Modifier.size(18.dp),
      )
    else if (status == ChatStepStatus.RUNNING)
      CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
    else
      Icon(
        painterResource(if (failed) R.drawable.ic_close else icon),
        contentDescription = if (failed) stringResource(R.string.step_failed) else null,
        tint =
          if (failed) MaterialTheme.colorScheme.error
          else MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.size(18.dp),
      )
  }
}

/** "Run `cargo test`" */
@Composable
private fun StepWords(step: ChatStep, color: Color = Color.Unspecified) {
  Text(stepVerb(step), color = color, style = MaterialTheme.typography.bodyMedium, maxLines = 1)
  val target = step.target()
  if (target.isNotEmpty())
    Text(
      target,
      style = MaterialTheme.typography.bodyMedium,
      fontFamily =
        if (
          step.kind in
            setOf(ChatStepKind.RUN, ChatStepKind.READ, ChatStepKind.EDIT, ChatStepKind.SEARCH)
        )
          FontFamily.Monospace
        else null,
      color = MaterialTheme.colorScheme.onSurfaceVariant,
      maxLines = 1,
      overflow = TextOverflow.Ellipsis,
    )
}

@Composable
private fun StepEnd(step: ChatStep) {
  val exit = step.exitCode
  val took = took(step.startedAt, step.endedAt)
  when {
    step.added > 0u || step.deleted > 0u -> DiffCount(step.added, step.deleted)
    exit != null && exit != 0 -> StepNote(stringResource(R.string.step_exit, exit))
    step.status == ChatStepStatus.COMPLETED && took != null && took >= 1000u ->
      StepNote(durationText(took))
    else -> StatusNote(step.status)
  }
}

@Composable
private fun StatusNote(status: ChatStepStatus) {
  if (status == ChatStepStatus.INTERRUPTED) StepNote(stringResource(R.string.marker_interrupted))
  // Never taken for success.
  if (status == ChatStepStatus.UNKNOWN) StepNote("?")
}

@Composable
private fun StepNote(text: String, color: Color = MaterialTheme.colorScheme.onSurfaceVariant) =
  Text(
    text,
    style = MaterialTheme.typography.labelMedium,
    color = color,
    maxLines = 1,
  )

/** A step as its page draws it, its long texts in parts. */
private class StepText(val content: ChatStepContent) {
  val step = content.step
  val asked = content.request?.content
  val input = content.input.trimEnd()
  val output = withoutEscapes(content.output).trimEnd()
  val inputParts = inPieces(input)
  val outputParts = inPieces(output)

  /** What a Request asked in words, and what the answer to it said. */
  val askedParts =
    inPieces(
      when (asked) {
        is ChatRequestContent.Permission -> asked.command()
        is ChatRequestContent.Question ->
          (listOfNotNull(asked.message) + asked.questions.map { it.text }).joinToString("\n\n")
        is ChatRequestContent.Unknown -> asked.summary
        is ChatRequestContent.Plan,
        null -> ""
      },
    )
  val answer = step.answer?.text.orEmpty().trim()
  val blocks = (asked as? ChatRequestContent.Plan)?.blocks ?: content.blocks
  val hasDiffs =
    content.diffs.isNotEmpty() ||
      (asked as? ChatRequestContent.Permission)?.diffs?.isNotEmpty() == true

  /** What it is about, where nothing else on the page says it. */
  val title =
    step.title.trim().takeUnless { title ->
      title.isEmpty() ||
        asked != null ||
        step.kind == ChatStepKind.THOUGHT ||
        title == input ||
        content.diffs.any { title.endsWith(it.file.path) }
    }
}

/** Everything one step did: its command and output, its diff, its text. */
@Composable
private fun StepPage(
  chat: OpenChat,
  id: String,
  open: (String) -> Unit,
  back: (() -> Unit)?,
) {
  val session = LocalStores.current.session
  var shown by remember(id) { mutableStateOf<StepText?>(null) }
  LaunchedEffect(id) {
    snapshotFlow { chat.stepsRevision }
      .conflate()
      .collect { shown = chat.step(id)?.let { withContext(Dispatchers.Default) { StepText(it) } } }
  }
  val text = shown
  if (text == null) {
    SheetTitle("", back)
    return
  }
  val content = text.content
  val step = text.step
  val took = took(step.startedAt, step.endedAt)
  var wraps by rememberSaveable { mutableStateOf(true) }
  SheetTitle(
    listOfNotNull(stepVerb(step), took?.takeIf { it >= 1000u }?.let { durationText(it) })
      .joinToString(" · "),
    back,
  ) {
    if (text.hasDiffs) WrapButton(wraps) { wraps = it }
    val copied = text.output.ifEmpty { text.input }
    if (copied.isNotEmpty())
      IconButton(onClick = { session.copy(copied) }) {
        Icon(
          painterResource(R.drawable.ic_copy),
          contentDescription = stringResource(R.string.copy),
          modifier = Modifier.size(20.dp),
        )
      }
  }
  BoxWithConstraints(Modifier.fillMaxWidth()) {
    val pieces = rememberPieces(text.blocks, constraints.maxWidth)
    val sideways = remember(id) { Sideways() }
    val across = remember(id) { Across() }
    LazyColumn(Modifier.fillMaxWidth().testTag("step")) {
      framed("input", text.inputParts, sideways.of("input"))
      text.title?.let { title ->
        item(key = "title") {
          Text(
            title,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = MARGIN, vertical = 8.dp),
          )
        }
      }
      step.exitCode
        ?.takeIf { it != 0 }
        ?.let { exit ->
          item(key = "exit") {
            Text(
              stringResource(R.string.step_exit, exit),
              style = MaterialTheme.typography.labelMedium,
              color = MaterialTheme.colorScheme.error,
              modifier = Modifier.padding(horizontal = MARGIN, vertical = 4.dp),
            )
          }
        }
      if (text.asked is ChatRequestContent.Permission)
        permission(text.asked, text.askedParts, wraps, across)
      else
        itemsIndexed(text.askedParts, key = { index, _ -> "asked $index" }) { _, part ->
          Text(
            part,
            style = MaterialTheme.typography.bodyMedium,
            modifier = Modifier.padding(horizontal = MARGIN),
          )
        }
      todo(content.todo)
      itemsIndexed(content.images, key = { _, image -> "image ${image.id}" }) { index, image ->
        Box(Modifier.padding(horizontal = MARGIN, vertical = 6.dp)) {
          Picture(image, chat, 200.dp, 328.dp) { chat.viewing = Viewing(content.images, index) }
        }
      }
      pieces?.let { pieces(it, sideways) }
      for ((index, diff) in content.diffs.withIndex()) {
        item(key = "file $index") { DiffFile(diff) }
        diffLines(diff, "$index", wraps, across)
      }
      if (text.answer.isNotEmpty())
        item(key = "answer") {
          MessageText(
            AnnotatedString(text.answer),
            Modifier.padding(start = 56.dp, end = MARGIN, top = 12.dp),
          )
        }
      itemsIndexed(text.outputParts, key = { index, _ -> "output $index" }) { _, part ->
        Mono(part, across = sideways.of("output"))
      }
      items(content.steps, key = { "step ${it.id}" }) { StepRow(it) { open(it.id) } }
      content.cut?.let { cut ->
        item(key = "cut") {
          Text(
            stringResource(
              if (content.step.kind == ChatStepKind.RUN) R.string.chat_cut_start
              else R.string.chat_cut,
              sizeText(cut),
            ),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(MARGIN),
          )
        }
      }
      item { Box(Modifier.padding(bottom = 24.dp)) }
    }
  }
}

/** A command in one frame, which its `parts` share. */
fun LazyListScope.framed(key: String, parts: List<String>, across: Across? = null) =
  itemsIndexed(parts, key = { index, _ -> "$key $index" }) { index, part ->
    Mono(part, across, framed = true, first = index == 0, last = index == parts.lastIndex)
  }

/**
 * Output as it is, or a command in a frame, which its parts share. Its long lines scroll `across`,
 * or wrap without one.
 */
@Composable
fun Mono(
  text: String,
  across: Across? = null,
  framed: Boolean = false,
  first: Boolean = true,
  last: Boolean = true,
) {
  val top = if (first) 12.dp else 0.dp
  val bottom = if (last) 12.dp else 0.dp
  val place =
    if (framed)
      Modifier.fillMaxWidth()
        .padding(horizontal = MARGIN)
        .padding(top = top / 2, bottom = bottom / 2)
        .background(
          MaterialTheme.colorScheme.surface,
          RoundedCornerShape(top, top, bottom, bottom),
        )
        .padding(start = 12.dp, end = 12.dp, top = top, bottom = bottom)
    else Modifier.fillMaxWidth().padding(horizontal = MARGIN)
  Text(
    text,
    style = mono(),
    softWrap = across == null,
    modifier = if (across == null) place else with(across) { place.moved() },
  )
}

@Composable
private fun mono() =
  MaterialTheme.typography.bodySmall.copy(
    fontFamily = FontFamily.Monospace,
    fontSize = 12.5.sp,
    lineHeight = 18.sp,
  )

/**
 * A long text in parts of whole lines, so that a list draws only those on screen. A line longer
 * than `most` is cut too, between two words.
 */
fun inPieces(text: String, lines: Int = 40, most: Int = 4_000): List<String> {
  if (text.isEmpty()) return emptyList()
  val pieces = ArrayList<String>()
  val piece = ArrayList<String>()
  for (line in text.split('\n')) {
    if (
      piece.size == lines || piece.isNotEmpty() && piece.sumOf { it.length } + line.length > most
    ) {
      pieces += piece.joinToString("\n")
      piece.clear()
    }
    var rest = line
    while (rest.length > most) {
      val end = cut(rest, most)
      pieces += rest.take(end)
      rest = rest.drop(end)
    }
    piece += rest
  }
  return pieces + piece.joinToString("\n")
}

/** Where a part of `line` ends, of at most `most` characters and not in the middle of one. */
private fun cut(line: String, most: Int): Int =
  (most downTo most / 2).firstOrNull { line[it - 1].isWhitespace() }
    ?: if (line[most - 1].isHighSurrogate()) most - 1 else most

/** `text` without a terminal's escape sequences, which some CLIs leave in an output. */
fun withoutEscapes(text: String): String = if ('\u001b' in text) ESCAPES.replace(text, "") else text

private val ESCAPES =
  Regex("\u001b(?:\\[[0-?]*[ -/]*[@-~]|\\][^\u0007\u001b]*(?:\u0007|\u001b\\\\)|[@-Z\\\\^_])")

// A diff, line by line

@Composable
fun WrapButton(wraps: Boolean, change: (Boolean) -> Unit) {
  androidx.compose.material3.IconToggleButton(checked = wraps, onCheckedChange = change) {
    Icon(
      painterResource(R.drawable.ic_wrap),
      contentDescription = stringResource(R.string.wrap_lines),
      modifier = Modifier.size(20.dp),
    )
  }
}

@Composable
fun DiffFile(diff: ChatDiff) {
  Row(
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(10.dp),
    modifier = Modifier.fillMaxWidth().padding(horizontal = MARGIN, vertical = 10.dp),
  ) {
    Text(
      diff.oldPath?.let { "$it → ${diff.file.path}" } ?: diff.file.path,
      style = MaterialTheme.typography.labelLarge,
      fontFamily = FontFamily.Monospace,
      maxLines = 1,
      overflow = TextOverflow.StartEllipsis,
      modifier = Modifier.weight(1f),
    )
    DiffCount(diff.file.added, diff.file.deleted)
  }
}

/** A diff's lines, wrapped or scrolling sideways together. */
fun LazyListScope.diffLines(
  diff: ChatDiff,
  key: String,
  wraps: Boolean,
  across: Across,
) {
  itemsIndexed(diff.lines, key = { index, _ -> "$key line $index" }) { _, line ->
    DiffLine(line, wraps, across)
  }
}

@Composable
private fun DiffLine(
  line: ChatDiffLine,
  wraps: Boolean,
  across: Across,
) {
  if (line.kind == ChatDiffLineKind.GAP) {
    Text(
      "⋯",
      style = mono(),
      color = MaterialTheme.colorScheme.onSurfaceVariant,
      modifier =
        Modifier.fillMaxWidth()
          .background(MaterialTheme.colorScheme.surfaceContainerHigh)
          .padding(horizontal = MARGIN),
    )
    return
  }
  val (sign, color) =
    when (line.kind) {
      ChatDiffLineKind.ADDED -> "+" to addedColor()
      ChatDiffLineKind.REMOVED -> "−" to deletedColor()
      else -> " " to Color.Transparent
    }
  Row(Modifier.fillMaxWidth().background(color.copy(alpha = color.alpha * 0.14f))) {
    Text(
      sign,
      style = mono(),
      color = if (color == Color.Transparent) MaterialTheme.colorScheme.onSurface else color,
      modifier = Modifier.padding(start = 10.dp, end = 8.dp),
    )
    // Tabs would draw as nothing at all.
    val text = line.text.replace("\t", "    ")
    if (wraps) Text(text, style = mono(), modifier = Modifier.weight(1f).padding(end = 10.dp))
    else
      Text(
        text,
        style = mono(),
        softWrap = false,
        maxLines = 1,
        modifier = with(across) { Modifier.weight(1f).moved() },
      )
  }
}
