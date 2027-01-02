package dev.condr.companion.ui.chat

import android.text.format.DateUtils
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import dev.condr.companion.R
import dev.condr.companion.model.fileName
import kotlinx.coroutines.delay
import uniffi.condr_mobile.ChatAnswerOutcome
import uniffi.condr_mobile.ChatAnswered
import uniffi.condr_mobile.ChatMarker
import uniffi.condr_mobile.ChatOffer
import uniffi.condr_mobile.ChatOption
import uniffi.condr_mobile.ChatOptionMeaning
import uniffi.condr_mobile.ChatOrigin
import uniffi.condr_mobile.ChatPause
import uniffi.condr_mobile.ChatRequestContent
import uniffi.condr_mobile.ChatRowContent
import uniffi.condr_mobile.ChatRule
import uniffi.condr_mobile.ChatRuleReach
import uniffi.condr_mobile.ChatSender
import uniffi.condr_mobile.ChatSenderKind
import uniffi.condr_mobile.ChatStep
import uniffi.condr_mobile.ChatStepCount
import uniffi.condr_mobile.ChatStepKind
import uniffi.condr_mobile.ChatStepStatus
import uniffi.condr_mobile.ChatTodo
import uniffi.condr_mobile.ChatTodoStatus
import uniffi.condr_mobile.ChatWork

// A Chat's records in words, as the desktop writes them (ADR 0115).

/** `3m 12s`, a part of a second counted as one. */
@Composable
fun durationText(ms: ULong): String {
  val seconds = ((ms + 999u) / 1000u).toInt()
  return when {
    seconds < 60 -> stringResource(R.string.duration_seconds, seconds)
    seconds < 3600 -> stringResource(R.string.duration_minutes, seconds / 60, seconds % 60)
    else -> stringResource(R.string.duration_hours, seconds / 3600, seconds % 3600 / 60)
  }
}

/** How long something took that has ended. */
fun took(startedAt: ULong?, endedAt: ULong?): ULong? =
  if (startedAt == null || endedAt == null || endedAt < startedAt) null else endedAt - startedAt

/** How long it is since `at`, counted on each second. */
@Composable
fun sinceNow(at: ULong): ULong {
  // The computer's clock may be ahead of the phone's.
  fun since() = maxOf(0, System.currentTimeMillis() - at.toLong())
  val since by
    produceState(since(), at) {
      while (true) {
        value = since()
        delay(1_000 - value % 1_000)
      }
    }
  return since.toULong()
}

/**
 * "Ran 3 commands · Read 2 files", or "Running" and "Reading" while the Agent is at it. What a step
 * does is said in English in every language, as the Agents' own terminals say it.
 */
fun countsText(counts: List<ChatStepCount>, atWork: Boolean): String =
  counts.joinToString(" · ") { sort ->
    val count = sort.count.toInt()
    fun of(thing: String) = "$count $thing" + if (count == 1) "" else "s"
    when (sort.kind) {
      ChatStepKind.THOUGHT -> "Thought"
      ChatStepKind.TODO -> "Updated the to-dos"
      ChatStepKind.RUN -> (if (atWork) "Running " else "Ran ") + of("command")
      ChatStepKind.READ -> (if (atWork) "Reading " else "Read ") + of("file")
      ChatStepKind.FETCH -> (if (atWork) "Fetching " else "Fetched ") + of("page")
      ChatStepKind.SEARCH ->
        when {
          atWork -> "Searching"
          count == 1 -> "Searched once"
          else -> "Searched $count times"
        }
      else ->
        when {
          atWork -> "Calling ${sort.tool}"
          count == 1 -> "Called ${sort.tool}"
          else -> "Called ${sort.tool} $count times"
        }
    }
  }

/** What a step works on: its command, or what it does and to what. */
@Composable
fun workText(work: ChatWork): String =
  when (work) {
    is ChatWork.Command -> "$ " + work.text.trim().lines().joinToString(" ")
    is ChatWork.Step ->
      listOf(stepVerb(work.step), work.step.target()).filter { it.isNotEmpty() }.joinToString(" ")
  }

