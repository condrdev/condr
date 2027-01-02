package dev.condr.companion.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.condr_mobile.ChatAnswer
import uniffi.condr_mobile.ChatCommand
import uniffi.condr_mobile.ChatDiff
import uniffi.condr_mobile.ChatEarlier
import uniffi.condr_mobile.ChatFile
import uniffi.condr_mobile.ChatInterface
import uniffi.condr_mobile.ChatModelChoice
import uniffi.condr_mobile.ChatNow
import uniffi.condr_mobile.ChatOffer
import uniffi.condr_mobile.ChatPart
import uniffi.condr_mobile.ChatPhase
import uniffi.condr_mobile.ChatQuestion
import uniffi.condr_mobile.ChatQueue
import uniffi.condr_mobile.ChatQueued
import uniffi.condr_mobile.ChatRequest
import uniffi.condr_mobile.ChatStep
import uniffi.condr_mobile.ChatStepContent
import uniffi.condr_mobile.MobileException

/** The Chat on screen (ADR 0115): what the library last said of it, and what the person does. */
class OpenChat(
  ref: PaneRef,
  private val chat: ChatInterface,
  writing: Writing,
  report: (String) -> Unit,
  waiting: CoroutineDispatcher = Dispatchers.IO,
  reading: CoroutineDispatcher = Dispatchers.Default,
) : OpenRoom(ref, writing, report, waiting, reading) {
  override var conversation by mutableStateOf(Conversation())
    private set

  /** None until the library said. */
  var now: ChatNow? by mutableStateOf(null)
    private set

  override val updating: Boolean
    get() = now?.updating != false

  override val earlier: ChatEarlier
    get() {
      val earlier = now?.earlier ?: ChatEarlier.Nothing
      val stopped = earlier is ChatEarlier.Loading && now?.phase is ChatPhase.Problem
      return if (stopped) ChatEarlier.Nothing else earlier
    }

  var queue: ChatQueue? by mutableStateOf(null)
    private set

  /** The Requests that wait: first those that hold the Agent up, the oldest before the others. */
  var requests: List<ChatRequest> by mutableStateOf(emptyList())
    private set

  var offer: ChatOffer? by mutableStateOf(null)
    private set

  /** Moves whenever a Turn's steps did, for a drawer that shows them. */
  var stepsRevision by mutableIntStateOf(0)
    private set

  /** The Requests whose answer is on its way. */
  var answering: Set<String> by mutableStateOf(emptySet())
    private set

  /** An edited message is on its way. */
  private var replacing by mutableStateOf(false)

  /** The Agent goes back once what is edited is sent, past all that it asks. */
  val goesBack: Boolean
    get() = writing.edit != null || replacing

  /** Another Chat that begins as this one is on its way. */
  var forking by mutableStateOf(false)
    private set

  /** Whether a message can go anywhere: not where the conversation is gone or held elsewhere. */
  val canWrite: Boolean
    get() = (now?.phase as? ChatPhase.Problem)?.canWrite != false

  init {
    enter()
  }

  override suspend fun read() {
    val before = conversation
    val (said, after) =
      withContext(reading) { chat.take().let { said -> said to before.after(said) } }
    conversation = after
    said.queue?.let { queue = it }
    if (said.order != null || said.rows.isNotEmpty() || said.queue != null) writing.moved()
    said.requests?.let { requests = it.sortedByDescending { request -> request.blocking } }
    said.offer?.let { offer = it }
    if (said.steps) stepsRevision += 1
    said.now?.let { now = it }
  }

  override fun left() = chat.leave()

  override fun loadPage() = chat.loadEarlier()

  override fun search(query: String): List<ChatFile> = chat.searchFiles(query)

  override fun fetch(image: String): ByteArray = chat.image(image)

  override fun upload(source: Attachment.Source, name: String?): ChatPart =
    when (source) {
      is Attachment.Source.Picture -> chat.uploadImage(source.jpeg, "image/jpeg", name)
      is Attachment.Source.Copy -> chat.uploadFile(source.file.path)
    }

  // Messages

  /** What the CLI expects next (ADR 0119), while nothing is written or on its way; may be empty. */
  val suggestion: List<ChatPart>
    get() {
      val untouched =
        writing.typed.text.isEmpty() &&
          writing.attached.isEmpty() &&
          writing.sending.isEmpty() &&
          !goesBack
      return if (untouched) now?.suggestion.orEmpty() else emptyList()
    }

  /** Writes the suggestion, for the person to change or send. */
  fun takeSuggestion() = writing.giveBack(suggestion)

  /** Sends what is written; what did not go is given back. */
  fun send(steer: Boolean) =
    if (writing.edit == null) send(writing.take(), steer) else sendEdited(endOthers = false)

  /**
   * Sends what is written in the place of the message that is edited, where the library shows it.
   * `endOthers` ends what the Agent left running, which [Edit.ends] names.
   */
  fun sendEdited(endOthers: Boolean) {
    val row = writing.edit?.row ?: return
    val parts = writing.take()
    sendings += 1
    replacing = true
    moving {
      try {
        ask { chat.sendEdited(row, parts, endOthers) }
      } catch (failure: MobileException) {
        // Without its place it can only go at the end, and another edited by now stays.
        if (failure is MobileException.MessageGone || writing.edit != null) {
          writing.giveBack(parts)
          throw failure
        }
        writing.edit(row, parts)
        if (failure !is MobileException.OtherProcesses) throw failure
        writing.edit?.ends = failure.message
      } finally {
        replacing = false
      }
    }
  }

  /** One of Condr's own commands, as a message. */
  fun command(text: String) = send(listOf(ChatPart.Text(text)), steer = false)

  private fun send(parts: List<ChatPart>, steer: Boolean) {
    if (parts.isEmpty()) return
    val waits = now?.running == true || queue?.messages?.isNotEmpty() == true
    // The Server queues what has no Turn to join.
    val message = writing.sends(parts, queues = waits && !(steer && now?.steers == true))
    sendings += 1
    moving {
      try {
        ask { chat.send(parts, steer) }
        writing.sent(message)
      } catch (failure: MobileException) {
        writing.giveBack(message)
        throw failure
      }
    }
  }

  fun sendAgain(message: String) = act { chat.sendAgain(message) }

  fun sendNow(message: String) = act { chat.sendNow(message) }

  /** Back from the queue into the composer, and to its place where it was to have one. */
  fun takeBack(message: ChatQueued) = moving {
    val parts = ask { chat.takeBack(message.id) }
    val row = message.edits
    if (row == null) writing.giveBack(parts) else writing.edit(row, parts)
  }

  /** Whether the Agent changed files after the message in `row`, which stay if it is edited. */
  suspend fun filesStay(row: String): Boolean = withContext(reading) { chat.filesStay(row) }

  /**
   * Opens another Chat that begins as this one up to the answer in `row`; none where that failed,
   * or one is on its way.
   */
  suspend fun fork(row: String): PaneRef? {
    if (forking) return null
    forking = true
    try {
      return PaneRef(ref.address, ask { chat.fork(row) })
    } catch (failure: MobileException) {
      failure.message?.let(report)
      return null
    } finally {
      forking = false
    }
  }

  fun interrupt() = act { chat.interrupt() }

  /** Stops one subagent or background task (ADR 0121). */
  fun stopStep(step: String) = act { chat.stopStep(step) }

  /** Continue and Retry. */
  fun goOn() = act { chat.goOn() }

  fun trustFolder() = act { chat.trustFolder() }

  // Requests

  fun answer(request: String, answer: ChatAnswer) {
    if (request in answering) return
    answering += request
    scope.launch {
      try {
        ask { chat.answer(request, answer) }
      } catch (failure: MobileException) {
        failure.message?.let(report)
      } finally {
        answering -= request
      }
    }
  }

  /** Fetches a Request that came cut. */
  suspend fun wholeRequest(request: String) = ask { chat.wholeRequest(request) }

  private var form: Pair<String, QuestionForm>? = null

  /** What is chosen so far for a Request's questions, which its page may be left with. */
  fun form(request: String, questions: List<ChatQuestion>): QuestionForm =
    form?.takeIf { it.first == request }?.second
      ?: QuestionForm(questions).also { form = request to it }

  // What it runs with

  fun setAgent(agent: String) = act { chat.setAgent(agent) }

  fun setMode(mode: String) = act { chat.setMode(mode) }

  fun setModel(model: String) = act { chat.setModel(model) }

  fun setEffort(effort: String) = act { chat.setEffort(effort) }

  fun setFast(on: Boolean) = act { chat.setFast(on) }

  fun setUltracode(on: Boolean) = act { chat.setUltracode(on) }

  /** The one it runs with, as it is offered. */
  val model: ChatModelChoice?
    get() = offer?.models?.firstOrNull { it.id == now?.model }

  /** What `/` lists: `/fast` only with a model that has it. */
  val commands: List<ChatCommand>
    get() =
      offer?.commands.orEmpty().filterNot {
        it.fromCondr && it.name == "fast" && model?.fast == null
      }

  // Reading

  /** Those of a row. */
  suspend fun steps(row: String): List<ChatStep> = withContext(reading) { chat.steps(row) }

  suspend fun step(id: String): ChatStepContent? = withContext(reading) { chat.step(id) }

  suspend fun changedFile(turn: String, path: String): List<ChatDiff> =
    withContext(reading) { chat.changedFile(turn, path) }

  override suspend fun text(row: String): String? = withContext(reading) { chat.text(row) }
}
