package dev.condr.companion.ui.chat

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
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
import androidx.compose.material.icons.filled.Check
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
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
import uniffi.condr_mobile.ChatStep
import uniffi.condr_mobile.ChatStepContent
import uniffi.condr_mobile.ChatStepKind
import uniffi.condr_mobile.ChatStepStatus
import uniffi.condr_mobile.ChatSteps
import uniffi.condr_mobile.ChatSubagent
import uniffi.condr_mobile.ChatTodo
import uniffi.condr_mobile.ChatTodoStatus

/**
 * What a Turn did, step by step, and its to-dos; a step opens on a page of its own here, a
 * subagent's steps from there (ADR 0115).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun StepsSheet(chat: OpenChat, turn: String?, dismiss: () -> Unit) {
  val sheet = rememberBottomSheetState(SheetValue.Hidden)
  /** The steps opened one from another. */
  var path by rememberSaveable { mutableStateOf(emptyList<String>()) }
  val back = { path = path.dropLast(1) }
  var steps by remember { mutableStateOf<ChatSteps?>(null) }
  LaunchedEffect(turn, chat.stepsRevision, chat.now?.turn?.id) {
    steps = turn?.let { chat.steps(it) }
  }
  ModalBottomSheet(onDismissRequest = dismiss, sheetState = sheet) {
    val id = path.lastOrNull()
    if (id != null) {
      BackHandler(onBack = back)
      StepPage(chat, id, open = { path += it }, back = back)
      return@ModalBottomSheet
    }
    if (turn == null) {
      Subagents(chat.now?.subagents.orEmpty()) { path += it }
      return@ModalBottomSheet
    }
    val shown = steps
    if (shown == null) {
      Box(Modifier.fillMaxWidth().heightIn(min = 160.dp), contentAlignment = Alignment.Center) {
        CircularProgressIndicator()
      }
      return@ModalBottomSheet
    }
    // To-dos of a Turn that ended are its last to-do step.
    val todo = if (shown.running) chat.now?.todo.orEmpty() else emptyList()
    val took =
      if (shown.running) shown.startedAt?.let { sinceNow(it) }
      else took(shown.startedAt, shown.endedAt)
    SheetTitle(stepsText(shown.count.toInt(), took))
    LazyColumn(Modifier.fillMaxWidth().testTag("steps")) {
      if (todo.isNotEmpty()) {
        todo(todo)
        item { HorizontalDivider(Modifier.padding(vertical = 8.dp)) }
      }
      items(shown.steps, key = { it.id }) { StepRow(it) { path += it.id } }
      item { Box(Modifier.padding(bottom = 24.dp)) }
    }
  }
}

/** Those that still work after the Turn that started them. */
@Composable
private fun Subagents(subagents: List<ChatSubagent>, open: (String) -> Unit) {
  SheetTitle(pluralStringResource(R.plurals.subagents, subagents.size, subagents.size))
  LazyColumn(Modifier.fillMaxWidth().padding(bottom = 24.dp)) {
    items(subagents, key = { it.step }) { subagent ->
      Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
        modifier =
          Modifier.fillMaxWidth()
            .clickable { open(subagent.step) }
            .heightIn(min = 48.dp)
            .padding(horizontal = 24.dp),
      ) {
        CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
        Text(subagent.title, style = MaterialTheme.typography.bodyMedium, maxLines = 2)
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
    StepMark(step)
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

@Composable
fun StepMark(step: ChatStep) {
  Box(Modifier.size(20.dp), contentAlignment = Alignment.Center) {
    val failed = step.status == ChatStepStatus.FAILED
    if (step.status == ChatStepStatus.RUNNING)
      CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
    else
      Icon(
        if (failed) painterResource(R.drawable.ic_close) else painterResource(step.icon()),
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
fun StepWords(step: ChatStep) {
  Text(stepVerb(step), style = MaterialTheme.typography.bodyMedium, maxLines = 1)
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
    step.status == ChatStepStatus.INTERRUPTED ->
      StepNote(stringResource(R.string.marker_interrupted))
    step.status == ChatStepStatus.UNKNOWN -> StepNote("?")
    took != null && took >= 1000u -> StepNote(durationText(took))
  }
}

@Composable
private fun StepNote(text: String) =
  Text(
    text,
    style = MaterialTheme.typography.labelMedium,
    color = MaterialTheme.colorScheme.onSurfaceVariant,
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
private fun StepPage(chat: OpenChat, id: String, open: (String) -> Unit, back: () -> Unit) {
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
      framed("input", text.inputParts)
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
      items(content.images, key = { "image ${it.id}" }) {
        Picture(it, chat, 480.dp, Modifier.padding(horizontal = MARGIN, vertical = 6.dp))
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
        Mono(part)
      }
      items(content.steps, key = { "step ${it.id}" }) { StepRow(it) { open(it.id) } }
      content.cut?.let { cut ->
        item(key = "cut") {
          Text(
            stringResource(R.string.chat_cut, sizeText(cut)),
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
fun LazyListScope.framed(key: String, parts: List<String>) =
  itemsIndexed(parts, key = { index, _ -> "$key $index" }) { index, part ->
    Mono(part, framed = true, first = index == 0, last = index == parts.lastIndex)
  }

/** Output as it is, or a command in a frame, which its parts share. */
@Composable
fun Mono(text: String, framed: Boolean = false, first: Boolean = true, last: Boolean = true) {
  val top = if (first) 12.dp else 0.dp
  val bottom = if (last) 12.dp else 0.dp
  Text(
    text,
    style = mono(),
    modifier =
      if (framed)
        Modifier.fillMaxWidth()
          .padding(horizontal = MARGIN)
          .padding(top = top / 2, bottom = bottom / 2)
          .background(
            MaterialTheme.colorScheme.surface,
            RoundedCornerShape(top, top, bottom, bottom),
          )
          .padding(start = 12.dp, end = 12.dp, top = top, bottom = bottom)
      else Modifier.fillMaxWidth().padding(horizontal = MARGIN),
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