/** `44k` or `1.2M` tokens. */
fun tokensText(tokens: ULong): String =
  when {
    tokens < 1_000u -> "$tokens"
    tokens < 1_000_000u -> "${tokens / 1_000u}k"
    else -> {
      val tenths = tokens / 100_000u
      if (tenths % 10u == 0uL) "${tenths / 10u}M" else "${tenths / 10u}.${tenths % 10u}M"
    }
  }

fun sizeText(bytes: ULong): String =
  if (bytes < 1024u * 1024u) "${(bytes + 1023u) / 1024u} KiB"
  else "%.1f MiB".format(bytes.toDouble() / (1024 * 1024))

@Composable
fun senderName(sender: ChatSender): String {
  val name = sender.name
  return when {
    // What the group chat gives one of its Members, by who said it there (ADR 0120).
    sender.kind == ChatSenderKind.GROUP ->
      if (name == null) stringResource(R.string.message_from_you)
      else stringResource(R.string.message_from, name)
    name != null -> name
    else ->
      stringResource(
        when (sender.kind) {
          ChatSenderKind.USER ->
            if (sender.origin == ChatOrigin.CLI) R.string.sender_cli else R.string.sender_user
          ChatSenderKind.AGENT -> R.string.sender_agent
          ChatSenderKind.TEAM_MEMBER -> R.string.sender_member
          ChatSenderKind.CONDR -> R.string.sender_condr
          ChatSenderKind.GROUP,
          ChatSenderKind.UNKNOWN -> R.string.sender_unknown
        },
      )
  }
}

/** `14:32`, with its day where that is not today. */
@Composable
fun timeText(at: ULong): String {
  val context = LocalContext.current
  return remember(at, context) {
    val time = at.toLong()
    val day = if (DateUtils.isToday(time)) 0 else DateUtils.FORMAT_SHOW_DATE
    val style = DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_ABBREV_MONTH or day
    DateUtils.formatDateTime(context, time, style)
  }
}

/** What happened to the conversation, and who did it when that was not the user in an app. */
@Composable
fun markerText(marker: ChatRowContent.Marker, agent: String, offer: ChatOffer?): String {
  val text = marker.text.trim()
  val by = marker.by?.let { senderName(it) }
  return when (marker.kind) {
    ChatMarker.MODEL_CHANGED -> doneBy(R.string.marker_model, R.string.marker_model_by, by, text)
    ChatMarker.MODE_CHANGED -> {
      val mode = offer?.modes?.firstOrNull { it.id == text }?.label ?: text
      doneBy(R.string.marker_mode, R.string.marker_mode_by, by, mode)
    }
    ChatMarker.EFFORT_CHANGED ->
      doneBy(
        R.string.marker_effort,
        R.string.marker_effort_by,
        by,
        effortLabel(offer, text) ?: text,
      )
    ChatMarker.SPEED_CHANGED ->
      when (text) {
        "fast" -> doneBy(R.string.marker_fast_on, R.string.marker_fast_on_by, by)
        "standard" -> doneBy(R.string.marker_fast_off, R.string.marker_fast_off_by, by)
        else -> text
      }
    ChatMarker.ULTRACODE_CHANGED ->
      if (text == "on") doneBy(R.string.marker_ultracode_on, R.string.marker_ultracode_on_by, by)
      else doneBy(R.string.marker_ultracode_off, R.string.marker_ultracode_off_by, by)
    ChatMarker.FAST_UNAVAILABLE ->
      when (text) {
        "free" -> stringResource(R.string.marker_fast_free)
        "extra_usage_disabled" -> stringResource(R.string.marker_fast_no_credits)
        "preference" -> stringResource(R.string.marker_fast_not_allowed)
        else -> stringResource(R.string.marker_fast_unavailable).with(text)
      }
    ChatMarker.FOLDER_TRUSTED -> doneBy(R.string.marker_trusted, R.string.marker_trusted_by, by)
    ChatMarker.INTERRUPTED ->
      doneBy(R.string.marker_interrupted, R.string.marker_interrupted_by, by).with(text)
    ChatMarker.STEP_STOPPED ->
      doneBy(R.string.marker_stopped, R.string.marker_stopped_by, by).with(text)
    ChatMarker.NOTICE -> marker.text
    ChatMarker.COMPACTED -> stringResource(R.string.marker_compacted).with(text)
    ChatMarker.PROCESS_LOST -> stringResource(R.string.marker_process_lost, agent).with(text)
    ChatMarker.FAILED -> stringResource(R.string.marker_failed).with(text)
  }
}

