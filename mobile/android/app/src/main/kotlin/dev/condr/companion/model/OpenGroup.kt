package dev.condr.companion.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.condr_mobile.AgentStatus
import uniffi.condr_mobile.ChatEarlier
import uniffi.condr_mobile.ChatFile
import uniffi.condr_mobile.ChatPart
import uniffi.condr_mobile.ChatPhase
import uniffi.condr_mobile.ChatProblem
import uniffi.condr_mobile.ChatRequest
import uniffi.condr_mobile.GroupGoes
import uniffi.condr_mobile.GroupInterface
import uniffi.condr_mobile.GroupMember
import uniffi.condr_mobile.GroupNow
import uniffi.condr_mobile.GroupQueued
import uniffi.condr_mobile.MobileException

/** At work, or held up in it. */
val GroupMember.busy: Boolean
  get() = status == AgentStatus.WORKING || status == AgentStatus.BLOCKED

/** Something a Member asks, answered in its own Chat: a Request, or without one its folder. */
class Asked(val member: GroupMember, val chat: OpenChat, val request: ChatRequest?) {
  /** The same for as long as it is asked. */
  val key = "${member.pane} ${request?.id}"
}

/** The group chat on screen (ADR 0120), and the Chats of its Members that wait for the person. */
class OpenGroup(
  ref: PaneRef,
  private val group: GroupInterface,
  writing: Writing,
  report: (String) -> Unit,
  waiting: CoroutineDispatcher = Dispatchers.IO,
  reading: CoroutineDispatcher = Dispatchers.Default,
) : OpenRoom(ref, writing, report, waiting, reading) {
  override var conversation by mutableStateOf(GroupConversation())
    private set

  /** None until the library said. */
  var now: GroupNow? by mutableStateOf(null)
    private set

  override val updating: Boolean
    get() = now?.updating != false

  override val earlier: ChatEarlier
    get() =
      when {
        now?.earlier == true -> ChatEarlier.More
        updating && now?.ended == null && conversation.rows.isEmpty() -> ChatEarlier.Loading
        else -> ChatEarlier.Nothing
      }

  val members: List<GroupMember>
    get() = now?.members.orEmpty()

  val busy: List<GroupMember>
    get() = members.filter { it.busy }

  /** By its Pane, the Chat of each Member that waits for the person. */
  private val chats = mutableStateMapOf<ULong, OpenChat>()

  init {
    enter()
  }

  override suspend fun read() {
    val before = conversation
    val (said, after) =
      withContext(reading) { group.take().let { said -> said to before.after(said) } }
    conversation = after
    val queued = said.now?.let { it.queue != now?.queue } == true
    if (said.order != null || said.rows.isNotEmpty() || queued) writing.moved()
    said.now?.let {
      now = it
      followAsking()
    }
  }

  /** What a Member asks is in its Chat, which is open only for that. */
  private fun followAsking() {
    val asking = members.filter { it.status == AgentStatus.BLOCKED }.map { it.pane }.toSet()
    for (pane in chats.keys - asking) chats.remove(pane)?.leave()
    for (pane in asking - chats.keys) {
      try {
        chats[pane] =
          OpenChat(
            PaneRef(ref.address, pane),
            group.member(pane),
            Writing(Draft()) {},
            report,
            waiting,
            reading,
          )
      } catch (failure: MobileException) {
        failure.message?.let(report)
      }
    }
  }

  /** The library has something new of the Chat in `pane`. */
  fun memberChanged(pane: ULong) {
    chats[pane]?.changed()
  }

  /** Whether [asked] is all of it: the Chat of one that waits may be on its way. */
  val knowsAsked: Boolean
    get() = chats.values.all { it.now != null }

  /** What the Members ask, the oldest first. */
  val asked: List<Asked>
    get() =
      members
        .flatMap { member ->
          val chat = chats[member.pane] ?: return@flatMap emptyList()
          val trust =
            (chat.now?.phase as? ChatPhase.Problem)?.kind == ChatProblem.FOLDER_NOT_TRUSTED
          // Nothing else can be asked before the folder is trusted.
          if (trust) listOf(Asked(member, chat, null))
          else chat.requests.map { Asked(member, chat, it) }
        }
        .sortedBy { if (it.request == null) 0uL else it.request.at ?: ULong.MAX_VALUE }

  override fun left() {
    chats.values.forEach { it.leave() }
    chats.clear()
    group.leave()
  }

  override fun loadPage() = group.loadEarlier()

  override fun search(query: String): List<ChatFile> = group.searchFiles(query)

  override fun fetch(image: String): ByteArray = group.image(image)

  override fun upload(source: Attachment.Source, name: String?): ChatPart =
    when (source) {
      is Attachment.Source.Picture -> group.uploadImage(source.jpeg, "image/jpeg", name)
      is Attachment.Source.Copy -> group.uploadFile(source.file.path)
    }

  override suspend fun text(row: String): String? =
    withContext(reading) { row.toULongOrNull()?.let(group::text) }

  // Messages

  /** The next message answers the one in `row`. */
  fun reply(row: String) {
    val id = row.toULongOrNull() ?: return
    scope.launch { withContext(reading) { group.reply(id) }?.let { writing.reply = it } }
  }

  /** Whom what is written would go to. */
  suspend fun goes(): GroupGoes {
    val (parts, reply) = writing.draft.parts() to writing.reply
    return withContext(reading) { group.goes(parts, reply?.row) }
  }

  /** Those `goes` names, as they are now. */
  fun recipients(goes: GroupGoes): List<GroupMember> =
    when (goes) {
      is GroupGoes.Everyone -> members
      is GroupGoes.To -> members.filter { it.name in goes.names }
    }

  /** Sends what is written, which is to go to `to`; what did not go is given back. */
  fun send(to: List<GroupMember>, steer: Boolean) {
    val reply = writing.reply
    val parts = writing.take()
    if (parts.isEmpty()) return
    // The Server queues what no one of them can be given yet.
    val message = writing.sends(parts, queues = !steer && to.all { it.busy }, reply)
    writing.reply = null
    sendings += 1
    moving {
      try {
        ask { group.send(parts, reply?.row, steer) }
        writing.sent(message)
      } catch (failure: MobileException) {
        writing.giveBack(message)
        throw failure
      }
    }
  }

  /** Back from the queue into the composer. */
  fun takeBack(message: GroupQueued) = moving {
    val taken = ask { group.takeBack(message.id) }
    writing.giveBack(taken.parts, taken.reply)
  }

  /** Has the Member go on whose failure is in `row`. */
  fun retry(row: ULong) = act { group.retry(row) }

  // The Members

  fun addMember(role: String) = act { group.addMember(role) }

  fun removeMember(name: String) = act { group.removeMember(name) }

  fun stop() = act { group.stop() }

  fun goOn() = act { group.goOn() }
}
