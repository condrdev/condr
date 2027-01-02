package dev.condr.companion

import uniffi.condr_mobile.ChatAnswer
import uniffi.condr_mobile.ChatBlock
import uniffi.condr_mobile.ChatBlockContent
import uniffi.condr_mobile.ChatChanges
import uniffi.condr_mobile.ChatDiff
import uniffi.condr_mobile.ChatEarlier
import uniffi.condr_mobile.ChatEditing
import uniffi.condr_mobile.ChatFile
import uniffi.condr_mobile.ChatImage
import uniffi.condr_mobile.ChatInterface
import uniffi.condr_mobile.ChatNow
import uniffi.condr_mobile.ChatPart
import uniffi.condr_mobile.ChatPhase
import uniffi.condr_mobile.ChatRow
import uniffi.condr_mobile.ChatRowContent
import uniffi.condr_mobile.ChatSent
import uniffi.condr_mobile.ChatStep
import uniffi.condr_mobile.ChatStepContent
import uniffi.condr_mobile.RichText

val NOTHING_NEW = ChatChanges(null, emptyList(), emptyList(), null, null, null, null, false)

fun now(updating: Boolean = false) =
  ChatNow(
    updating = updating,
    ended = null,
    empty = false,
    earlier = ChatEarlier.Nothing,
    phase = ChatPhase.Ready,
    running = false,
    todo = emptyList(),
    subagents = emptyList(),
    background = emptyList(),
    stopsSteps = false,
    mode = null,
    model = null,
    effort = null,
    fast = false,
    ultracode = false,
    context = null,
    working = false,
    steers = false,
    handsOver = false,
    takesImages = true,
    suggestion = emptyList(),
  )

fun paragraph(id: UInt, text: String) =
  ChatBlock(id, emptyList(), null, ChatBlockContent.Paragraph(RichText(text, emptyList())))

fun answer(id: String, vararg blocks: ChatBlock, running: Boolean = false) =
  ChatRow(id, ChatRowContent.Answer(blocks.toList(), running, cut = null, foot = null))

fun message(id: String, text: String, sending: Boolean = false) =
  ChatRow(
    id,
    ChatRowContent.Message(
      id,
      listOf(ChatPart.Text(text)),
      sender = null,
      at = null,
      steered = false,
      unconfirmed = false,
      sending,
      ChatEditing.POSSIBLE,
    ),
  )

/** A Chat of the library's that writes down what it is asked and refuses with [refusal]. */
class FakeChat : ChatInterface {
  val asked = ArrayList<String>()
  val sent = ArrayList<List<ChatPart>>()
  var refusal: Exception? = null
  var takenBack: List<ChatPart> = emptyList()
  private val changes = ArrayDeque<ChatChanges>()

  fun says(change: ChatChanges) = changes.addLast(change)

  private fun ask(what: String) {
    asked.add(what)
    refusal?.let { throw it }
  }

  override fun take(): ChatChanges = changes.removeFirstOrNull() ?: NOTHING_NEW

  override fun send(parts: List<ChatPart>, steer: Boolean): ChatSent {
    ask(if (steer) "steer" else "send")
    sent.add(parts)
    return ChatSent.Delivered
  }

  override fun sendEdited(row: String, parts: List<ChatPart>, endOthers: Boolean): ChatSent {
    ask(if (endOthers) "edit $row and end the others" else "edit $row")
    sent.add(parts)
    return ChatSent.Delivered
  }

  override fun filesStay(row: String): Boolean = false

  override fun fork(row: String): ULong {
    ask("fork $row")
    return 7u
  }

  override fun takeBack(message: String): List<ChatPart> {
    ask("take back $message")
    return takenBack
  }

  override fun uploadImage(image: ByteArray, mime: String, name: String?): ChatPart {
    ask("image")
    return ChatPart.Image(ChatImage("i1", mime, name, image.size.toULong()))
  }

  override fun uploadFile(path: String): ChatPart {
    ask("file")
    return ChatPart.File("/uploads/${path.substringAfterLast('/')}")
  }

  override fun answer(request: String, answer: ChatAnswer) = ask("answer $request")

  override fun loadEarlier() = ask("earlier")

  override fun sendAgain(message: String): ChatSent =
    ChatSent.Delivered.also { ask("again $message") }

  override fun sendNow(message: String) = ask("now $message")

  override fun interrupt() = ask("interrupt")

  override fun stopStep(step: String) = ask("stop $step")

  override fun goOn() = ask("go on")

  override fun trustFolder() = ask("trust")

  override fun wholeRequest(request: String) = ask("whole $request")

  override fun setAgent(agent: String) = ask("agent $agent")

  override fun setMode(mode: String) = ask("mode $mode")

  override fun setModel(model: String) = ask("model $model")

  override fun setEffort(effort: String) = ask("effort $effort")

  override fun setFast(on: Boolean) = ask("fast $on")

  override fun setUltracode(on: Boolean) = ask("ultracode $on")

  override fun searchFiles(query: String): List<ChatFile> = emptyList()

  override fun steps(row: String): List<ChatStep> = emptyList()

  override fun step(id: String): ChatStepContent? = null

  override fun changedFile(turn: String, path: String): List<ChatDiff> = emptyList()

  override fun text(row: String): String? = null

  override fun image(id: String): ByteArray = ByteArray(0)

  override fun leave() {
    asked.add("leave")
  }
}