@Composable
private fun doneBy(
  @StringRes plain: Int,
  @StringRes named: Int,
  by: String?,
  vararg what: String,
): String = if (by == null) stringResource(plain, *what) else stringResource(named, *what, by)

private fun String.with(more: String) = if (more.isEmpty()) this else "$this · $more"

/** An effort's label, which each model gives its own. */
fun effortLabel(offer: ChatOffer?, id: String): String? =
  offer?.models?.firstNotNullOfOrNull { model -> model.efforts.firstOrNull { it.id == id }?.label }

@Composable
fun pauseText(pause: ChatPause, agent: String): String =
  when (pause) {
    ChatPause.INTERRUPTED -> stringResource(R.string.queue_interrupted)
    ChatPause.TURN_FAILED -> stringResource(R.string.queue_turn_failed)
    ChatPause.PROCESS_LOST -> stringResource(R.string.queue_process_lost, agent)
    ChatPause.SERVER_RESTARTED -> stringResource(R.string.queue_server_restarted)
  }

/** `2 / 5` */
fun todoText(todo: List<ChatTodo>): String =
  "${todo.count { it.status == ChatTodoStatus.COMPLETED }} / ${todo.size}"

@DrawableRes fun ChatStep.icon(): Int = kind.icon()

@DrawableRes
fun ChatStepKind.icon(): Int =
  when (this) {
    ChatStepKind.THOUGHT -> R.drawable.ic_thought
    ChatStepKind.READ -> R.drawable.ic_file
    ChatStepKind.EDIT -> R.drawable.ic_diff
    ChatStepKind.RUN -> R.drawable.ic_terminal
    ChatStepKind.SEARCH -> R.drawable.ic_search
    ChatStepKind.FETCH -> R.drawable.ic_globe
    ChatStepKind.SUBAGENT -> R.drawable.ic_subagent
    ChatStepKind.TODO,
    ChatStepKind.PLAN -> R.drawable.ic_checklist
    ChatStepKind.ANSWER,
    ChatStepKind.QUESTION -> R.drawable.ic_chat
    ChatStepKind.PERMISSION -> R.drawable.ic_key
    ChatStepKind.TOOL,
    ChatStepKind.UNKNOWN -> R.drawable.ic_tool
  }

/** What was done, apart from what to: "Run", "Edit", or the tool's own name. */
@Composable
fun stepVerb(step: ChatStep): String =
  when (step.kind) {
    ChatStepKind.THOUGHT -> if (step.status == ChatStepStatus.RUNNING) "Thinking" else "Thought"
    ChatStepKind.READ -> "Read"
    ChatStepKind.EDIT -> "Edit"
    ChatStepKind.RUN -> "Run"
    ChatStepKind.SEARCH -> "Search"
    ChatStepKind.FETCH -> "Fetch"
    ChatStepKind.SUBAGENT -> "Subagent"
    ChatStepKind.TODO -> "To-dos"
    ChatStepKind.ANSWER -> stringResource(R.string.step_answer)
    ChatStepKind.PERMISSION,
    ChatStepKind.QUESTION,
    ChatStepKind.PLAN ->
      step.answer?.let { answeredText(step.kind, it) }
        ?: stringResource(
          when (step.kind) {
            ChatStepKind.PLAN -> R.string.request_plan
            ChatStepKind.QUESTION -> R.string.step_question
            else -> R.string.step_permission
          },
        )
    ChatStepKind.TOOL -> step.tool.ifEmpty { step.title }
    ChatStepKind.UNKNOWN -> step.title.ifEmpty { stringResource(R.string.chat_unknown) }
  }

/** What it was done to, where [stepVerb] has not said it. */
fun ChatStep.target(): String {
  val line = title.trim().lineSequence().firstOrNull().orEmpty()
  return when (kind) {
    ChatStepKind.THOUGHT,
    ChatStepKind.UNKNOWN -> ""
    ChatStepKind.TOOL -> if (tool.isEmpty()) "" else line
    ChatStepKind.READ,
    ChatStepKind.EDIT -> fileName(line)
    else -> line
  }
}

