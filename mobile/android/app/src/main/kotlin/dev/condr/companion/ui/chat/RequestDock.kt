package dev.condr.companion.ui.chat

import androidx.annotation.DrawableRes
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.OpenChat
import dev.condr.companion.ui.theme.tint
import uniffi.condr_mobile.AgentStatus
import uniffi.condr_mobile.ChatAnswer
import uniffi.condr_mobile.ChatBlock
import uniffi.condr_mobile.ChatOption
import uniffi.condr_mobile.ChatOptionMeaning
import uniffi.condr_mobile.ChatRequest
import uniffi.condr_mobile.ChatRequestContent
import uniffi.condr_mobile.ChatStepKind
import uniffi.condr_mobile.MobileException

/** How far a Request that came cut has been fetched. */
private enum class Fetch {
  UNDER_WAY,
  FAILED,
}

/**
 * What the Agent waits for, in the composer's place (ADR 0115). What it asks scrolls, the answers
 * stay in sight, and folding it brings the composer back.
 */
@Composable
fun RequestDock(request: ChatRequest, chat: OpenChat, agent: String, fold: () -> Unit) {
  val content = request.content
  var fetch by remember(request.id) { mutableStateOf<Fetch?>(null) }
  var tries by remember(request.id) { mutableIntStateOf(0) }
  LaunchedEffect(request.id, request.whole, tries) {
    fetch = null
    if (request.whole) return@LaunchedEffect
    fetch = Fetch.UNDER_WAY
    try {
      chat.wholeRequest(request.id)
    } catch (_: MobileException) {
      fetch = Fetch.FAILED
    }
  }
  val squeezed = isSqueezed()
  Surface(
    shape = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp),
    color = MaterialTheme.colorScheme.surfaceContainerHigh,
    shadowElevation = 8.dp,
    modifier = Modifier.fillMaxWidth().testTag("request"),
  ) {
    Column(
      Modifier.navigationBarsPadding()
        .imePadding()
        .atMost(if (squeezed) 1f else FOOT_SHARE)
        .padding(bottom = 8.dp),
    ) {
      val form =
        (content as? ChatRequestContent.Question)
          ?.takeIf { request.whole && it.questions.isNotEmpty() }
          ?.let { chat.form(request.id, it.questions) }
      if (!squeezed)
        Row(
          verticalAlignment = Alignment.CenterVertically,
          horizontalArrangement = Arrangement.spacedBy(10.dp),
          modifier = Modifier.fillMaxWidth().padding(start = 18.dp, end = 6.dp, top = 6.dp),
        ) {
          Icon(
            painterResource(content.icon()),
            contentDescription = null,
            tint = AgentStatus.BLOCKED.tint,
            modifier = Modifier.size(20.dp),
          )
          Text(
            form?.question?.header?.takeIf { it.isNotBlank() } ?: requestTitle(content, agent),
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
            modifier =
              Modifier.weight(1f).semantics {
                heading()
                liveRegion = LiveRegionMode.Polite
              },
          )
          if (form != null && form.questions.size > 1)
            Text(
              "${form.at + 1} / ${form.questions.size}",
              style = MaterialTheme.typography.labelLarge,
              color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
          IconButton(onClick = fold) {
            Icon(
              Icons.Filled.KeyboardArrowDown,
              contentDescription = stringResource(R.string.fold_request),
            )
          }
        }
      val busy = request.id in chat.answering
      when (content) {
        is ChatRequestContent.Permission ->
          // Only the reason for a refusal is typed here, and what is asked was seen by then.
          Asked({ permission(content) }, least = if (squeezed) 0f else LEAST_ASKED) {
            FetchLine(fetch) { tries += 1 }
            Options(request, content.options, plan = false, busy) { chat.answer(request.id, it) }
          }
        is ChatRequestContent.Plan ->
          Asked(planText(content.blocks), least = if (squeezed) 0f else LEAST_ASKED) {
            FetchLine(fetch) { tries += 1 }
            Options(request, content.options, plan = true, busy) { chat.answer(request.id, it) }
          }
        is ChatRequestContent.Question ->
          if (form == null) FetchLine(fetch) { tries += 1 }
          else QuestionPage(content.message, form, busy, squeezed) { chat.answer(request.id, it) }
        is ChatRequestContent.Unknown -> Asked({ item { Said(content.summary) } }) {}
      }
    }
  }
}

@DrawableRes
private fun ChatRequestContent.icon(): Int =
  when (this) {
    is ChatRequestContent.Permission ->
      when (kind) {
        ChatStepKind.RUN -> R.drawable.ic_terminal
        ChatStepKind.EDIT -> R.drawable.ic_diff
        ChatStepKind.READ -> R.drawable.ic_file
        ChatStepKind.SEARCH -> R.drawable.ic_search
        ChatStepKind.FETCH -> R.drawable.ic_globe
        ChatStepKind.SUBAGENT -> R.drawable.ic_subagent
        else -> R.drawable.ic_tool
      }
    is ChatRequestContent.Question -> R.drawable.ic_chat
    is ChatRequestContent.Plan -> R.drawable.ic_checklist
    is ChatRequestContent.Unknown -> R.drawable.ic_tool
  }

