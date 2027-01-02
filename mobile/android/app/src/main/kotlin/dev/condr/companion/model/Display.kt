package dev.condr.companion.model

import androidx.annotation.StringRes
import dev.condr.companion.R
import uniffi.condr_mobile.AgentStatus
import uniffi.condr_mobile.AgentView
import uniffi.condr_mobile.DeviceStatus
import uniffi.condr_mobile.DeviceView
import uniffi.condr_mobile.NeedsYouItem
import uniffi.condr_mobile.PaneView
import uniffi.condr_mobile.WorkspaceView

// The library's records as the lists show them.

val DeviceView.connected: Boolean
  get() = status == DeviceStatus.Connected

/** The title its program set, else what stands in: its Agent's name or "Shell". */
fun PaneView.name(fallback: String): String = title ?: fallback

val PaneView.name: String
  get() = name(agent?.label ?: "Shell")

/** Those in the lists, and the Members' of its group chats, which are in none (ADR 0120). */
val WorkspaceView.everyPane: List<PaneView>
  get() = panes + members

/** A group chat in which nobody is given anything before the person says so (ADR 0120). */
val PaneView.paused: Boolean
  get() = group && agent?.status == AgentStatus.BLOCKED && agent?.detail == null

/** What its Agent's `detail` says, and in a group chat the Member it begins with (ADR 0120). */
val PaneView.said: Pair<String?, String>?
  get() {
    val detail = agent?.detail ?: return null
    val member = if (group) detail.substringBefore(": ", "") else ""
    return if (member.isEmpty()) null to detail else member to detail.drop(member.length + 2)
  }

val NeedsYouItem.ref: PaneRef
  get() = PaneRef(address, pane)

/** Waiting for an answer or halted on a failure: the person has to come (ADR 0044). */
val AgentStatus.needsYou: Boolean
  get() = this == AgentStatus.BLOCKED || this == AgentStatus.ERROR

/**
 * Whether it came to call for the person since `before`. In a group chat another Member may need
 * them while one does (ADR 0120).
 */
fun AgentView.calls(before: AgentView, group: Boolean): Boolean {
  val another = group && status.needsYou && detail != null && detail != before.detail
  return (status.needsYou || status == AgentStatus.DONE) && (status != before.status || another)
}

/** Most urgent first, the order a score draws them in, so each colour reads as a run. */
val AgentStatus.urgency: Int
  get() =
    when (this) {
      AgentStatus.BLOCKED -> 0
      AgentStatus.ERROR -> 1
      AgentStatus.DONE -> 2
      AgentStatus.WORKING -> 3
      AgentStatus.UNKNOWN -> 4
      AgentStatus.IDLE -> 5
    }

@get:StringRes
val AgentStatus.title: Int
  get() =
    when (this) {
      AgentStatus.WORKING -> R.string.status_working
      AgentStatus.BLOCKED -> R.string.status_needs_you
      AgentStatus.ERROR -> R.string.status_failed
      AgentStatus.DONE -> R.string.status_done
      AgentStatus.IDLE -> R.string.status_idle
      AgentStatus.UNKNOWN -> R.string.status_not_reporting
    }

fun urgencyOf(status: AgentStatus): Int = status.urgency

/** In the order a score draws them: most urgent first, stable within a state. */
fun List<AgentItem>.byUrgency(): List<AgentItem> = sortedBy { it.agent.status.urgency }

/** "condr · macmini" */
fun place(workspace: String, device: String): String = "$workspace · $device"

/**
 * A Blocked Agent's `detail` as the agent wrote it (ADR 0024): "Tool: command" for a permission,
 * else a question or the notification's text.
 */
class BlockedOn(raw: String) {
  val tool: String?
  val text: String

  init {
    val colon = raw.indexOf(": ")
    val head = if (colon > 0) raw.substring(0, colon) else ""
    if (colon > 0 && head.all { it.isLetterOrDigit() || it == '_' }) {
      tool = head
      text = raw.substring(colon + 2)
    } else {
      tool = null
      text = raw
    }
  }
}