/** How a Request ended, naming who answered when that was not the user in an app. */
@Composable
private fun answeredText(kind: ChatStepKind, answered: ChatAnswered): String {
  val plan = kind == ChatStepKind.PLAN
  val question = kind == ChatStepKind.QUESTION
  val (plain, by) =
    when (answered.outcome) {
      ChatAnswerOutcome.WITHDRAWN -> return stringResource(R.string.answered_withdrawn)
      ChatAnswerOutcome.ALLOWED,
      ChatAnswerOutcome.ALWAYS_ALLOWED ->
        when {
          plan -> R.string.answered_approved to R.string.answered_approved_by
          answered.outcome == ChatAnswerOutcome.ALLOWED ->
            R.string.answered_allowed to R.string.answered_allowed_by
          else -> R.string.answered_always to R.string.answered_always_by
        }
      ChatAnswerOutcome.DENIED ->
        when {
          question -> R.string.answered_skipped to R.string.answered_skipped_by
          plan -> R.string.answered_commented to R.string.answered_commented_by
          else -> R.string.answered_denied to R.string.answered_denied_by
        }
      ChatAnswerOutcome.ANSWERED ->
        if (plan) R.string.answered_commented to R.string.answered_commented_by
        else R.string.answered_answered to R.string.answered_answered_by
    }
  return answered.by?.let { stringResource(by, senderName(it)) } ?: stringResource(plain)
}

/** What the Agent asks for, as the head of its Request. */
@Composable
fun requestTitle(content: ChatRequestContent, agent: String): String =
  when (content) {
    is ChatRequestContent.Permission ->
      when (content.kind) {
        ChatStepKind.READ -> stringResource(R.string.request_read)
        ChatStepKind.EDIT -> stringResource(R.string.request_edit)
        ChatStepKind.RUN -> stringResource(R.string.request_run)
        ChatStepKind.SEARCH -> stringResource(R.string.request_search)
        ChatStepKind.FETCH -> stringResource(R.string.request_fetch)
        ChatStepKind.SUBAGENT -> stringResource(R.string.request_subagent)
        else -> stringResource(R.string.request_tool, content.tool)
      }
    is ChatRequestContent.Question ->
      // One with a message alone.
      if (content.questions.isEmpty()) stringResource(R.string.step_question)
      else
        pluralStringResource(
          R.plurals.request_asks,
          content.questions.size,
          content.questions.size,
        )
    is ChatRequestContent.Plan -> stringResource(R.string.request_plan)
    is ChatRequestContent.Unknown -> stringResource(R.string.request_newer, agent)
  }

/** An option in the vendor's words, else in Condr's; none for one that says neither. */
@Composable
fun optionLabel(option: ChatOption, plan: Boolean): String? {
  option.label
    ?.takeIf { it.isNotEmpty() }
    ?.let {
      return it
    }
  return stringResource(
    when (option.meaning) {
      ChatOptionMeaning.ALLOW_ONCE -> if (plan) R.string.approve else R.string.allow
      ChatOptionMeaning.ALLOW_ALWAYS -> R.string.always_allow
      ChatOptionMeaning.ALLOW_WITH_EDITS -> R.string.approve_with_edits
      ChatOptionMeaning.DENY_ONCE -> if (plan) R.string.keep_planning else R.string.deny
      ChatOptionMeaning.DENY_ALWAYS -> R.string.always_deny
      ChatOptionMeaning.OTHER -> return null
    },
  )
}

/** Where a rule is kept, and whether a terminal follows it too. */
@Composable
fun ruleText(rule: ChatRule): String {
  val (inTerminal, notInTerminal) =
    when (rule.reach) {
      ChatRuleReach.CONVERSATION ->
        R.string.rule_conversation_in_terminal to R.string.rule_conversation_not_in_terminal
      ChatRuleReach.FOLDER ->
        R.string.rule_folder_in_terminal to R.string.rule_folder_not_in_terminal
      ChatRuleReach.SHARED_FOLDER ->
        R.string.rule_shared_folder_in_terminal to R.string.rule_shared_folder_not_in_terminal
      ChatRuleReach.EVERYWHERE ->
        R.string.rule_everywhere_in_terminal to R.string.rule_everywhere_not_in_terminal
    }
  return stringResource(if (rule.inTerminal) inTerminal else notInTerminal)
}