/** The share of the height that what is asked keeps, however much there is to answer with. */
const val LEAST_ASKED = 0.4f

/**
 * What is asked, over what answers it. Where there is no room for both each scrolls in its own
 * part, so that nothing is allowed that was never in sight.
 */
@Composable
fun Asked(
  asked: LazyListScope.() -> Unit,
  least: Float = LEAST_ASKED,
  answers: @Composable ColumnScope.() -> Unit,
) {
  Layout(
    content = {
      LazyColumn(Modifier.fillMaxWidth().testTag("asked"), content = asked)
      Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()), content = answers)
    },
  ) { (above, below), constraints ->
    val room = constraints.maxHeight
    val under =
      below.measure(
        Constraints(maxWidth = constraints.maxWidth, maxHeight = (room * (1 - least)).toInt()),
      )
    val over =
      above.measure(Constraints(maxWidth = constraints.maxWidth, maxHeight = room - under.height))
    layout(constraints.maxWidth, over.height + under.height) {
      over.place(0, 0)
      under.place(0, over.height)
    }
  }
}

@Composable
private fun Said(text: String) {
  if (text.isNotBlank())
    Text(
      text,
      style = MaterialTheme.typography.bodyMedium,
      color = MaterialTheme.colorScheme.onSurfaceVariant,
      modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 6.dp),
    )
}

/** The diff, or the whole command or arguments, with what the Agent says about it. */
private fun LazyListScope.permission(content: ChatRequestContent.Permission) {
  val input = content.input.trimEnd()
  if (content.diffs.isEmpty()) {
    val parts = inPieces(input.ifEmpty { content.title.trim() })
    itemsIndexed(parts, key = { index, _ -> "input $index" }) { index, part ->
      Mono(
        part,
        framed = true,
        first = index == 0,
        last = index == parts.lastIndex,
      )
    }
  }
  for ((index, diff) in content.diffs.withIndex()) {
    item(key = "file $index") { DiffFile(diff) }
    diffLines(diff, "$index", wraps = true, Across())
  }
  val title = content.title.trim()
  // The title is the command itself, or the CLI's sentence about it.
  if (content.diffs.isEmpty() && title.isNotEmpty() && input.isNotEmpty() && title !in input)
    item(key = "title") { Said(title) }
  content.reason
    ?.trim()
    ?.takeIf { it.isNotEmpty() && it != title }
    ?.let { reason -> item(key = "reason") { Said(reason) } }
}

@Composable
private fun planText(blocks: List<ChatBlock>): LazyListScope.() -> Unit {
  var width by remember { mutableIntStateOf(0) }
  val sideways = remember { Sideways() }
  val pieces = if (width == 0) null else rememberPieces(blocks, width)
  return {
    // Something with a width, before there is anything to lay out in it.
    item(key = "width") { Box(Modifier.fillMaxWidth().onSizeChanged { width = it.width }) }
    pieces?.let { pieces(it, sideways) }
  }
}

/** A Request too long to come with the rest is fetched before it can be allowed. */
@Composable
private fun FetchLine(fetch: Fetch?, again: () -> Unit) {
  if (fetch == null) return
  Row(
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(10.dp),
    modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(horizontal = 18.dp),
  ) {
    if (fetch == Fetch.UNDER_WAY)
      CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
    Text(
      stringResource(
        if (fetch == Fetch.UNDER_WAY) R.string.request_loading else R.string.request_not_whole,
      ),
      style = MaterialTheme.typography.bodyMedium,
      color =
        if (fetch == Fetch.FAILED) MaterialTheme.colorScheme.error
        else MaterialTheme.colorScheme.onSurfaceVariant,
      modifier = Modifier.weight(1f),
    )
    if (fetch == Fetch.FAILED) TextButton(onClick = again) { Text(stringResource(R.string.retry)) }
  }
}

private val ChatOption.denies: Boolean
  get() = meaning == ChatOptionMeaning.DENY_ONCE || meaning == ChatOptionMeaning.DENY_ALWAYS

/**
 * The vendor's options: denying and allowing this once are the two buttons, and all others stand
 * apart below them in the vendor's order, those for good with their rule and where it is kept.
 */
class Answers(options: List<ChatOption>) {
  val deny = options.firstOrNull { it.meaning == ChatOptionMeaning.DENY_ONCE }
  val allow = options.firstOrNull { it.meaning == ChatOptionMeaning.ALLOW_ONCE }
  val others = options.filter { it !== deny && it !== allow }
}

