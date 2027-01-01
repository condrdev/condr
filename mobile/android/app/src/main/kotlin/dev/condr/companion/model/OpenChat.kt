package dev.condr.companion.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.condr_mobile.ChatAnswer
import uniffi.condr_mobile.ChatCommand
import uniffi.condr_mobile.ChatDiff
import uniffi.condr_mobile.ChatFile
import uniffi.condr_mobile.ChatImage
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

/** How often the connection may drop an attachment before the person is asked. */
private const val MOST_DROPS = 3

/** The images open over the page, from the one at [at] on. */
class Viewing(val images: List<ChatImage>, val at: Int)

/**
 * The Chat on screen (ADR 0115): what the library last said of it, and what the person does in it.
 * Every member runs on the main thread. The library is read and waited on off it, and a refusal is
 * reported.
 */
class OpenChat(
  val ref: PaneRef,
  private val chat: ChatInterface,
  val writing: Writing,
  private val report: (String) -> Unit,
  private val waiting: CoroutineDispatcher = Dispatchers.IO,
  private val reading: CoroutineDispatcher = Dispatchers.Default,
) {
  private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
  private val changes = Channel<Unit>(Channel.CONFLATED)
  private val taking = Mutex()

  var conversation by mutableStateOf(Conversation())
    private set

  /** None until the library said. */
  var now: ChatNow? by mutableStateOf(null)
    private set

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

  /** Moves whenever a message goes out, for the list to follow it. */
  var sendings by mutableIntStateOf(0)
    private set

  /** The Requests whose answer is on its way. */
  var answering: Set<String> by mutableStateOf(emptySet())
    private set

  /** Moves whenever the phone has caught up, for what could not be fetched before. */
  var catchUps by mutableIntStateOf(0)
    private set

  /** The page's own, since the row they were opened from may go meanwhile. */
  var viewing: Viewing? by mutableStateOf(null)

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
    writing.page = this
    scope.launch { for (change in changes) take() }
    changed()
  }

  /** The library has something new. */
  fun changed() {
    changes.trySend(Unit)
  }

  private suspend fun take() = taking.withLock {
    val before = conversation
    val (said, after) =
      withContext(reading) { chat.take().let { said -> said to before.after(said) } }
    conversation = after
    said.queue?.let { queue = it }
    if (said.order != null || said.rows.isNotEmpty() || said.queue != null) writing.moved()
    said.requests?.let { requests = it.sortedByDescending { request -> request.blocking } }
    said.offer?.let { offer = it }
    if (said.steps) stepsRevision += 1
    said.now?.let {
      if (now?.updating != false && !it.updating) catchUps += 1
      now = it
    }
    if (now?.updating == false) uploadRest()
  }

  /** The page is gone: the phone no longer watches the Chat. */
  fun leave() {
    if (writing.page === this) writing.page = null
    scope.cancel()
    chat.leave()
  }

  private suspend fun <T> ask(call: ChatInterface.() -> T): T {
    try {
      return withContext(waiting) { chat.call() }
    } finally {
      changed()
    }
  }

  private fun act(call: ChatInterface.() -> Unit) {
    scope.launch {
      try {
        ask(call)
      } catch (failure: MobileException) {
        failure.message?.let(report)
      }
    }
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
        ask { sendEdited(row, parts, endOthers) }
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
        ask { send(parts, steer) }
        writing.sent(message)
      } catch (failure: MobileException) {
        writing.giveBack(message)
        throw failure
      }
    }
  }

  /** For what is nowhere else meanwhile: leaving the page does not lose a message on its way. */
  private fun moving(message: suspend () -> Unit) {
    writing.scope.launch {
      try {
        message()
      } catch (failure: MobileException) {
        failure.message?.let(report)
      }
    }
  }

  fun sendAgain(message: String) = act { sendAgain(message) }

  fun sendNow(message: String) = act { sendNow(message) }

  /** Back from the queue into the composer, and to its place where it was to have one. */
  fun takeBack(message: ChatQueued) = moving {
    val parts = ask { takeBack(message.id) }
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
      return PaneRef(ref.address, ask { fork(row) })
    } catch (failure: MobileException) {
      failure.message?.let(report)
      return null
    } finally {
      forking = false
    }
  }

  fun interrupt() = act { interrupt() }

  /** Continue and Retry. */
  fun goOn() = act { goOn() }

  fun trustFolder() = act { trustFolder() }

  // Requests

  fun answer(request: String, answer: ChatAnswer) {
    if (request in answering) return
    answering += request
    scope.launch {
      try {
        ask { answer(request, answer) }
      } catch (failure: MobileException) {
        failure.message?.let(report)
      } finally {
        answering -= request
      }
    }
  }

  /** Fetches a Request that came cut. */
  suspend fun wholeRequest(request: String) = ask { wholeRequest(request) }

  private var form: Pair<String, QuestionForm>? = null

  /** What is chosen so far for a Request's questions, which its page may be left with. */
  fun form(request: String, questions: List<ChatQuestion>): QuestionForm =
    form?.takeIf { it.first == request }?.second
      ?: QuestionForm(questions).also { form = request to it }

  // What it runs with

  fun setAgent(agent: String) = act { setAgent(agent) }

  fun setMode(mode: String) = act { setMode(mode) }

  fun setModel(model: String) = act { setModel(model) }

  fun setEffort(effort: String) = act { setEffort(effort) }

  fun setFast(on: Boolean) = act { setFast(on) }

  fun setUltracode(on: Boolean) = act { setUltracode(on) }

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

  /** Whether the page before the first row is on its way. */
  private var bringing = false

  /** Moves whenever such a page came, one without a row of its own too. */
  var earlierPages by mutableIntStateOf(0)
    private set

  /** Why it did not come, until it is asked for again. */
  var earlierProblem: String? by mutableStateOf(null)
    private set

  fun loadEarlier() {
    if (bringing) return
    bringing = true
    earlierProblem = null
    scope.launch {
      try {
        ask { loadEarlier() }
        take()
        earlierPages += 1
      } catch (failure: MobileException) {
        earlierProblem = failure.message.orEmpty()
      } finally {
        bringing = false
      }
    }
  }

  /** Those of a row. */
  suspend fun steps(row: String): List<ChatStep> = withContext(reading) { chat.steps(row) }

  suspend fun step(id: String): ChatStepContent? = withContext(reading) { chat.step(id) }

  suspend fun changedFile(turn: String, path: String): List<ChatDiff> =
    withContext(reading) { chat.changedFile(turn, path) }

  /** A row's text as it was written, for Copy and Select text. */
  suspend fun text(row: String): String? = withContext(reading) { chat.text(row) }

  /** The files that fit what follows an `@`; none where they cannot be had. */
  suspend fun files(query: String): List<ChatFile> =
    try {
      withContext(waiting) { chat.searchFiles(query) }
    } catch (_: MobileException) {
      emptyList()
    }

  suspend fun image(id: String): ByteArray = withContext(waiting) { chat.image(id) }

  // What goes with a message

  /** It may be ready only after the page was left, or opened again. */
  fun attach(attachment: Attachment) {
    writing.attach(attachment)
    val open = writing.page ?: this
    if (open.now?.updating == false) open.upload(attachment)
  }

  /** One that did not go up, once more. */
  fun attachAgain(attachment: Attachment) {
    attachment.drops = 0
    upload(attachment)
  }

  /** Choosing a photo leaves the app, whose connections end meanwhile (ADR 0040). */
  private fun uploadRest() =
    writing.allAttached.filter { it.part == null && it.problem == null }.forEach(::upload)

  private fun upload(attachment: Attachment) {
    val source = attachment.source ?: return
    if (attachment.goingUp) return
    attachment.goingUp = true
    attachment.problem = null
    writing.scope.launch {
      try {
        val part =
          withContext(waiting) {
            when (source) {
              is Attachment.Source.Picture ->
                chat.uploadImage(source.jpeg, "image/jpeg", attachment.name)
              is Attachment.Source.Copy ->
                chat.uploadFile(source.file.path).also { attachment.dropCopy() }
            }
          }
        attachment.part = DraftPart.of(part)
        writing.attachedChanged()
      } catch (failure: MobileException) {
        attachment.drops += 1
        if (failure !is MobileException.Connection || attachment.drops == MOST_DROPS)
          attachment.problem = failure.message
      } finally {
        attachment.goingUp = false
      }
      // One the connection dropped goes up again as soon as the open Chat has caught up.
      writing.page?.changed()
    }
  }
}
