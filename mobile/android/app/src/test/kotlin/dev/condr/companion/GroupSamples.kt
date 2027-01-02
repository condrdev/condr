package dev.condr.companion

import uniffi.condr_mobile.AgentStatus
import uniffi.condr_mobile.Chat
import uniffi.condr_mobile.ChatAnswer
import uniffi.condr_mobile.ChatBlock
import uniffi.condr_mobile.ChatChanges
import uniffi.condr_mobile.ChatFile
import uniffi.condr_mobile.ChatPart
import uniffi.condr_mobile.GroupAuthor
import uniffi.condr_mobile.GroupChanges
import uniffi.condr_mobile.GroupGoes
import uniffi.condr_mobile.GroupInterface
import uniffi.condr_mobile.GroupMember
import uniffi.condr_mobile.GroupNow
import uniffi.condr_mobile.GroupReplied
import uniffi.condr_mobile.GroupRow
import uniffi.condr_mobile.GroupRowContent
import uniffi.condr_mobile.GroupSent
import uniffi.condr_mobile.GroupSpeaker
import uniffi.condr_mobile.GroupTaken
import uniffi.condr_mobile.NoHandle

fun member(
  name: String,
  pane: ULong,
  status: AgentStatus = AgentStatus.IDLE,
  detail: String? = null,
) =
  GroupMember(
    name,
    leader = name == "lead",
    pane,
    kind = "codex",
    agent = "Codex",
    status,
    detail,
    activity = null,
    since = null,
    waiting = 0u,
    awaited = false,
  )

fun groupNow(vararg members: GroupMember) =
  GroupNow(
    updating = false,
    ended = null,
    earlier = false,
    members.toList(),
    roles = emptyList(),
    queue = emptyList(),
    paused = null,
  )

fun replied(row: ULong) = GroupReplied(row, GroupAuthor.You, emptyList())

fun said(id: ULong, by: String, vararg blocks: ChatBlock) =
  GroupRow(
    id,
    0u,
    GroupRowContent.Said(
      GroupSpeaker(by, "codex", null, null),
      blocks.toList(),
      reply = null,
      undelivered = emptyList(),
      changed = null,
    ),
  )

/** A group chat of the library's that writes down what it is asked and refuses with [refusal]. */
class FakeGroup : GroupInterface {
  val asked = ArrayList<String>()
  val chats = HashMap<ULong, FakeMemberChat>()
  var refusal: Exception? = null
  var goes: GroupGoes = GroupGoes.To(listOf("lead"))
  var takenBack = GroupTaken(emptyList(), null)
  private val changes = ArrayDeque<GroupChanges>()

  fun says(
    now: GroupNow? = null,
    order: List<ULong>? = null,
    rows: List<GroupRow> = emptyList(),
  ) = changes.addLast(GroupChanges(order, rows, now))

  private fun ask(what: String) {
    asked.add(what)
    refusal?.let { throw it }
  }

  override fun take(): GroupChanges =
    changes.removeFirstOrNull() ?: GroupChanges(null, emptyList(), null)

  override fun goes(parts: List<ChatPart>, replyTo: ULong?): GroupGoes {
    asked.add("goes $parts to $replyTo")
    return goes
  }

  override fun reply(row: ULong): GroupReplied? = replied(row)

  override fun send(parts: List<ChatPart>, replyTo: ULong?, steer: Boolean): GroupSent {
    val text = parts.filterIsInstance<ChatPart.Text>().joinToString("") { it.text }
    ask("${if (steer) "steer" else "send"} $text to $replyTo")
    return GroupSent(emptyList(), queued = false)
  }

  override fun takeBack(message: String): GroupTaken {
    ask("take back $message")
    return takenBack
  }

  override fun member(pane: ULong): Chat {
    ask("open $pane")
    return chats.getOrPut(pane) { FakeMemberChat() }
  }

  override fun addMember(role: String) = ask("add $role")

  override fun removeMember(member: String) = ask("remove $member")

  override fun retry(row: ULong) = ask("retry $row")

  override fun stop() = ask("stop")

  override fun goOn() = ask("go on")

  override fun loadEarlier() = ask("earlier")

  override fun text(row: ULong): String? = "text $row"

  override fun image(id: String): ByteArray = ByteArray(0)

  override fun searchFiles(query: String): List<ChatFile> = emptyList()

  override fun uploadFile(path: String): ChatPart = ChatPart.File(path)

  override fun uploadImage(image: ByteArray, mime: String, name: String?): ChatPart =
    ChatPart.File(name.orEmpty())

  override fun leave() {
    asked.add("leave")
  }
}

/** A Member's Chat, which says once what it is given. */
class FakeMemberChat : Chat(NoHandle) {
  val answered = ArrayList<String>()
  var left = false
  private val changes = ArrayDeque<ChatChanges>()

  fun says(change: ChatChanges) = changes.addLast(change)

  override fun take(): ChatChanges = changes.removeFirstOrNull() ?: NOTHING_NEW

  override fun answer(request: String, answer: ChatAnswer) {
    answered.add(request)
  }

  override fun leave() {
    left = true
  }
}