@Composable
private fun Options(
  request: ChatRequest,
  options: List<ChatOption>,
  plan: Boolean,
  busy: Boolean,
  answer: (ChatAnswer) -> Unit,
) {
  val answers = remember(options) { Answers(options) }
  var denying by rememberSaveable(request.id) { mutableStateOf(false) }
  if (denying) {
    val deny = answers.deny ?: return
    Denying(plan, busy, back = { denying = false }) { reason ->
      answer(if (reason.isEmpty()) ChatAnswer.Option(deny.id) else ChatAnswer.Deny(reason))
    }
    return
  }
  Row(
    horizontalArrangement = Arrangement.spacedBy(10.dp),
    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp),
  ) {
    answers.deny?.let {
      FilledTonalButton(
        enabled = !busy,
        onClick = { denying = true },
        modifier = Modifier.weight(1f).heightIn(min = 48.dp).testTag("deny"),
        contentPadding = PaddingValues(horizontal = 12.dp),
      ) {
        OptionText(it, plan)
      }
    }
    answers.allow?.let {
      Button(
        // Nothing is allowed that could not be read whole.
        enabled = !busy && request.whole,
        onClick = { answer(ChatAnswer.Option(it.id)) },
        modifier = Modifier.weight(1f).heightIn(min = 48.dp).testTag("allow"),
        contentPadding = PaddingValues(horizontal = 12.dp),
      ) {
        OptionText(it, plan)
      }
    }
  }
  if (answers.others.isNotEmpty())
    HorizontalDivider(
      Modifier.padding(horizontal = 18.dp),
      color = MaterialTheme.colorScheme.outlineVariant,
    )
  for (option in answers.others) {
    val label = optionLabel(option, plan) ?: option.id
    TextButton(
      enabled = !busy && (request.whole || option.denies),
      onClick = { answer(ChatAnswer.Option(option.id)) },
      modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp).heightIn(min = 48.dp),
    ) {
      Column(horizontalAlignment = Alignment.CenterHorizontally) {
        val rule = option.rule
        Text(label, textAlign = TextAlign.Center)
        if (rule != null) {
          if (rule.text.isNotBlank() && rule.text !in label)
            Text(
              rule.text,
              fontFamily = FontFamily.Monospace,
              style = MaterialTheme.typography.bodySmall,
              textAlign = TextAlign.Center,
              maxLines = 4,
              overflow = TextOverflow.Ellipsis,
            )
          Text(
            ruleText(rule),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
          )
        }
      }
    }
  }
}

@Composable
private fun OptionText(option: ChatOption, plan: Boolean) =
  Text(
    optionLabel(option, plan) ?: option.id,
    maxLines = 2,
    overflow = TextOverflow.Ellipsis,
    textAlign = TextAlign.Center,
  )

/** The reason for a refusal, or the comments that send a plan back. */
@Composable
private fun Denying(plan: Boolean, busy: Boolean, back: () -> Unit, deny: (String) -> Unit) {
  var reason by rememberSaveable { mutableStateOf("") }
  val focus = remember { FocusRequester() }
  LaunchedEffect(Unit) { focus.requestFocus() }
  androidx.activity.compose.BackHandler(onBack = back)
  OutlinedTextField(
    value = reason,
    onValueChange = { reason = it },
    label = { Text(stringResource(if (plan) R.string.plan_comment else R.string.deny_reason)) },
    maxLines = 4,
    modifier =
      Modifier.fillMaxWidth()
        .padding(horizontal = 16.dp, vertical = 6.dp)
        .focusRequester(focus)
        .testTag("reason"),
  )
  Row(
    horizontalArrangement = Arrangement.spacedBy(10.dp),
    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
  ) {
    FilledTonalButton(onClick = back, Modifier.weight(1f).heightIn(min = 48.dp)) {
      Text(stringResource(R.string.back))
    }
    Button(
      enabled = !busy,
      onClick = { deny(reason.trim()) },
      modifier = Modifier.weight(1f).heightIn(min = 48.dp).testTag("deny now"),
    ) {
      Text(stringResource(if (plan) R.string.keep_planning else R.string.deny))
    }
  }
}

/** A Request folded, or one that arrived while something was written: one line to tap. */
@Composable
fun RequestBar(request: ChatRequest, agent: String, open: () -> Unit) {
  val tint = AgentStatus.BLOCKED.tint
  Surface(
    onClick = open,
    shape = RoundedCornerShape(20.dp),
    color = MaterialTheme.colorScheme.surfaceContainer,
    border = BorderStroke(1.dp, tint),
    modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp).testTag("request bar"),
  ) {
    Row(
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(8.dp),
      modifier = Modifier.heightIn(min = 48.dp).padding(horizontal = 14.dp),
    ) {
      Icon(
        painterResource(request.content.icon()),
        contentDescription = null,
        tint = tint,
        modifier = Modifier.size(18.dp),
      )
      Text(
        requestTitle(request.content, agent),
        style = MaterialTheme.typography.labelLarge,
        maxLines = 1,
        modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
      )
      val about =
        (request.content as? ChatRequestContent.Permission)?.let {
          (it.input.ifBlank { it.title }).trim().lineSequence().firstOrNull()
        }
      Text(
        about.orEmpty(),
        style = MaterialTheme.typography.bodySmall,
        fontFamily = FontFamily.Monospace,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
        modifier = Modifier.weight(1f),
      )
      Icon(
        Icons.Filled.KeyboardArrowUp,
        contentDescription = null,
        tint = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.size(20.dp),
      )
    }
  }
}
