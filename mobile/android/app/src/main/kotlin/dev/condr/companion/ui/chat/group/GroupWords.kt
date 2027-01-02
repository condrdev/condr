package dev.condr.companion.ui.chat.group

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import dev.condr.companion.R
import dev.condr.companion.ui.chat.durationText
import dev.condr.companion.ui.chat.senderName
import dev.condr.companion.ui.chat.sinceNow
import uniffi.condr_mobile.AgentStatus
import uniffi.condr_mobile.ChatAnswerOutcome
import uniffi.condr_mobile.ChatStepKind
import uniffi.condr_mobile.GroupActivity
import uniffi.condr_mobile.GroupAuthor
import uniffi.condr_mobile.GroupMember
import uniffi.condr_mobile.GroupPause
import uniffi.condr_mobile.GroupRowContent
import uniffi.condr_mobile.GroupSpeaker

// What a group chat's page says (ADR 0120), in the desktop's words.

@Composable
fun namesText(names: List<String>): String =
  names.joinToString(stringResource(R.string.name_separator))

/** Who works, the first two by name where there are more, beside a mark that says so. */
@Composable
fun atWorkText(names: List<String>): String =
  if (names.size <= 2) namesText(names)
  else stringResource(R.string.at_work_more, namesText(names.take(2)), names.size)

@Composable
fun authorName(author: GroupAuthor): String =
  when (author) {
    is GroupAuthor.You -> stringResource(R.string.you)
    is GroupAuthor.Other -> senderName(author.sender)
  }

@Composable
fun speakerName(speaker: GroupSpeaker): String =
  speaker.name ?: stringResource(R.string.sender_agent)

/** What a Member is at; none at rest. */
@Composable
fun doingText(member: GroupMember): String? =
  when (member.status) {
    AgentStatus.BLOCKED -> withDetail(stringResource(R.string.member_blocked), member.detail)
    AgentStatus.ERROR -> withDetail(stringResource(R.string.member_failed), member.detail)
    AgentStatus.WORKING -> activityText(member.activity)
    else -> null
  }

private fun withDetail(what: String, detail: String?) =
  listOfNotNull(what, detail?.takeIf { it.isNotBlank() }).joinToString(" · ")

@Composable
private fun activityText(activity: GroupActivity?): String {
  val what = activity?.title?.trim() ?: return stringResource(R.string.member_thinking)
  if (activity.kind == null) return stringResource(R.string.member_writing)
  if (what.isEmpty()) return stringResource(R.string.member_working)
  return when (activity.kind) {
    ChatStepKind.READ -> stringResource(R.string.member_reading, what)
    ChatStepKind.EDIT -> stringResource(R.string.member_editing, what)
    ChatStepKind.RUN -> stringResource(R.string.member_running, what)
    ChatStepKind.SEARCH -> stringResource(R.string.member_searching, what)
    ChatStepKind.FETCH -> stringResource(R.string.member_fetching, what)
    ChatStepKind.SUBAGENT -> stringResource(R.string.member_delegating, what)
    else -> what
  }
}

/** What a Member is at or whose Agent it is, for how long, and what waits for it. */
@Composable
fun memberText(member: GroupMember): String {
  val waiting = member.waiting.toInt()
  val since = member.since?.takeIf { member.status == AgentStatus.WORKING }
  return listOfNotNull(
      doingText(member) ?: member.agent,
      since?.let { durationText(sinceNow(it)) },
      if (waiting == 0) null
      else pluralStringResource(R.plurals.messages_waiting, waiting, waiting),
    )
    .joinToString(" · ")
}

@Composable
fun pausedText(pause: GroupPause): String =
  when (pause) {
    is GroupPause.Wakes -> stringResource(R.string.paused_wakes, pause.count.toInt())
    is GroupPause.Restarted -> stringResource(R.string.paused_restarted)
    is GroupPause.Stopped -> stringResource(R.string.paused_stopped)
  }

/** What happened in the group without anyone saying it; none for what was said. */
@Composable
fun quietText(row: GroupRowContent): String? =
  when (row) {
    is GroupRowContent.Joined -> stringResource(R.string.member_joined, row.member)
    is GroupRowContent.Left -> stringResource(R.string.member_left, row.member)
    is GroupRowContent.Silent -> stringResource(R.string.member_silent, row.member)
    is GroupRowContent.Answered ->
      stringResource(
        when (row.outcome) {
          ChatAnswerOutcome.ALLOWED -> R.string.allowed_member
          ChatAnswerOutcome.ALWAYS_ALLOWED -> R.string.always_allowed_member
          ChatAnswerOutcome.DENIED -> R.string.denied_member
          ChatAnswerOutcome.ANSWERED,
          ChatAnswerOutcome.WITHDRAWN -> R.string.answered_member
        },
        authorName(row.by),
        row.member,
        row.request,
      )
    is GroupRowContent.Stopped -> {
      val member = row.member
      val by = row.by?.let { authorName(it) }
      when {
        member == null && by == null -> stringResource(R.string.all_stopped)
        member == null -> stringResource(R.string.all_stopped_by, by.orEmpty())
        by == null -> stringResource(R.string.member_stopped, member)
        else -> stringResource(R.string.member_stopped_by, by, member)
      }
    }
    else -> null
  }
